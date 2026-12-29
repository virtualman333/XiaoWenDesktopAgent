//! Tauri v2 命令与事件契约：Rust 持有配置与网络，前端只持有视图状态。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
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
    /// 挂起等待异步唤醒的任务：task_id -> 唤醒信号通道
    pub wake_waiters: Arc<Mutex<HashMap<String, oneshot::Sender<String>>>>,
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
            wake_waiters: Arc::new(Mutex::new(HashMap::new())),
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
    pub delta: String,
    pub chars: usize,
}

/// 工具轮次伴随的过程文本：只进过程面板，不进助手正文，也不写回模型历史。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentNotePayload {
    pub session_id: String,
    pub task_id: String,
    pub text: String,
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

/// 新建工作空间时准备目录：指定路径则确保存在，留空则在用户主目录下按时间戳创建。
#[tauri::command]
pub fn prepare_workspace_dir(dir: Option<String>) -> Result<String, String> {
    let home = config::home_dir().ok_or("无法获取用户主目录")?;
    let target = match dir.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let p = Path::new(&raw);
            if p.is_absolute() { p.to_path_buf() } else { home.join(p) }
        }
        None => default_workspace_dir(&home, now_millis(), |p| p.exists()),
    };
    std::fs::create_dir_all(&target).map_err(|e| format!("创建工作目录失败：{e}"))?;
    Ok(target.to_string_lossy().into_owned())
}

/// 用户主目录下按时间戳生成不冲突的工作目录路径。
fn default_workspace_dir(home: &Path, stamp: u128, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let mut path = home.join(format!("小问工作空间-{stamp}"));
    for i in 1..20 {
        if !exists(&path) {
            return path;
        }
        path = home.join(format!("小问工作空间-{stamp}-{i}"));
    }
    home.join(format!("小问工作空间-{stamp}-{}-{}", std::process::id(), stamp))
}

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

// ---- 定时任务 ----
#[tauri::command]
pub fn schedule_list() -> crate::core::schedule::ScheduleData {
    crate::core::schedule::load()
}

#[tauri::command]
pub fn schedule_create(patch: Value) -> Result<crate::core::schedule::ScheduleData, String> {
    let mut args = patch;
    args["action"] = Value::String("create".into());
    crate::core::schedule::apply_action(&args)?;
    Ok(crate::core::schedule::load())
}

#[tauri::command]
pub fn schedule_toggle(
    id: String,
    enabled: Option<bool>,
) -> Result<crate::core::schedule::ScheduleData, String> {
    let mut args = json!({ "action": "toggle", "id": id });
    if let Some(v) = enabled {
        args["enabled"] = Value::Bool(v);
    }
    crate::core::schedule::apply_action(&args)?;
    Ok(crate::core::schedule::load())
}

#[tauri::command]
pub fn schedule_delete(id: String) -> Result<crate::core::schedule::ScheduleData, String> {
    crate::core::schedule::apply_action(&json!({ "action": "cancel", "id": id }))?;
    Ok(crate::core::schedule::load())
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
        on_reasoning: |_: &str, _: usize| {},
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
    state
        .wake_waiters
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    state.streaming.store(false, Ordering::Release);
}

/// 用户主动结束当前目标：清除 active 状态，下一轮目标请求会设定新目标。
#[tauri::command]
pub fn goal_clear() -> Result<(), String> {
    let mut goal = crate::core::goal::load();
    if !goal.objective.is_empty() {
        goal.phase = "cancelled".into();
        goal.updated_at = crate::core::memory::now_secs();
        crate::core::goal::save(&goal)?;
    }
    Ok(())
}

