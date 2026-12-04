use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::{RwLock, broadcast};

use crate::config::Config;
use crate::events::{ServerEvent, StatusSnapshot};
use crate::platform::{AudioController, Capabilities, InputController, MediaController, Platform};
use crate::plugin::PluginRegistry;

pub struct AppState {
    pub config: Arc<RwLock<Config>>,
    pub config_path: PathBuf,
    pub audio: Arc<dyn AudioController>,
    pub media: Arc<dyn MediaController>,
    pub input: Arc<dyn InputController>,
    pub capabilities: Capabilities,
    pub plugins: Arc<PluginRegistry>,
    pub events: broadcast::Sender<ServerEvent>,
}

impl AppState {
    pub fn new(
        config: Config,
        config_path: PathBuf,
        platform: Platform,
        plugins: Arc<PluginRegistry>,
        events: broadcast::Sender<ServerEvent>,
    ) -> Self {
        Self {
            config: Arc::new(RwLock::new(config)),
            config_path,
            audio: platform.audio,
            media: platform.media,
            input: platform.input,
            capabilities: platform.capabilities,
            plugins,
            events,
        }
    }

    pub async fn snapshot(&self) -> StatusSnapshot {
        let master_volume = self.audio.get_master_volume().unwrap_or_else(|err| {
            tracing::warn!(error = %err, "failed to read master volume");
            0
        });
        let muted = self.audio.is_muted().unwrap_or_else(|err| {
            tracing::warn!(error = %err, "failed to read mute state");
            false
        });
        let now_playing = match self.media.now_playing() {
            Ok(now_playing) => now_playing,
            Err(err) => {
                tracing::warn!(error = %err, "failed to read now playing");
                None
            }
        };
        StatusSnapshot::new(master_volume, muted, now_playing)
    }

    pub fn broadcast(&self, event: ServerEvent) {
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::broadcast;

    fn test_state(events: broadcast::Sender<ServerEvent>) -> AppState {
        let plugins = Arc::new(PluginRegistry::load(std::path::Path::new(
            "__rustdeck_missing_plugins__",
        )));
        AppState::new(
            Config::default(),
            std::path::PathBuf::from("config.toml"),
            crate::platform::mock_platform(),
            plugins,
            events,
        )
    }

    #[tokio::test]
    async fn snapshot_reflects_backend_state() {
        let (tx, _rx) = broadcast::channel(8);
        let state = test_state(tx);
        let snapshot = state.snapshot().await;
        assert_eq!(snapshot.master_volume, 40);
        assert!(!snapshot.muted);
        assert_eq!(
            snapshot.now_playing.as_ref().map(|np| np.title.as_str()),
            Some("示例歌曲")
        );
    }

    #[tokio::test]
    async fn broadcast_reaches_subscriber() {
        let (tx, mut rx) = broadcast::channel(8);
        let state = test_state(tx);
        state.broadcast(ServerEvent::ConfigUpdated);
        assert!(matches!(
            rx.try_recv().unwrap(),
            ServerEvent::ConfigUpdated
        ));
    }

    #[tokio::test]
    async fn config_is_shared_and_mutable() {
        let (tx, _rx) = broadcast::channel(8);
        let state = test_state(tx);
        state.config.write().await.ui.title = "新标题".to_string();
        assert_eq!(state.config.read().await.ui.title, "新标题");
    }
}
