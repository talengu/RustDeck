use std::sync::Mutex;

use super::{
    AppSession, AudioController, InputController, InstalledApp, MediaController, NowPlaying,
    PlatformError, PlatformResult,
};

pub struct MockBackend {
    volume: Mutex<u8>,
    muted: Mutex<bool>,
    playing: Mutex<bool>,
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MockBackend {
    pub fn new() -> Self {
        Self {
            volume: Mutex::new(40),
            muted: Mutex::new(false),
            playing: Mutex::new(false),
        }
    }
}

impl AudioController for MockBackend {
    fn get_master_volume(&self) -> PlatformResult<u8> {
        Ok(*self.volume.lock().unwrap())
    }

    fn set_master_volume(&self, level: u8) -> PlatformResult<()> {
        let level = level.min(100);
        *self.volume.lock().unwrap() = level;
        tracing::info!(level, "[mock] master volume set");
        Ok(())
    }

    fn change_master_volume(&self, delta: i32) -> PlatformResult<u8> {
        let mut volume = self.volume.lock().unwrap();
        let next = (*volume as i32 + delta).clamp(0, 100) as u8;
        *volume = next;
        tracing::info!(delta, level = next, "[mock] master volume changed");
        Ok(next)
    }

    fn is_muted(&self) -> PlatformResult<bool> {
        Ok(*self.muted.lock().unwrap())
    }

    fn toggle_mute(&self) -> PlatformResult<bool> {
        let mut muted = self.muted.lock().unwrap();
        *muted = !*muted;
        tracing::info!(muted = *muted, "[mock] mute toggled");
        Ok(*muted)
    }

    fn list_app_sessions(&self) -> PlatformResult<Vec<AppSession>> {
        Ok(vec![AppSession {
            id: "mock-player".to_string(),
            name: "Mock Player".to_string(),
            volume: 30,
        }])
    }

    fn set_app_volume(&self, session_id: &str, level: u8) -> PlatformResult<()> {
        if session_id == "mock-player" {
            tracing::info!(level = level.min(100), "[mock] app volume set");
            Ok(())
        } else {
            Err(PlatformError::Backend(format!(
                "unknown session: {session_id}"
            )))
        }
    }
}

impl MediaController for MockBackend {
    fn play_pause(&self) -> PlatformResult<()> {
        let mut playing = self.playing.lock().unwrap();
        *playing = !*playing;
        tracing::info!(playing = *playing, "[mock] play_pause");
        Ok(())
    }

    fn next(&self) -> PlatformResult<()> {
        tracing::info!("[mock] next");
        Ok(())
    }

    fn prev(&self) -> PlatformResult<()> {
        tracing::info!("[mock] prev");
        Ok(())
    }

    fn stop(&self) -> PlatformResult<()> {
        *self.playing.lock().unwrap() = false;
        tracing::info!("[mock] stop");
        Ok(())
    }

    fn now_playing(&self) -> PlatformResult<Option<NowPlaying>> {
        Ok(Some(NowPlaying {
            title: "示例歌曲".to_string(),
            artist: "示例艺术家".to_string(),
            playing: *self.playing.lock().unwrap(),
        }))
    }
}

impl InputController for MockBackend {
    fn move_pointer(&self, dx: i32, dy: i32) -> PlatformResult<()> {
        tracing::info!(dx, dy, "[mock] pointer move");
        Ok(())
    }

    fn click(&self, button: &str) -> PlatformResult<()> {
        tracing::info!(button, "[mock] pointer click");
        Ok(())
    }

    fn scroll(&self, dx: i32, dy: i32) -> PlatformResult<()> {
        tracing::info!(dx, dy, "[mock] pointer scroll");
        Ok(())
    }

    fn press_key(&self, key: &str) -> PlatformResult<()> {
        tracing::info!(key, "[mock] key press");
        Ok(())
    }

    fn type_text(&self, text: &str) -> PlatformResult<()> {
        tracing::info!(len = text.chars().count(), "[mock] type text");
        Ok(())
    }

    fn launch_app(&self, app: &str) -> PlatformResult<()> {
        tracing::info!(app, "[mock] launch app");
        Ok(())
    }

    fn list_apps(&self) -> PlatformResult<Vec<InstalledApp>> {
        Ok(vec![])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_is_clamped() {
        let backend = MockBackend::new();
        assert_eq!(backend.change_master_volume(1000).unwrap(), 100);
        assert_eq!(backend.change_master_volume(-1000).unwrap(), 0);
        backend.set_master_volume(45).unwrap();
        assert_eq!(backend.get_master_volume().unwrap(), 45);
    }

    #[test]
    fn mute_toggles() {
        let backend = MockBackend::new();
        assert!(!backend.is_muted().unwrap());
        assert!(backend.toggle_mute().unwrap());
        assert!(backend.is_muted().unwrap());
        assert!(!backend.toggle_mute().unwrap());
    }

    #[test]
    fn play_pause_changes_now_playing_state() {
        let backend = MockBackend::new();
        let before = backend.now_playing().unwrap().unwrap();
        backend.play_pause().unwrap();
        let after = backend.now_playing().unwrap().unwrap();
        assert_ne!(before.playing, after.playing);
        assert_eq!(before.title, after.title);
    }

    #[test]
    fn unknown_app_session_is_rejected() {
        let backend = MockBackend::new();
        assert!(backend.set_app_volume("nope", 20).is_err());
        assert!(backend.set_app_volume("mock-player", 20).is_ok());
    }
}
