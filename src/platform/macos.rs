use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{
    AppSession, AudioController, InputController, InstalledApp, MediaController, NowPlaying,
    PlatformError, PlatformResult,
};

// ---------- Core Audio HAL FFI ----------
// 只声明需要的符号，常量用 fourcc 硬编码，避免引入额外头文件绑定。

#[repr(C)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object_id: u32,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        data_size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object_id: u32,
        address: *const AudioObjectPropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        data_size: u32,
        data: *const c_void,
    ) -> i32;
    fn AudioObjectIsPropertySettable(
        object_id: u32,
        address: *const AudioObjectPropertyAddress,
        settable: *mut u8,
    ) -> i32;
}

const fn fourcc(bytes: &[u8; 4]) -> u32 {
    ((bytes[0] as u32) << 24)
        | ((bytes[1] as u32) << 16)
        | ((bytes[2] as u32) << 8)
        | (bytes[3] as u32)
}

const SYSTEM_OBJECT: u32 = 1;
const PROP_DEFAULT_OUTPUT_DEVICE: u32 = fourcc(b"dOut");
const SCOPE_GLOBAL: u32 = fourcc(b"glob");
const SCOPE_OUTPUT: u32 = fourcc(b"outp");
const ELEMENT_MAIN: u32 = 0;
const PROP_VOLUME_SCALAR: u32 = fourcc(b"volm");
const PROP_MUTE: u32 = fourcc(b"mute");

fn address(selector: u32, scope: u32, element: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        selector,
        scope,
        element,
    }
}

fn default_output_device() -> PlatformResult<u32> {
    let addr = address(PROP_DEFAULT_OUTPUT_DEVICE, SCOPE_GLOBAL, ELEMENT_MAIN);
    let mut device: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            &mut device as *mut u32 as *mut c_void,
        )
    };
    if status != 0 || device == 0 {
        return Err(PlatformError::DeviceUnavailable(format!(
            "no default output device (status {status})"
        )));
    }
    Ok(device)
}

fn read_volume_element(device: u32, element: u32) -> Option<f32> {
    let addr = address(PROP_VOLUME_SCALAR, SCOPE_OUTPUT, element);
    let mut value: f32 = 0.0;
    let mut size = std::mem::size_of::<f32>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            &mut value as *mut f32 as *mut c_void,
        )
    };
    (status == 0).then_some(value)
}

fn read_mute_element(device: u32, element: u32) -> Option<bool> {
    let addr = address(PROP_MUTE, SCOPE_OUTPUT, element);
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        AudioObjectGetPropertyData(
            device,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            &mut value as *mut u32 as *mut c_void,
        )
    };
    (status == 0).then_some(value != 0)
}

fn is_settable(device: u32, selector: u32, element: u32) -> bool {
    let addr = address(selector, SCOPE_OUTPUT, element);
    let mut settable: u8 = 0;
    let status = unsafe { AudioObjectIsPropertySettable(device, &addr, &mut settable) };
    status == 0 && settable != 0
}

fn write_volume_element(device: u32, element: u32, value: f32) -> bool {
    let addr = address(PROP_VOLUME_SCALAR, SCOPE_OUTPUT, element);
    let size = std::mem::size_of::<f32>() as u32;
    let status = unsafe {
        AudioObjectSetPropertyData(
            device,
            &addr,
            0,
            std::ptr::null(),
            size,
            &value as *const f32 as *const c_void,
        )
    };
    status == 0
}

fn write_mute_element(device: u32, element: u32, muted: bool) -> bool {
    let addr = address(PROP_MUTE, SCOPE_OUTPUT, element);
    let value: u32 = muted as u32;
    let size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        AudioObjectSetPropertyData(
            device,
            &addr,
            0,
            std::ptr::null(),
            size,
            &value as *const u32 as *const c_void,
        )
    };
    status == 0
}

