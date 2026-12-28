//! 系统托盘 + 全局热键（Tauri v2 版）。
//!
//! 托盘图标沿用旧版 assets/tray.png；菜单项与旧版右键菜单对齐。
//! 菜单/热键事件直接在 Rust 侧操作 Tauri 窗口，并向前端 emit("system-event", kind)。

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use serde_json::Value;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};
use tray_icon::TrayIconEvent;
use tray_icon::menu::{Menu, MenuItem, MenuEvent};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::core::config::str_of;

pub struct SystemBridge {
    /// 热键被占用时只降级提示，不阻断启动（旧版并行运行期必然冲突）
    pub hotkey_error: Option<String>,
    _tray: TrayIcon,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    _hotkey: HotKey,
}

impl SystemBridge {
    pub fn new(cfg: &Value, app: AppHandle) -> Result<Self, String> {
        let hotkey_spec = str_of(cfg, "hotkey");

        // ---- 托盘菜单 ----
        let menu = Menu::new();
        let i_panel = MenuItem::with_id("panel", "打开面板", true, None);
        let i_voice = MenuItem::with_id("voice", format!("语音问答 ({hotkey_spec})"), true, None);
        let i_settings = MenuItem::with_id("settings", "设置", true, None);
        let i_quit = MenuItem::with_id("quit", "退出", true, None);
        menu.append_items(&[&i_panel, &i_voice, &i_settings, &i_quit])
            .map_err(|e| format!("托盘菜单构建失败: {e}"))?;

        let icon = load_tray_icon().map_err(|e| format!("托盘图标加载失败: {e}"))?;
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon(icon)
            .with_tooltip("小问助手")
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| format!("托盘创建失败: {e}"))?;

        // 菜单事件（muda 的 receiver 是全局静态，事件循环独立线程）
        let menu_app = app.clone();
        std::thread::spawn(move || {
            let rx = MenuEvent::receiver();
            while let Ok(ev) = rx.recv() {
                match ev.id.as_ref() {
                    "panel" => toggle_window(&menu_app),
                    "voice" => {
                        show_window(&menu_app);
                        let _ = menu_app.emit("system-event", "voice");
                    }
                    "settings" => {
                        show_window(&menu_app);
                        let _ = menu_app.emit("system-event", "settings");
                    }
                    "quit" => {
                        menu_app.exit(0);
                        break;
                    }
                    _ => {}
                }
            }
        });

        // 托盘左键：切换面板显隐
        let click_app = app.clone();
        std::thread::spawn(move || {
            let rx = TrayIconEvent::receiver();
            while let Ok(ev) = rx.recv() {
                if let TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                } = ev
                {
                    toggle_window(&click_app);
                }
            }
        });

        // ---- 全局热键：注册失败只降级，不阻断启动 ----
        let hotkey = parse_hotkey(hotkey_spec);
        let manager = GlobalHotKeyManager::new().ok();
        let mut hotkey_error = None;
        if let Some(m) = &manager {
            if let Err(e) = m.register(hotkey) {
                let _ = e;
                hotkey_error = Some(format!("{hotkey_spec} 被占用（旧版可能仍在运行）"));
            }
        } else {
            hotkey_error = Some("全局热键管理器不可用".into());
        }
        if hotkey_error.is_none() {
            let hotkey_app = app.clone();
            std::thread::spawn(move || {
                let rx = GlobalHotKeyEvent::receiver();
                while let Ok(ev) = rx.recv() {
                    if ev.id() == hotkey.id() {
                        show_window(&hotkey_app);
                        let _ = hotkey_app.emit("system-event", "voice");
                    }
                }
            });
        }

        Ok(Self {
            hotkey_error,
            _tray: tray,
            _hotkey_manager: manager,
            _hotkey: hotkey,
        })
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

fn load_tray_icon() -> Result<Icon, String> {
    let candidates = candidate_icon_paths();
    for p in candidates {
        if p.is_file()
            && let Ok(icon) = Icon::from_path(&p, None)
        {
            return Ok(icon);
        }
    }
    // 兜底：16x16 紫色圆点（品牌色 #7166F0），保证托盘永远有图标
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let dx = x as f32 - 7.5;
            let dy = y as f32 - 7.5;
            let inside = dx * dx + dy * dy <= 56.0;
            rgba.extend_from_slice(if inside {
                &[0x71, 0x66, 0xF0, 0xFF]
            } else {
                &[0, 0, 0, 0]
            });
        }
    }
    Icon::from_rgba(rgba, 16, 16).map_err(|e| e.to_string())
}

fn candidate_icon_paths() -> Vec<PathBuf> {
    let mut list = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        list.push(dir.join("assets").join("tray.png"));
        list.push(dir.join("tray.png"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        list.push(cwd.join("assets").join("tray.png"));
        list.push(cwd.join("dist").join("assets").join("tray.png"));
    }
    list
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
}
