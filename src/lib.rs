pub mod commands;
pub mod core;

pub mod platform;

use commands::AppState;
use std::sync::Arc;
use tauri::Manager;

pub fn run() -> Result<(), String> {
    core::logger::init();
    if let Err(msg) = acquire_single_instance() {
        core::logger::warn(msg);
        return Ok(());
    }

    // UI/命令线程进入 tokio 上下文，后台 SSE 任务可以直接 spawn
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio 运行时初始化失败: {e}"))?;
    let _enter = runtime.enter();

    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::new()?)
        .setup(|app| {
            let handle = app.handle().clone();
            let (cfg, hotkey_slot) = {
                let state = app.state::<AppState>();
                (
                    state.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    Arc::clone(&state.hotkey_error),
                )
            };
            crate::core::llm::set_proxy(
                crate::core::config::str_of(&cfg, "proxyMode"),
                crate::core::config::str_of(&cfg, "proxyUrl"),
            );
            crate::platform::system::apply_power_state(
                crate::core::config::bool_of(&cfg, "preventSleep", true),
            );
            if let Err(e) = platform::tray::SystemBridge::spawn(cfg, handle, hotkey_slot) {
                crate::core::logger::error(e);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::get_config_dir,
            commands::pick_directory,
            commands::open_external,
            commands::enhance_prompt,
            commands::memory_list,
            commands::memory_add,
            commands::memory_delete,
            commands::memory_clear,
            commands::memory_feedback,
            commands::get_health,
            commands::set_config,
            commands::select_model,
            commands::refresh_models,
            commands::read_clipboard_attachments,
            commands::save_workspace_state,
            commands::append_chat_history,
            commands::approve_tool,
            commands::stop_chat,
            commands::reset_streaming,
            commands::send_chat,
        ])
        .run(tauri::generate_context!())
        .map_err(|e| format!("Tauri 启动失败: {e}"))
}

/// Windows 命名互斥体：同一时刻只允许一个小问实例。
/// 句柄故意不关闭，进程退出时由系统回收。
#[cfg(target_os = "windows")]
fn acquire_single_instance() -> Result<(), String> {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::core::PCWSTR;

    let name: Vec<u16> = "Local\\XiaoWenAssistantSingleInstance"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()))
            .map_err(|e| format!("单实例锁创建失败: {e}"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Err("小问助手已在运行".into());
        }
        // HANDLE 是 Copy 且无 Drop，句柄在进程存活期间由系统持有
        let _ = handle;
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn acquire_single_instance() -> Result<(), String> {
    Ok(())
}