// ---------- osascript 兜底 ----------
fn osascript(script: &str) -> PlatformResult<String> {
    let output = std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .map_err(|err| PlatformError::Backend(format!("failed to run osascript: {err}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PlatformError::Backend(format!(
            "osascript failed: {}",
            stderr.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn osascript_volume() -> PlatformResult<u8> {
    let out = osascript("output volume of (get volume settings)")?;
    out.parse::<u8>()
        .map(|v| v.min(100))
        .map_err(|_| PlatformError::Backend(format!("unexpected volume output: {out}")))
}

fn osascript_set_volume(level: u8) -> PlatformResult<()> {
    osascript(&format!("set volume output volume {}", level.min(100))).map(|_| ())
}

fn osascript_muted() -> PlatformResult<bool> {
    let out = osascript("output muted of (get volume settings)")?;
    Ok(out == "true")
}

fn osascript_set_muted(muted: bool) -> PlatformResult<()> {
    osascript(&format!("set volume output muted {muted}")).map(|_| ())
}

// ---------- MediaRemote ----------
const MEDIAREMOTE_PATH: &str =
    "/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote";
const RTLD_NOW: c_int = 2;

// kMRMediaRemoteCommand 枚举
const CMD_TOGGLE_PLAY_PAUSE: u32 = 2;
const CMD_STOP: u32 = 3;
const CMD_NEXT_TRACK: u32 = 4;
const CMD_PREVIOUS_TRACK: u32 = 5;

type SendCommandFn = unsafe extern "C" fn(u32, *mut c_void) -> u8;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

fn media_send_command_fn() -> Option<SendCommandFn> {
    static CACHE: OnceLock<Option<SendCommandFn>> = OnceLock::new();
    *CACHE.get_or_init(|| unsafe {
        let path = CString::new(MEDIAREMOTE_PATH).ok()?;
        let handle = dlopen(path.as_ptr(), RTLD_NOW);
        if handle.is_null() {
            tracing::warn!("failed to dlopen MediaRemote");
            return None;
        }
        let name = CString::new("MRMediaRemoteSendCommand").ok()?;
        let symbol = dlsym(handle, name.as_ptr());
        if symbol.is_null() {
            tracing::warn!("MRMediaRemoteSendCommand not found");
            return None;
        }
        Some(std::mem::transmute::<*mut c_void, SendCommandFn>(symbol))
    })
}

fn send_media_command(command: u32) -> PlatformResult<()> {
    let send = media_send_command_fn()
        .ok_or(PlatformError::Unsupported("media control: MediaRemote unavailable"))?;
    // 命令为一次性投递，返回值含义不稳定，这里不以其成败判定。
    unsafe { send(command, std::ptr::null_mut()) };
    Ok(())
}

// ---------- 后端实现 ----------
/// macOS 后端：Core Audio HAL 控制音量/静音，MediaRemote 发送媒体命令。
pub struct MacBackend;

impl Default for MacBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MacBackend {
    pub fn new() -> Self {
        Self
    }
}

impl AudioController for MacBackend {
    fn get_master_volume(&self) -> PlatformResult<u8> {
        if let Ok(device) = default_output_device() {
            for element in [ELEMENT_MAIN, 1, 2] {
                if let Some(value) = read_volume_element(device, element) {
                    return Ok((value * 100.0).round().clamp(0.0, 100.0) as u8);
                }
            }
        }
        tracing::warn!("HAL volume read failed, falling back to osascript");
        osascript_volume()
    }

    fn set_master_volume(&self, level: u8) -> PlatformResult<()> {
        let level = level.min(100);
        let scalar = level as f32 / 100.0;
        if let Ok(device) = default_output_device() {
            if is_settable(device, PROP_VOLUME_SCALAR, ELEMENT_MAIN) {
                if write_volume_element(device, ELEMENT_MAIN, scalar) {
                    return Ok(());
                }
            } else {
                // 某些设备只暴露独立声道（1=左, 2=右）
                let mut wrote = false;
                for element in [1, 2] {
                    if is_settable(device, PROP_VOLUME_SCALAR, element)
                        && write_volume_element(device, element, scalar)
                    {
                        wrote = true;
                    }
                }
                if wrote {
                    return Ok(());
                }
            }
        }
        tracing::warn!("HAL volume write failed, falling back to osascript");
        osascript_set_volume(level)
    }

    fn change_master_volume(&self, delta: i32) -> PlatformResult<u8> {
        let current = self.get_master_volume()?;
        let next = (current as i32 + delta).clamp(0, 100) as u8;
        self.set_master_volume(next)?;
        Ok(next)
    }

    fn is_muted(&self) -> PlatformResult<bool> {
        if let Ok(device) = default_output_device() {
            for element in [ELEMENT_MAIN, 1, 2] {
                if let Some(muted) = read_mute_element(device, element) {
                    return Ok(muted);
                }
            }
        }
        tracing::warn!("HAL mute read failed, falling back to osascript");
        osascript_muted()
    }

    fn toggle_mute(&self) -> PlatformResult<bool> {
        let next = !self.is_muted()?;
        let mut wrote = false;
        if let Ok(device) = default_output_device() {
            if is_settable(device, PROP_MUTE, ELEMENT_MAIN) {
                wrote = write_mute_element(device, ELEMENT_MAIN, next);
            } else {
                for element in [1, 2] {
                    if is_settable(device, PROP_MUTE, element)
                        && write_mute_element(device, element, next)
                    {
                        wrote = true;
                    }
                }
            }
        }
        if !wrote {
            tracing::warn!("HAL mute write failed, falling back to osascript");
            osascript_set_muted(next)?;
        }
        Ok(next)
    }

    fn list_app_sessions(&self) -> PlatformResult<Vec<AppSession>> {
        Err(PlatformError::Unsupported("app volume"))
    }

    fn set_app_volume(&self, _session_id: &str, _level: u8) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("app volume"))
    }
}

impl MediaController for MacBackend {
    fn play_pause(&self) -> PlatformResult<()> {
        send_media_command(CMD_TOGGLE_PLAY_PAUSE)
    }

    fn next(&self) -> PlatformResult<()> {
        send_media_command(CMD_NEXT_TRACK)
    }

    fn prev(&self) -> PlatformResult<()> {
        send_media_command(CMD_PREVIOUS_TRACK)
    }

    fn stop(&self) -> PlatformResult<()> {
        send_media_command(CMD_STOP)
    }

    fn now_playing(&self) -> PlatformResult<Option<NowPlaying>> {
        // GetNowPlayingInfo 依赖 block 回调，Phase 4 暂不接入，后续补。
        Ok(None)
    }
}

// ---------- 系统输入注入（CGEvent，需要「辅助功能」权限） ----------

type CGEventRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_MOUSE_EVENT_CLICK_STATE: u32 = 1;
const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
const K_CG_MOUSE_BUTTON_LEFT: u32 = 0;
const K_CG_MOUSE_BUTTON_RIGHT: u32 = 1;
const K_CG_SCROLL_EVENT_UNIT_PIXEL: u32 = 0;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *const c_void) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventCreateMouseEvent(
        source: *const c_void,
        mouse_type: u32,
        mouse_cursor_position: CGPoint,
        mouse_button: u32,
    ) -> CGEventRef;
    fn CGEventCreateScrollWheelEvent(
        source: *const c_void,
        units: u32,
        wheel_count: u32,
        ...
    ) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventKeyboardSetUnicodeString(
        event: CGEventRef,
        string_length: u64,
        unicode_string: *const u16,
    );
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: CFDictionaryKeyCallBacks;
    static kCFTypeDictionaryValueCallBacks: CFDictionaryValueCallBacks;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const CFDictionaryKeyCallBacks,
        value_callbacks: *const CFDictionaryValueCallBacks,
    ) -> *const c_void;
}

