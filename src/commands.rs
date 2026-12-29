//! Tauri v2 命令与事件契约：Rust 持有配置与网络，前端只持有视图状态。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::oneshot;

use crate::core::clipboard::{PasteAttachment, read_paste_attachments};
use crate::core::config::{
    self, ConfigStore, bool_of, resolve_key_patch, sanitize, str_of,
};
use crate::core::llm::{
    self, ChatCallbacks, ChatMessage, ToolCallDelta, tool_calls_from_deltas,
};
use crate::core::memory;
use crate::core::tools::{self, Risk};

pub struct AppState {
    pub store: Mutex<ConfigStore>,
    pub cfg: Mutex<Value>,
    /// 当前任务的独立取消标志；停止或复位后立即释放，旧任务不会误伤新任务
    pub cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    pub streaming: Arc<AtomicBool>,
    pub models: Mutex<Vec<String>>,
    pub hotkey_error: Arc<Mutex<Option<String>>>,
    pub pending_approvals: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    /// 串行化所有 config.json 读-改-写，避免主窗与宠物窗并发覆盖
    pub cfg_write: Mutex<()>,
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
            pending_approvals: Arc::new(Mutex::new(HashMap::new())),
            cfg_write: Mutex::new(()),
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRequestPayload {
    pub session_id: String,
    pub task_id: String,
    pub call_id: String,
    pub name: String,
    pub arguments: Value,
    pub risk: Risk,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResultPayload {
    pub session_id: String,
    pub task_id: String,
    pub call_id: String,
    pub name: String,
    pub ok: bool,
    pub output: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatusPayload {
    pub session_id: String,
    pub task_id: String,
    pub text: String,
}

const SECRET_KEYS: [&str; 4] = ["apiKey", "asrApiKey", "ttsApiKey", "ttsOpenaiKey"];

#[tauri::command]
pub fn bootstrap(app: AppHandle, state: State<'_, AppState>) -> Result<Bootstrap, String> {
    let pet = app.get_webview_window("pet").map(|w| {
        w.url()
            .map(|u| u.to_string())
            .unwrap_or_else(|e| format!("err: {e}"))
    });
    crate::core::logger::info(format!("bootstrap 调用；宠物窗口 URL = {pet:?}"));
    Ok(state.bootstrap())
}

#[tauri::command]
pub fn todo_list() -> crate::core::todo::TodoState {
    crate::core::todo::load()
}

#[tauri::command]
pub fn todo_clear() -> Result<crate::core::todo::TodoState, String> {
    let state = crate::core::todo::TodoState::default();
    crate::core::todo::save(&state)?;
    Ok(state)
}

#[tauri::command]
pub fn todo_toggle(id: String) -> Result<crate::core::todo::TodoState, String> {
    let mut state = crate::core::todo::load();
    if let Some(item) = state.items.iter_mut().find(|i| i.id == id) {
        item.status = if item.status == "completed" {
            "pending"
        } else {
            "completed"
        }
        .into();
        state.updated_at = crate::core::memory::now_secs();
        crate::core::todo::save(&state)?;
    }
    Ok(state)
}

#[tauri::command]
pub fn memory_list() -> memory::MemoryData {
    memory::load()
}

#[tauri::command]
pub fn memory_add(
    state: State<'_, AppState>,
    kind: String,
    content: String,
) -> Result<memory::MemoryData, String> {
    let mut data = memory::load();
    if !memory::add_item(&mut data, &kind, &content, "manual") {
        return Err("内容为空、过长或与已有记忆重复".into());
    }
    let cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner());
    let max = memory_max_items(&cfg);
    memory::prune(&mut data, max);
    memory::save(&data)?;
    Ok(data)
}

#[tauri::command]
pub fn memory_delete(id: String) -> Result<memory::MemoryData, String> {
    let mut data = memory::load();
    data.items.retain(|m| m.id != id);
    memory::save(&data)?;
    Ok(data)
}

#[tauri::command]
pub fn memory_clear() -> Result<memory::MemoryData, String> {
    let data = memory::MemoryData::default();
    memory::save(&data)?;
    Ok(data)
}

#[tauri::command]
pub fn memory_feedback(positive: bool, message_text: String) -> Result<memory::MemoryData, String> {
    let mut data = memory::load();
    memory::record_feedback(&mut data, positive, &message_text);
    memory::save(&data)?;
    Ok(data)
}

/// 兼容旧版 agentUseMemory 开关：任一关闭即关闭记忆。
fn memory_enabled(cfg: &Value) -> bool {
    bool_of(cfg, "memoryEnabled", true) && bool_of(cfg, "agentUseMemory", true)
}

fn memory_max_items(cfg: &Value) -> usize {
    cfg.get("memoryMaxItems")
        .and_then(|v| v.as_i64())
        .unwrap_or(200)
        .clamp(10, 1000) as usize
}

/// 原生层控制宠物窗口显隐并可选持久化，避免前端 getByLabel 的启动/跨窗口竞态。
#[tauri::command]
pub fn set_pet_visible(
    app: AppHandle,
    state: State<'_, AppState>,
    visible: bool,
    persist: bool,
) -> Result<Bootstrap, String> {
    if let Some(pet) = app.get_webview_window("pet") {
        if visible {
            pet.show().map_err(|e| e.to_string())?;
        } else {
            pet.hide().map_err(|e| e.to_string())?;
        }
    }
    if persist {
        let _write = state.cfg_write.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cfg["petEnabled"] = Value::Bool(visible);
        state
            .store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .save(&cfg)?;
        *state.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    }
    Ok(state.bootstrap())
}

#[tauri::command]
pub fn pet_loaded(app: AppHandle) {
    let url = app
        .get_webview_window("pet")
        .map(|w| w.url().map(|u| u.to_string()).unwrap_or_else(|e| format!("err: {e}")))
        .unwrap_or_else(|| "missing".into());
    crate::core::logger::info(format!("桌面宠物窗口已加载：{url}"));
}

#[tauri::command]
pub fn get_config_dir() -> String {
    config::app_data_dir().to_string_lossy().into_owned()
}

/// 打开系统原生文件夹选择对话框（供工作空间绑定多个工作目录）。
#[tauri::command]
pub fn pick_directory() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("选择要绑定的工作目录")
        .pick_folder()
        .map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub fn open_external(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("仅支持打开 http/https 链接".into());
    }
    app.opener().open_url(url, None::<String>).map_err(|e| e.to_string())
}

/// 增强提示词：把草稿改写为清晰、具体、可执行的任务描述。
#[tauri::command]
pub async fn enhance_prompt(
    state: State<'_, AppState>,
    text: String,
) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("请先输入需要增强的内容".into());
    }
    let (base, api_key, model) = {
        let cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner());
        (
            str_of(&cfg, "apiBaseUrl").to_string(),
            str_of(&cfg, "apiKey").to_string(),
            str_of(&cfg, "model").to_string(),
        )
    };
    if api_key.is_empty() || api_key.contains("***") {
        return Err("请先在设置里配置 API Key".into());
    }
    let messages = vec![
        ChatMessage::text("system",
            "你是提示词优化助手。把用户的原始描述改写为清晰、具体、可执行的任务提示，明确目标、约束条件与期望的交付形式；保持原意与语言，不编造事实，只输出改写后的正文。"),
        ChatMessage::text("user", text),
    ];
    let mut callbacks = ChatCallbacks {
        on_delta: |d: &str| { let _ = d; },
        on_reasoning: |n: usize| { let _ = n; },
    };
    let enhanced = llm::stream_chat(
        &base,
        &api_key,
        &model,
        &messages,
        &mut callbacks,
        Arc::new(AtomicBool::new(false)),
        Duration::from_secs(60),
    )
    .await?;
    Ok(enhanced.trim().to_string())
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
    let _write = state.cfg_write.lock().unwrap_or_else(|e| e.into_inner());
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
    apply_runtime_settings(&cfg, patch_obj)?;
    *state.cfg.lock().unwrap_or_else(|e| e.into_inner()) = cfg;
    Ok(state.bootstrap())
}

