use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

pub mod mock;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppSession {
    pub id: String,
    pub name: String,
    pub volume: u8,
}

/// 已安装应用（用于设置页选择启动目标）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct InstalledApp {
    /// `.app` 文件名（不含扩展名），如 `MediaCenter`
    pub name: String,
    /// Info.plist 中的显示名，如 `VidHub`
    pub display_name: String,
    pub bundle_id: String,
    pub path: String,
}

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("this platform does not support {0}")]
    Unsupported(&'static str),
    #[error("permission denied: {0}")]
    PermissionDenied(&'static str),
    #[error("audio device unavailable: {0}")]
    DeviceUnavailable(String),
    #[error("{0}")]
    Backend(String),
}

pub type PlatformResult<T> = Result<T, PlatformError>;

pub trait AudioController: Send + Sync {
    fn get_master_volume(&self) -> PlatformResult<u8>;
    fn set_master_volume(&self, level: u8) -> PlatformResult<()>;
    fn change_master_volume(&self, delta: i32) -> PlatformResult<u8>;
    fn is_muted(&self) -> PlatformResult<bool>;
    fn toggle_mute(&self) -> PlatformResult<bool>;
    fn list_app_sessions(&self) -> PlatformResult<Vec<AppSession>>;
    fn set_app_volume(&self, session_id: &str, level: u8) -> PlatformResult<()>;
}

pub trait MediaController: Send + Sync {
    fn play_pause(&self) -> PlatformResult<()>;
    fn next(&self) -> PlatformResult<()>;
    fn prev(&self) -> PlatformResult<()>;
    fn stop(&self) -> PlatformResult<()>;
    fn now_playing(&self) -> PlatformResult<Option<NowPlaying>>;
}

/// 系统级输入注入：鼠标、键盘与应用启动（macOS 走 CGEvent，需要「辅助功能」权限）。
pub trait InputController: Send + Sync {
    fn move_pointer(&self, dx: i32, dy: i32) -> PlatformResult<()>;
    fn click(&self, button: &str) -> PlatformResult<()>;
    fn scroll(&self, dx: i32, dy: i32) -> PlatformResult<()>;
    fn press_key(&self, key: &str) -> PlatformResult<()>;
    fn type_text(&self, text: &str) -> PlatformResult<()>;
    fn launch_app(&self, app: &str) -> PlatformResult<()>;
    fn list_apps(&self) -> PlatformResult<Vec<InstalledApp>>;
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Capabilities {
    pub platform: &'static str,
    pub master_volume: bool,
    pub app_volume: bool,
    pub now_playing: bool,
    pub media: bool,
    pub pointer: bool,
    pub keyboard: bool,
    pub app_launch: bool,
}

pub struct Platform {
    pub audio: Arc<dyn AudioController>,
    pub media: Arc<dyn MediaController>,
    pub input: Arc<dyn InputController>,
    pub capabilities: Capabilities,
}

pub fn create_platform() -> Platform {
    let requested = std::env::var("RUSTDECK_BACKEND").unwrap_or_default();
    match requested.as_str() {
        "mock" => mock_platform(),
        "native" | "" => native_platform(),
        other => {
            tracing::warn!(backend = other, "unknown RUSTDECK_BACKEND, falling back to mock");
            mock_platform()
        }
    }
}

pub(crate) fn mock_platform() -> Platform {
    let backend = Arc::new(mock::MockBackend::new());
    Platform {
        audio: backend.clone(),
        media: backend.clone(),
        input: backend,
        capabilities: Capabilities {
            platform: "mock",
            master_volume: true,
            app_volume: true,
            now_playing: true,
            media: true,
            pointer: true,
            keyboard: true,
            app_launch: true,
        },
    }
}

#[cfg(target_os = "macos")]
fn native_platform() -> Platform {
    let backend = Arc::new(macos::MacBackend::new());
    Platform {
        audio: backend.clone(),
        media: backend.clone(),
        input: backend,
        capabilities: Capabilities {
            platform: "macos",
            master_volume: true,
            app_volume: false,
            now_playing: false,
            media: true,
            pointer: true,
            keyboard: true,
            app_launch: true,
        },
    }
}

#[cfg(target_os = "windows")]
fn native_platform() -> Platform {
    let backend = Arc::new(windows::WinBackend::new());
    Platform {
        audio: backend.clone(),
        media: backend.clone(),
        input: backend,
        capabilities: Capabilities {
            platform: "windows",
            master_volume: true,
            app_volume: false,
            now_playing: false,
            media: true,
            pointer: true,
            keyboard: true,
            app_launch: true,
        },
    }
}

#[cfg(target_os = "linux")]
fn native_platform() -> Platform {
    let backend = Arc::new(linux::LinuxBackend::new());
    let capabilities = backend.capabilities();
    Platform {
        audio: backend.clone(),
        media: backend.clone(),
        input: backend,
        capabilities,
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn native_platform() -> Platform {
    tracing::warn!("native backend is not implemented on this platform, using mock");
    mock_platform()
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
