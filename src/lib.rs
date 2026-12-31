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
        .on_page_load(|window, payload| {
            core::logger::info(format!(
                "页面加载 {} {:?}: {}",
                window.label(),
                payload.event(),
                payload.url()
            ));
        })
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
            // 在原生 setup 阶段按配置显示宠物窗口，避免前端 WebviewWindow.getByLabel 的启动竞态
            let pet_enabled = crate::core::config::bool_of(&cfg, "petEnabled", true);
            if pet_enabled {
                if let Some(pet) = app.get_webview_window("pet") {
                    crate::core::logger::info(format!("宠物窗口初始 URL：{}", pet.url().map(|u| u.to_string()).unwrap_or_else(|e| e.to_string())));
                    let size = cfg
                        .get("petSize")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(120.0)
                        .clamp(72.0, 220.0);
                    let _ = pet.set_size(tauri::LogicalSize::new(size, size));
                    let _ = pet.set_always_on_top(crate::core::config::bool_of(&cfg, "petTop", true));
                    if let Err(e) = pet.show() {
                        crate::core::logger::error(format!("显示桌面宠物失败：{e}"));
                    }
                } else {
                    crate::core::logger::error("未找到桌面宠物窗口");
                }
            }
            if let Err(e) = platform::tray::SystemBridge::spawn(cfg, handle.clone(), hotkey_slot) {
                crate::core::logger::error(e);
            }
            crate::core::goal::disarm_on_startup();
            platform::scheduler::spawn(handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::get_config_dir,
            commands::pet_loaded,
            commands::set_pet_visible,
            commands::pick_directory,
            commands::prepare_workspace_dir,
            commands::schedule_list,
            commands::schedule_create,
            commands::schedule_toggle,
            commands::schedule_delete,
            commands::wake_task,
            commands::agent_state_get,
            commands::goal_clear,
            commands::skill_list,
            commands::mcp_status,
            commands::mcp_reload,
            commands::trust_project_dir,
            commands::set_scope_disabled,
            commands::open_external,
            commands::enhance_prompt,
            commands::todo_list,
            commands::todo_clear,
            commands::todo_toggle,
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

    let mutex_name = std::env::var("XIAOWEN_SINGLE_INSTANCE_NAME")
        .unwrap_or_else(|_| "Local\\XiaoWenAssistantSingleInstance".into());
    let name: Vec<u16> = mutex_name.encode_utf16().chain(Some(0)).collect();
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