/// 配置落盘后立即生效的系统项：防休眠、代理、开机自启。
fn apply_runtime_settings(cfg: &Value, patch: &Map<String, Value>) -> Result<(), String> {
    if patch.contains_key("preventSleep") {
        crate::platform::system::apply_power_state(bool_of(cfg, "preventSleep", true));
    }
    if patch.contains_key("proxyMode") || patch.contains_key("proxyUrl") {
        llm::set_proxy(str_of(cfg, "proxyMode"), str_of(cfg, "proxyUrl"));
    }
    if patch.contains_key("autoStart") {
        crate::platform::system::set_auto_start(bool_of(cfg, "autoStart", false))?;
    }
    Ok(())
}

#[tauri::command]
pub fn select_model(state: State<'_, AppState>, model: String) -> Result<Bootstrap, String> {
    let model = model.trim().to_string();
    if model.is_empty() {
        return Err("模型名不能为空".into());
    }
    let _write = state.cfg_write.lock().unwrap_or_else(|e| e.into_inner());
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
    let _write = state.cfg_write.lock().unwrap_or_else(|e| e.into_inner());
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
    let _write = state.cfg_write.lock().unwrap_or_else(|e| e.into_inner());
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

#[tauri::command]
pub fn approve_tool(
    state: State<'_, AppState>,
    task_id: String,
    call_id: String,
    approve: bool,
) -> Result<(), String> {
    let key = format!("{task_id}:{call_id}");
    if let Some(tx) = state
        .pending_approvals
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key)
    {
        let _ = tx.send(approve);
    }
    Ok(())
}