#[repr(C)]
struct CFDictionaryKeyCallBacks {
    _private: [u8; 0],
}

#[repr(C)]
struct CFDictionaryValueCallBacks {
    _private: [u8; 0],
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

static PROMPTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 带系统提示地检查辅助功能权限：首次调用会让 rustdeck 出现在
/// 「系统设置 → 隐私与安全性 → 辅助功能」列表中，并弹出授权请求。
fn trust_with_prompt() -> bool {
    unsafe {
        let keys: [*const c_void; 1] = [kAXTrustedCheckOptionPrompt];
        let values: [*const c_void; 1] = [kCFBooleanTrue];
        let options = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        );
        if options.is_null() {
            return AXIsProcessTrusted();
        }
        let trusted = AXIsProcessTrustedWithOptions(options);
        CFRelease(options as *const c_void);
        trusted
    }
}

fn ensure_input_permission() -> PlatformResult<()> {
    // 仅在进程内首次检查时触发系统提示，避免频繁操作反复弹窗
    let should_prompt = !PROMPTED.swap(true, std::sync::atomic::Ordering::Relaxed);
    let trusted = if should_prompt {
        trust_with_prompt()
    } else {
        unsafe { AXIsProcessTrusted() }
    };
    if trusted {
        Ok(())
    } else {
        Err(PlatformError::PermissionDenied(
            "需要「辅助功能」权限：系统设置 → 隐私与安全性 → 辅助功能 中勾选 rustdeck。若列表中没有 rustdeck，点 + 添加二进制（Cmd+Shift+G 输入路径）；从终端启动时也可能需要给终端授权。",
        ))
    }
}

