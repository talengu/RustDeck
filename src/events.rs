use serde::{Deserialize, Serialize};

use crate::platform::{NowPlaying, now_unix};

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerEvent {
    Status(StatusSnapshot),
    ConfigUpdated,
    PluginError { plugin_id: String, message: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusSnapshot {
    pub master_volume: u8,
    pub muted: bool,
    pub now_playing: Option<NowPlaying>,
    pub timestamp: i64,
}

impl StatusSnapshot {
    pub fn new(master_volume: u8, muted: bool, now_playing: Option<NowPlaying>) -> Self {
        Self {
            master_volume,
            muted,
            now_playing,
            timestamp: now_unix(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_event_serializes_with_type_and_data() {
        let event = ServerEvent::Status(StatusSnapshot::new(45, false, None));
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "status");
        assert_eq!(json["data"]["master_volume"], 45);
        assert_eq!(json["data"]["muted"], false);
        assert!(json["data"]["timestamp"].is_i64());
    }

    #[test]
    fn config_updated_event_serializes_with_type_only() {
        let json = serde_json::to_value(ServerEvent::ConfigUpdated).unwrap();
        assert_eq!(json["type"], "config_updated");
    }

    #[test]
    fn plugin_error_event_carries_details() {
        let event = ServerEvent::PluginError {
            plugin_id: "example".to_string(),
            message: "boom".to_string(),
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "plugin_error");
        assert_eq!(json["data"]["plugin_id"], "example");
        assert_eq!(json["data"]["message"], "boom");
    }
}