fn cancel_current(state: &AppState) {
    if let Some(c) = state.cancel.lock().unwrap_or_else(|e| e.into_inner()).take() {
        c.store(true, Ordering::Relaxed);
    }
    state.streaming.store(false, Ordering::Release);
}

#[tauri::command]
#[allow(clippy::too_many_arguments, reason = "Tauri 命令上下文参数")]
pub async fn send_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: String,
    task_id: String,
    mode: String,
    workspace_dirs: Vec<String>,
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
    let (base, api_key, model, user_system, agent_on, full_access, max_turns, memory_on, memory_auto, memory_max) = {
        let cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner());
        (
            str_of(&cfg, "apiBaseUrl").to_string(),
            str_of(&cfg, "apiKey").to_string(),
            str_of(&cfg, "model").to_string(),
            str_of(&cfg, "systemPrompt").trim().to_string(),
            mode == "task"
                && bool_of(&cfg, "agentEnabled", true)
                && bool_of(&cfg, "agentUseTools", true),
            bool_of(&cfg, "fullAccess", true),
            cfg.get("orchMaxTasks")
                .and_then(|v| v.as_i64())
                .unwrap_or(100)
                .clamp(1, 200) as usize,
            memory_enabled(&cfg),
            bool_of(&cfg, "memoryAutoExtract", true),
            memory_max_items(&cfg),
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

    let mut system_text = mode_system_prompt(&mode, &user_system);
    if agent_on {
        system_text.push_str(
            "\n你可以调用本地工具完成任务。需要操作本机时先说明计划再调用工具；收到工具结果后继续推进，并在最终回复里交付完整结果。",
        );
    }
    if !workspace_dirs.is_empty() {
        system_text.push_str("\n当前工作空间绑定的工作目录（相对路径以第一个目录为基准）：");
        for d in &workspace_dirs {
            system_text.push_str(&format!("\n- {d}"));
        }
    }
    // 检索相关记忆并注入 system prompt，命中计数写回实现权重进化
    let last_user_text = messages
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.text.clone())
        .unwrap_or_default();
    if memory_on {
        let mut data = memory::load();
        let selected = memory::select_relevant(&mut data, &last_user_text, 8);
        let ctx = memory::system_context(&data, &selected);
        if !ctx.is_empty() {
            system_text.push('\n');
            system_text.push_str(&ctx);
        }
        let _ = memory::save(&data);
    }
    let mut payload: Vec<Value> = vec![ChatMessage::text("system", &system_text).to_json()];
    payload.extend(
        messages
            .iter()
            .rev()
            .take(20)
            .rev()
            .filter(|m| !m.text.trim().is_empty())
            .map(|m| ChatMessage::text(&m.role, &m.text).to_json()),
    );
    let mut note = String::new();
    if !attachments.is_empty()
        && let Some(last) = payload.last_mut()
        && last.get("role").and_then(|v| v.as_str()) == Some("user")
    {
        let mut parts = vec![json!({ "type": "text", "text": last_text_str(last) })];
        for a in &attachments {
            match a {
                PasteAttachment::Image { data_url, .. } => {
                    parts.push(json!({ "type": "image_url", "image_url": { "url": data_url } }));
                }
                PasteAttachment::Video { name, .. } => {
                    note.push_str(&format!("\n[附视频：{name}]"));
                }
            }
        }
        let base_text = parts[0]["text"].as_str().unwrap_or("").to_string();
        parts[0]["text"] = Value::String(format!("{base_text}{note}"));
        last["content"] = Value::Array(parts);
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_slot = Arc::clone(&state.cancel);
    *cancel_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::clone(&cancel));
    let streaming = Arc::clone(&state.streaming);
    let approvals = Arc::clone(&state.pending_approvals);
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
        let idle = std::time::Duration::from_secs(180);
        let (ok, text) = if agent_on {
            run_agent_loop(
                &app,
                &base,
                &api_key,
                &model,
                &sid,
                &tid,
                payload,
                workspace_dirs,
                full_access,
                max_turns,
                approvals,
                &mut callbacks,
                Arc::clone(&cancel),
                idle,
            )
            .await
        } else {
            match llm::stream_chat_with_tools(
                &base, &api_key, &model, &payload, Value::Null, &mut callbacks, &mut |_| {},
                Arc::clone(&cancel), idle,
            ).await {
                Ok(t) => (true, t),
                Err(e) => (false, e),
            }
        };
        // 后台异步提取长期记忆（节流：任务模式或显式记忆意图，间隔至少 30s）
        let last_extract = memory::load().last_extract_at;
        if memory_auto
            && ok
            && memory::should_extract(&mode, &last_user_text, memory::now_secs(), last_extract)
            && !text.trim().is_empty()
        {
            let ex_base = base.clone();
            let ex_key = api_key.clone();
            let ex_model = model.clone();
            let ex_user = last_user_text;
            let ex_text = text.clone();
            tokio::spawn(async move {
                extract_memory(&ex_base, &ex_key, &ex_model, &ex_user, &ex_text, memory_max).await;
            });
        }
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