fn current_cursor() -> CGPoint {
    unsafe {
        let event = CGEventCreate(std::ptr::null());
        if event.is_null() {
            return CGPoint { x: 0.0, y: 0.0 };
        }
        let point = CGEventGetLocation(event);
        CFRelease(event as *const c_void);
        point
    }
}

fn post_mouse(kind: u32, point: CGPoint, button: u32) -> PlatformResult<()> {
    post_click(kind, point, button, 1)
}

fn post_click(kind: u32, point: CGPoint, button: u32, click_state: i64) -> PlatformResult<()> {
    unsafe {
        let event = CGEventCreateMouseEvent(std::ptr::null(), kind, point, button);
        if event.is_null() {
            return Err(PlatformError::Backend("创建鼠标事件失败".to_string()));
        }
        if click_state > 1 {
            CGEventSetIntegerValueField(event, K_CG_MOUSE_EVENT_CLICK_STATE, click_state);
        }
        CGEventPost(K_CG_HID_EVENT_TAP, event);
        CFRelease(event as *const c_void);
    }
    Ok(())
}

fn keycode(name: &str) -> Option<u16> {
    let code = match name.trim().to_ascii_lowercase().as_str() {
        "space" | "" => 49,
        "return" | "enter" => 36,
        "esc" | "escape" => 53,
        "tab" => 48,
        "backspace" | "delete" => 51,
        "forward_delete" | "del" => 117,
        "left" | "arrowleft" => 123,
        "right" | "arrowright" => 124,
        "down" | "arrowdown" => 125,
        "up" | "arrowup" => 126,
        "home" => 115,
        "end" => 119,
        "pageup" => 116,
        "pagedown" => 121,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        "0" => 29,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "5" => 23,
        "6" => 22,
        "7" => 26,
        "8" => 28,
        "9" => 25,
        "," | "comma" => 43,
        "." | "period" => 47,
        "/" | "slash" => 44,
        ";" | "semicolon" => 41,
        "'" | "quote" | "apostrophe" => 39,
        "[" | "leftbracket" | "bracketleft" => 33,
        "]" | "rightbracket" | "bracketright" => 30,
        "-" | "minus" => 27,
        "=" | "equal" => 24,
        "`" | "backtick" | "grave" => 50,
        "\\" | "backslash" => 42,
        "a" => 0,
        "s" => 1,
        "d" => 2,
        "f" => 3,
        "h" => 4,
        "g" => 5,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "b" => 11,
        "q" => 12,
        "w" => 13,
        "e" => 14,
        "r" => 15,
        "y" => 16,
        "t" => 17,
        "o" => 31,
        "u" => 32,
        "i" => 34,
        "p" => 35,
        "l" => 37,
        "j" => 38,
        "k" => 40,
        "n" => 45,
        "m" => 46,
        _ => return None,
    };
    Some(code)
}

const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_ALTERNATE: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;
const FLAG_FUNCTION: u64 = 0x0080_0000;

/// 解析单键或组合键，如 `cmd+shift+f`、`⌘⇧F`、`ctrl+alt+left`。
fn parse_key_combo(input: &str) -> Option<(u16, u64)> {
    let mut text = input.trim().to_string();
    if text.is_empty() {
        return keycode("").map(|code| (code, 0));
    }

    let mut flags = 0_u64;
    for (symbol, flag) in [
        ('⌘', FLAG_COMMAND),
        ('⇧', FLAG_SHIFT),
        ('⌃', FLAG_CONTROL),
        ('⌥', FLAG_ALTERNATE),
    ] {
        if text.contains(symbol) {
            flags |= flag;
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
            "cmd" | "command" | "meta" | "super" => flags |= FLAG_COMMAND,
            "shift" => flags |= FLAG_SHIFT,
            "ctrl" | "control" => flags |= FLAG_CONTROL,
            "alt" | "option" | "opt" => flags |= FLAG_ALTERNATE,
            "fn" | "function" => flags |= FLAG_FUNCTION,
            _ => {
                if key.is_some() {
                    return None;
                }
                key = Some(token);
            }
        }
    }

    let code = keycode(key?)?;
    Some((code, flags))
}

