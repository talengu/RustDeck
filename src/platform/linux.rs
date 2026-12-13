use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::{
    AppSession, AudioController, Capabilities, InputController, InstalledApp, MediaController,
    NowPlaying, PlatformError, PlatformResult,
};

/// Linux 原生后端：通过系统自带的命令行工具控制音量、媒体、输入与应用启动。
///
/// - 音量：`pactl`（PulseAudio / PipeWire-pulse），回退 `wpctl`（WirePlumber）
/// - 媒体：`playerctl`，回退发送 XF86 媒体键
/// - 输入：X11 用 `xdotool`，Wayland 用 `ydotool`
/// - 应用：扫描 `.desktop` 桌面入口，用 `gio launch` 或直接执行 `Exec`
pub struct LinuxBackend {
    audio: Option<AudioTool>,
    playerctl: bool,
    input: Option<InputTool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AudioTool {
    Pactl,
    Wpctl,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InputTool {
    Xdotool,
    Ydotool,
}

const MOD_SHIFT: u8 = 1;
const MOD_CTRL: u8 = 2;
const MOD_ALT: u8 = 4;
const MOD_WIN: u8 = 8;

impl LinuxBackend {
    pub fn new() -> Self {
        let audio = if command_exists("pactl") {
            Some(AudioTool::Pactl)
        } else if command_exists("wpctl") {
            Some(AudioTool::Wpctl)
        } else {
            None
        };

        // Wayland 会话优先 ydotool；X11 会话优先 xdotool。
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let x11 = std::env::var_os("DISPLAY").is_some();
        let input = if wayland && command_exists("ydotool") {
            Some(InputTool::Ydotool)
        } else if x11 && command_exists("xdotool") {
            Some(InputTool::Xdotool)
        } else if command_exists("xdotool") {
            Some(InputTool::Xdotool)
        } else if command_exists("ydotool") {
            Some(InputTool::Ydotool)
        } else {
            None
        };

        Self {
            audio,
            playerctl: command_exists("playerctl"),
            input,
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        Capabilities {
            platform: "linux",
            master_volume: self.audio.is_some(),
            app_volume: false,
            now_playing: self.playerctl,
            media: self.playerctl || self.input.is_some(),
            pointer: self.input.is_some(),
            keyboard: self.input.is_some(),
            app_launch: true,
        }
    }

    fn require_input(&self) -> PlatformResult<InputTool> {
        self.input.ok_or_else(|| {
            PlatformError::Backend(
                "未检测到输入注入工具：X11 请安装 xdotool，Wayland 请安装 ydotool".to_string(),
            )
        })
    }

    fn media_action(&self, action: &str) -> PlatformResult<()> {
        if self.playerctl {
            if let Ok(output) = Command::new("playerctl").arg(action).output() {
                if output.status.success() {
                    return Ok(());
                }
            }
        }

        // playerctl 不可用或没有播放器时，退化为发送系统媒体键。
        let key = match action {
            "play-pause" => "XF86AudioPlay",
            "next" => "XF86AudioNext",
            "previous" => "XF86AudioPrev",
            "stop" => "XF86AudioStop",
            _ => return Err(PlatformError::Unsupported("media")),
        };

        match self.require_input()? {
            InputTool::Xdotool => {
                run("xdotool", &["key", key])?;
                Ok(())
            }
            InputTool::Ydotool => {
                let code = match key {
                    "XF86AudioPlay" => 164,
                    "XF86AudioNext" => 163,
                    "XF86AudioPrev" => 165,
                    _ => 166,
                };
                let down = format!("{code}:1");
                let up = format!("{code}:0");
                run("ydotool", &["key", &down, &up])?;
                Ok(())
            }
        }
    }
}

// ---------- 音量（PulseAudio / PipeWire） ----------

fn parse_percent(text: &str) -> Option<u8> {
    let index = text.find('%')?;
    let digits: String = text[..index]
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse::<u32>().ok().map(|value| value.min(100) as u8)
}

fn pactl_volume() -> PlatformResult<u8> {
    let text = run("pactl", &["get-sink-volume", "@DEFAULT_SINK@"])?;
    parse_percent(&text)
        .ok_or_else(|| PlatformError::Backend("无法解析 pactl 音量输出".to_string()))
}

fn pactl_muted() -> PlatformResult<bool> {
    let text = run("pactl", &["get-sink-mute", "@DEFAULT_SINK@"])?;
    Ok(text
        .split_whitespace()
        .last()
        .is_some_and(|value| value.eq_ignore_ascii_case("yes")))
}

fn wpctl_volume() -> PlatformResult<u8> {
    let text = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    let value = text
        .split_once(':')
        .map(|(_, rest)| rest.trim())
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|token| token.parse::<f32>().ok())
        .ok_or_else(|| PlatformError::Backend("无法解析 wpctl 音量输出".to_string()))?;
    Ok((value * 100.0).round().clamp(0.0, 100.0) as u8)
}

fn wpctl_muted() -> PlatformResult<bool> {
    let text = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    Ok(text.contains("[MUTED]"))
}

impl AudioController for LinuxBackend {
    fn get_master_volume(&self) -> PlatformResult<u8> {
        match self.audio {
            Some(AudioTool::Pactl) => pactl_volume(),
            Some(AudioTool::Wpctl) => wpctl_volume(),
            None => Err(PlatformError::Unsupported("master volume")),
        }
    }

    fn set_master_volume(&self, level: u8) -> PlatformResult<()> {
        let level = level.min(100);
        match self.audio {
            Some(AudioTool::Pactl) => {
                let value = format!("{level}%");
                run("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &value])?;
                Ok(())
            }
            Some(AudioTool::Wpctl) => {
                let value = format!("{level}%");
                run("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &value])?;
                Ok(())
            }
            None => Err(PlatformError::Unsupported("master volume")),
        }
    }

    fn change_master_volume(&self, delta: i32) -> PlatformResult<u8> {
        let current = self.get_master_volume()?;
        let next = (current as i32 + delta).clamp(0, 100) as u8;
        self.set_master_volume(next)?;
        Ok(next)
    }

    fn is_muted(&self) -> PlatformResult<bool> {
        match self.audio {
            Some(AudioTool::Pactl) => pactl_muted(),
            Some(AudioTool::Wpctl) => wpctl_muted(),
            None => Err(PlatformError::Unsupported("master volume")),
        }
    }

    fn toggle_mute(&self) -> PlatformResult<bool> {
        let next = !self.is_muted()?;
        match self.audio {
            Some(AudioTool::Pactl) => {
                let value = if next { "1" } else { "0" };
                run("pactl", &["set-sink-mute", "@DEFAULT_SINK@", value])?;
            }
            Some(AudioTool::Wpctl) => {
                let value = if next { "1" } else { "0" };
                run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", value])?;
            }
            None => return Err(PlatformError::Unsupported("master volume")),
        }
        Ok(next)
    }

    fn list_app_sessions(&self) -> PlatformResult<Vec<AppSession>> {
        Ok(Vec::new())
    }

    fn set_app_volume(&self, _session_id: &str, _level: u8) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("app volume"))
    }
}

// ---------- 媒体 ----------

impl MediaController for LinuxBackend {
    fn play_pause(&self) -> PlatformResult<()> {
        self.media_action("play-pause")
    }

    fn next(&self) -> PlatformResult<()> {
        self.media_action("next")
    }

    fn prev(&self) -> PlatformResult<()> {
        self.media_action("previous")
    }

    fn stop(&self) -> PlatformResult<()> {
        self.media_action("stop")
    }

    fn now_playing(&self) -> PlatformResult<Option<NowPlaying>> {
        if !self.playerctl {
            return Ok(None);
        }
        let output = Command::new("playerctl")
            .args(["metadata", "--format", "{{status}}\t{{title}}\t{{artist}}"])
            .output();
        let Ok(output) = output else {
            return Ok(None);
        };
        if !output.status.success() {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let line = text.lines().next().unwrap_or("").trim();
        if line.is_empty() {
            return Ok(None);
        }
        let mut parts = line.split('\t');
        let status = parts.next().unwrap_or("").trim();
        let title = parts.next().unwrap_or("").trim().to_string();
        let artist = parts.next().unwrap_or("").trim().to_string();
        if title.is_empty() {
            return Ok(None);
        }
        Ok(Some(NowPlaying {
            title,
            artist,
            playing: status.eq_ignore_ascii_case("playing"),
        }))
    }
}

// ---------- 按键名称映射 ----------

/// xdotool 使用的 keysym 名称。
fn keysym(name: &str) -> Option<String> {
    if name.chars().count() == 1 {
        let ch = name.chars().next()?;
        if ch.is_ascii_alphanumeric() {
            return Some(ch.to_string());
        }
    }
    let value = match name {
        "space" | "" => "space",
        "return" | "enter" => "Return",
        "esc" | "escape" => "Escape",
        "tab" => "Tab",
        "backspace" | "delete" => "BackSpace",
        "forward_delete" | "del" => "Delete",
        "insert" => "Insert",
        "left" | "arrowleft" => "Left",
        "right" | "arrowright" => "Right",
        "up" | "arrowup" => "Up",
        "down" | "arrowdown" => "Down",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Prior",
        "pagedown" => "Next",
        "f1" => "F1",
        "f2" => "F2",
        "f3" => "F3",
        "f4" => "F4",
        "f5" => "F5",
        "f6" => "F6",
        "f7" => "F7",
        "f8" => "F8",
        "f9" => "F9",
        "f10" => "F10",
        "f11" => "F11",
        "f12" => "F12",
        "," | "comma" => "comma",
        "." | "period" => "period",
        "/" | "slash" => "slash",
        ";" | "semicolon" => "semicolon",
        "'" | "quote" | "apostrophe" => "apostrophe",
        "[" | "leftbracket" | "bracketleft" => "bracketleft",
        "]" | "rightbracket" | "bracketright" => "bracketright",
        "-" | "minus" => "minus",
        "=" | "equal" => "equal",
        "`" | "backtick" | "grave" => "grave",
        "\\" | "backslash" => "backslash",
        _ => return None,
    };
    Some(value.to_string())
}

/// ydotool 使用的 Linux 输入事件键码。
fn keycode(name: &str) -> Option<u16> {
    if name.chars().count() == 1 {
        let ch = name.chars().next()?;
        if ch.is_ascii_lowercase() {
            return Some(30 + (ch as u16 - 'a' as u16));
        }
        if ch.is_ascii_digit() {
            return Some(if ch == '0' {
                11
            } else {
                ch as u16 - '0' as u16 + 1
            });
        }
    }
    let code = match name {
        "space" | "" => 57,
        "return" | "enter" => 28,
        "esc" | "escape" => 1,
        "tab" => 15,
        "backspace" | "delete" => 14,
        "forward_delete" | "del" => 111,
        "insert" => 110,
        "left" | "arrowleft" => 105,
        "right" | "arrowright" => 106,
        "up" | "arrowup" => 103,
        "down" | "arrowdown" => 108,
        "home" => 102,
        "end" => 107,
        "pageup" => 104,
        "pagedown" => 109,
        "f1" => 59,
        "f2" => 60,
        "f3" => 61,
        "f4" => 62,
        "f5" => 63,
        "f6" => 64,
        "f7" => 65,
        "f8" => 66,
        "f9" => 67,
        "f10" => 68,
        "f11" => 87,
        "f12" => 88,
        "," | "comma" => 51,
        "." | "period" => 52,
        "/" | "slash" => 53,
        ";" | "semicolon" => 39,
        "'" | "quote" | "apostrophe" => 40,
        "[" | "leftbracket" | "bracketleft" => 26,
        "]" | "rightbracket" | "bracketright" => 27,
        "-" | "minus" => 12,
        "=" | "equal" => 13,
        "`" | "backtick" | "grave" => 41,
        "\\" | "backslash" => 43,
        _ => return None,
    };
    Some(code)
}

/// 解析单键或组合键，如 `ctrl+shift+f`、`⌘⇧F`、`alt+left`。
fn parse_combo(input: &str) -> Option<(String, u8)> {
    let mut text = input.trim().to_string();
    let mut mods = 0u8;
    for (symbol, flag) in [
        ('⌘', MOD_WIN),
        ('⇧', MOD_SHIFT),
        ('⌃', MOD_CTRL),
        ('⌥', MOD_ALT),
    ] {
        if text.contains(symbol) {
            mods |= flag;
            text = text.replace(symbol, "");
        }
    }

    let mut key: Option<String> = None;
    for token in text
        .split(|c: char| c == '+' || c.is_whitespace())
        .filter(|token| !token.is_empty())
    {
        match token.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "meta" | "super" | "win" | "windows" => mods |= MOD_WIN,
            "shift" => mods |= MOD_SHIFT,
            "ctrl" | "control" => mods |= MOD_CTRL,
            "alt" | "option" | "opt" => mods |= MOD_ALT,
            "fn" | "function" => {}
            _ => {
                if key.is_some() {
                    return None;
                }
                key = Some(token.to_ascii_lowercase());
            }
        }
    }

    let key = match key {
        Some(key) => key,
        // 与其它平台一致：空字符串表示空格键，其它“只有修饰键”的组合视为非法。
        None if input.trim().is_empty() => "space".to_string(),
        None => return None,
    };
    if keysym(&key).is_none() || keycode(&key).is_none() {
        return None;
    }
    Some((key, mods))
}

fn xdotool_combo(key: &str, mods: u8) -> Option<String> {
    let mut parts = Vec::new();
    if mods & MOD_CTRL != 0 {
        parts.push("ctrl".to_string());
    }
    if mods & MOD_ALT != 0 {
        parts.push("alt".to_string());
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("shift".to_string());
    }
    if mods & MOD_WIN != 0 {
        parts.push("super".to_string());
    }
    parts.push(keysym(key)?);
    Some(parts.join("+"))
}

// ---------- 输入注入 ----------

impl InputController for LinuxBackend {
    fn move_pointer(&self, dx: i32, dy: i32) -> PlatformResult<()> {
        match self.require_input()? {
            InputTool::Xdotool => {
                let (dx, dy) = (dx.to_string(), dy.to_string());
                run("xdotool", &["mousemove_relative", "--", &dx, &dy])?;
            }
            InputTool::Ydotool => {
                let (dx, dy) = (dx.to_string(), dy.to_string());
                run("ydotool", &["mousemove", "-x", &dx, "-y", &dy])?;
            }
        }
        Ok(())
    }

    fn click(&self, button: &str) -> PlatformResult<()> {
        match self.require_input()? {
            InputTool::Xdotool => {
                let args: &[&str] = match button {
                    "left" => &["click", "1"],
                    "right" => &["click", "3"],
                    "double" => &["click", "--repeat", "2", "--delay", "80", "1"],
                    other => {
                        return Err(PlatformError::Backend(format!("未知点击类型：{other}")));
                    }
                };
                run("xdotool", args)?;
            }
            InputTool::Ydotool => {
                let args: &[&str] = match button {
                    "left" => &["click", "0xC0"],
                    "right" => &["click", "0xC1"],
                    "double" => &["click", "--repeat", "2", "0xC0"],
                    other => {
                        return Err(PlatformError::Backend(format!("未知点击类型：{other}")));
                    }
                };
                run("ydotool", args)?;
            }
        }
        Ok(())
    }

    fn scroll(&self, dx: i32, dy: i32) -> PlatformResult<()> {
        match self.require_input()? {
            InputTool::Xdotool => {
                for (button, times) in [("4", dy), ("5", -dy), ("7", dx), ("6", -dx)] {
                    if times <= 0 {
                        continue;
                    }
                    let repeat = times.min(20).to_string();
                    run("xdotool", &["click", "--repeat", &repeat, button])?;
                }
                Ok(())
            }
            InputTool::Ydotool => {
                if dx == 0 && dy == 0 {
                    return Ok(());
                }
                Err(PlatformError::Backend(
                    "Wayland 下的滚轮暂不支持，请使用 X11 会话或安装 xdotool".to_string(),
                ))
            }
        }
    }

    fn press_key(&self, key: &str) -> PlatformResult<()> {
        let (name, mods) =
            parse_combo(key).ok_or_else(|| PlatformError::Backend(format!("未知按键：{key}")))?;

        match self.require_input()? {
            InputTool::Xdotool => {
                let combo = xdotool_combo(&name, mods)
                    .ok_or_else(|| PlatformError::Backend(format!("未知按键：{key}")))?;
                run("xdotool", &["key", "--clearmodifiers", &combo])?;
            }
            InputTool::Ydotool => {
                let code = keycode(&name)
                    .ok_or_else(|| PlatformError::Backend(format!("未知按键：{key}")))?;
                let mut sequence: Vec<String> = Vec::new();
                for (flag, modifier) in [
                    (MOD_CTRL, 29u16),
                    (MOD_ALT, 56),
                    (MOD_SHIFT, 42),
                    (MOD_WIN, 125),
                ] {
                    if mods & flag != 0 {
                        sequence.push(format!("{modifier}:1"));
                    }
                }
                sequence.push(format!("{code}:1"));
                sequence.push(format!("{code}:0"));
                for (flag, modifier) in [
                    (MOD_SHIFT, 42u16),
                    (MOD_ALT, 56),
                    (MOD_CTRL, 29),
                    (MOD_WIN, 125),
                ] {
                    if mods & flag != 0 {
                        sequence.push(format!("{modifier}:0"));
                    }
                }
                let mut args: Vec<String> = vec!["key".to_string()];
                args.extend(sequence);
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                run("ydotool", &refs)?;
            }
        }
        Ok(())
    }

    fn type_text(&self, text: &str) -> PlatformResult<()> {
        if text.is_empty() {
            return Ok(());
        }
        match self.require_input()? {
            InputTool::Xdotool => {
                run(
                    "xdotool",
                    &["type", "--clearmodifiers", "--delay", "12", "--", text],
                )?;
            }
            InputTool::Ydotool => {
                run("ydotool", &["type", "--", text])?;
            }
        }
        Ok(())
    }

    fn list_apps(&self) -> PlatformResult<Vec<InstalledApp>> {
        let mut entries = Vec::new();
        for dir in app_dirs() {
            collect_desktop_entries(&dir, 3, &mut entries);
        }

        let mut seen = HashSet::new();
        let mut apps: Vec<InstalledApp> = entries
            .into_iter()
            .filter(|entry| seen.insert(entry.display_name.to_lowercase()))
            .map(|entry| InstalledApp {
                name: entry.name.clone(),
                display_name: entry.display_name,
                bundle_id: entry.name,
                path: entry.path.to_string_lossy().to_string(),
            })
            .collect();
        apps.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
        });
        Ok(apps)
    }

