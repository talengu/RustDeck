mod config;
mod events;
mod net;
mod obs;
mod paths;
mod platform;
mod plugin;
mod state;
mod web;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::Context;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use crate::config::Config;
use crate::events::ServerEvent;
use crate::platform::create_platform;
use crate::state::AppState;

#[cfg(target_os = "macos")]
mod menubar {
    unsafe extern "C" {
        pub fn rustdeck_menubar_start();
    }
}

static CONTROLLER: OnceLock<Arc<WebController>> = OnceLock::new();

enum WebCommand {
    Start,
    Stop,
    Shutdown,
}

/// 控制 Web 服务的启停；菜单栏通过全局实例调用。
struct WebController {
    tx: UnboundedSender<WebCommand>,
    running: Arc<AtomicBool>,
    port: u16,
}

impl WebController {
    fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    fn toggle(&self) {
        let command = if self.is_running() {
            WebCommand::Stop
        } else {
            WebCommand::Start
        };
        let _ = self.tx.send(command);
    }

    fn open_panel(&self) {
        let url = format!("http://127.0.0.1:{}/", self.port);
        if let Err(err) = std::process::Command::new("open").arg(&url).spawn() {
            tracing::warn!(error = %err, url, "failed to open panel");
        }
    }

    fn open_settings(&self) {
        if !self.is_running() {
            let _ = self.tx.send(WebCommand::Start);
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        let url = format!("http://127.0.0.1:{}/settings", self.port);
        if let Err(err) = std::process::Command::new("open").arg(&url).spawn() {
            tracing::warn!(error = %err, url, "failed to open settings");
        }
    }

    fn shutdown(&self) {
        let _ = self.tx.send(WebCommand::Shutdown);
    }
}

fn main() -> anyhow::Result<()> {
    init_tracing();

    let config_path = config::default_config_path();
    let config = Config::load_or_create(&config_path)?;
    tracing::info!(
        path = %config_path.display(),
        title = %config.ui.title,
        buttons = config.buttons.len(),
        "config loaded"
    );

    let addr = format!("{}:{}", config.server.bind, config.server.port);
    addr.parse::<SocketAddr>()
        .with_context(|| format!("invalid bind address: {addr}"))?;
    let port = config.server.port;

    let platform = create_platform();
    let capabilities = platform.capabilities.clone();
    tracing::info!(
        platform = capabilities.platform,
        master_volume = capabilities.master_volume,
        app_volume = capabilities.app_volume,
        now_playing = capabilities.now_playing,
        media = capabilities.media,
        "platform backend ready"
    );

    let (events, _) = tokio::sync::broadcast::channel::<ServerEvent>(64);
    let plugins_dir = paths::plugins_dir(&config_path);
    let plugins = Arc::new(plugin::PluginRegistry::load(&plugins_dir));
    tracing::info!(
        dir = %plugins_dir.display(),
        count = plugins.len(),
        "plugins ready"
    );
    let state = Arc::new(AppState::new(config, config_path, platform, plugins, events));

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("failed to create async runtime")?;
    spawn_status_poller(&runtime.handle().clone(), state.clone());

    let (tx, rx) = unbounded_channel();
    let running = Arc::new(AtomicBool::new(false));
    let controller = Arc::new(WebController {
        tx,
        running: running.clone(),
        port,
    });
    let _ = CONTROLLER.set(controller.clone());

    runtime.spawn(run_web_coordinator(rx, state, addr, running));
    let _ = controller.tx.send(WebCommand::Start);

    #[cfg(target_os = "macos")]
    {
        if std::env::var("RUSTDECK_NO_MENUBAR").is_err() {
            tracing::info!("starting menu bar");
            // 主线程进入 AppKit 事件循环；Web 服务在 Tokio 线程中运行。
            unsafe { menubar::rustdeck_menubar_start() };
            return Ok(());
        }
    }

    // 无菜单栏（其它平台或显式关闭）时阻塞等待 Ctrl+C。
    runtime.block_on(async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to listen for ctrl-c");
        }
    });
    let _ = controller.tx.send(WebCommand::Shutdown);
    std::thread::sleep(Duration::from_millis(150));
    Ok(())
}

async fn run_web_coordinator(
    mut rx: UnboundedReceiver<WebCommand>,
    state: Arc<AppState>,
    bind: String,
    running: Arc<AtomicBool>,
) {
    let mut server: Option<tokio::task::JoinHandle<()>> = None;

    while let Some(command) = rx.recv().await {
        match command {
            WebCommand::Start => {
                if server.is_some() {
                    continue;
                }
                match tokio::net::TcpListener::bind(&bind).await {
                    Ok(listener) => {
                        let app = web::router(state.clone());
                        let flag = running.clone();
                        let handle = tokio::spawn(async move {
                            if let Err(err) = axum::serve(listener, app).await {
                                tracing::error!(error = %err, "web server stopped unexpectedly");
                            }
                            flag.store(false, Ordering::Relaxed);
                        });
                        running.store(true, Ordering::Relaxed);
                        server = Some(handle);
                        tracing::info!(addr = %bind, "rustdeck web server listening");
                    }
                    Err(err) => {
                        running.store(false, Ordering::Relaxed);
                        tracing::error!(addr = %bind, error = %err, "failed to bind web server");
                    }
                }
            }
            WebCommand::Stop => {
                if let Some(handle) = server.take() {
                    handle.abort();
                    let _ = handle.await;
                }
                running.store(false, Ordering::Relaxed);
                tracing::info!("rustdeck web server stopped");
            }
            WebCommand::Shutdown => {
                if let Some(handle) = server.take() {
                    handle.abort();
                    let _ = handle.await;
                }
                running.store(false, Ordering::Relaxed);
                break;
            }
        }
    }
}

fn init_tracing() {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rustdeck=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();
}

fn spawn_status_poller(handle: &tokio::runtime::Handle, state: Arc<AppState>) {
    handle.spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            if state.events.receiver_count() == 0 {
                continue;
            }
            state.broadcast(ServerEvent::Status(state.snapshot().await));
        }
    });
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
#[allow(dead_code)]
pub extern "C" fn rustdeck_web_running() -> i32 {
    CONTROLLER
        .get()
        .map(|controller| controller.is_running() as i32)
        .unwrap_or(0)
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
#[allow(dead_code)]
pub extern "C" fn rustdeck_toggle_web() {
    if let Some(controller) = CONTROLLER.get() {
        controller.toggle();
    }
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
#[allow(dead_code)]
pub extern "C" fn rustdeck_open_panel() {
    if let Some(controller) = CONTROLLER.get() {
        controller.open_panel();
    }
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
#[allow(dead_code)]
pub extern "C" fn rustdeck_open_settings() {
    if let Some(controller) = CONTROLLER.get() {
        controller.open_settings();
    }
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
#[allow(dead_code)]
pub extern "C" fn rustdeck_quit() {
    if let Some(controller) = CONTROLLER.get() {
        controller.shutdown();
    }
    std::process::exit(0);
}
