//! Tauri v2 命令与事件契约：Rust 持有配置与网络，前端只持有视图状态。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tauri::{AppHandle, Emitter, State};

use crate::core::clipboard::{PasteAttachment, read_paste_attachments};
use crate::core::config::{
    self, ConfigStore, resolve_key_patch, sanitize, str_of,
};
use crate::core::llm::{self, ChatCallbacks, ChatMessage, ContentPart};

pub struct AppState {
    pub store: Mutex<ConfigStore>,
    pub cfg: Mutex<Value>,
    /// 当前任务的独立取消标志；停止或复位后立即释放，旧任务不会误伤新任务
    pub cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    pub streaming: Arc<AtomicBool>,
    pub models: Mutex<Vec<String>>,
    pub hotkey_error: Arc<Mutex<Option<String>>>,
}

impl AppState {
    pub fn new() -> Result<Self, String> {
        let mut store = ConfigStore::new(config::app_data_dir());
        let cfg = store.load();
        let models = Mutex::new(vec![str_of(&cfg, "model").to_string()]);
        Ok(Self {
            store: Mutex::new(store),
            cfg: Mutex::new(cfg),
            cancel: Arc::new(Mutex::new(None)),
            streaming: Arc::new(AtomicBool::new(false)),
            models,
            hotkey_error: Arc::new(Mutex::new(None)),
        })
    }