    fn launch_app(&self, app: &str) -> PlatformResult<()> {
        let app = app.trim();
        if app.is_empty() {
            return Err(PlatformError::Backend("应用名称不能为空".to_string()));
        }

        let path = expand_path(app);
        if path.exists() {
            return launch_path(&path);
        }

        let found = self.list_apps()?.into_iter().find(|item| {
            item.name.eq_ignore_ascii_case(app)
                || item.display_name.eq_ignore_ascii_case(app)
                || item.bundle_id.eq_ignore_ascii_case(app)
        });
        if let Some(item) = found {
            return launch_desktop(Path::new(&item.path));
        }

        spawn_detached(app, &[]).map_err(|err| {
            PlatformError::Backend(format!(
                "未找到应用：{app}（{err}）。可填写桌面入口名称，或可执行文件完整路径"
            ))
        })
    }
}

// ---------- 进程与命令工具 ----------

fn command_exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

fn run(program: &str, args: &[&str]) -> PlatformResult<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound => {
                PlatformError::Backend(format!("未找到命令 {program}，请先安装对应工具"))
            }
            _ => PlatformError::Backend(format!("执行 {program} 失败：{err}")),
        })?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(PlatformError::DeviceUnavailable(if stderr.is_empty() {
            format!("{program} 执行失败（退出码 {}）", output.status)
        } else {
            stderr
        }))
    }
}

