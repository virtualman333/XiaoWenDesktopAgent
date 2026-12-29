//! 统一对话请求出口（纯 core，不依赖 UI）。
//!
//! 语义对齐旧版 `src/main/llm.js`：
//!   - 一律走流式（stream: true），个别网关不支持非流式
//!   - **必须保留 /v1**：末尾带版本段就原样用，没带则 404 后补 /v1 重试
//!   - 超时是「空闲超时」：推理模型吐几十秒思维链时不能按总时长掐断
//!   - 思维链不进正文，但要能推给界面显示「还在思考」

use futures_util::StreamExt;
use std::sync::Mutex;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// 文本或一个图片 data URL（多模态）
#[derive(Clone, Debug)]
pub enum ContentPart {
    Text(String),
    Image(String),
}

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub role: String,
    pub content: Vec<ContentPart>,
}

impl ChatMessage {
    pub fn text(role: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: vec![ContentPart::Text(text.into())],
        }
    }

    pub fn to_json(&self) -> Value {
        let only_text = self.content.len() == 1
            && matches!(self.content[0], ContentPart::Text(_));
        let content = if only_text {
            match &self.content[0] {
                ContentPart::Text(t) => Value::String(t.clone()),
                ContentPart::Image(_) => unreachable!(),
            }
        } else {
            Value::Array(
                self.content
                    .iter()
                    .map(|p| match p {
                        ContentPart::Text(t) => json!({ "type": "text", "text": t }),
                        ContentPart::Image(url) => {
                            json!({ "type": "image_url", "image_url": { "url": url } })
                        }
                    })
                    .collect(),
            )
        };
        json!({ "role": self.role, "content": content })
    }
}

static PROXY_MODE: Mutex<String> = Mutex::new(String::new());
static PROXY_URL: Mutex<String> = Mutex::new(String::new());

/// 由配置层调用：system（系统代理）/ direct（直连）/ custom（自定义地址）。
pub fn set_proxy(mode: &str, url: &str) {
    *PROXY_MODE.lock().unwrap_or_else(|e| e.into_inner()) = mode.to_string();
    *PROXY_URL.lock().unwrap_or_else(|e| e.into_inner()) = url.to_string();
}

fn build_client() -> Result<reqwest::Client, String> {
    let mode = PROXY_MODE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let url = PROXY_URL.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut b = reqwest::Client::builder().connect_timeout(Duration::from_secs(15));
    match mode.as_str() {
        "direct" => {
            b = b.no_proxy();
        }
        "custom" if !url.trim().is_empty() => {
            let proxy = reqwest::Proxy::all(url.trim()).map_err(|e| format!("代理地址无效：{e}"))?;
            b = b.proxy(proxy);
        }
        "" | "system" => {} // system：reqwest system-proxy 特性自动读取系统代理
        _ => {}
    }
    b.build().map_err(|e| e.to_string())
}

pub fn normalize_base_url(base: &str) -> String {
    let mut u = base.trim().trim_end_matches('/').to_string();
    if let Some(stripped) = u.strip_suffix("/chat/completions") {
        u = stripped.to_string();
    }
    if !u.is_empty() && !u.to_ascii_lowercase().starts_with("http://")
        && !u.to_ascii_lowercase().starts_with("https://")
    {
        u = format!("https://{u}");
    }
    u
}

/// 候选地址：末尾带版本段（/v1、/api/v2）只试原样；否则 404 后补 /v1
pub fn chat_urls(root: &str) -> Vec<String> {
    let mut list = vec![format!("{root}/chat/completions")];
    let tail = root.rsplit('/').next().unwrap_or("");
    if !(tail.len() >= 2 && tail.starts_with('v') && tail[1..].chars().all(|c| c.is_ascii_digit())) {
        list.push(format!("{root}/v1/chat/completions"));
    }
    list
}

fn model_urls(root: &str) -> Vec<String> {
    let mut list = vec![format!("{root}/models")];
    let tail = root.rsplit('/').next().unwrap_or("");
    if !(tail.len() >= 2 && tail.starts_with('v') && tail[1..].chars().all(|c| c.is_ascii_digit())) {
        list.push(format!("{root}/v1/models"));
    }
    list
}