    fn bootstrap(&self) -> Bootstrap {
        let cfg = self.cfg.lock().unwrap_or_else(|e| e.into_inner());
        let health = self
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .health()
            .describe();
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let api_key = str_of(&cfg, "apiKey");
        Bootstrap {
            config: sanitize(&cfg),
            health,
            models,
            streaming: self.streaming.load(Ordering::Relaxed),
            hotkey_error: self
                .hotkey_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            api_key_set: !api_key.is_empty() && !api_key.contains("***"),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub config: Value,
    pub health: String,
    pub models: Vec<String>,
    pub streaming: bool,
    pub hotkey_error: Option<String>,
    pub api_key_set: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiChatMessage {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeltaPayload {
    pub session_id: String,
    pub task_id: String,
    pub delta: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasoningPayload {
    pub session_id: String,
    pub task_id: String,
    pub chars: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DonePayload {
    pub session_id: String,
    pub task_id: String,
    pub ok: bool,
    pub text: String,
    pub elapsed_ms: u64,
}

const SECRET_KEYS: [&str; 4] = ["apiKey", "asrApiKey", "ttsApiKey", "ttsOpenaiKey"];

#[tauri::command]
pub fn bootstrap(state: State<'_, AppState>) -> Result<Bootstrap, String> {
    Ok(state.bootstrap())
}

#[tauri::command]
pub fn get_config_dir() -> String {
    config::app_data_dir().to_string_lossy().into_owned()
}

#[tauri::command]
pub fn get_health(state: State<'_, AppState>) -> String {
    state
        .store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .health()
        .describe()
}

/// 浅合并配置补丁；打码 Key 与 `__KEEP__` 占位不会覆盖真实 Key。
#[tauri::command]
pub fn set_config(
    state: State<'_, AppState>,
    patch: Value,
) -> Result<Bootstrap, String> {
    let Some(patch_obj) = patch.as_object() else {
        return Err("配置补丁必须是对象".into());
    };
    let mut cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (k, v) in patch_obj {
        let value = if SECRET_KEYS.contains(&k.as_str())
            && let Some(patch_str) = v.as_str()
        {
            let cur = str_of(&cfg, k);
            Value::String(resolve_key_patch(patch_str, cur))
        } else {
            v.clone()
        };
        cfg[k.clone()] = value;
    }
    state
        .store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .save(&cfg)?;
    *state.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    Ok(state.bootstrap())
}

#[tauri::command]
pub fn select_model(state: State<'_, AppState>, model: String) -> Result<Bootstrap, String> {
    let model = model.trim().to_string();
    if model.is_empty() {
        return Err("模型名不能为空".into());
    }
    let mut cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
    cfg["model"] = Value::String(model);
    state
        .store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .save(&cfg)?;
    *state.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    Ok(state.bootstrap())
}

#[tauri::command]
pub async fn refresh_models(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    let (base, key) = {
        let cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner());
        (str_of(&cfg, "apiBaseUrl").to_string(), str_of(&cfg, "apiKey").to_string())
    };
    if key.is_empty() || key.contains("***") {
        return Err("API Key 为空".into());
    }
    let list = llm::fetch_models(&base, &key).await?;
    *state.models.lock().unwrap_or_else(|e| e.into_inner()) = list.clone();
    let _ = app.emit("models-updated", &list);
    Ok(list)
}

#[tauri::command]
pub fn read_clipboard_attachments() -> Result<Vec<PasteAttachment>, String> {
    Ok(read_paste_attachments())
}

/// 追加对话记录到 config.json 的 history（与旧版字段兼容）。
#[tauri::command]
pub fn append_chat_history(state: State<'_, AppState>, entry: Value) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
    config::append_history(&mut cfg, entry);
    state
        .store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .save(&cfg)?;
    *state.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    Ok(())
}

/// 持久化工作空间与会话列表（前端负责结构，Rust 只保证原子写盘与大小上限）。
#[tauri::command]
pub fn save_workspace_state(
    state: State<'_, AppState>,
    workspaces: Value,
    sessions: Value,
) -> Result<(), String> {
    let mut cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
    cfg["workspaces"] = workspaces;
    cfg["sessions"] = sessions;
    state
        .store
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .save(&cfg)?;
    *state.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    Ok(())
}

#[tauri::command]
pub fn stop_chat(state: State<'_, AppState>) -> Result<(), String> {
    cancel_current(&state);
    Ok(())
}

/// 前端启动或遇到「正在生成中」残留时复位流式状态。
#[tauri::command]
pub fn reset_streaming(state: State<'_, AppState>) -> Result<(), String> {
    cancel_current(&state);
    Ok(())
}

fn cancel_current(state: &AppState) {
    if let Some(c) = state.cancel.lock().unwrap_or_else(|e| e.into_inner()).take() {
        c.store(true, Ordering::Relaxed);
    }
    state.streaming.store(false, Ordering::Release);
}

#[tauri::command]
pub async fn send_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    task_id: String,
    mode: String,
    messages: Vec<UiChatMessage>,
    attachments: Vec<PasteAttachment>,
) -> Result<(), String> {
    // 原子占位，避免并发请求同时进入；任何失败路径都要释放占位
    if state
        .streaming
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("正在生成中".into());
    }
    let release_on_error = || {
        cancel_current(&state);
    };
    let (base, api_key, model, user_system) = {
        let cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner());
        (
            str_of(&cfg, "apiBaseUrl").to_string(),
            str_of(&cfg, "apiKey").to_string(),
            str_of(&cfg, "model").to_string(),
            str_of(&cfg, "systemPrompt").trim().to_string(),
        )
    };
    if api_key.is_empty() || api_key.contains("***") {
        release_on_error();
        return Err("请先在设置里配置 API Key".into());
    }
    if messages.is_empty() {
        release_on_error();
        return Err("消息不能为空".into());
    }

    let mut payload: Vec<ChatMessage> =
        vec![ChatMessage::text("system", mode_system_prompt(&mode, &user_system))];
    payload.extend(
        messages
            .iter()
            .rev()
            .take(20)
            .rev()
            .filter(|m| !m.text.trim().is_empty())
            .map(|m| ChatMessage::text(&m.role, &m.text)),
    );
    let mut note = String::new();
    if !attachments.is_empty()
        && let Some(last) = payload.last_mut()
        && last.role == "user"
    {
        let mut parts = vec![ContentPart::Text(last_text(&last.content))];
        for a in &attachments {
            match a {
                PasteAttachment::Image { data_url, .. } => {
                    parts.push(ContentPart::Image(data_url.clone()));
                }
                PasteAttachment::Video { name, .. } => {
                    note.push_str(&format!("\n[附视频：{name}]"));
                }
            }
        }
        if let Some(ContentPart::Text(t)) = parts.first_mut() {
            t.push_str(&note);
        }
        last.content = parts;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_slot = Arc::clone(&state.cancel);
    *cancel_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&cancel));
    let streaming = Arc::clone(&state.streaming);
    let sent_at = Instant::now();
    let sid = session_id;
    let tid = task_id;

    tokio::spawn(async move {
        let delta_app = app.clone();
        let reason_app = app.clone();
        let sid_delta = sid.clone();
        let tid_delta = tid.clone();
        let sid_reason = sid.clone();
        let tid_reason = tid.clone();
        let mut callbacks = ChatCallbacks {
            on_delta: move |d: &str| {
                let _ = delta_app.emit(
                    "chat-delta",
                    DeltaPayload {
                        session_id: sid_delta.clone(),
                        task_id: tid_delta.clone(),
                        delta: d.to_string(),
                    },
                );
            },
            on_reasoning: move |chars: usize| {
                let _ = reason_app.emit(
                    "chat-reasoning",
                    ReasoningPayload {
                        session_id: sid_reason.clone(),
                        task_id: tid_reason.clone(),
                        chars,
                    },
                );
            },
        };
        let result = llm::stream_chat(
            &base,
            &api_key,
            &model,
            &payload,
            &mut callbacks,
            Arc::clone(&cancel),
            std::time::Duration::from_secs(60),
        )
        .await;
        let (ok, text) = match result {
            Ok(t) => (true, t),
            Err(e) => (false, e),
        };
        let _ = app.emit(
            "chat-done",
            DonePayload {
                session_id: sid,
                task_id: tid,
                ok,
                text,
                elapsed_ms: sent_at.elapsed().as_millis() as u64,
            },
        );
        // 仅当槽位里仍是本任务时才释放占位，避免误清后续任务
        let mut slot = cancel_slot.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|c| Arc::ptr_eq(c, &cancel)) {
            *slot = None;
            streaming.store(false, Ordering::Release);
        }
    });
    Ok(())
}

/// 模式系统提示：问答求快、任务求完整交付；用户自定义 systemPrompt 追加在后。
fn mode_system_prompt(mode: &str, user_system: &str) -> String {
    let mut text = if mode == "qa" {
        "当前为问答模式：直接、简洁地回答用户问题，不调用工具，不展开长篇产物，快速响应。"
    } else {
        "当前为任务模式：可以调用工具、分步执行并交付完整产物，输出结构化结果。"
    }
    .to_string();
    if !user_system.is_empty() {
        text.push('\n');
        text.push_str(user_system);
    }
    text
}

fn last_text(parts: &[ContentPart]) -> String {
    parts
        .iter()
        .find_map(|p| match p {
            ContentPart::Text(t) => Some(t.clone()),
            ContentPart::Image(_) => None,
        })
        .unwrap_or_else(|| "看看这个附件".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_system_prompt_distinguishes_qa_and_task() {
        let qa = mode_system_prompt("qa", "用中文回答");
        assert!(qa.contains("问答模式"));
        assert!(!qa.contains("任务模式"));
        assert!(qa.ends_with("用中文回答"));

        let task = mode_system_prompt("task", "");
        assert!(task.contains("任务模式"));
        assert!(!task.contains("用中文回答"));
    }
}