fn spawn_detached(program: &str, args: &[String]) -> PlatformResult<()> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|err| PlatformError::Backend(format!("启动失败：{err}")))
}

// ---------- 桌面入口（.desktop） ----------

struct DesktopEntry {
    name: String,
    display_name: String,
    path: PathBuf,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn app_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/snapd/desktop/applications"),
    ];

    if let Some(home) = home_dir() {
        dirs.push(home.join(".local/share/applications"));
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(data_home).join("applications"));
    }
    if let Some(data_dirs) = std::env::var_os("XDG_DATA_DIRS") {
        for dir in std::env::split_paths(&data_dirs) {
            dirs.push(dir.join("applications"));
        }
    }

    let mut seen = HashSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

fn collect_desktop_entries(dir: &Path, depth: u8, apps: &mut Vec<DesktopEntry>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_desktop_entries(&path, depth - 1, apps);
            continue;
        }
        let is_desktop = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("desktop"));
        if !is_desktop {
            continue;
        }
        if let Some(entry) = parse_desktop_entry(&path) {
            apps.push(entry);
        }
    }
}

fn parse_desktop_entry(path: &Path) -> Option<DesktopEntry> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    let mut display_name: Option<String> = None;
    let mut has_exec = false;
    let mut type_ok = true;
    let mut hidden = false;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(value) = line.strip_prefix("Name=") {
            display_name = Some(value.trim().to_string());
        } else if line.starts_with("Exec=") {
            has_exec = true;
        } else if let Some(value) = line.strip_prefix("Type=") {
            type_ok = value.trim().eq_ignore_ascii_case("Application");
        } else if line == "Hidden=true" || line == "NoDisplay=true" {
            hidden = true;
        }
    }

    if hidden || !type_ok || !has_exec {
        return None;
    }

    let name = path.file_stem()?.to_str()?.to_string();
    let display_name = display_name
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| name.clone());
    Some(DesktopEntry {
        name,
        display_name,
        path: path.to_path_buf(),
    })
}