/// Agent 多轮工具循环：模型输出 tool_calls → 前端确认 → 执行 → 回填 tool 消息 → 继续。
#[allow(clippy::too_many_arguments, reason = "Agent 循环所需上下文参数")]
async fn run_agent_loop<F, G>(
    app: &AppHandle,
    base: &str,
    api_key: &str,
    model: &str,
    sid: &str,
    tid: &str,
    mut messages: Vec<Value>,
    workspace_dirs: Vec<String>,
    full_access: bool,
    max_turns: usize,
    approvals: Arc<Mutex<HashMap<String, oneshot::Sender<bool>>>>,
    callbacks: &mut ChatCallbacks<F, G>,
    cancel: Arc<AtomicBool>,
    idle: Duration,
) -> (bool, String)
where
    F: FnMut(&str) + Send,
    G: FnMut(usize) + Send,
{
    let started_at = crate::core::memory::now_secs();
    let mut empty_retries = 0usize;
    for turn in 0..max_turns {
        if cancel.load(Ordering::Relaxed) {
            return (false, "已停止".into());
        }
        let mut deltas: Vec<ToolCallDelta> = Vec::new();
        let res = llm::stream_chat_with_tools(
            base,
            api_key,
            model,
            &messages,
            tools::tools_schema(),
            callbacks,
            &mut |d| deltas.extend(d),
            Arc::clone(&cancel),
            idle,
        )
        .await;
        let text = match res {
            Ok(t) => t,
            Err(e) => return (false, e),
        };
        let calls = tool_calls_from_deltas(&deltas);
        crate::core::logger::info(format!(
            "Agent 第 {} 轮：正文 {} 字，工具调用 {} 个",
            turn + 1,
            text.chars().count(),
            calls.len()
        ));
        if calls.is_empty() {
            // 仅当本次任务写过 TODO 且模型返回空响应时自动续跑，正常最终答复直接交付
            let todo = crate::core::todo::load();
            if let Some(next) =
                should_retry_empty_agent_turn(&text, started_at, empty_retries, &todo)
            {
                empty_retries += 1;
                messages.push(json!({
                    "role": "assistant",
                    "content": Value::Null
                }));
                messages.push(json!({
                    "role": "user",
                    "content": format!(
                        "请继续执行未完成的任务：{}。用 todo_write 把该步骤标为 in_progress，调用工具实际执行，完成后标为 completed；不要输出空回复。",
                        next.text
                    )
                }));
                continue;
            }
            if text.trim().is_empty() {
                return (false, "模型返回了空响应，请重试或切换模型".into());
            }
            finalize_todos(app);
            return (true, text);
        }
        empty_retries = 0;

        messages.push(json!({
            "role": "assistant",
            "content": if text.is_empty() { Value::Null } else { json!(text) },
            "tool_calls": calls.iter().map(|c| json!({
                "id": c.id,
                "type": "function",
                "function": { "name": c.name, "arguments": serde_json::to_string(&c.arguments).unwrap_or_else(|_| "{}".into()) }
            })).collect::<Vec<_>>()
        }));

        for call in calls {
            if cancel.load(Ordering::Relaxed) {
                return (false, "已停止".into());
            }
            let risk = tools::classify_risk(&call.name, &call.arguments);
            let summary = tools::summarize(&call.name, &call.arguments);
            // 用户开启「允许完全访问」后不再逐条询问，风险等级仍用于界面标红与日志
            let need_confirm = !full_access;
            if need_confirm {
                let _ = app.emit(
                    "tool-request",
                    ToolRequestPayload {
                        session_id: sid.to_string(),
                        task_id: tid.to_string(),
                        call_id: call.id.clone(),
                        name: call.name.clone(),
                        arguments: call.arguments.clone(),
                        risk,
                        summary: summary.clone(),
                    },
                );
            }
            let _ = app.emit(
                "agent-status",
                AgentStatusPayload {
                    session_id: sid.to_string(),
                    task_id: tid.to_string(),
                    text: format!("正在执行 {}：{}", call.name, summary),
                },
            );
            let approved = if need_confirm {
                let (tx, mut rx) = oneshot::channel::<bool>();
                let key = format!("{tid}:{}", call.id);
                approvals.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), tx);
                // 等待用户确认，最多 120 秒，期间响应取消
                let mut granted = false;
                for _ in 0..600 {
                    if cancel.load(Ordering::Relaxed) {
                        approvals.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
                        return (false, "已停止".into());
                    }
                    if let Ok(v) = rx.try_recv() {
                        granted = v;
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                approvals.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
                granted
            } else {
                true
            };

            // 模型忘记标 in_progress 时，首个工具执行自动把第一个 pending 步骤置为进行中
            if call.name != "todo_write" && call.name != "todo_read" {
                let mut t = crate::core::todo::load();
                if !t.items.iter().any(|i| i.status == "in_progress")
                    && let Some(first) = t.items.iter_mut().find(|i| i.status == "pending")
                {
                    first.status = "in_progress".into();
                    t.updated_at = crate::core::memory::now_secs();
                    let _ = crate::core::todo::save(&t);
                    let _ = app.emit("todo-updated", t);
                }
            }
            let (ok, output) = if approved {
                match tools::execute_tool_with_dirs(&call.name, &call.arguments, &workspace_dirs).await {
                    Ok(o) => (true, o),
                    Err(e) => (false, e),
                }
            } else {
                (false, "用户拒绝执行该工具".into())
            };
            // 模型未主动维护 TODO 时，成功执行工具后自动推进清单（完成当前步、开启下一步）
            if ok && !matches!(call.name.as_str(), "todo_write" | "todo_read") {
                advance_todos_if_unmanaged(app, started_at);
            }
            let preview: String = output.chars().take(1200).collect();
            let _ = app.emit(
                "tool-result",
                ToolResultPayload {
                    session_id: sid.to_string(),
                    task_id: tid.to_string(),
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    ok,
                    output: preview.clone(),
                },
            );
            if call.name == "todo_write" {
                let _ = app.emit("todo-updated", crate::core::todo::load());
            }
            let _ = app.emit(
                "agent-status",
                AgentStatusPayload {
                    session_id: sid.to_string(),
                    task_id: tid.to_string(),
                    text: if ok { format!("工具完成：{}", call.name) } else { format!("工具失败：{}", call.name) },
                },
            );
            messages.push(json!({ "role": "tool", "tool_call_id": call.id, "content": preview }));
        }
    }
    // 轮次耗尽时先做一次不带工具的收尾总结，尽量交付阶段结论而非直接报错
    messages.push(json!({
        "role": "user",
        "content": "已达执行轮次上限，请基于已完成的工具结果给出阶段性结论、已发现的问题与未完成事项，不要调用工具。"
    }));
    let mut wrap_cb = ChatCallbacks {
        on_delta: &mut callbacks.on_delta,
        on_reasoning: &mut callbacks.on_reasoning,
    };
    match llm::stream_chat_with_tools(
        base,
        api_key,
        model,
        &messages,
        Value::Null,
        &mut wrap_cb,
        &mut |_| {},
        Arc::clone(&cancel),
        idle,
    )
    .await
    {
        Ok(t) if !t.trim().is_empty() => {
            finalize_todos(app);
            (true, t)
        }
        _ => (false, max_turns_exhausted_message().into()),
    }
}

