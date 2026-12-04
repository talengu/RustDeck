use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server: ServerConfig,
    pub ui: UiConfig,
    pub obs: ObsConfig,
    pub input: InputConfig,
    pub buttons: Vec<Button>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server: ServerConfig::default(),
            ui: UiConfig::default(),
            obs: ObsConfig::default(),
            input: InputConfig::default(),
            buttons: default_buttons(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub bind: String,
    pub port: u16,
    pub auth_token: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: "0.0.0.0".to_string(),
            port: 8765,
            auth_token: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub title: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            title: "RustDeck".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObsConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub password: String,
    /// 用于读取静音状态的 OBS 输入源名称（为空则不显示麦克风状态）。
    pub mic_input: String,
    /// 用于读取摄像头源显隐状态的场景名与源名（为空则不显示摄像头状态）。
    pub webcam_scene: String,
    pub webcam_source: String,
}

impl Default for ObsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "127.0.0.1".to_string(),
            port: 4455,
            password: String::new(),
            mic_input: String::new(),
            webcam_scene: String::new(),
            webcam_source: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputConfig {
    /// 是否启用虚拟触控板（鼠标移动 / 点击 / 滚轮）。
    pub trackpad: bool,
    /// 是否启用远程文本输入（把网页文字注入到 Mac 当前焦点）。
    pub remote_text: bool,
}