fn read_desktop_exec(path: &Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut in_entry = false;
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(value) = line.strip_prefix("Exec=") {
            return Some(value.trim().to_string());
        }
    }
    None
}

/// 解析 `Exec` 行，处理引号与转义，避免经过 shell。
fn split_command(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;

    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) if ch == '\\' => escaped = true,
            Some(_) => current.push(ch),
            None => match ch {
                '\'' | '"' => quote = Some(ch),
                '\\' => escaped = true,
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        args.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            },
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

/// 去掉 `.desktop` 规范里的字段代码（`%U`、`%f` 等）。
fn strip_field_codes(args: Vec<String>) -> Vec<String> {
    args.into_iter()
        .filter(|arg| !arg.starts_with('%'))
        .map(|arg| {
            let mut cleaned = arg;
            for code in ["%f", "%F", "%u", "%U", "%i", "%c", "%k", "%%"] {
                cleaned = cleaned.replace(code, "");
            }
            cleaned
        })
        .filter(|arg| !arg.is_empty())
        .collect()
}

fn launch_desktop(path: &Path) -> PlatformResult<()> {
    // gio 能处理 DBus 激活、Flatpak 与启动通知，失败再退回直接执行 Exec。
    if command_exists("gio") {
        if let Ok(output) = Command::new("gio").arg("launch").arg(path).output() {
            if output.status.success() {
                return Ok(());
            }
        }
    }

    let exec = read_desktop_exec(path)
        .ok_or_else(|| PlatformError::Backend(format!("无法解析桌面入口：{}", path.display())))?;
    let mut parts = strip_field_codes(split_command(&exec));
    if parts.is_empty() {
        return Err(PlatformError::Backend("桌面入口命令为空".to_string()));
    }
    let program = parts.remove(0);
    spawn_detached(&program, &parts)
}