impl InputController for MacBackend {
    fn move_pointer(&self, dx: i32, dy: i32) -> PlatformResult<()> {
        ensure_input_permission()?;
        let cursor = current_cursor();
        let target = CGPoint {
            x: cursor.x + dx as f64,
            y: cursor.y + dy as f64,
        };
        post_mouse(K_CG_EVENT_MOUSE_MOVED, target, K_CG_MOUSE_BUTTON_LEFT)
    }

    fn click(&self, button: &str) -> PlatformResult<()> {
        ensure_input_permission()?;
        let point = current_cursor();
        match button {
            "left" => {
                post_mouse(K_CG_EVENT_LEFT_MOUSE_DOWN, point, K_CG_MOUSE_BUTTON_LEFT)?;
                post_mouse(K_CG_EVENT_LEFT_MOUSE_UP, point, K_CG_MOUSE_BUTTON_LEFT)
            }
            "right" => {
                post_mouse(K_CG_EVENT_RIGHT_MOUSE_DOWN, point, K_CG_MOUSE_BUTTON_RIGHT)?;
                post_mouse(K_CG_EVENT_RIGHT_MOUSE_UP, point, K_CG_MOUSE_BUTTON_RIGHT)
            }
            "double" => {
                post_click(K_CG_EVENT_LEFT_MOUSE_DOWN, point, K_CG_MOUSE_BUTTON_LEFT, 1)?;
                post_click(K_CG_EVENT_LEFT_MOUSE_UP, point, K_CG_MOUSE_BUTTON_LEFT, 1)?;
                post_click(K_CG_EVENT_LEFT_MOUSE_DOWN, point, K_CG_MOUSE_BUTTON_LEFT, 2)?;
                post_click(K_CG_EVENT_LEFT_MOUSE_UP, point, K_CG_MOUSE_BUTTON_LEFT, 2)
            }
            other => Err(PlatformError::Backend(format!("未知点击类型：{other}"))),
        }
    }

    fn scroll(&self, dx: i32, dy: i32) -> PlatformResult<()> {
        ensure_input_permission()?;
        unsafe {
            let event = CGEventCreateScrollWheelEvent(
                std::ptr::null(),
                K_CG_SCROLL_EVENT_UNIT_PIXEL,
                2,
                dy,
                dx,
            );
            if event.is_null() {
                return Err(PlatformError::Backend("创建滚轮事件失败".to_string()));
            }
            CGEventPost(K_CG_HID_EVENT_TAP, event);
            CFRelease(event as *const c_void);
        }
        Ok(())
    }

    fn press_key(&self, key: &str) -> PlatformResult<()> {
        ensure_input_permission()?;
        let (code, flags) = parse_key_combo(key)
            .ok_or_else(|| PlatformError::Backend(format!("未知按键：{key}")))?;
        unsafe {
            let down = CGEventCreateKeyboardEvent(std::ptr::null(), code, true);
            let up = CGEventCreateKeyboardEvent(std::ptr::null(), code, false);
            if down.is_null() || up.is_null() {
                if !down.is_null() {
                    CFRelease(down as *const c_void);
                }
                if !up.is_null() {
                    CFRelease(up as *const c_void);
                }
                return Err(PlatformError::Backend("创建键盘事件失败".to_string()));
            }
            if flags != 0 {
                CGEventSetFlags(down, flags);
                CGEventSetFlags(up, flags);
            }
            CGEventPost(K_CG_HID_EVENT_TAP, down);
            CGEventPost(K_CG_HID_EVENT_TAP, up);
            CFRelease(down as *const c_void);
            CFRelease(up as *const c_void);
        }
        Ok(())
    }

