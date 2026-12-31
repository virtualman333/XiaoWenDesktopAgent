//! Agent TODO / PLAN 状态：按会话独立的本地 todos/<session>.json 原子持久化。
//! 旧 todos.json 保留兼容读取，首次写入按会话隔离。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoItem {
    pub id: String,
    pub text: String,
    pub status: String, // pending | in_progress | completed
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TodoState {
    #[serde(default)]
    pub items: Vec<TodoItem>,
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub updated_at: u64,
}

impl TodoState {
    pub fn all_completed(&self) -> bool {
        !self.items.is_empty() && self.items.iter().all(|i| i.status == "completed")
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn safe_session(session_id: &str) -> String {
    let s: String = session_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(80)
        .collect();
    if s.is_empty() { "default".into() } else { s }
}

/// 兼容旧版全局 todos.json。
pub fn todo_path() -> PathBuf {
    crate::core::config::app_data_dir().join("todos.json")
}

pub fn todo_path_for(session_id: &str) -> PathBuf {
    crate::core::config::app_data_dir()
        .join("todos")
        .join(format!("{}.json", safe_session(session_id)))
}

pub fn load() -> TodoState {
    fs::read_to_string(todo_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// 读取指定会话的清单；新会话独立，不共享其他会话状态。
pub fn load_for(session_id: &str) -> TodoState {
    fs::read_to_string(todo_path_for(session_id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(state: &TodoState) -> Result<(), String> {
    let path = todo_path();
    let dir = path.parent().ok_or("状态目录无效")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(state).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn save_for(session_id: &str, state: &TodoState) -> Result<(), String> {
    let path = todo_path_for(session_id);
    let dir = path.parent().ok_or("状态目录无效")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(state).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

/// 任务完成后关闭清单：删除该会话的清单文件，使 UI 自动隐藏面板。
pub fn clear_for(session_id: &str) -> Result<(), String> {
    let path = todo_path_for(session_id);
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// 解析 todo_write 工具参数，返回更新后的状态。
pub fn apply_write(state: &mut TodoState, args: &Value) -> Result<(), String> {
    if let Some(plan) = args.get("plan").and_then(|v| v.as_str()) {
        state.plan = plan.to_string();
    }
    let Some(list) = args.get("todos").and_then(|v| v.as_array()) else {
        return Err("todo_write 缺少 todos 数组".into());
    };
    let mut items: Vec<TodoItem> = Vec::new();
    for (i, entry) in list.iter().enumerate() {
        let text = entry
            .get("text")
            .or_else(|| entry.get("content"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if text.is_empty() {
            continue;
        }
        let status = match entry.get("status").and_then(|v| v.as_str()).unwrap_or("pending") {
            "in_progress" | "doing" => "in_progress",
            "completed" | "done" => "completed",
            _ => "pending",
        };
        items.push(TodoItem {
            id: entry
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("t{}", i + 1)),
            text: text.to_string(),
            status: status.to_string(),
        });
    }
    state.items = items;
    state.updated_at = now_secs();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn applies_todo_write_and_normalizes_status() {
        let mut s = TodoState::default();
        apply_write(
            &mut s,
            &json!({
                "plan": "1. 检查 2. 修复",
                "todos": [
                    {"text": "检查代码", "status": "completed"},
                    {"text": "运行测试", "status": "doing"},
                    {"text": "打包发布"}
                ]
            }),
        )
        .unwrap();
        assert_eq!(s.items.len(), 3);
        assert_eq!(s.items[1].status, "in_progress");
        assert_eq!(s.items[2].status, "pending");
        assert_eq!(s.plan, "1. 检查 2. 修复");
        assert!(!s.all_completed());
    }

    #[test]
    fn sessions_have_independent_todos_and_all_completed_detection() {
        let a = "session-a";
        let b = "session-b";
        let mut s = TodoState::default();
        apply_write(&mut s, &json!({"todos":[{"text":"完成","status":"completed"}]})).unwrap();
        save_for(a, &s).unwrap();
        assert!(load_for(a).all_completed());
        assert!(load_for(b).items.is_empty());
        clear_for(a).unwrap();
        assert!(load_for(a).items.is_empty());
    }
}