/// 空回复续跑条件：本次任务更新过 TODO、仍有未完成步骤、模型正文为空、重试未超上限。
fn should_retry_empty_agent_turn<'a>(
    text: &str,
    started_at: u64,
    empty_retries: usize,
    todo: &'a crate::core::todo::TodoState,
) -> Option<&'a crate::core::todo::TodoItem> {
    if !text.trim().is_empty() || empty_retries >= 2 || todo.updated_at < started_at {
        return None;
    }
    todo.items.iter().find(|i| i.status != "completed")
}

/// 仅当模型本轮未主动维护 TODO 时，替代它推进清单：完成当前步、开启下一步。
fn advance_todos_if_unmanaged(app: &AppHandle, started_at: u64) {
    let mut t = crate::core::todo::load();
    if t.updated_at >= started_at || t.items.is_empty() {
        return;
    }
    let mut changed = false;
    if let Some(cur) = t.items.iter_mut().find(|i| i.status == "in_progress") {
        cur.status = "completed".into();
        changed = true;
    }
    if let Some(next) = t.items.iter_mut().find(|i| i.status == "pending") {
        next.status = "in_progress".into();
        changed = true;
    }
    if changed {
        t.updated_at = crate::core::memory::now_secs();
        let _ = crate::core::todo::save(&t);
        let _ = app.emit("todo-updated", t);
    }
}