fn launch_path(path: &Path) -> PlatformResult<()> {
    let is_desktop = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("desktop"));
    if is_desktop {
        return launch_desktop(path);
    }
    spawn_detached(&path.to_string_lossy(), &[])
}

fn expand_path(app: &str) -> PathBuf {
    if let Some(rest) = app.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_combinations() {
        assert_eq!(
            parse_combo("ctrl+shift+f"),
            Some(("f".to_string(), MOD_CTRL | MOD_SHIFT))
        );
        assert_eq!(
            parse_combo("⌘⇧F"),
            Some(("f".to_string(), MOD_WIN | MOD_SHIFT))
        );
        assert_eq!(parse_combo("alt+left"), Some(("left".to_string(), MOD_ALT)));
        assert_eq!(parse_combo("space"), Some(("space".to_string(), 0)));
        assert!(parse_combo("ctrl+shift").is_none());
        assert!(parse_combo("ctrl+unknown").is_none());
    }

    #[test]
    fn builds_xdotool_combo() {
        assert_eq!(
            xdotool_combo("f", MOD_CTRL | MOD_SHIFT).as_deref(),
            Some("ctrl+shift+f")
        );
        assert_eq!(xdotool_combo("left", MOD_ALT).as_deref(), Some("alt+Left"));
    }

    #[test]
    fn maps_linux_keycodes() {
        assert_eq!(keycode("f12"), Some(88));
        assert_eq!(keycode("1"), Some(2));
        assert_eq!(keycode("0"), Some(11));
        assert_eq!(keycode("comma"), Some(51));
    }

    #[test]
    fn parses_pactl_volume() {
        let text =
            "Volume: front-left: 42664 /  65% / -11.11 dB,   front-right: 42664 /  65% / -11.11 dB";
        assert_eq!(parse_percent(text), Some(65));
        assert_eq!(parse_percent("no percent here"), None);
    }

    #[test]
    fn splits_exec_command() {
        assert_eq!(
            split_command("app --flag \"a b\" %U"),
            vec!["app", "--flag", "a b", "%U"]
        );
        assert_eq!(
            strip_field_codes(vec![
                "app".to_string(),
                "%U".to_string(),
                "--file=%f".to_string()
            ]),
            vec!["app", "--file="]
        );
    }
}
