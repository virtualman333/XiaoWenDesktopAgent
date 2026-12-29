//! 系统托盘（Win32 原生实现）+ 全局热键。
//!
//! 托盘图标、隐藏消息窗口与右键菜单全部由本模块直接通过 Shell_NotifyIconW / TrackPopupMenu 实现：
//! 左键抬起切换主面板，右键抬起弹出菜单并直接拿到所选命令，整条点击链路不经过任何图标区域矩形查找。
//! 托盘窗口与 GlobalHotKeyManager 非 Send，全部在同一常驻线程创建并持有，该线程自行泵送 Win32 消息。

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use serde_json::Value;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::{PCWSTR, w};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    GetCursorPos, HICON, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE, LoadImageW, MF_STRING, MSG,
    PM_REMOVE, PeekMessageW, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TRACK_POPUP_MENU_FLAGS, TrackPopupMenu, TranslateMessage, WNDCLASSW, WM_APP, WM_LBUTTONUP,
    WM_NULL, WM_RBUTTONUP, WS_OVERLAPPED,
};

use crate::core::config::{bool_of, str_of};

pub struct SystemBridge {
    pub hotkey_error: Option<String>,
}

/// 托盘回调消息（lParam 为鼠标消息）。
const WM_APP_TRAY: u32 = WM_APP + 1;
const TRAY_UID: u32 = 1;
const MENU_PANEL: usize = 1;
const MENU_PET: usize = 2;
const MENU_VOICE: usize = 3;
const MENU_UPDATE: usize = 4;
const MENU_SETTINGS: usize = 5;
const MENU_QUIT: usize = 6;

struct TrayCtx {
    app: Option<AppHandle>,
    hicon: Option<HICON>,
    taskbar_created: u32,
}

thread_local! {
    static TRAY: RefCell<TrayCtx> = const { RefCell::new(TrayCtx { app: None, hicon: None, taskbar_created: 0 }) };
}