/// 任务收尾时兜底：把残留 in_progress 标为 completed，不让 UI 永远转圈。
fn finalize_todos(app: &AppHandle) {
    let mut t = crate::core::todo::load();
    let mut changed = false;
    for item in &mut t.items {
        if item.status == "in_progress" {
            item.status = "completed".into();
            changed = true;
        }
    }
    if changed {
        t.updated_at = crate::core::memory::now_secs();
        let _ = crate::core::todo::save(&t);
        let _ = app.emit("todo-updated", t);
    }
}

fn max_turns_exhausted_message() -> &'static str {
    "已达最大工具轮次，任务未收尾；请继续追问以基于已有结果给出最终结论。"
}

fn last_text_str(msg: &Value) -> String {
    match &msg["content"] {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .find_map(|p| p.get("text").and_then(|v| v.as_str()))
            .unwrap_or("看看这个附件")
            .to_string(),
        _ => "看看这个附件".into(),
    }
}

/// 从一轮对话中后台提取值得长期保留的记忆，去重写盘并按容量淘汰。
async fn extract_memory(
    base: &str,
    api_key: &str,
    model: &str,
    user_text: &str,
    assistant_text: &str,
    max_items: usize,
) {
    let user_short: String = user_text.chars().take(600).collect();
    let assistant_short: String = assistant_text.chars().take(600).collect();
    let messages = vec![
        ChatMessage::text("system", memory::EXTRACT_SYSTEM),
        ChatMessage::text(
            "user",
            format!("用户：{user_short}\n助手：{assistant_short}"),
        ),
    ];
    let mut cb = ChatCallbacks {
        on_delta: |d: &str| { let _ = d; },
        on_reasoning: |n: usize| { let _ = n; },
    };
    let Ok(out) = llm::stream_chat(
        base,
        api_key,
        model,
        &messages,
        &mut cb,
        Arc::new(AtomicBool::new(false)),
        Duration::from_secs(30),
    )
    .await else {
        return;
    };
    let extracted = memory::parse_extracted(&out);
    let mut data = memory::load();
    data.last_extract_at = memory::now_secs();
    let mut added = false;
    for (kind, content) in extracted {
        if memory::add_item(&mut data, &kind, &content, "auto") {
            added = true;
        }
    }
    if added {
        memory::prune(&mut data, max_items);
    }
    let _ = memory::save(&data);
}