impl Default for InputConfig {
    fn default() -> Self {
        Self {
            trackpad: true,
            remote_text: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Button {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub icon: String,
    /// 按钮强调色，空字符串表示使用默认配色；格式为 `#RRGGBB`。
    #[serde(default)]
    pub color: String,
    /// 按钮尺寸，默认 `medium`，用于实现类似桌面小组件的放大/缩小。
    #[serde(default)]
    pub size: ButtonSize,
    /// 是否在控制面板显示；`false` 时保留配置但不在面板渲染。
    #[serde(default = "default_true")]
    pub visible: bool,
    pub action: Action,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ButtonSize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    VolumeSet { level: u8 },
    VolumeChange { delta: i32 },
    VolumeMuteToggle,
    Media { command: MediaCommand },
    Plugin { plugin_id: String, entry: String },
    LaunchApp { app: String },
    SendKey { key: String },
    PointerClick { button: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaCommand {
    PlayPause,
    Next,
    Prev,
    Stop,
}

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("failed to read config: {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("failed to parse config: {}", path.display()))
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let text = toml::to_string_pretty(self).context("failed to serialize config")?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create directory: {}", parent.display()))?;
        }
        fs::write(path, text)
            .with_context(|| format!("failed to write config: {}", path.display()))?;
        Ok(())
    }

    pub fn load_or_create(path: &Path) -> anyhow::Result<Self> {
        if path.exists() {
            let mut config = Self::load(path)?;
            // 旧版默认音量按钮已并入音量卡片，启动时做一次清理并写回
            if config.remove_legacy_volume_buttons() {
                config.save(path)?;
            }
            Ok(config)
        } else {
            let config = Self::default();
            config.save(path)?;
            Ok(config)
        }
    }

    /// 旧版默认配置把「音量 - / 音量 + / 静音」放在按钮网格里。
    /// 现在这些控制已合并进音量滑块卡片，检测到完整三件套时一次性移除。
    fn remove_legacy_volume_buttons(&mut self) -> bool {
        let has = |id: &str, action: &Action| {
            self.buttons
                .iter()
                .any(|button| button.id == id && &button.action == action)
        };
        let legacy = has("vol_down", &Action::VolumeChange { delta: -5 })
            && has("vol_up", &Action::VolumeChange { delta: 5 })
            && has("mute", &Action::VolumeMuteToggle);
        if !legacy {
            return false;
        }

        let before = self.buttons.len();
        self.buttons.retain(|button| {
            !matches!(
                (button.id.as_str(), &button.action),
                ("vol_down", Action::VolumeChange { delta: -5 })
                    | ("vol_up", Action::VolumeChange { delta: 5 })
                    | ("mute", Action::VolumeMuteToggle)
            )
        });
        self.buttons.len() != before
    }
}

pub fn default_config_path() -> PathBuf {
    crate::paths::default_config_path()
}

fn default_buttons() -> Vec<Button> {
    vec![
        Button {
            id: "prev".to_string(),
            label: "上一首".to_string(),
            icon: "⏮".to_string(),
            color: String::new(),
            size: ButtonSize::Medium,
            visible: true,
            action: Action::Media {
                command: MediaCommand::Prev,
            },
        },
        Button {
            id: "play_pause".to_string(),
            label: "播放/暂停".to_string(),
            icon: "⏯".to_string(),
            color: String::new(),
            size: ButtonSize::Medium,
            visible: true,
            action: Action::Media {
                command: MediaCommand::PlayPause,
            },
        },
        Button {
            id: "next".to_string(),
            label: "下一首".to_string(),
            icon: "⏭".to_string(),
            color: String::new(),
            size: ButtonSize::Medium,
            visible: true,
            action: Action::Media {
                command: MediaCommand::Next,
            },
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("rustdeck-{name}-{}-{unique}", std::process::id()))
    }

    #[test]
    fn default_config_roundtrip() {
        let config = Config::default();
        let text = toml::to_string_pretty(&config).unwrap();
        let parsed: Config = toml::from_str(&text).unwrap();
        assert_eq!(config, parsed);
    }

    #[test]
    fn parses_spec_example() {
        let text = r#"
[server]
bind = "0.0.0.0"
port = 8765
auth_token = ""

[ui]
title = "我的控制台"

[[buttons]]
id = "vol_down"
label = "音量 -"
icon = "🔉"
action = { type = "volume_change", delta = -5 }

[[buttons]]
id = "mute"
label = "静音"
icon = "🔇"
action = { type = "volume_mute_toggle" }

[[buttons]]
id = "play_pause"
label = "播放/暂停"
icon = "⏯"
action = { type = "media", command = "play_pause" }

[[buttons]]
id = "script"
label = "脚本"
action = { type = "plugin", plugin_id = "example", entry = "on_press" }
"#;
        let config: Config = toml::from_str(text).unwrap();
        assert_eq!(config.server.port, 8765);
        assert_eq!(config.ui.title, "我的控制台");
        assert_eq!(config.buttons.len(), 4);
        assert!(config.input.remote_text);
        assert_eq!(config.buttons[0].size, ButtonSize::Medium);
        assert_eq!(config.buttons[0].action, Action::VolumeChange { delta: -5 });
        assert_eq!(config.buttons[1].action, Action::VolumeMuteToggle);
        assert_eq!(
            config.buttons[2].action,
            Action::Media {
                command: MediaCommand::PlayPause
            }
        );
        assert_eq!(
            config.buttons[3].action,
            Action::Plugin {
                plugin_id: "example".to_string(),
                entry: "on_press".to_string()
            }
        );
    }

    #[test]
    fn omitted_sections_fall_back_to_defaults() {
        let config: Config = toml::from_str("").unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn load_or_create_writes_default_file() {
        let path = temp_path("config").join("config.toml");
        let config = Config::load_or_create(&path).unwrap();
        assert!(path.exists());
        assert_eq!(config, Config::default());

        let reloaded = Config::load(&path).unwrap();
        assert_eq!(reloaded, config);

        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn load_or_create_removes_legacy_volume_buttons() {
        let path = temp_path("legacy-volume").join("config.toml");
        let mut config = Config::default();
        let legacy = [
            ("vol_down", "音量 -", Action::VolumeChange { delta: -5 }),
            ("vol_up", "音量 +", Action::VolumeChange { delta: 5 }),
            ("mute", "静音", Action::VolumeMuteToggle),
        ];
        for (index, (id, label, action)) in legacy.into_iter().enumerate() {
            config.buttons.insert(
                index,
                Button {
                    id: id.to_string(),
                    label: label.to_string(),
                    icon: String::new(),
                    color: String::new(),
                    size: ButtonSize::Medium,
                    visible: true,
                    action,
                },
            );
        }
        let total = config.buttons.len();
        config.save(&path).unwrap();

        let loaded = Config::load_or_create(&path).unwrap();
        assert_eq!(loaded.buttons.len(), total - 3);
        assert!(loaded
            .buttons
            .iter()
            .any(|button| button.id == "play_pause"));

        // 迁移结果已写回文件，重启不会反复处理
        let reloaded = Config::load(&path).unwrap();
        assert_eq!(reloaded, loaded);

        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
