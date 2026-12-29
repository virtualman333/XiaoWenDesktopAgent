//! 长期记忆与进化：本地 memory.json 持久化、相关度检索、命中加权、反馈风格。
//!
//! 不引入向量库或外部服务：用字符 bigram 重叠度做轻量检索，常用记忆命中权重逐步上升，
//! 用户赞/踩反馈沉淀为风格提示，超限时按价值淘汰低命中旧条目。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub const EXTRACT_SYSTEM: &str = "你是长期记忆提取器。阅读用户与助手的一轮对话，只提取明确、长期有效、对未来有用的用户画像、偏好、稳定事实或工作约定。输出严格 JSON 数组，元素形如 {\"kind\":\"preference\",\"content\":\"...\"}，kind 只能是 profile / preference / fact / lesson；没有值得记住的内容就输出 []。不要编造、不要记录临时任务内容、不要记录密钥或隐私凭据，每条不超过 120 字。";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryItem {
    pub id: String,
    pub kind: String,
    pub content: String,
    pub source: String,
    pub created_at: u64,
    pub hits: u32,
    pub last_used_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryData {
    pub version: u32,
    pub items: Vec<MemoryItem>,
    pub positive: u32,
    pub negative: u32,
    pub style_hint: String,
    #[serde(default)]
    pub last_extract_at: u64,
}

impl Default for MemoryData {
    fn default() -> Self {
        Self {
            version: 1,
            items: Vec::new(),
            positive: 0,
            negative: 0,
            style_hint: String::new(),
            last_extract_at: 0,
        }
    }
}

const MEMORY_INTENT: [&str; 9] = [
    "记住", "以后", "偏好", "不要", "喜欢", "我是", "叫我", "约定", "每次",
];

/// 提取节流：仅任务模式或显式记忆意图触发，且两次提取至少间隔 30 秒。
pub fn should_extract(mode: &str, user_text: &str, now: u64, last_at: u64) -> bool {
    if now.saturating_sub(last_at) < 30 {
        return false;
    }
    mode == "task" || MEMORY_INTENT.iter().any(|k| user_text.contains(k))
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn memory_path() -> PathBuf {
    crate::core::config::app_data_dir().join("memory.json")
}

pub fn load() -> MemoryData {
    let path = memory_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return MemoryData::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|_| {
        // 坏文件备份后返回空记忆，不覆盖原文件数据
        let bad = path.with_extension("bad-memory");
        let _ = fs::copy(&path, &bad);
        MemoryData::default()
    })
}

pub fn save(data: &MemoryData) -> Result<(), String> {
    let dir = crate::core::config::app_data_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = memory_path();
    let tmp = dir.join("memory.json.tmp");
    let text = serde_json::to_string_pretty(data).map_err(|e| e.to_string())?;
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// 字符 bigram 重叠度（兼容中文，无需分词器）。
pub fn relevance(query: &str, content: &str) -> usize {
    let q: Vec<char> = norm(query).chars().collect();
    let c = norm(content);
    if q.len() < 2 || c.is_empty() {
        return 0;
    }
    let mut score = 0usize;
    for pair in q.windows(2) {
        let gram: String = pair.iter().collect();
        if c.contains(&gram) {
            score += 1;
        }
    }
    score
}

/// 取出与当前输入最相关的 top-K 记忆并更新命中统计（进化权重）。
pub fn select_relevant(data: &mut MemoryData, query: &str, limit: usize) -> Vec<MemoryItem> {
    let mut scored: Vec<(usize, usize)> = data
        .items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let s = relevance(query, &item.content);
            // 命中次数提供轻微加权；高相关度优先
            (s * 4 + item.hits as usize, i)
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| {
        data.items[b.1].created_at.cmp(&data.items[a.1].created_at)
    }));
    let picked: Vec<usize> = scored.into_iter().take(limit).map(|(_, i)| i).collect();
    let ts = now_secs();
    for i in &picked {
        data.items[*i].hits += 1;
        data.items[*i].last_used_at = Some(ts);
    }
    picked.into_iter().map(|i| data.items[i].clone()).collect()
}

/// 添加一条记忆（按归一化内容去重），返回是否新增。
pub fn add_item(data: &mut MemoryData, kind: &str, content: &str, source: &str) -> bool {
    let content = content.trim().trim_matches('"').trim();
    if content.is_empty() || content.len() > 500 {
        return false;
    }
    let key = norm(content);
    if data.items.iter().any(|m| norm(&m.content) == key || norm(&m.content).contains(&key)) {
        return false;
    }
    let kind = match kind {
        "profile" | "preference" | "fact" | "lesson" => kind.to_string(),
        _ => "fact".to_string(),
    };
    data.items.push(MemoryItem {
        id: format!("{:x}-{:x}", now_secs(), data.items.len()),
        kind,
        content: content.to_string(),
        source: source.to_string(),
        created_at: now_secs(),
        hits: 0,
        last_used_at: None,
    });
    true
}