/// 模式系统提示：问答求快、任务求完整交付；用户自定义 systemPrompt 追加在后。
fn mode_system_prompt(mode: &str, user_system: &str) -> String {
    let mut text = if mode == "qa" {
        "当前为问答模式：直接、简洁地回答用户问题，不调用工具，不展开长篇产物，快速响应。".to_string()
    } else if mode == "plan" {
        format!(
            "当前为计划模式：只输出清晰、可执行的编号分步计划（含目标、关键步骤、需要的工具与验收标准），不要调用工具、不要直接执行。\n\n{}",
            crate::core::prompt::plan_prompt()
        )
    } else {
        format!(
            "当前为任务模式：可以调用工具、分步执行并交付完整产物，输出结构化结果。\n\n{}",
            crate::core::prompt::task_prompt()
        )
    };
    if !user_system.is_empty() {
        text.push('\n');
        text.push_str(user_system);
    }
    text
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

        let plan = mode_system_prompt("plan", "");
        assert!(plan.contains("计划模式"));
        assert!(plan.contains("不要调用工具"));
    }

    #[test]
    fn empty_agent_turn_retry_only_for_current_task_empty_reply() {
        use crate::core::todo::{TodoItem, TodoState};
        let todo = TodoState {
            items: vec![TodoItem {
                id: "t1".into(),
                text: "编译验收".into(),
                status: "in_progress".into(),
            }],
            plan: String::new(),
            updated_at: 100,
        };
        assert!(should_retry_empty_agent_turn("", 100, 0, &todo).is_some());
        assert!(should_retry_empty_agent_turn("已完成任务", 100, 0, &todo).is_none());
        assert!(should_retry_empty_agent_turn("", 101, 0, &todo).is_none());
        assert!(should_retry_empty_agent_turn("", 100, 2, &todo).is_none());
    }
}
