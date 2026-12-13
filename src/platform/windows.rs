use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, mouse_event, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_WHEEL, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F1, VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3,
    VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD,
    VK_OEM_PLUS, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::{
    AppSession, AudioController, InputController, InstalledApp, MediaController, NowPlaying,
    PlatformError, PlatformResult,
};

/// Windows 原生后端：Core Audio 主音量、媒体键、SendInput 鼠标/键盘、ShellExecute 启动应用。
pub struct WinBackend;

impl WinBackend {
    pub fn new() -> Self {
        Self
    }
}

// ---------- Core Audio ----------

fn with_endpoint_volume<T>(
    f: impl FnOnce(&IAudioEndpointVolume) -> PlatformResult<T>,
) -> PlatformResult<T> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let initialized = hr.is_ok();

        let result = (|| {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|err| {
                    PlatformError::Backend(format!("初始化 Core Audio 失败：{err}"))
                })?;
            let device = enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .map_err(|err| {
                    PlatformError::DeviceUnavailable(format!("找不到默认输出设备：{err}"))
                })?;
            let volume: IAudioEndpointVolume = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|err| PlatformError::Backend(format!("打开音量控制失败：{err}")))?;
            f(&volume)
        })();

        if initialized {
            CoUninitialize();
        }
        result
    }
}

impl AudioController for WinBackend {
    fn get_master_volume(&self) -> PlatformResult<u8> {
        with_endpoint_volume(|volume| {
            let level = unsafe { volume.GetMasterVolumeLevelScalar() }
                .map_err(|err| PlatformError::Backend(format!("读取音量失败：{err}")))?;
            Ok((level * 100.0).round().clamp(0.0, 100.0) as u8)
        })
    }

    fn set_master_volume(&self, level: u8) -> PlatformResult<()> {
        with_endpoint_volume(|volume| {
            let scalar = level.min(100) as f32 / 100.0;
            unsafe { volume.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }
                .map_err(|err| PlatformError::Backend(format!("设置音量失败：{err}")))
        })
    }

    fn change_master_volume(&self, delta: i32) -> PlatformResult<u8> {
        with_endpoint_volume(|volume| {
            let current = unsafe { volume.GetMasterVolumeLevelScalar() }
                .map_err(|err| PlatformError::Backend(format!("读取音量失败：{err}")))?;
            let next = (current + delta as f32 / 100.0).clamp(0.0, 1.0);
            unsafe { volume.SetMasterVolumeLevelScalar(next, std::ptr::null()) }
                .map_err(|err| PlatformError::Backend(format!("设置音量失败：{err}")))?;
            Ok((next * 100.0).round() as u8)
        })
    }

    fn is_muted(&self) -> PlatformResult<bool> {
        with_endpoint_volume(|volume| {
            let muted = unsafe { volume.GetMute() }
                .map_err(|err| PlatformError::Backend(format!("读取静音状态失败：{err}")))?;
            Ok(muted.as_bool())
        })
    }

    fn toggle_mute(&self) -> PlatformResult<bool> {
        with_endpoint_volume(|volume| {
            let muted = unsafe { volume.GetMute() }
                .map_err(|err| PlatformError::Backend(format!("读取静音状态失败：{err}")))?
                .as_bool();
            let next = !muted;
            unsafe { volume.SetMute(BOOL(next as i32), std::ptr::null()) }
                .map_err(|err| PlatformError::Backend(format!("切换静音失败：{err}")))?;
            Ok(next)
        })
    }

    fn list_app_sessions(&self) -> PlatformResult<Vec<AppSession>> {
        Ok(Vec::new())
    }

    fn set_app_volume(&self, _session_id: &str, _level: u8) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("app volume"))
    }
}

// ---------- 媒体控制（系统媒体键） ----------

