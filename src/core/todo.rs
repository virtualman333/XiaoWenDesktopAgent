//! Agent TODO / PLAN 状态：本地 todos.json 原子持久化。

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

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn todo_path() -> PathBuf {
    crate::core::config::app_data_dir().join("todos.json")
}

pub fn load() -> TodoState {
    fs::read_to_string(todo_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(state: &TodoState) -> Result<(), String> {
    let dir = crate::core::config::app_data_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("todos.json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(state).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, todo_path()).map_err(|e| e.to_string())?;
    Ok(())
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
    }
}