/// 异步工作完成后唤醒挂起的任务；若任务未挂起，则把唤醒内容作为新任务入队。
#[tauri::command]
pub fn wake_task(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
    result: Option<String>,
) -> Result<String, String> {
    let msg = result
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "异步任务已完成，请继续执行".into());
    if let Some(tx) = state
        .wake_waiters
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&task_id)
    {
        let _ = tx.send(msg.clone());
        return Ok(format!("已唤醒任务 {task_id}：{msg}"));
    }
    app.emit("wake-signal", json!({ "taskId": task_id, "result": msg }))
        .map_err(|e| e.to_string())?;
    Ok(format!("任务 {task_id} 当前未挂起，已将唤醒内容入队"))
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
    let goal_mode = mode == "goal";
    let (base, api_key, model, user_system, agent_on, full_access, max_turns, memory_on, memory_auto, memory_max) = {
        let cfg = state.cfg.lock().unwrap_or_else(|e| e.into_inner());
        let configured_goal_rounds = cfg
            .get("goalMaxRounds")
            .and_then(|v| v.as_i64())
            .unwrap_or(crate::core::goal::DEFAULT_MAX_GOAL_ROUNDS as i64)
            .clamp(1, 500) as usize;
        let max_turns = if goal_mode {
            configured_goal_rounds
        } else {
            cfg.get("orchMaxTasks")
                .and_then(|v| v.as_i64())
                .unwrap_or(100)
                .clamp(1, 200) as usize
        };
        (
            str_of(&cfg, "apiBaseUrl").to_string(),
            str_of(&cfg, "apiKey").to_string(),
            str_of(&cfg, "model").to_string(),
            str_of(&cfg, "systemPrompt").trim().to_string(),
            (mode == "task" || goal_mode)
                && bool_of(&cfg, "agentEnabled", true)
                && bool_of(&cfg, "agentUseTools", true),
            bool_of(&cfg, "fullAccess", true),
            max_turns,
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
    if goal_mode {
        let mut goal = crate::core::goal::load();
        if !goal.is_active() {
            goal = crate::core::goal::GoalState::start(&last_user_text, max_turns);
            let _ = crate::core::goal::save(&goal);
        }
        system_text.push_str(&format!(
            "\n当前持久目标：{}（第 {}/{} 轮；只有证据充分时调用 goal_update complete，目标完成前不得交付）",
            goal.objective, goal.rounds, goal.max_rounds
        ));
    }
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
    let wake_waiters = Arc::clone(&state.wake_waiters);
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
            on_reasoning: move |delta: &str, chars: usize| {
                let _ = reason_app.emit(
                    "chat-reasoning",
                    ReasoningPayload {
                        session_id: sid_reason.clone(),
                        task_id: tid_reason.clone(),
                        delta: delta.to_string(),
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
                wake_waiters,
                &mut callbacks,
                Arc::clone(&cancel),
                idle,
                goal_mode,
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
    wake_waiters: Arc<Mutex<HashMap<String, oneshot::Sender<String>>>>,
    callbacks: &mut ChatCallbacks<F, G>,
    cancel: Arc<AtomicBool>,
    idle: Duration,
    goal_mode: bool,
) -> (bool, String)
where
    F: FnMut(&str) + Send,
    G: FnMut(&str, usize) + Send,
{
    let mut completion_retries = 0usize;
    let mut tool_turns = 0usize;
    let mut goal_stall = 0usize;
    let mut recent_rounds: Vec<RoundFingerprint> = Vec::new();
    let mut stagnation_warned = false;
    // 本任务内模型成功写入清单的次数：<=1 视为「只建清单、不维护」，由宿主自动推进
    let mut todo_writes = 0usize;
    for turn in 0..max_turns {
        if cancel.load(Ordering::Relaxed) {
            return (false, "已停止".into());
        }
        let folded = compact_messages(&mut messages, CONTEXT_BUDGET_CHARS, CONTEXT_KEEP_RECENT_TOOLS);
        if folded > 0 {
            crate::core::logger::info(format!("上下文超预算，已折叠 {folded} 条早期工具输出"));
        }
        // DSH 目标模式：每轮准入一个 <goal_round>（或终局指令），目标完成前不交付
        let mut goal_terminal = false;
        let mut goal_tools = tools::tools_schema();
        if goal_mode {
            let mut g = crate::core::goal::load();
            match g.phase.as_str() {
                "complete" | "blocked" => {
                    goal_terminal = true;
                    goal_tools = Value::Null;
                    messages.push(json!({ "role": "user", "content": goal_wrapup_text(&g) }));
                }
                _ => {
                    // 历史里只保留最新一条 <goal_round>，避免长程目标累积重复指令
                    messages.retain(|m| {
                        !(m["role"] == "user"
                            && m["content"].as_str().is_some_and(|s| s.starts_with("<goal_round>")))
                    });
                    let Some(round) = g.admit_round() else {
                        break;
                    };
                    let _ = crate::core::goal::save(&g);
                    messages.push(json!({ "role": "user", "content": goal_round_text(&g, round) }));
                }
            }
        }
        let mut deltas: Vec<ToolCallDelta> = Vec::new();
        let mut attempt = 0usize;
        let outcome = loop {
            deltas.clear();
            // 仅在本次尝试尚未向界面输出正文时才允许重试，避免重试造成正文重复
            let emitted = Arc::new(AtomicBool::new(false));
            let mut turn_cb = ChatCallbacks {
                on_delta: {
                    let flag = Arc::clone(&emitted);
                    move |_: &str| {
                        flag.store(true, Ordering::Relaxed);
                    }
                },
                on_reasoning: &mut callbacks.on_reasoning,
            };
            match llm::stream_chat_with_tools(
                base,
                api_key,
                model,
                &messages,
                goal_tools.clone(),
                &mut turn_cb,
                &mut |d| deltas.extend(d),
                Arc::clone(&cancel),
                idle,
            )
            .await
            {
                Ok(t) => break Ok(t),
                Err(e) => {
                    let retryable = !cancel.load(Ordering::Relaxed)
                        && is_transient_llm_error(&e)
                        && !emitted.load(Ordering::Relaxed)
                        && attempt < LLM_RETRY_MAX;
                    if !retryable {
                        break Err(e);
                    }
                    attempt += 1;
                    let _ = app.emit(
                        "agent-status",
                        AgentStatusPayload {
                            session_id: sid.to_string(),
                            task_id: tid.to_string(),
                            text: format!("网络波动，正在重试（{attempt}/{LLM_RETRY_MAX}）"),
                        },
                    );
                    tokio::time::sleep(Duration::from_secs(LLM_RETRY_DELAYS_SECS[attempt - 1])).await;
                }
            }
        };
        let text = match outcome {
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
            // 目标模式：目标仍 active 时绝不提前交付；由下一轮 <goal_round> 续行，直到 complete/blocked 或轮次上限
            if goal_mode && !goal_terminal && crate::core::goal::load().is_active() {
                emit_agent_note(app, sid, tid, &text);
                if text.trim().is_empty() {
                    goal_stall += 1;
                    if goal_stall >= 6 {
                        let g = crate::core::goal::load();
                        let body = format!(
                            "[目标未达成：连续 {} 轮没有工具调用或可验证进展，已停止自动续行；目标「{}」保留为 active，可补充指令后继续。]",
                            goal_stall, g.objective
                        );
                        (callbacks.on_delta)(&body);
                        return (true, body);
                    }
                    if goal_stall == 3 {
                        let _ = app.emit(
                            "agent-status",
                            AgentStatusPayload {
                                session_id: sid.to_string(),
                                task_id: tid.to_string(),
                                text: "目标仍在进行：请调用工具做具体进展，或仅在证据充分时调用 goal_update complete".into(),
                            },
                        );
                    }
                } else {
                    goal_stall = 0;
                }
                continue;
            }
            // 完成判定以清单为准：存在未完成步骤时不得交付为「完成」，宿主自动推进下一步并续跑
            let todo = crate::core::todo::load();
            let unfinished = next_incomplete_step(&todo);
            if let Some((next, remaining)) = unfinished {
                if let Some(decision) = decide_unfinished_continuation(
                    &text,
                    &todo,
                    todo_writes > 0 || tool_turns > 0,
                    completion_retries,
                    COMPLETION_RETRY_MAX,
                ) {
                    // 防止反复列举同一份「未完成事项」：连续重复且清单无变化时先要求换路径，再自动停止
                    let fp = RoundFingerprint {
                        tool_sig: String::new(),
                        text: text.clone(),
                        todo_sig: todo_snapshot_text(&todo).unwrap_or_default(),
                    };
                    if is_stagnant(&recent_rounds, &fp) {
                        if stagnation_warned {
                            let notice = format!(
                                "\n\n[任务尚未收尾：连续 {} 轮重复列举未完成事项且清单无变化，已停止自动续跑；请补充信息或调整清单后继续。]",
                                recent_rounds.len() + 1
                            );
                            let body = format!("{}{}", text.trim_end(), notice);
                            (callbacks.on_delta)(&body);
                            return (true, body);
                        }
                        stagnation_warned = true;
                        messages.push(json!({ "role": "assistant", "content": json!(text) }));
                        messages.push(json!({ "role": "user", "content": stagnation_prompt() }));
                        continue;
                    }
                    stagnation_warned = false;
                    recent_rounds.push(fp);
                    if recent_rounds.len() > 8 {
                        recent_rounds.remove(0);
                    }

                    completion_retries += 1;
                    emit_agent_note(app, sid, tid, &text);
                    if decision.advance {
                        advance_todos(app);
                    } else {
                        start_first_pending_todo(app);
                    }
                    let refreshed = crate::core::todo::load();
                    let status_text = match next_incomplete_step(&refreshed) {
                        Some((item, _)) => format!("清单未完成，自动推进：{}", item.text),
                        None => "清单已全部完成，等待最终答复".into(),
                    };
                    let _ = app.emit(
                        "agent-status",
                        AgentStatusPayload {
                            session_id: sid.to_string(),
                            task_id: tid.to_string(),
                            text: status_text,
                        },
                    );
                    let followup = match next_incomplete_step(&refreshed) {
                        Some((item, count)) => format!(
                            "任务尚未完成，清单还有 {count} 个未完成步骤；请直接调用工具继续执行下一步「{}」，把刚列出的未完成事项逐项做完，用 todo_write 更新状态后再给出最终答复。禁止再次只输出「未完成事项」清单就结束。{}",
                            item.text,
                            todo_snapshot_text(&refreshed).unwrap_or_default()
                        ),
                        None => "清单已全部完成，请基于已执行的工具结果给出最终答复。".into(),
                    };
                    // 保留模型刚列出的未完成事项，供下一轮对照执行，避免重复列举
                    messages.push(json!({
                        "role": "assistant",
                        "content": if text.is_empty() { Value::Null } else { json!(text) }
                    }));
                    messages.push(json!({ "role": "user", "content": followup }));
                    continue;
                }
                // 续跑次数用尽或任务未实际开始：如实交付阶段结论，不把未完成项伪装成完成
                let notice = format!(
                    "\n\n[任务尚未收尾：清单仍有 {remaining} 项未完成，下一步为「{}」；请继续追问以推进。]",
                    next.text
                );
                let body = if text.trim().is_empty() {
                    format!("模型返回了空响应{notice}")
                } else {
                    format!("{}{}", text.trim_end(), notice)
                };
                (callbacks.on_delta)(&body);
                return (true, body);
            }
            if text.trim().is_empty() {
                return (false, "模型返回了空响应，请重试或切换模型".into());
            }
            // 只有最终答复轮才进入助手正文；工具轮与续跑轮正文只进过程面板
            (callbacks.on_delta)(&text);
            complete_todos(app);
            return (true, text);
        }
        let mut turn_tool_ok = false;
        let tool_sig = call_signature(&calls);
        emit_agent_note(app, sid, tid, &text);

        messages.push(json!({
            "role": "assistant",
            "content": Value::Null,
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
                    text: {
                        let brief: String = summary.chars().take(80).collect();
                        format!("正在执行 {}：{}{}", call.name, brief, if summary.chars().count() > 80 { "…" } else { "" })
                    },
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

            let is_todo_tool = matches!(call.name.as_str(), "todo_write" | "todo_read");
            // 模型忘记标 in_progress 时，工具执行前自动把第一个 pending 步骤置为进行中
            if !is_todo_tool {
                start_first_pending_todo(app);
            }
            let (ok, output) = if !approved {
                (false, "用户拒绝执行该工具".into())
            } else if call.name == "wait_for_wake" {
                await_wake(app, sid, tid, &call.arguments, &wake_waiters, &cancel).await
            } else {
                match tools::execute_tool_with_dirs(&call.name, &call.arguments, &workspace_dirs).await {
                    Ok(o) => (true, o),
                    Err(e) => (false, e),
                }
            };
            if ok && is_todo_tool && call.name == "todo_write" {
                todo_writes += 1;
            }
            if ok && !is_todo_tool {
                turn_tool_ok = true;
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
        // 模型只建清单不维护时，按「一轮工具 = 推进一步」由宿主推进（完成当前步、开启下一步）
        if turn_tool_ok {
            tool_turns += 1;
            goal_stall = 0;
            if goal_mode {
                let mut g = crate::core::goal::load();
                g.note_progress();
                let _ = crate::core::goal::save(&g);
            }
        }
        // 工具回执只提供清单快照，绝不代替模型把步骤标为 completed：
        // 完成度由模型显式维护，宿主只在最终答复处做「未完成自动推进下一步」判定
        attach_todo_snapshot(&mut messages, &crate::core::todo::load());
        let fp = RoundFingerprint {
            tool_sig,
            text: text.clone(),
            todo_sig: todo_snapshot_text(&crate::core::todo::load()).unwrap_or_default(),
        };
        if goal_mode {
            if is_stagnant(&recent_rounds, &fp) {
                if stagnation_warned {
                    let g = crate::core::goal::load();
                    let body = format!(
                        "[目标未达成：连续 {} 轮重复相同检查或叙述、清单无变化，自动熔断以避免死循环与无谓消耗；目标「{}」仍为 active，请补充信息或调整目标后继续。]",
                        recent_rounds.len() + 1,
                        g.objective
                    );
                    (callbacks.on_delta)(&body);
                    return (true, body);
                }
                stagnation_warned = true;
                let _ = app.emit(
                    "agent-status",
                    AgentStatusPayload {
                        session_id: sid.to_string(),
                        task_id: tid.to_string(),
                        text: "检测到重复空转，要求换路径或收尾".into(),
                    },
                );
                messages.push(json!({ "role": "user", "content": stagnation_prompt() }));
                continue;
            }
            stagnation_warned = false;
        }
        recent_rounds.push(fp);
        if recent_rounds.len() > 8 {
            recent_rounds.remove(0);
        }
    }
    // 轮次耗尽时先做一次不带工具的收尾总结，尽量交付阶段结论而非直接报错
    let goal_exhausted = goal_mode && crate::core::goal::load().is_active();
    let wrap_prompt = if goal_exhausted {
        let g = crate::core::goal::load();
        format!(
            "<goal_exhausted>\n已自动执行 {} 轮，目标仍未达成：{}\n请基于已证实的工具结果如实报告已完成部分与剩余工作，不要声称目标已完成，也不要调用工具。\n</goal_exhausted>",
            g.rounds, g.objective
        )
    } else {
        "已达执行轮次上限，请基于已完成的工具结果给出阶段性结论、已发现的问题与未完成事项，不要调用工具。".into()
    };
    messages.push(json!({ "role": "user", "content": wrap_prompt }));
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
            if goal_exhausted {
                (true, t)
            } else if let Some((next, count)) = next_incomplete_step(&crate::core::todo::load()) {
                let notice = format!(
                    "\n\n[已达轮次上限，任务尚未收尾：清单仍有 {count} 项未完成，下一步为「{}」；请继续追问以推进。]",
                    next.text
                );
                start_first_pending_todo(app);
                (true, format!("{}{}", t.trim_end(), notice))
            } else {
                complete_todos(app);
                (true, t)
            }
        }
        _ => (false, max_turns_exhausted_message().into()),
    }
}

/// 无进展滑动窗口：连续 N 轮工具签名或正文高度重复且清单不变，判定为原地打转。
const STAGNATION_WINDOW: usize = 4;
const STAGNATION_SIMILARITY: f64 = 0.72;

#[derive(Debug, Clone)]
struct RoundFingerprint {
    tool_sig: String,
    text: String,
    todo_sig: String,
}

/// 本轮工具调用签名：按名称与参数前 160 字排序拼接。
fn call_signature(calls: &[crate::core::tools::ToolCall]) -> String {
    let mut parts: Vec<String> = calls
        .iter()
        .map(|c| {
            let args = serde_json::to_string(&c.arguments).unwrap_or_default();
            let short: String = args.chars().take(160).collect();
            format!("{}:{short}", c.name)
        })
        .collect();
    parts.sort();
    parts.join("|")
}

fn bigrams(s: &str) -> HashSet<String> {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
    chars.windows(2).map(|w| format!("{}{}", w[0], w[1])).collect()
}

fn text_similarity(a: &str, b: &str) -> f64 {
    let x = bigrams(a);
    let y = bigrams(b);
    if x.is_empty() || y.is_empty() {
        return 0.0;
    }
    x.intersection(&y).count() as f64 / x.union(&y).count() as f64
}

fn is_stagnant(recent: &[RoundFingerprint], cur: &RoundFingerprint) -> bool {
    if recent.len() < STAGNATION_WINDOW {
        return false;
    }
    let last = &recent[recent.len() - STAGNATION_WINDOW..];
    if last.iter().any(|h| h.todo_sig != cur.todo_sig) {
        return false;
    }
    let tool_repeat = !cur.tool_sig.is_empty() && last.iter().all(|h| h.tool_sig == cur.tool_sig);
    let text_repeat = last
        .iter()
        .all(|h| text_similarity(&h.text, &cur.text) >= STAGNATION_SIMILARITY);
    tool_repeat || text_repeat
}

fn stagnation_prompt() -> &'static str {
    "<goal_stagnation>\n检测到连续多轮重复相同检查或叙述，且任务清单无变化，属于原地打转。禁止再次执行同样的命令或复述同样的计划；请换一条实质不同的路径、更新任务清单，或在证据充分时调用 goal_update(complete/blocked) 结束。\n</goal_stagnation>"
}

/// 工具轮伴随文本进入过程面板的规范化文本。
fn note_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(600).collect())
}

fn emit_agent_note(app: &AppHandle, sid: &str, tid: &str, text: &str) {
    if let Some(note) = note_text(text) {
        let _ = app.emit(
            "agent-note",
            AgentNotePayload {
                session_id: sid.to_string(),
                task_id: tid.to_string(),
                text: note,
            },
        );
    }
}

/// 挂起当前任务并等待 wake_task 唤醒；响应取消与超时。
async fn await_wake(
    app: &AppHandle,
    sid: &str,
    tid: &str,
    args: &Value,
    wake_waiters: &Arc<Mutex<HashMap<String, oneshot::Sender<String>>>>,
    cancel: &Arc<AtomicBool>,
) -> (bool, String) {
    let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("异步任务");
    let timeout_sec = args
        .get("timeout_sec")
        .and_then(|v| v.as_u64())
        .unwrap_or(600)
        .clamp(1, 3600);
    let _ = app.emit(
        "agent-status",
        AgentStatusPayload {
            session_id: sid.to_string(),
            task_id: tid.to_string(),
            text: format!("等待异步唤醒：{reason}（最多 {timeout_sec} 秒）"),
        },
    );
    let (tx, mut rx) = oneshot::channel::<String>();
    wake_waiters
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(tid.to_string(), tx);
    let deadline = Instant::now() + Duration::from_secs(timeout_sec);
    let outcome = loop {
        if cancel.load(Ordering::Relaxed) {
            break Err("已停止".into());
        }
        match rx.try_recv() {
            Ok(msg) => break Ok(msg),
            Err(oneshot::error::TryRecvError::Empty) => {}
            Err(oneshot::error::TryRecvError::Closed) => break Err("唤醒通道已关闭".into()),
        }
        if Instant::now() >= deadline {
            break Err(format!("等待唤醒超时（{timeout_sec} 秒）；可继续等待或换用其他路径"));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    wake_waiters
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(tid);
    match outcome {
        Ok(msg) => (true, format!("已被唤醒：{msg}")),
        Err(e) => (false, e),
    }
}

/// 单轮请求的最大重试次数与对应间隔（秒）：网络抖动、网关 5xx、限流时自动续上。
const LLM_RETRY_MAX: usize = 2;
const LLM_RETRY_DELAYS_SECS: [u64; LLM_RETRY_MAX] = [2, 5];

/// 上下文体积上限（字符）：超出后折叠最早的工具输出，避免长任务撞上模型上下文窗口。
const CONTEXT_BUDGET_CHARS: usize = 160_000;
/// 最近 N 条工具输出保持原样，更早的才参与折叠。
const CONTEXT_KEEP_RECENT_TOOLS: usize = 12;
const FOLDED_PREFIX: &str = "[早期工具输出已折叠] ";

/// 瞬时错误判定：空闲超时、连接层失败、网关 5xx 与限流可重试；参数与鉴权错误不重试。
fn is_transient_llm_error(err: &str) -> bool {
    err.starts_with("请求超时")
        || err.starts_with("HTTP 5")
        || err.starts_with("HTTP 429")
        || err.contains("error sending request")
        || err.contains("connection")
        || err.contains("timed out")
        || err.contains("连接不上")
}

/// 统计消息正文总字符数。
fn messages_chars(messages: &[Value]) -> usize {
    messages
        .iter()
        .map(|m| match &m["content"] {
            Value::String(s) => s.chars().count(),
            Value::Array(arr) => arr
                .iter()
                .map(|p| p["text"].as_str().map(|t| t.chars().count()).unwrap_or(0))
                .sum(),
            _ => 0,
        })
        .sum()
}

/// 上下文超预算时把最早的工具输出折叠为「首 200 字 + 折叠标记」，
/// tool_calls 与 tool 消息的配对关系保持不变；返回折叠条数。
fn compact_messages(messages: &mut [Value], budget: usize, keep_recent: usize) -> usize {
    if messages_chars(messages) <= budget {
        return 0;
    }
    let tool_idx: Vec<usize> = messages
        .iter()
        .enumerate()
        .filter(|(_, m)| m["role"] == "tool")
        .map(|(i, _)| i)
        .collect();
    let foldable = tool_idx.len().saturating_sub(keep_recent);
    let mut folded = 0;
    for &i in &tool_idx[..foldable] {
        if messages_chars(messages) <= budget {
            break;
        }
        let Some(s) = messages[i]["content"].as_str() else { continue };
        if s.starts_with(FOLDED_PREFIX) {
            continue;
        }
        let head: String = s.chars().take(200).collect();
        messages[i]["content"] = Value::String(format!("{FOLDED_PREFIX}{head}"));
        folded += 1;
    }
    folded
}

/// 最终答复续跑上限：清单仍有未完成步骤时，宿主最多自动推进这么多次。
const COMPLETION_RETRY_MAX: usize = 16;

struct ContinuationDecision {
    /// 模型给出了非空答复（视为当前步已结束），宿主推进到下一步
    advance: bool,
}

/// 找出第一个未完成步骤与未完成总数：优先进行中步骤，其次第一个待办。
fn next_incomplete_step(
    todo: &crate::core::todo::TodoState,
) -> Option<(&crate::core::todo::TodoItem, usize)> {
    let unfinished: Vec<&crate::core::todo::TodoItem> = todo
        .items
        .iter()
        .filter(|i| i.status != "completed")
        .collect();
    let count = unfinished.len();
    let next = unfinished
        .iter()
        .find(|i| i.status == "in_progress")
        .or_else(|| unfinished.first())
        .copied();
    next.map(|item| (item, count))
}

/// 任务完成判定：清单还有未完成步骤且本轮确实推进过工作时，要求模型继续执行下一步。
fn decide_unfinished_continuation(
    text: &str,
    todo: &crate::core::todo::TodoState,
    has_worked: bool,
    retries: usize,
    max_retries: usize,
) -> Option<ContinuationDecision> {
    next_incomplete_step(todo)?;
    if !has_worked || retries >= max_retries {
        return None;
    }
    Some(ContinuationDecision {
        advance: !text.trim().is_empty(),
    })
}

/// 清单里没有进行中步骤时，把第一个 pending 置为 in_progress。
fn start_first_pending_todo(app: &AppHandle) {
    let mut t = crate::core::todo::load();
    if start_first_pending_state(&mut t) {
        save_and_emit_todos(app, &mut t);
    }
}

fn start_first_pending_state(state: &mut crate::core::todo::TodoState) -> bool {
    if state.items.iter().any(|i| i.status == "in_progress") {
        return false;
    }
    let Some(first) = state.items.iter_mut().find(|i| i.status == "pending") else {
        return false;
    };
    first.status = "in_progress".into();
    true
}

/// 宿主代为推进：完成当前 in_progress，并把下一个 pending 置为 in_progress。
fn advance_todos(app: &AppHandle) {
    let mut t = crate::core::todo::load();
    if advance_todo_state(&mut t) {
        save_and_emit_todos(app, &mut t);
    }
}

fn advance_todo_state(state: &mut crate::core::todo::TodoState) -> bool {
    let mut changed = false;
    if let Some(cur) = state.items.iter_mut().find(|i| i.status == "in_progress") {
        cur.status = "completed".into();
        changed = true;
    }
    if let Some(next) = state.items.iter_mut().find(|i| i.status == "pending") {
        next.status = "in_progress".into();
        changed = true;
    }
    changed
}

/// 清单全部完成时的收尾兜底：把残留的 in_progress 标为 completed。
fn complete_todos(app: &AppHandle) {
    let mut t = crate::core::todo::load();
    let mut changed = false;
    for item in &mut t.items {
        if item.status == "in_progress" {
            item.status = "completed".into();
            changed = true;
        }
    }
    if changed {
        save_and_emit_todos(app, &mut t);
    }
}

fn save_and_emit_todos(app: &AppHandle, state: &mut crate::core::todo::TodoState) {
    state.updated_at = crate::core::memory::now_secs();
    let _ = crate::core::todo::save(state);
    let _ = app.emit("todo-updated", state.clone());
}

/// 把清单快照附到本轮最后一条工具结果末尾；清单为空时不附加。
fn attach_todo_snapshot(messages: &mut [Value], todo: &crate::core::todo::TodoState) {
    let Some(snapshot) = todo_snapshot_text(todo) else {
        return;
    };
    let Some(last_tool) = messages.iter_mut().rev().find(|m| m["role"] == "tool") else {
        return;
    };
    let Some(content) = last_tool["content"].as_str() else {
        return;
    };
    last_tool["content"] = Value::String(format!("{content}\n\n{snapshot}"));
}

/// 清单快照文本：带状态的编号列表 + 维护提醒。
fn todo_snapshot_text(todo: &crate::core::todo::TodoState) -> Option<String> {
    if todo.items.is_empty() {
        return None;
    }
    let mut s = String::from("<todo>\n");
    for (i, item) in todo.items.iter().enumerate() {
        s.push_str(&format!("{}. [{}] {}\n", i + 1, item.status, item.text));
    }
    s.push_str(
        "</todo>\n清单状态只以 todo_write 为准；完成一步后立即调用 todo_write 把它标为 completed 并开启下一步，全部完成后再给出最终答复。",
    );
    Some(s)
}

/// 每轮准入的目标续行提示（对齐 DSH goal-round-driver 的 <goal_round> 块）。
fn goal_round_text(goal: &crate::core::goal::GoalState, round: usize) -> String {
    format!(
        "<goal_round>\nObjective: {}\nRound: {}/{}\n\n继续在同一会话中推进上述目标。以当前工作区、工具结果与持久状态为准，先核对再动手，做具体且可验证的进展。宣称完成前必须收集整个目标已达成的证据，并调用 goal_update(action=\"complete\")；若仍有工作，保持 active 进入下一轮；同一阻塞连续 3 轮未解才调用 goal_update(action=\"blocked\")。\n</goal_round>",
        serde_json::to_string(&goal.objective).unwrap_or_else(|_| format!("{:?}", goal.objective)),
        round,
        goal.max_rounds
    )
}

/// 目标终局指令（对齐 DSH tool-goal 的 <goal_complete> / <goal_blocked> 收尾块）。
fn goal_wrapup_text(goal: &crate::core::goal::GoalState) -> String {
    let objective = serde_json::to_string(&goal.objective).unwrap_or_default();
    if goal.phase == "complete" {
        format!(
            "<goal_complete>\nObjective: {objective}\n目标已标记完成，本次自主运行结束。请向用户写最终答复：说明结果、完成内容与验证方式，指明具体产物与下一步；只陈述会话内已证实的事实，不再调用工具。\n</goal_complete>"
        )
    } else {
        let reason = serde_json::to_string(goal.blocked_reason.as_deref().unwrap_or("未知阻塞"))
            .unwrap_or_default();
        format!(
            "<goal_blocked>\nObjective: {objective}\nBlocked: {reason}\n目标已标记阻塞，本次自主运行结束。请向用户说明已完成部分、具体阻塞条件与尝试过的路径，以及继续所需条件；只陈述会话内已证实的事实，不再调用工具。\n</goal_blocked>"
        )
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
        on_reasoning: |_: &str, _: usize| {},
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
    } else if mode == "goal" {
        format!(
            "当前为目标模式：定一个目标后持续自主执行，直到目标真正达成才结束；计划与分步编排属于本模式与任务模式的内置能力。\n\n{}",
            crate::core::prompt::goal_prompt()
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

        let goal = mode_system_prompt("goal", "");
        assert!(goal.contains("目标模式"));
        assert!(goal.contains("goal_update"));
        assert!(!goal.contains("计划模式"));
    }

    #[test]
    fn goal_round_and_wrapup_prompts_match_dsh_contract() {
        let mut g = crate::core::goal::GoalState::start("修好所有失败测试", 256);
        assert_eq!(g.admit_round(), Some(1));
        let round = goal_round_text(&g, 1);
        assert!(round.starts_with("<goal_round>\nObjective: "));
        assert!(round.contains("Round: 1/256"));
        assert!(round.contains("goal_update(action=\"complete\")"));
        assert!(round.contains("连续 3 轮"));

        g.complete();
        let wrap = goal_wrapup_text(&g);
        assert!(wrap.starts_with("<goal_complete>\nObjective: "));
        assert!(wrap.contains("不再调用工具"));

        let mut blocked = crate::core::goal::GoalState::start("迁移", 256);
        for _ in 0..3 {
            let _ = blocked.report_blocked("接口持续 429");
        }
        let wrap_blocked = goal_wrapup_text(&blocked);
        assert!(wrap_blocked.starts_with("<goal_blocked>\nObjective: "));
        assert!(wrap_blocked.contains("接口持续 429"));
    }

    #[test]
    fn unfinished_step_detection_prefers_in_progress_and_counts_remaining() {
        use crate::core::todo::{TodoItem, TodoState};
        let empty = TodoState::default();
        assert!(next_incomplete_step(&empty).is_none());

        let all_done = TodoState {
            items: vec![TodoItem { id: "t1".into(), text: "a".into(), status: "completed".into() }],
            ..Default::default()
        };
        assert!(next_incomplete_step(&all_done).is_none());

        let todo = TodoState {
            items: vec![
                TodoItem { id: "t1".into(), text: "已完成".into(), status: "completed".into() },
                TodoItem { id: "t2".into(), text: "待办一".into(), status: "pending".into() },
                TodoItem { id: "t3".into(), text: "进行中".into(), status: "in_progress".into() },
                TodoItem { id: "t4".into(), text: "待办二".into(), status: "pending".into() },
            ],
            ..Default::default()
        };
        let (next, remaining) = next_incomplete_step(&todo).unwrap();
        assert_eq!(next.text, "进行中");
        assert_eq!(remaining, 3);
    }

    #[test]
    fn unfinished_continuation_advances_only_after_nonempty_final_reply() {
        use crate::core::todo::{TodoItem, TodoState};
        let todo = TodoState {
            items: vec![
                TodoItem { id: "t1".into(), text: "进行中".into(), status: "in_progress".into() },
                TodoItem { id: "t2".into(), text: "下一步".into(), status: "pending".into() },
            ],
            ..Default::default()
        };
        // 空回复：保持当前步进行中，直接续跑
        let empty = decide_unfinished_continuation("", &todo, true, 0, COMPLETION_RETRY_MAX).unwrap();
        assert!(!empty.advance);
        // 非空最终答复：宿主推进到下一步
        let final_reply = decide_unfinished_continuation("已完成", &todo, true, 0, COMPLETION_RETRY_MAX).unwrap();
        assert!(final_reply.advance);
        // 未实际执行过工具，或续跑已达上限：不再续跑
        assert!(decide_unfinished_continuation("", &todo, false, 0, COMPLETION_RETRY_MAX).is_none());
        assert!(decide_unfinished_continuation("已完成", &todo, true, COMPLETION_RETRY_MAX, COMPLETION_RETRY_MAX).is_none());
        // 清单全部完成时允许交付
        let done = TodoState {
            items: vec![TodoItem { id: "t1".into(), text: "完成".into(), status: "completed".into() }],
            ..Default::default()
        };
        assert!(decide_unfinished_continuation("已完成", &done, true, 0, COMPLETION_RETRY_MAX).is_none());
    }

    #[test]
    fn todo_state_advances_step_by_step_until_all_completed() {
        use crate::core::todo::{TodoItem, TodoState};
        let mut state = TodoState {
            items: (1..=3)
                .map(|i| TodoItem { id: format!("t{i}"), text: format!("步骤 {i}"), status: "pending".into() })
                .collect(),
            ..Default::default()
        };
        assert!(start_first_pending_state(&mut state));
        assert_eq!(state.items[0].status, "in_progress");
        assert!(!start_first_pending_state(&mut state));

        for expect in [1usize, 2, 3] {
            assert!(advance_todo_state(&mut state));
            assert_eq!(state.items[expect - 1].status, "completed");
            if expect < 3 {
                assert_eq!(state.items[expect].status, "in_progress");
            }
        }
        assert!(state.items.iter().all(|i| i.status == "completed"));
        assert!(!advance_todo_state(&mut state));
        assert!(next_incomplete_step(&state).is_none());
    }

    #[test]
    fn note_text_trims_and_caps_process_notes() {
        assert_eq!(note_text("   \n  "), None);
        assert_eq!(note_text("  继续推进  "), Some("继续推进".into()));
        let long = "继".repeat(1000);
        assert_eq!(note_text(&long).unwrap().chars().count(), 600);
    }

    #[test]
    fn stagnation_detects_repeated_tools_and_narration_but_not_progress() {
        use crate::core::tools::ToolCall;
        let call = ToolCall {
            id: "c1".into(),
            name: "exec_command".into(),
            arguments: json!({"command": "gh run view 52523643513"}),
        };
        let sig = call_signature(&[call]);
        let fp = |s: &str, t: &str| RoundFingerprint {
            tool_sig: s.to_string(),
            text: t.to_string(),
            todo_sig: "1:[in_progress]A|2:[pending]B".into(),
        };
        let mut recent: Vec<RoundFingerprint> = Vec::new();
        for _ in 0..3 {
            recent.push(fp(&sig, "继续跟进 CI 发布流程状态"));
        }
        assert!(!is_stagnant(&recent, &fp(&sig, "继续跟进 CI 发布流程状态"))); // 窗口不足 4
        recent.push(fp(&sig, "继续跟进 CI 发布流程状态"));
        assert!(is_stagnant(&recent, &fp(&sig, "继续跟进 CI 发布流程状态")));
        assert!(!is_stagnant(&recent, &fp("read_file:{\"path\":\"README.md\"}", "读取新文件")));

        // 清单有变化时视为有进展
        let mut changed = fp(&sig, "继续跟进 CI 发布流程状态");
        changed.todo_sig = "1:[completed]A|2:[in_progress]B".into();
        assert!(!is_stagnant(&recent, &changed));

        // 纯文字高度重复也判为原地打转
        let mut text_only = recent.clone();
        for h in &mut text_only {
            h.tool_sig.clear();
        }
        assert!(is_stagnant(&text_only, &fp("", "继续跟进 CI 发布流程状态")));
        assert!(!is_stagnant(&text_only, &fp("", "读取 README.md 并修改托盘实现")));
    }

    #[test]
    fn transient_errors_are_retried_but_config_errors_are_not() {
        assert!(is_transient_llm_error("请求超时：180 秒没有收到新数据"));
        assert!(is_transient_llm_error("HTTP 502 Bad Gateway · upstream"));
        assert!(is_transient_llm_error("HTTP 429 Too Many Requests · rate limit"));
        assert!(!is_transient_llm_error("HTTP 401 Unauthorized · bad key"));
        assert!(!is_transient_llm_error("已停止"));
        assert!(!is_transient_llm_error("HTTP 400 Bad Request · invalid arguments"));
    }

    #[test]
    fn compaction_folds_oldest_tool_outputs_and_keeps_recent_intact() {
        let big = "x".repeat(5000);
        let mut messages = vec![
            json!({ "role": "system", "content": "sys" }),
            json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": "c1", "type": "function", "function": { "name": "read_file", "arguments": "{}" } }] }),
            json!({ "role": "tool", "tool_call_id": "c1", "content": big }),
            json!({ "role": "assistant", "content": null, "tool_calls": [{ "id": "c2", "type": "function", "function": { "name": "read_file", "arguments": "{}" } }] }),
            json!({ "role": "tool", "tool_call_id": "c2", "content": "recent output" }),
        ];
        // 预算刚好容不下第一条大输出：只折叠最早的一条，最近一条原样保留
        let budget = messages_chars(&messages) - 4000;
        let folded = compact_messages(&mut messages, budget, 1);
        assert_eq!(folded, 1);
        assert!(messages[2]["content"].as_str().unwrap().starts_with(FOLDED_PREFIX));
        assert_eq!(messages[4]["content"], "recent output");
        assert!(messages_chars(&messages) <= budget);
        // 已折叠过的消息不会被重复计数
        assert_eq!(compact_messages(&mut messages, 1, 1), 0);
    }

    #[test]
    fn todo_snapshot_attaches_to_last_tool_message_only() {
        use crate::core::todo::{TodoItem, TodoState};
        let todo = TodoState {
            items: vec![
                TodoItem { id: "t1".into(), text: "读取配置".into(), status: "completed".into() },
                TodoItem { id: "t2".into(), text: "修复托盘".into(), status: "in_progress".into() },
                TodoItem { id: "t3".into(), text: "打包验收".into(), status: "pending".into() },
            ],
            plan: String::new(),
            updated_at: 0,
        };
        let mut messages = vec![
            json!({ "role": "tool", "tool_call_id": "c1", "content": "out-1" }),
            json!({ "role": "tool", "tool_call_id": "c2", "content": "out-2" }),
        ];
        attach_todo_snapshot(&mut messages, &todo);
        assert_eq!(messages[0]["content"], "out-1");
        let attached = messages[1]["content"].as_str().unwrap();
        assert!(attached.starts_with("out-2\n\n<todo>\n"));
        assert!(attached.contains("1. [completed] 读取配置"));
        assert!(attached.contains("2. [in_progress] 修复托盘"));
        assert!(attached.contains("3. [pending] 打包验收"));
        assert!(attached.contains("todo_write"));

        let mut empty = vec![json!({ "role": "tool", "tool_call_id": "c1", "content": "out-1" })];
        attach_todo_snapshot(&mut empty, &TodoState::default());
        assert_eq!(empty[0]["content"], "out-1");
    }

    #[test]
    fn default_workspace_dir_uses_timestamp_and_avoids_collisions() {
        let home = PathBuf::from("home");
        let first = default_workspace_dir(&home, 1798539393123, |_| false);
        assert_eq!(first, home.join("小问工作空间-1798539393123"));
        let second = default_workspace_dir(&home, 1798539393123, |p| p == first);
        assert_eq!(second, home.join("小问工作空间-1798539393123-1"));
    }
}