impl SystemBridge {
    pub fn spawn(
        cfg: Value,
        app: AppHandle,
        hotkey_slot: Arc<Mutex<Option<String>>>,
    ) -> Result<Self, String> {
        let hotkey_spec = str_of(&cfg, "hotkey").to_string();
        let pet_hotkey_spec = str_of(&cfg, "petSummonHotkey").to_string();

        // 在独立常驻线程创建并持有非 Send 对象
        std::thread::spawn(move || {
            TRAY.with(|t| {
                let mut ctx = t.borrow_mut();
                ctx.app = Some(app.clone());
                ctx.hicon = Some(load_hicon());
                ctx.taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
            });
            let hwnd = match create_tray_window() {
                Ok(h) => h,
                Err(e) => {
                    crate::core::logger::error(format!("托盘窗口创建失败：{e}"));
                    return;
                }
            };
            let hicon = TRAY.with(|t| t.borrow().hicon);
            add_tray_icon(hwnd, hicon, "小问助手 · 就绪");

            // ---- 全局热键：注册失败只降级，不阻断启动 ----
            let manager = GlobalHotKeyManager::new().ok();
            let hotkey = parse_hotkey(&hotkey_spec);
            let pet_hotkey = parse_hotkey(&pet_hotkey_spec);
            let mut hotkey_error = None;
            if let Some(m) = &manager {
                if m.register(hotkey).is_err() {
                    hotkey_error = Some(format!("{hotkey_spec} 被占用（旧版可能仍在运行）"));
                }
                if m.register(pet_hotkey).is_err() {
                    crate::core::logger::warn(format!("宠物热键 {pet_hotkey_spec} 被占用，已跳过"));
                }
            } else {
                hotkey_error = Some("全局热键管理器不可用".into());
            }
            *hotkey_slot.lock().unwrap_or_else(|e| e.into_inner()) = hotkey_error.clone();
            add_tray_icon(hwnd, hicon, &match &hotkey_error {
                Some(e) => format!("小问助手 · {e}"),
                None => "小问助手 · 就绪".into(),
            });
            crate::core::logger::info("托盘与全局热键已就绪");

            let main_id = hotkey.id();
            let pet_id = pet_hotkey.id();
            let has_hotkey = manager.is_some();
            loop {
                pump_thread_messages();
                if has_hotkey {
                    while let Ok(ev) = GlobalHotKeyEvent::receiver().try_recv() {
                        if ev.id() == main_id {
                            show_window(&app);
                            let _ = app.emit("system-event", "voice");
                        } else if ev.id() == pet_id {
                            let _ = app.emit("system-event", "toggle-pet");
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        });

        Ok(Self { hotkey_error: None })
    }
}

fn tray_app() -> Option<AppHandle> {
    TRAY.with(|t| t.borrow().app.clone())
}

/// 泵送当前线程的全部待处理 Win32 消息，保证托盘/热键隐藏窗口的回调得以执行。
fn pump_thread_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn create_tray_window() -> Result<HWND, String> {
    unsafe {
        let hinstance = GetModuleHandleW(PCWSTR::null())
            .map(|h| HINSTANCE(h.0))
            .unwrap_or(HINSTANCE(std::ptr::null_mut()));
        let class = WNDCLASSW {
            lpfnWndProc: Some(tray_proc),
            lpszClassName: w!("xiaowen_tray"),
            hInstance: hinstance,
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            Default::default(),
            w!("xiaowen_tray"),
            w!(""),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance),
            None,
        )
        .map_err(|e| e.to_string())
    }
}

fn tray_nid(hwnd: HWND, hicon: Option<HICON>, tooltip: &str) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        ..Default::default()
    };
    if let Some(h) = hicon {
        nid.hIcon = h;
    }
    let tip: Vec<u16> = tooltip.encode_utf16().take(127).collect();
    for (i, c) in tip.iter().enumerate() {
        nid.szTip[i] = *c;
    }
    nid
}

fn add_tray_icon(hwnd: HWND, hicon: Option<HICON>, tooltip: &str) {
    let nid = tray_nid(hwnd, hicon, tooltip);
    unsafe {
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            // 已存在时改为更新（同一 (hWnd, uID) 重复 ADD 会被拒绝）
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let taskbar_created = TRAY.with(|t| t.borrow().taskbar_created);
    match msg {
        WM_APP_TRAY => {
            let mouse = lparam.0 as u32;
            if mouse == WM_LBUTTONUP {
                if let Some(app) = tray_app() {
                    toggle_window(&app);
                }
                return LRESULT(0);
            }
            if mouse == WM_RBUTTONUP {
                let app = tray_app();
                if let Some(app) = app {
                    show_menu(hwnd, &app);
                }
                return LRESULT(0);
            }
        }
        m if m == taskbar_created && taskbar_created != 0 => {
            // 资源管理器重启后托盘图标会被清空，需要重新注册
            let hicon = TRAY.with(|t| t.borrow().hicon);
            add_tray_icon(hwnd, hicon, "小问助手 · 就绪");
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// 弹出托盘右键菜单：TrackPopupMenu 直接返回所选命令 id。
fn show_menu(hwnd: HWND, app: &AppHandle) {
    let Some(hmenu) = (unsafe { CreatePopupMenu() }).ok() else {
        crate::core::logger::error("托盘菜单创建失败");
        return;
    };
    let pet_enabled = app
        .try_state::<crate::commands::AppState>()
        .map(|s| bool_of(&s.cfg.lock().unwrap_or_else(|e| e.into_inner()), "petEnabled", true))
        .unwrap_or(true);
    let hotkey = app
        .try_state::<crate::commands::AppState>()
        .map(|s| str_of(&s.cfg.lock().unwrap_or_else(|e| e.into_inner()), "hotkey").to_string())
        .unwrap_or_default();
    let items: [(usize, String); 6] = [
        (MENU_PANEL, "显示 / 隐藏面板".into()),
        (MENU_PET, if pet_enabled { "隐藏桌面宠物" } else { "显示桌面宠物" }.into()),
        (MENU_VOICE, format!("语音问答 ({hotkey})")),
        (MENU_UPDATE, "检查更新".into()),
        (MENU_SETTINGS, "设置".into()),
        (MENU_QUIT, "退出".into()),
    ];
    for (id, text) in &items {
        let label: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        unsafe {
            let _ = AppendMenuW(hmenu, MF_STRING, *id, PCWSTR(label.as_ptr()));
        }
    }
    let mut pt = POINT::default();
    let chosen = unsafe {
        let _ = GetCursorPos(&mut pt);
        // 先把隐藏窗口置前，菜单才能在点击外部时自动关闭
        let _ = SetForegroundWindow(hwnd);
        let flags: TRACK_POPUP_MENU_FLAGS =
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN;
        let picked = TrackPopupMenu(hmenu, flags, pt.x, pt.y, None, hwnd, None).0 as usize;
        let _ = DestroyMenu(hmenu);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        picked
    };
    if chosen != 0 {
        handle_menu_action(app, chosen);
    }
}

/// 托盘菜单点击分发。
fn handle_menu_action(app: &AppHandle, id: usize) {
    crate::core::logger::info(format!("托盘菜单点击：{id}"));
    match id {
        MENU_PANEL => toggle_window(app),
        MENU_PET => {
            let _ = app.emit("system-event", "toggle-pet");
        }
        MENU_VOICE => {
            show_window(app);
            let _ = app.emit("system-event", "voice");
        }
        MENU_UPDATE => {
            show_window(app);
            let _ = app.emit("system-event", "check-update");
        }
        MENU_SETTINGS => {
            show_window(app);
            let _ = app.emit("system-event", "settings");
        }
        MENU_QUIT => app.exit(0),
        _ => {}
    }
}

fn toggle_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        } else {
            let _ = w.show();
            let _ = w.set_focus();
        }
    }
}

fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// 内嵌多尺寸 ICO：安装版目录无 assets/ 时也能显示完整 LOGO。
const EMBEDDED_ICO: &[u8] = include_bytes!("../../assets/icon.ico");

/// 按系统默认图标尺寸加载内嵌 ICO（写入临时文件后 LoadImage，加载完成后立即删除）。
fn load_hicon() -> HICON {
    let tmp = std::env::temp_dir().join(format!("xiaowen-tray-{}.ico", std::process::id()));
    let hicon = std::fs::write(&tmp, EMBEDDED_ICO)
        .map_err(|e| e.to_string())
        .and_then(|_| {
            let path: Vec<u16> = tmp.to_string_lossy().encode_utf16().chain(Some(0)).collect();
            unsafe { LoadImageW(None, PCWSTR(path.as_ptr()), IMAGE_ICON, 0, 0, LR_LOADFROMFILE | LR_DEFAULTSIZE) }
                .map(|h| HICON(h.0))
                .map_err(|e| e.to_string())
        });
    let _ = std::fs::remove_file(&tmp);
    match hicon {
        Ok(h) => h,
        Err(e) => {
            crate::core::logger::error(format!("托盘图标加载失败：{e}"));
            HICON::default()
        }
    }
}

/// 解析 Electron 风格快捷键字符串，解析失败回退 Alt+Space。
/// Windows 下 CommandOrControl 映射 Ctrl。
pub fn parse_hotkey(spec: &str) -> HotKey {
    parse_hotkey_strict(spec).unwrap_or_else(|| HotKey::new(Some(Modifiers::ALT), Code::Space))
}

pub fn parse_hotkey_strict(spec: &str) -> Option<HotKey> {
    let mut mods = Modifiers::empty();
    let mut code = None;
    for part in spec.split('+') {
        match part.trim().to_ascii_lowercase().as_str() {
            "alt" | "option" => mods |= Modifiers::ALT,
            "ctrl" | "control" | "commandorcontrol" | "cmd" | "super" | "meta" => {
                mods |= Modifiers::CONTROL
            }
            "shift" => mods |= Modifiers::SHIFT,
            "space" => code = Some(Code::Space),
            "enter" | "return" => code = Some(Code::Enter),
            "esc" | "escape" => code = Some(Code::Escape),
            "tab" => code = Some(Code::Tab),
            "backspace" => code = Some(Code::Backspace),
            "delete" => code = Some(Code::Delete),
            "up" => code = Some(Code::ArrowUp),
            "down" => code = Some(Code::ArrowDown),
            "left" => code = Some(Code::ArrowLeft),
            "right" => code = Some(Code::ArrowRight),
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphabetic() => {
                const LETTERS: [Code; 26] = [
                    Code::KeyA, Code::KeyB, Code::KeyC, Code::KeyD, Code::KeyE, Code::KeyF,
                    Code::KeyG, Code::KeyH, Code::KeyI, Code::KeyJ, Code::KeyK, Code::KeyL,
                    Code::KeyM, Code::KeyN, Code::KeyO, Code::KeyP, Code::KeyQ, Code::KeyR,
                    Code::KeyS, Code::KeyT, Code::KeyU, Code::KeyV, Code::KeyW, Code::KeyX,
                    Code::KeyY, Code::KeyZ,
                ];
                let idx = (s.as_bytes()[0].to_ascii_uppercase() - b'A') as usize;
                code = Some(LETTERS[idx]);
            }
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => {
                const DIGITS: [Code; 10] = [
                    Code::Digit0, Code::Digit1, Code::Digit2, Code::Digit3, Code::Digit4,
                    Code::Digit5, Code::Digit6, Code::Digit7, Code::Digit8, Code::Digit9,
                ];
                code = Some(DIGITS[(s.as_bytes()[0] - b'0') as usize]);
            }
            _ => return None,
        }
    }
    Some(HotKey::new(Some(mods), code?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_electron_hotkey_styles() {
        let hk = parse_hotkey_strict("Alt+Space").unwrap();
        assert_eq!(hk.mods, Modifiers::ALT);
        assert_eq!(hk.key, Code::Space);
        let hk2 = parse_hotkey_strict("CommandOrControl+Shift+A").unwrap();
        assert_eq!(hk2.mods, Modifiers::CONTROL | Modifiers::SHIFT);
        assert_eq!(hk2.key, Code::KeyA);
        assert!(parse_hotkey_strict("???").is_none());
        assert_eq!(parse_hotkey("???").key, Code::Space);
    }

    #[test]
    fn tray_tooltip_is_bounded_and_terminated() {
        let nid = tray_nid(HWND::default(), None, &"提示".repeat(100));
        assert_eq!(nid.uID, TRAY_UID);
        assert_eq!(nid.uCallbackMessage, WM_APP_TRAY);
        assert_eq!(nid.szTip[127], 0);
        assert_eq!(nid.szTip[0], '提' as u16);
    }
}
