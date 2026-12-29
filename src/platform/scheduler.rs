//! 定时任务调度器：每 15 秒检查本地时间，到点把任务指令交给前端队列由 Agent 执行。

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::core::schedule::{self, ScheduleItem};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleFiredPayload {
    pub id: String,
    pub title: String,
    pub prompt: String,
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || loop {
        tick(&app);
        std::thread::sleep(std::time::Duration::from_secs(15));
    });
}

/// 单次调度检查：先落盘防重触发，再通知前端把指令加入 Agent 队列。
pub fn tick(app: &AppHandle) {
    let now = schedule::local_now();
    let mut data = schedule::load();
    let mut fired: Vec<ScheduleItem> = Vec::new();
    for item in &mut data.items {
        if schedule::is_due(item, &now) {
            schedule::mark_fired(item, &now);
            fired.push(item.clone());
        }
    }
    if fired.is_empty() {
        return;
    }
    if let Err(e) = schedule::save(&data) {
        crate::core::logger::error(format!("定时任务状态保存失败：{e}"));
        return;
    }
    let _ = app.emit("schedule-updated", &data);
    for item in fired {
        crate::core::logger::info(format!("定时任务触发：{}（{}）", item.title, item.id));
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
        let _ = app.emit(
            "schedule-fired",
            ScheduleFiredPayload {
                id: item.id,
                title: item.title,
                prompt: item.prompt,
            },
        );
    }
}