/// 从 OpenAI 兼容 /models 接口拉取模型列表（按 id 排序去重）。
pub async fn fetch_models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
    let root = normalize_base_url(base_url);
    if root.is_empty() {
        return Err("接口地址为空".into());
    }
    if api_key.is_empty() {
        return Err("API Key 为空".into());
    }
    let client = build_client()?;
    let mut last_err = String::new();
    for url in model_urls(&root) {
        let res = client
            .get(&url)
            .bearer_auth(api_key)
            .send()
            .await
            .map_err(|e| format!("{}{}", e, net_hint(&e.to_string())))?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            last_err = "HTTP 404".into();
            continue;
        }
        if !res.status().is_success() {
            return Err(format!("HTTP {} {}", res.status(), res.status().canonical_reason().unwrap_or("")));
        }
        let body: Value = res.json().await.map_err(|e| e.to_string())?;
        let mut ids: Vec<String> = body
            .get("data")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        ids.sort();
        ids.dedup();
        if ids.is_empty() {
            return Err("接口返回了空的模型列表".into());
        }
        return Ok(ids);
    }
    Err(format!("模型列表接口不存在：{last_err}（仍可手动输入模型名）"))
}

/// 流式 tool_call 片段（按 index 累积）。
#[derive(Debug, Clone, Default)]
pub struct ToolCallDelta {
    pub index: usize,
    pub id: String,
    pub name: String,
    pub arguments: String,
}

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(arr) => arr
            .iter()
            .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

fn tool_call_delta(tc: &Value, fallback_index: usize) -> ToolCallDelta {
    let f = tc.get("function").unwrap_or(&Value::Null);
    let args = match f.get("arguments") {
        Some(Value::String(s)) => s.clone(),
        Some(v @ (Value::Object(_) | Value::Array(_))) => v.to_string(),
        _ => String::new(),
    };
    ToolCallDelta {
        index: tc.get("index").and_then(|v| v.as_u64()).unwrap_or(fallback_index as u64) as usize,
        id: tc.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        name: f.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        arguments: args,
    }
}

/// 逐行解析 SSE 中的一条 data 载荷，提取 (正文增量, 思维链增量, 工具调用片段)。
/// 兼容 array/object 形式的 tool_calls、对象形式的 arguments 及旧版 function_call。
pub fn parse_sse_payload_full(payload: &str) -> (String, String, Vec<ToolCallDelta>) {
    if payload.is_empty() || payload == "[DONE]" {
        return (String::new(), String::new(), Vec::new());
    }
    let Ok(j) = serde_json::from_str::<Value>(payload) else {
        return (String::new(), String::new(), Vec::new());
    };
    let delta = j
        .pointer("/choices/0/delta")
        .or_else(|| j.pointer("/choices/0/message"))
        .unwrap_or(&Value::Null);
    let reasoning = text_of(
        delta
            .get("reasoning_content")
            .or_else(|| delta.get("reasoning"))
            .unwrap_or(&Value::Null),
    );
    let content = text_of(
        delta
            .get("content")
            .unwrap_or(&Value::Null),
    );
    let mut calls = Vec::new();
    if let Some(tc) = delta.get("tool_calls") {
        match tc {
            Value::Array(arr) => {
                for (i, item) in arr.iter().enumerate() {
                    calls.push(tool_call_delta(item, i));
                }
            }
            Value::Object(_) => calls.push(tool_call_delta(tc, 0)),
            _ => {}
        }
    }
    if calls.is_empty()
        && let Some(fc) = delta.get("function_call")
    {
        calls.push(tool_call_delta(
            &json!({ "index": 0, "function": fc }),
            0,
        ));
    }
    (content, reasoning, calls)
}