    fn type_text(&self, text: &str) -> PlatformResult<()> {
        ensure_input_permission()?;
        let units: Vec<u16> = text.encode_utf16().collect();
        if units.is_empty() {
            return Ok(());
        }
        // 单次设置建议不超过 20 个 UTF-16 单元，超出则分块
        for chunk in units.chunks(20) {
            unsafe {
                let down = CGEventCreateKeyboardEvent(std::ptr::null(), 0, true);
                let up = CGEventCreateKeyboardEvent(std::ptr::null(), 0, false);
                if down.is_null() || up.is_null() {
                    if !down.is_null() {
                        CFRelease(down as *const c_void);
                    }
                    if !up.is_null() {
                        CFRelease(up as *const c_void);
                    }
                    return Err(PlatformError::Backend("创建键盘事件失败".to_string()));
                }
                CGEventKeyboardSetUnicodeString(down, chunk.len() as u64, chunk.as_ptr());
                CGEventKeyboardSetUnicodeString(up, chunk.len() as u64, chunk.as_ptr());
                CGEventPost(K_CG_HID_EVENT_TAP, down);
                CGEventPost(K_CG_HID_EVENT_TAP, up);
                CFRelease(down as *const c_void);
                CFRelease(up as *const c_void);
            }
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
        Ok(())
    }

    fn list_apps(&self) -> PlatformResult<Vec<InstalledApp>> {
        let mut apps = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut dirs = vec![
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join("Applications"));
        }
        for dir in dirs {
            collect_apps(&dir, 2, &mut apps, &mut seen);
        }
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(apps)
    }

    fn launch_app(&self, app: &str) -> PlatformResult<()> {
        let app = app.trim();
        if app.is_empty() {
            return Err(PlatformError::Backend("应用名称不能为空".to_string()));
        }

        // 支持完整路径与 ~ 展开，优先直接打开
        let path = expand_path(app);
        if path.exists() {
            return open_target(&path);
        }

        // 先让 LaunchServices 按名称解析（可覆盖外接磁盘等位置）
        let status = std::process::Command::new("open")
            .arg("-a")
            .arg(app)
            .status()
            .map_err(|err| PlatformError::Backend(format!("启动应用失败：{err}")))?;
        if status.success() {
            return Ok(());
        }

        // LaunchServices 找不到时，再扫描常见应用目录（忽略大小写）
        if let Some(found) = find_app(app) {
            return open_target(&found);
        }

        Err(PlatformError::Backend(format!(
            "未找到应用：{app}。请确认已安装，或在设置页选择「已安装应用」，也可填写完整路径（如 /Applications/VidHub.app）"
        )))
    }
}

fn expand_path(app: &str) -> PathBuf {
    if app == "~" {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(app));
    }
    if let Some(rest) = app.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(app)
}

fn open_target(path: &Path) -> PlatformResult<()> {
    let status = std::process::Command::new("open")
        .arg(path)
        .status()
        .map_err(|err| PlatformError::Backend(format!("启动应用失败：{err}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(PlatformError::Backend(format!(
            "启动应用失败：{}",
            path.display()
        )))
    }
}

fn find_app(name: &str) -> Option<PathBuf> {
    let target = name.trim_end_matches(".app");
    let mut dirs = vec![
        PathBuf::from("/Applications"),
        PathBuf::from("/System/Applications"),
        PathBuf::from("/Applications/Utilities"),
        PathBuf::from("/System/Applications/Utilities"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("Applications"));
    }
    for dir in dirs {
        let direct = dir.join(format!("{target}.app"));
        if direct.exists() {
            return Some(direct);
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("app") {
                continue;
            }
            if app_matches(&path, target, name) {
                return Some(path);
            }
        }
    }
    None
}

fn app_matches(path: &Path, target: &str, original: &str) -> bool {
    let stem = match path.file_stem().and_then(|stem| stem.to_str()) {
        Some(stem) => stem,
        None => return false,
    };
    let (display_name, bundle_id) = app_metadata(path);
    stem.eq_ignore_ascii_case(target)
        || display_name.eq_ignore_ascii_case(target)
        || bundle_id.eq_ignore_ascii_case(target)
        || path.to_string_lossy().eq_ignore_ascii_case(original)
}