fn send_media_key(vk: u16) {
    unsafe {
        keybd_event(vk as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
        keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

impl MediaController for WinBackend {
    fn play_pause(&self) -> PlatformResult<()> {
        send_media_key(VK_MEDIA_PLAY_PAUSE.0);
        Ok(())
    }

    fn next(&self) -> PlatformResult<()> {
        send_media_key(VK_MEDIA_NEXT_TRACK.0);
        Ok(())
    }

    fn prev(&self) -> PlatformResult<()> {
        send_media_key(VK_MEDIA_PREV_TRACK.0);
        Ok(())
    }

    fn stop(&self) -> PlatformResult<()> {
        send_media_key(VK_MEDIA_STOP.0);
        Ok(())
    }

    fn now_playing(&self) -> PlatformResult<Option<NowPlaying>> {
        // 当前版本通过系统媒体键控制，不读取 SMTC 元数据。
        Ok(None)
    }
}

// ---------- 键盘组合键 ----------

const MOD_SHIFT: u8 = 1;
const MOD_CTRL: u8 = 2;
const MOD_ALT: u8 = 4;
const MOD_WIN: u8 = 8;

fn keycode(name: &str) -> Option<u16> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.len() == 1 {
        let ch = lower.as_bytes()[0];
        if ch.is_ascii_digit() {
            return Some(ch as u16);
        }
        if ch.is_ascii_lowercase() {
            return Some(ch.to_ascii_uppercase() as u16);
        }
    }

    let code = match lower.as_str() {
        "space" | "" => VK_SPACE.0,
        "return" | "enter" => VK_RETURN.0,
        "esc" | "escape" => VK_ESCAPE.0,
        "tab" => VK_TAB.0,
        "backspace" | "delete" => VK_BACK.0,
        "forward_delete" | "del" => VK_DELETE.0,
        "insert" => VK_INSERT.0,
        "left" | "arrowleft" => VK_LEFT.0,
        "right" | "arrowright" => VK_RIGHT.0,
        "down" | "arrowdown" => VK_DOWN.0,
        "up" | "arrowup" => VK_UP.0,
        "home" => VK_HOME.0,
        "end" => VK_END.0,
        "pageup" => VK_PRIOR.0,
        "pagedown" => VK_NEXT.0,
        "f1" => VK_F1.0,
        "f2" => VK_F1.0 + 1,
        "f3" => VK_F1.0 + 2,
        "f4" => VK_F1.0 + 3,
        "f5" => VK_F1.0 + 4,
        "f6" => VK_F1.0 + 5,
        "f7" => VK_F1.0 + 6,
        "f8" => VK_F1.0 + 7,
        "f9" => VK_F1.0 + 8,
        "f10" => VK_F1.0 + 9,
        "f11" => VK_F1.0 + 10,
        "f12" => VK_F1.0 + 11,
        "," | "comma" => VK_OEM_COMMA.0,
        "." | "period" => VK_OEM_PERIOD.0,
        "/" | "slash" => VK_OEM_2.0,
        ";" | "semicolon" => VK_OEM_1.0,
        "'" | "quote" | "apostrophe" => VK_OEM_7.0,
        "[" | "leftbracket" | "bracketleft" => VK_OEM_4.0,
        "]" | "rightbracket" | "bracketright" => VK_OEM_6.0,
        "-" | "minus" => VK_OEM_MINUS.0,
        "=" | "equal" => VK_OEM_PLUS.0,
        "`" | "backtick" | "grave" => VK_OEM_3.0,
        "\\" | "backslash" => VK_OEM_5.0,
        _ => return None,
    };
    Some(code)
}

/// 解析单键或组合键，如 `ctrl+shift+f`、`⌘⇧F`、`alt+left`。
fn parse_key_combo(input: &str) -> Option<(u16, u8)> {
    let mut text = input.trim().to_string();
    if text.is_empty() {
        return keycode("").map(|code| (code, 0));
    }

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

    let mut key = None;
    for token in text
        .split(|c: char| c == '+' || c.is_whitespace())
        .filter(|token| !token.is_empty())
    {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "cmd" | "command" | "meta" | "super" | "win" | "windows" => mods |= MOD_WIN,
            "shift" => mods |= MOD_SHIFT,
            "ctrl" | "control" => mods |= MOD_CTRL,
            "alt" | "option" | "opt" => mods |= MOD_ALT,
            "fn" | "function" => {}
            _ => {
                if key.is_some() {
                    return None;
                }
                key = Some(token);
            }
        }
    }

    let code = keycode(key?)?;
    Some((code, mods))
}

fn key_down(vk: u16) {
    unsafe {
        keybd_event(vk as u8, 0, KEYBD_EVENT_FLAGS(0), 0);
    }
}

fn key_up(vk: u16) {
    unsafe {
        keybd_event(vk as u8, 0, KEYEVENTF_KEYUP, 0);
    }
}

// ---------- 输入注入 ----------

impl InputController for WinBackend {
    fn move_pointer(&self, dx: i32, dy: i32) -> PlatformResult<()> {
        unsafe {
            mouse_event(MOUSEEVENTF_MOVE, dx, dy, 0, 0);
        }
        Ok(())
    }

    fn click(&self, button: &str) -> PlatformResult<()> {
        match button {
            "left" => {
                unsafe {
                    mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                }
                Ok(())
            }
            "right" => {
                unsafe {
                    mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, 0);
                    mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, 0);
                }
                Ok(())
            }
            "double" => {
                for _ in 0..2 {
                    unsafe {
                        mouse_event(MOUSEEVENTF_LEFTDOWN, 0, 0, 0, 0);
                        mouse_event(MOUSEEVENTF_LEFTUP, 0, 0, 0, 0);
                    }
                    std::thread::sleep(Duration::from_millis(60));
                }
                Ok(())
            }
            other => Err(PlatformError::Backend(format!("未知点击类型：{other}"))),
        }
    }

    fn scroll(&self, _dx: i32, dy: i32) -> PlatformResult<()> {
        unsafe {
            mouse_event(MOUSEEVENTF_WHEEL, 0, 0, dy * 120, 0);
        }
        Ok(())
    }

    fn press_key(&self, key: &str) -> PlatformResult<()> {
        let (code, mods) =
            parse_key_combo(key).ok_or_else(|| PlatformError::Backend(format!("未知按键：{key}")))?;

        let modifiers = [
            (MOD_SHIFT, VK_SHIFT.0),
            (MOD_CTRL, VK_CONTROL.0),
            (MOD_ALT, VK_MENU.0),
            (MOD_WIN, VK_LWIN.0),
        ];
        for (flag, vk) in modifiers {
            if mods & flag != 0 {
                key_down(vk);
            }
        }
        std::thread::sleep(Duration::from_millis(8));
        key_down(code);
        key_up(code);
        for (flag, vk) in modifiers.iter().rev() {
            if mods & flag != 0 {
                key_up(*vk);
            }
        }
        Ok(())
    }

    fn type_text(&self, text: &str) -> PlatformResult<()> {
        let units: Vec<u16> = text.encode_utf16().collect();
        for chunk in units.chunks(32) {
            let mut inputs = Vec::with_capacity(chunk.len() * 2);
            for unit in chunk {
                inputs.push(unicode_input(*unit, false));
                inputs.push(unicode_input(*unit, true));
            }
            let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
            if sent == 0 {
                return Err(PlatformError::Backend("发送键盘输入失败".to_string()));
            }
            std::thread::sleep(Duration::from_millis(6));
        }
        Ok(())
    }

    fn list_apps(&self) -> PlatformResult<Vec<InstalledApp>> {
        let mut apps = Vec::new();
        let mut seen = HashSet::new();
        for dir in start_menu_dirs() {
            collect_shortcuts(&dir, 4, &mut apps, &mut seen);
        }
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(apps)
    }

    fn launch_app(&self, app: &str) -> PlatformResult<()> {
        let app = app.trim();
        if app.is_empty() {
            return Err(PlatformError::Backend("应用名称不能为空".to_string()));
        }

        let path = expand_path(app);
        let target = if path.exists() {
            path.to_string_lossy().to_string()
        } else {
            self.list_apps()?
                .into_iter()
                .find(|item| {
                    item.name.eq_ignore_ascii_case(app)
                        || item.display_name.eq_ignore_ascii_case(app)
                })
                .map(|item| item.path)
                .unwrap_or_else(|| app.to_string())
        };

        if shell_execute(&target).is_ok() {
            return Ok(());
        }

        // 兜底交给 `start`，可处理注册过的应用名与协议。
        let status = std::process::Command::new("cmd")
            .args(["/C", "start", "", &target])
            .status()
            .map_err(|err| PlatformError::Backend(format!("启动应用失败：{err}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(PlatformError::Backend(format!(
                "未找到应用：{app}。请确认已安装，或在设置页选择「已安装应用」，也可填写完整路径（如 C:\\Program Files\\App\\App.exe）"
            )))
        }
    }
}