pub fn parse_sse_finish_reason(payload: &str) -> Option<String> {
    let j = serde_json::from_str::<Value>(payload).ok()?;
    j.pointer("/choices/0/finish_reason")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

pub fn parse_sse_payload(payload: &str) -> (String, String) {
    let (content, reasoning, _) = parse_sse_payload_full(payload);
    (content, reasoning)
}

/// 把流式片段合并成完整工具调用列表。
pub fn tool_calls_from_deltas(deltas: &[ToolCallDelta]) -> Vec<crate::core::tools::ToolCall> {
    let mut merged: Vec<ToolCallDelta> = Vec::new();
    for d in deltas {
        if let Some(slot) = merged.iter_mut().find(|m| m.index == d.index) {
            if !d.id.is_empty() { slot.id = d.id.clone(); }
            if !d.name.is_empty() { slot.name = d.name.clone(); }
            slot.arguments.push_str(&d.arguments);
        } else {
            merged.push(d.clone());
        }
    }
    merged.sort_by_key(|m| m.index);
    merged
        .into_iter()
        .filter(|m| !m.name.is_empty())
        .map(|m| {
            let arguments = serde_json::from_str(&m.arguments)
                .unwrap_or_else(|_| json!({ "raw": m.arguments }));
            crate::core::tools::ToolCall {
                id: if m.id.is_empty() { format!("call_{}", m.index) } else { m.id },
                name: m.name,
                arguments,
            }
        })
        .collect()
}

/// 流式回调：正文增量 + 思维链累计字数。
pub struct ChatCallbacks<F, G> {
    pub on_delta: F,
    pub on_reasoning: G,
}

/// 普通流式对话（无工具）。
pub async fn stream_chat<F, G>(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[ChatMessage],
    callbacks: &mut ChatCallbacks<F, G>,
    cancel: Arc<AtomicBool>,
    idle_timeout: Duration,
) -> Result<String, String>
where
    F: FnMut(&str) + Send,
    G: FnMut(&str, usize) + Send,
{
    let raw: Vec<Value> = messages.iter().map(|m| m.to_json()).collect();
    stream_chat_raw(
        base_url,
        api_key,
        model,
        &raw,
        None,
        callbacks,
        &mut |_| {},
        cancel,
        idle_timeout,
    )
    .await
}

/// 带工具声明的流式对话：messages 为原始 OpenAI 消息数组（可含 tool_calls / tool 角色）。
#[allow(clippy::too_many_arguments, reason = "流式工具请求上下文参数")]
pub async fn stream_chat_with_tools<F, G, H>(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[Value],
    tools: Value,
    callbacks: &mut ChatCallbacks<F, G>,
    on_tool_delta: &mut H,
    cancel: Arc<AtomicBool>,
    idle_timeout: Duration,
) -> Result<String, String>
where
    F: FnMut(&str) + Send,
    G: FnMut(&str, usize) + Send,
    H: FnMut(Vec<ToolCallDelta>) + Send,
{
    stream_chat_raw(
        base_url,
        api_key,
        model,
        messages,
        Some(tools),
        callbacks,
        on_tool_delta,
        cancel,
        idle_timeout,
    )
    .await
}

#[allow(clippy::too_many_arguments, reason = "流式请求内部上下文参数")]
async fn stream_chat_raw<F, G, H>(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[Value],
    tools: Option<Value>,
    callbacks: &mut ChatCallbacks<F, G>,
    on_tool_delta: &mut H,
    cancel: Arc<AtomicBool>,
    idle_timeout: Duration,
) -> Result<String, String>
where
    F: FnMut(&str) + Send,
    G: FnMut(&str, usize) + Send,
    H: FnMut(Vec<ToolCallDelta>) + Send,
{
    let root = normalize_base_url(base_url);
    if root.is_empty() {
        return Err("请先在设置中填写接口地址".into());
    }
    if api_key.is_empty() {
        return Err("请先在设置中配置 API Key".into());
    }
    if model.trim().is_empty() {
        return Err("模型名为空".into());
    }

    let client = build_client()?;
    let mut payload = json!({
        "model": model,
        "messages": messages,
        "stream": true,
        "temperature": 0.7
    });
    if let Some(t) = tools
        && !t.is_null()
    {
        payload["tools"] = t;
    }

    let urls = chat_urls(&root);
    let mut res = None;
    for (i, url) in urls.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("已停止".into());
        }
        let r = client
            .post(url)
            .bearer_auth(api_key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("{}{}", e, net_hint(&e.to_string())))?;
        if r.status() == reqwest::StatusCode::NOT_FOUND && i < urls.len() - 1 {
            continue;
        }
        res = Some(r);
        break;
    }
    let res = res.ok_or_else(|| "请求地址不存在".to_string())?;
    if !res.status().is_success() {
        let status = res.status();
        let raw = res.text().await.unwrap_or_default();
        let msg = serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|j| {
                j.pointer("/error/message")
                    .or_else(|| j.get("msg"))
                    .or_else(|| j.get("message"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| raw.chars().take(200).collect());
        return Err(format!("HTTP {} {} · {}", status, status.canonical_reason().unwrap_or(""), msg));
    }

    let mut stream = res.bytes_stream();
    let mut buffer = String::new();
    let mut full = String::new();
    let mut reasoning_chars = 0usize;

    let mut handle = |payload: &str| {
        let (delta, reasoning, tc) = parse_sse_payload_full(payload);
        if !reasoning.is_empty() {
            reasoning_chars += reasoning.chars().count();
            (callbacks.on_reasoning)(&reasoning, reasoning_chars);
        }
        if !delta.is_empty() {
            full.push_str(&delta);
            (callbacks.on_delta)(&delta);
        }
        if !tc.is_empty() {
            (on_tool_delta)(tc);
        }
    };

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("已停止".into());
        }
        let chunk = tokio::time::timeout(idle_timeout, stream.next()).await;
        let Ok(Some(Ok(bytes))) = chunk else {
            match chunk {
                Err(_) => return Err(format!("请求超时：{} 秒没有收到新数据", idle_timeout.as_secs())),
                Ok(Some(Err(e))) => return Err(format!("{}{}", e, net_hint(&e.to_string()))),
                Ok(None) => break,
                _ => unreachable!(),
            }
        };
        buffer.push_str(&String::from_utf8_lossy(&bytes));
        let lines: Vec<String> = buffer.split('\n').map(str::to_string).collect();
        buffer = lines.last().cloned().unwrap_or_default();
        for raw in lines.iter().take(lines.len().saturating_sub(1)) {
            let line = raw.trim();
            let p = if let Some(p) = line.strip_prefix("data:") {
                p.trim()
            } else if line.starts_with('{') {
                line
            } else {
                continue;
            };
            handle(p);
        }
    }

    // 流结束：处理 buffer 中全部剩余行，避免末尾多条 SSE 事件被丢弃
    for line in buffer.lines() {
        let line = line.trim();
        let p = if let Some(p) = line.strip_prefix("data:") {
            p.trim()
        } else if line.starts_with('{') {
            line
        } else {
            continue;
        };
        handle(p);
    }

    Ok(full)
}