/// 读取 `.app/Contents/Info.plist`，返回显示名与 bundle id。
fn app_metadata(path: &Path) -> (String, String) {
    let info = path.join("Contents").join("Info.plist");
    let value = match plist::Value::from_file(&info) {
        Ok(value) => value,
        Err(_) => return (String::new(), String::new()),
    };
    let dict = match value.as_dictionary() {
        Some(dict) => dict,
        None => return (String::new(), String::new()),
    };
    let display_name = dict
        .get("CFBundleDisplayName")
        .and_then(|value| value.as_string())
        .or_else(|| dict.get("CFBundleName").and_then(|value| value.as_string()))
        .unwrap_or_default()
        .to_string();
    let bundle_id = dict
        .get("CFBundleIdentifier")
        .and_then(|value| value.as_string())
        .unwrap_or_default()
        .to_string();
    (display_name, bundle_id)
}

fn collect_apps(
    dir: &Path,
    depth: usize,
    apps: &mut Vec<InstalledApp>,
    seen: &mut std::collections::HashSet<PathBuf>,
) {
    if depth == 0 {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        if path.extension().and_then(|ext| ext.to_str()) == Some("app") {
            if seen.insert(path.clone()) {
                if let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) {
                    if !name.is_empty() {
                        let (display_name, bundle_id) = app_metadata(&path);
                        apps.push(InstalledApp {
                            name: name.to_string(),
                            display_name,
                            bundle_id,
                            path: path.to_string_lossy().to_string(),
                        });
                    }
                }
            }
            continue;
        }
        if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            if name.starts_with('.') {
                continue;
            }
        }
        collect_apps(&path, depth - 1, apps, seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_apps_from_directory() {
        let root = std::env::temp_dir().join(format!("rustdeck-apps-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Demo.app")).unwrap();
        std::fs::create_dir_all(root.join("Utilities").join("Nested.app")).unwrap();

        let mut apps = Vec::new();
        let mut seen = std::collections::HashSet::new();
        collect_apps(&root, 2, &mut apps, &mut seen);

        assert!(apps.iter().any(|app| app.name == "Demo"));
        assert!(apps.iter().any(|app| app.name == "Nested"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn parses_key_combinations() {
        assert_eq!(
            parse_key_combo("cmd+shift+f"),
            Some((3, FLAG_COMMAND | FLAG_SHIFT))
        );
        assert_eq!(
            parse_key_combo("⇧⌘F"),
            Some((3, FLAG_COMMAND | FLAG_SHIFT))
        );
        assert_eq!(
            parse_key_combo("ctrl+alt+left"),
            Some((123, FLAG_CONTROL | FLAG_ALTERNATE))
        );
        assert_eq!(parse_key_combo("space"), Some((49, 0)));
        assert_eq!(parse_key_combo("cmd+comma"), Some((43, FLAG_COMMAND)));
        assert_eq!(keycode(","), Some(43));
        assert_eq!(keycode("comma"), Some(43));
        assert_eq!(keycode("1"), Some(18));
        assert!(parse_key_combo("cmd+shift").is_none());
        assert!(parse_key_combo("cmd+unknown").is_none());
    }

    #[test]
    fn matches_app_by_display_name_and_bundle_id() {
        let root = std::env::temp_dir().join(format!("rustdeck-meta-{}", std::process::id()));
        let app = root.join("MediaCenter.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(
            app.join("Contents").join("Info.plist"),
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key>
  <string>VidHub</string>
  <key>CFBundleIdentifier</key>
  <string>com.example.mediacenter</string>
</dict>
</plist>
"#,
        )
        .unwrap();

        assert!(app_matches(&app, "VidHub", "VidHub"));
        assert!(app_matches(&app, "MediaCenter", "MediaCenter"));
        assert!(app_matches(
            &app,
            "com.example.mediacenter",
            "com.example.mediacenter"
        ));
        assert!(app_matches(&app, "MediaCenter", &app.to_string_lossy()));
        assert!(!app_matches(&app, "Other", "Other"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn expands_home_path() {
        let path = expand_path("~/Applications/Demo.app");
        let home = std::env::var_os("HOME").unwrap().to_string_lossy().to_string();
        assert_eq!(path, PathBuf::from(home).join("Applications/Demo.app"));
    }
}
