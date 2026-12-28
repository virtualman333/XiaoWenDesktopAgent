//! 统一对话请求出口（纯 core，不依赖 UI）。
//!
//! 语义对齐旧版 `src/main/llm.js`：
//!   - 一律走流式（stream: true），个别网关不支持非流式
//!   - **必须保留 /v1**：末尾带版本段就原样用，没带则 404 后补 /v1 重试
//!   - 超时是「空闲超时」：推理模型吐几十秒思维链时不能按总时长掐断
//!   - 思维链不进正文，但要能推给界面显示「还在思考」

use futures_util::StreamExt;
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
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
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

/// 逐行解析 SSE 中的一条 data 载荷，提取 (正文增量, 思维链增量)。
pub fn parse_sse_payload(payload: &str) -> (String, String) {
    if payload.is_empty() || payload == "[DONE]" {
        return (String::new(), String::new());
    }
    let Ok(j) = serde_json::from_str::<Value>(payload) else {
        return (String::new(), String::new());
    };
    let delta = j.pointer("/choices/0/delta").unwrap_or(&Value::Null);
    let reasoning = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let content = delta
        .get("content")
        .or_else(|| j.pointer("/choices/0/message/content"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    (content, reasoning)
}

/// 流式回调：正文增量 + 思维链累计字数。
pub struct ChatCallbacks<F, G> {
    pub on_delta: F,
    pub on_reasoning: G,
}

/// 流式对话。
///
/// `cancel` 置 true 时中断请求；空闲超过 `idle_timeout` 没收到任何数据也中断。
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
    G: FnMut(usize) + Send,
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

    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let payload = json!({
        "model": model,
        "messages": messages.iter().map(|m| m.to_json()).collect::<Vec<_>>(),
        "stream": true,
        "temperature": 0.7
    });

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
        // 上面把最后一段（可能不完整）留回 buffer，这里只处理前面的完整行
        for raw in lines.iter().take(lines.len().saturating_sub(1)) {
            let line = raw.trim();
            let payload = if let Some(p) = line.strip_prefix("data:") {
                p.trim()
            } else if line.starts_with('{') {
                line
            } else {
                continue;
            };
            let (delta, reasoning) = parse_sse_payload(payload);
            if !reasoning.is_empty() {
                reasoning_chars += reasoning.chars().count();
                (callbacks.on_reasoning)(reasoning_chars);
            }
            if !delta.is_empty() {
                full.push_str(&delta);
                (callbacks.on_delta)(&delta);
            }
        }
    }

    // 流结束时把 buffer 里残留的最后一行也处理掉
    let line = buffer.trim();
    let payload = line.strip_prefix("data:").map(str::trim).unwrap_or(line);
    let (delta, reasoning) = parse_sse_payload(payload);
    if !reasoning.is_empty() {
        reasoning_chars += reasoning.chars().count();
        (callbacks.on_reasoning)(reasoning_chars);
    }
    if !delta.is_empty() {
        full.push_str(&delta);
        (callbacks.on_delta)(&delta);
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