fn net_hint(m: &str) -> String {
    if m.contains("ENOTFOUND") || m.contains("EAI_AGAIN") || m.contains("getaddrinfo") {
        "（域名解析失败，检查接口地址或网络/DNS）".into()
    } else if m.contains("ECONNREFUSED") || m.contains("ETIMEDOUT") || m.contains("ECONNRESET") {
        "（连接不上服务器，检查网络、代理）".into()
    } else if m.contains("certificate") || m.contains("SSL") || m.contains("TLS") {
        "（证书校验失败，可能是代理拦截了 HTTPS）".into()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keeps_v1_and_strips_completions() {
        assert_eq!(normalize_base_url(" https://api.deepseek.com/v1/ "), "https://api.deepseek.com/v1");
        assert_eq!(
            normalize_base_url("https://example.com/openapi/v1/chat/completions"),
            "https://example.com/openapi/v1"
        );
        assert_eq!(normalize_base_url("api.example.com"), "https://api.example.com");
        assert_eq!(chat_urls("https://api.openai.com/v1"), vec!["https://api.openai.com/v1/chat/completions"]);
        assert_eq!(
            chat_urls("https://api.deepseek.com"),
            vec!["https://api.deepseek.com/chat/completions", "https://api.deepseek.com/v1/chat/completions"]
        );
    }

    #[test]
    fn message_serializes_text_and_multimodal() {
        let plain = ChatMessage::text("user", "你好");
        assert_eq!(plain.to_json()["content"], "你好");
        let mm = ChatMessage {
            role: "user".into(),
            content: vec![
                ContentPart::Text("看图".into()),
                ContentPart::Image("data:image/png;base64,AAA".into()),
            ],
        };
        let j = mm.to_json();
        assert_eq!(j["content"][0]["type"], "text");
        assert_eq!(j["content"][1]["type"], "image_url");
        assert_eq!(j["content"][1]["image_url"]["url"], "data:image/png;base64,AAA");
    }

    #[test]
    fn tool_call_deltas_merge_by_index() {
        let deltas = vec![
            ToolCallDelta { index: 0, id: "call_1".into(), name: "exec_command".into(), arguments: "{\"com".into() },
            ToolCallDelta { index: 0, id: String::new(), name: String::new(), arguments: "mand\":\"ipconfig\"}".into() },
        ];
        let calls = tool_calls_from_deltas(&deltas);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "call_1");
        assert_eq!(calls[0].name, "exec_command");
        assert_eq!(calls[0].arguments["command"], "ipconfig");
    }

    #[test]
    fn parses_object_tool_calls_and_legacy_function_call() {
        let (c, _, calls) = parse_sse_payload_full(
            r#"{"choices":[{"delta":{"tool_calls":{"index":0,"id":"c1","function":{"name":"todo_write","arguments":{"todos":[{"text":"a"}]}}}}}]}"#
        );
        assert!(c.is_empty());
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "todo_write");
        assert!(calls[0].arguments.contains("todo"));

        let (_, _, legacy) = parse_sse_payload_full(
            r#"{"choices":[{"delta":{"function_call":{"name":"exec_command","arguments":"{\"command\":\"ipconfig\"}"}}}]}"#
        );
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].name, "exec_command");
    }

    #[test]
    fn parse_sse_extracts_delta_and_reasoning() {
        assert_eq!(parse_sse_payload("[DONE]"), (String::new(), String::new()));
        let (c, r) = parse_sse_payload(
            r#"{"choices":[{"delta":{"reasoning_content":"想想","content":"你好"}}]}"#
        );
        assert_eq!(c, "你好");
        assert_eq!(r, "想想");
        assert_eq!(parse_sse_payload("{bad json"), (String::new(), String::new()));
    }
}