/// 解析模型返回的提取结果（JSON 数组或逐行文本）。
pub fn parse_extracted(text: &str) -> Vec<(String, String)> {
    let cleaned = text
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    if let Ok(v) = serde_json::from_str::<Value>(cleaned)
        && let Some(arr) = v.as_array()
    {
        return arr
            .iter()
            .filter_map(|x| {
                let kind = x.get("kind")?.as_str()?.to_string();
                let content = x.get("content")?.as_str()?;
                Some((kind, content.to_string()))
            })
            .collect();
    }
    cleaned
        .lines()
        .map(|l| l.trim().trim_start_matches("- ").trim())
        .filter(|l| l.len() >= 4)
        .map(|l| ("fact".to_string(), l.to_string()))
        .collect()
}

/// 超限时淘汰低价值条目：优先保留高 hits 与最新条目。
pub fn prune(data: &mut MemoryData, max_items: usize) {
    let max = max_items.max(10);
    if data.items.len() <= max {
        return;
    }
    let mut indexed: Vec<(u64, u32, u64, usize)> = data
        .items
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let manual = if m.source == "manual" { 1_000_000 } else { 0 };
            (manual + m.hits as u64 * 100, m.hits, m.created_at, i)
        })
        .collect();
    indexed.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.2.cmp(&a.2)));
    let keep: std::collections::HashSet<usize> =
        indexed.into_iter().take(max).map(|(_, _, _, i)| i).collect();
    data.items = data
        .items
        .drain(..)
        .enumerate()
        .filter(|(i, _)| keep.contains(i))
        .map(|(_, m)| m)
        .collect();
}

/// 组装注入 system prompt 的记忆段落。
pub fn system_context(data: &MemoryData, selected: &[MemoryItem]) -> String {
    let mut out = String::new();
    if !selected.is_empty() {
        out.push_str("长期记忆（用户偏好与工作约定，请自然遵循，不要主动复述）：");
        for m in selected {
            out.push_str(&format!("\n- [{}] {}", m.kind, m.content));
        }
    }
    if !data.style_hint.is_empty() {
        out.push_str("\n用户反馈形成的风格约定：");
        out.push_str(&data.style_hint);
    }
    out
}

/// 记录一次赞/踩反馈，并沉淀风格提示（进化）。
pub fn record_feedback(data: &mut MemoryData, positive: bool, message_text: &str) {
    if positive {
        data.positive += 1;
    } else {
        data.negative += 1;
        if !message_text.trim().is_empty() {
            let hint = format!("避免类似回复：{}", message_text.chars().take(80).collect::<String>());
            if data.style_hint.len() < 600 && !data.style_hint.contains(&hint) {
                if !data.style_hint.is_empty() {
                    data.style_hint.push('\n');
                }
                data.style_hint.push_str(&hint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relevance_matches_chinese_bigrams() {
        assert!(relevance("我喜欢用 Rust 写后端", "偏好：使用 Rust 开发后端") > 0);
        assert_eq!(relevance("", "偏好：Rust"), 0);
    }

    #[test]
    fn add_item_dedups_and_select_updates_hits() {
        let mut d = MemoryData::default();
        assert!(add_item(&mut d, "preference", "用中文回复", "manual"));
        assert!(!add_item(&mut d, "preference", "用中文回复", "manual"));
        assert!(add_item(&mut d, "fact", "主力项目在 E:/agent/小问", "auto"));
        let picked = select_relevant(&mut d, "请用中文回复我", 2);
        assert_eq!(picked[0].content, "用中文回复");
        assert_eq!(d.items[0].hits, 1);
    }

    #[test]
    fn parses_json_extraction_and_prunes_low_value() {
        let out = parse_extracted(r#"```json
[{"kind":"preference","content":"简洁回答"}]
```"#);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1, "简洁回答");

        let mut d = MemoryData::default();
        for i in 0..25 {
            add_item(&mut d, "fact", &format!("条目编号{}内容", i), "auto");
        }
        d.items[0].hits = 10;
        prune(&mut d, 10);
        assert_eq!(d.items.len(), 10);
        assert!(d.items.iter().any(|m| m.hits == 10));
    }

    #[test]
    fn extraction_throttled_to_task_or_explicit_intent() {
        assert!(!should_extract("qa", "你好", 100, 0));
        assert!(should_extract("qa", "以后请叫我 virtualman", 100, 0));
        assert!(should_extract("task", "查一下 ipconfig", 100, 0));
        assert!(!should_extract("task", "查一下 ipconfig", 110, 100));
        assert!(should_extract("task", "查一下 ipconfig", 200, 100));
    }

    #[test]
    fn feedback_records_style_hint() {
        let mut d = MemoryData::default();
        record_feedback(&mut d, true, "");
        record_feedback(&mut d, false, "太冗长的解释");
        assert_eq!(d.positive, 1);
        assert_eq!(d.negative, 1);
        assert!(d.style_hint.contains("太冗长的解释"));
    }
}
