//! 系统托盘 + 全局热键（Tauri v2 版）。
//!
//! 托盘图标沿用旧版 assets/tray.png；菜单项与旧版右键菜单对齐并增强：
//! 显示/隐藏面板、桌面宠物勾选、检查更新、语音问答、设置、退出。
//! TrayIcon / 菜单项 / GlobalHotKeyManager 非 Send，全部在同一常驻线程创建并持有。

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager};
use serde_json::Value;
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager};
use tray_icon::TrayIconEvent;
use tray_icon::menu::{Menu, MenuItem, MenuEvent};
use tray_icon::{Icon, TrayIconBuilder};

use std::sync::{Arc, Mutex};
use crate::core::config::{bool_of, str_of};

pub struct SystemBridge {
    pub hotkey_error: Option<String>,
}

impl SystemBridge {
    pub fn spawn(
        cfg: Value,
        app: AppHandle,
        hotkey_slot: Arc<Mutex<Option<String>>>,
    ) -> Result<Self, String> {
        let hotkey_spec = str_of(&cfg, "hotkey").to_string();
        let pet_hotkey_spec = str_of(&cfg, "petSummonHotkey").to_string();
        let pet_enabled = bool_of(&cfg, "petEnabled", true);

        // 在独立常驻线程创建并持有非 Send 对象
        std::thread::spawn(move || {
            // 菜单文案保持静态：Windows 上运行时修改菜单项会重建 HMENU，导致右击失效
            let menu = Menu::new();
            let i_panel = MenuItem::with_id("panel", "显示 / 隐藏面板", true, None);
            let i_pet = MenuItem::with_id(
                "pet",
                if pet_enabled { "隐藏桌面宠物" } else { "显示桌面宠物" },
                true,
                None,
            );
            let i_voice = MenuItem::with_id("voice", format!("语音问答 ({hotkey_spec})"), true, None);
            let i_update = MenuItem::with_id("update", "检查更新", true, None);
            let i_settings = MenuItem::with_id("settings", "设置", true, None);
            let i_quit = MenuItem::with_id("quit", "退出", true, None);
            if let Err(e) = menu.append_items(&[
                &i_panel, &i_pet, &i_voice, &i_update, &i_settings, &i_quit,
            ]) {
                crate::core::logger::error(format!("托盘菜单构建失败: {e}"));
                return;
            }

            let icon = match load_tray_icon() {
                Ok(i) => i,
                Err(e) => {
                    crate::core::logger::error(format!("托盘图标加载失败: {e}"));
                    return;
                }
            };
            // 必须绑定 with_menu（Windows 的 show_menu 依赖 hpopupmenu）；
            // 关闭 Shell 自动弹菜单，改由右击事件显式 show_menu，避免双弹
            let tray = match TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_menu_on_right_click(false)
                .with_icon(icon)
                .with_tooltip("小问助手")
                .build()
            {
                Ok(t) => t,
                Err(e) => {
                    crate::core::logger::error(format!("托盘创建失败: {e}"));
                    return;
                }
            };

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
            let _ = tray.set_tooltip(Some(match &hotkey_error {
                Some(e) => format!("小问助手 · {e}"),
                None => "小问助手 · 就绪".into(),
            }));

            // 所有非 Send 对象在同一线程持有并轮询三类事件
            let main_id = hotkey.id();
            let pet_id = pet_hotkey.id();
            let has_hotkey = manager.is_some();
            loop {
                if let Ok(ev) = MenuEvent::receiver().recv_timeout(std::time::Duration::from_millis(20)) {
                    crate::core::logger::info(format!("托盘菜单点击：{}", ev.id.as_ref()));
                    match ev.id.as_ref() {
                        "panel" => toggle_window(&app),
                        "pet" => {
                            let _ = app.emit("system-event", "toggle-pet");
                        }
                        "voice" => {
                            show_window(&app);
                            let _ = app.emit("system-event", "voice");
                        }
                        "update" => {
                            show_window(&app);
                            let _ = app.emit("system-event", "check-update");
                        }
                        "settings" => {
                            show_window(&app);
                            let _ = app.emit("system-event", "settings");
                        }
                        "quit" => {
                            app.exit(0);
                            break;
                        }
                        _ => {}
                    }
                }
                while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                    match ev {
                        TrayIconEvent::Click {
                            button: tray_icon::MouseButton::Left,
                            button_state: tray_icon::MouseButtonState::Up,
                            ..
                        } => toggle_window(&app),
                        TrayIconEvent::Click {
                            button: tray_icon::MouseButton::Right,
                            button_state: tray_icon::MouseButtonState::Up,
                            ..
                        } => {
                            tray.show_menu();
                            crate::core::logger::info("托盘右键菜单已触发");
                        }
                        _ => {}
                    }
                }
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
            }
            let _keep = (tray, manager, hotkey, pet_hotkey, i_panel, i_pet, i_voice, i_update, i_settings, i_quit);
        });

        Ok(Self { hotkey_error: None })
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

/// 内嵌多尺寸 ICO：安装版目录无 assets/ 时也能显示完整 LOGO
const EMBEDDED_ICO: &[u8] = include_bytes!("../../assets/icon.ico");

fn load_tray_icon() -> Result<Icon, String> {
    for p in candidate_icon_paths() {
        if p.is_file()
            && let Ok(icon) = Icon::from_path(&p, None)
        {
            return Ok(icon);
        }
    }
    let tmp = std::env::temp_dir().join(format!("xiaowen-tray-{}.ico", std::process::id()));
    if std::fs::write(&tmp, EMBEDDED_ICO).is_ok()
        && let Ok(icon) = Icon::from_path(&tmp, None)
    {
        let _ = std::fs::remove_file(&tmp);
        return Ok(icon);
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
        // 优先多尺寸 ICO：Windows 托盘按 DPI 自动挑 16/24/32，比单张 PNG 清晰
        list.push(dir.join("assets").join("icon.ico"));
        list.push(dir.join("icon.ico"));
        list.push(dir.join("assets").join("tray.png"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        list.push(cwd.join("assets").join("icon.ico"));
        list.push(cwd.join("assets").join("tray.png"));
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