fn unicode_input(unit: u16, keyup: bool) -> INPUT {
    let flags = if keyup {
        KEYBD_EVENT_FLAGS(KEYEVENTF_UNICODE.0 | KEYEVENTF_KEYUP.0)
    } else {
        KEYEVENTF_UNICODE
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

// ---------- 应用发现与启动 ----------

fn start_menu_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(base) = std::env::var_os("ProgramData") {
        dirs.push(
            PathBuf::from(base)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Some(base) = std::env::var_os("APPDATA") {
        dirs.push(
            PathBuf::from(base)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    dirs
}

fn collect_shortcuts(
    dir: &Path,
    depth: u8,
    apps: &mut Vec<InstalledApp>,
    seen: &mut HashSet<String>,
) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_shortcuts(&path, depth - 1, apps, seen);
            continue;
        }
        let is_shortcut = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"));
        if !is_shortcut {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() || !seen.insert(name.to_lowercase()) {
            continue;
        }
        apps.push(InstalledApp {
            name: name.clone(),
            display_name: name,
            bundle_id: String::new(),
            path: path.to_string_lossy().to_string(),
        });
    }
}

fn expand_path(app: &str) -> PathBuf {
    if let Some(rest) = app.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(app)
}

fn shell_execute(target: &str) -> PlatformResult<()> {
    let operation: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            HWND(std::ptr::null_mut()),
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        Err(PlatformError::Backend(format!("启动应用失败：{target}")))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_combinations() {
        assert_eq!(parse_key_combo("ctrl+shift+f"), Some(('F' as u16, MOD_CTRL | MOD_SHIFT)));
        assert_eq!(parse_key_combo("⌘⇧F"), Some(('F' as u16, MOD_WIN | MOD_SHIFT)));
        assert_eq!(parse_key_combo("alt+left"), Some((VK_LEFT.0, MOD_ALT)));
        assert_eq!(parse_key_combo("space"), Some((VK_SPACE.0, 0)));
        assert_eq!(parse_key_combo("cmd+comma"), Some((VK_OEM_COMMA.0, MOD_WIN)));
        assert!(parse_key_combo("ctrl+shift").is_none());
        assert!(parse_key_combo("ctrl+unknown").is_none());
    }

    #[test]
    fn maps_keys() {
        assert_eq!(keycode("f12"), Some(VK_F1.0 + 11));
        assert_eq!(keycode("1"), Some('1' as u16));
        assert_eq!(keycode(","), Some(VK_OEM_COMMA.0));
        assert_eq!(keycode("comma"), Some(VK_OEM_COMMA.0));
    }
}
