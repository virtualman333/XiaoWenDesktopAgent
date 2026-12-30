//! 配置读写与旧版 Electron 数据兼容。
//!
//! 判据只此一份，语义对齐旧版 `src/main/config-store.js`：
//!   1. 读不出来 ≠ 没有配置：先把原始内容逐字节备份成 `config.json.bad-<时间戳>-<指纹>`，
//!      再回落默认值；同一份坏内容只备份一次（按内容指纹去重）。
//!   2. 坏文件备份过了就允许继续写；读不动（权限/占用）才拒绝写。
//!   3. 空文件不算损坏（写入中断的残留），不备份。
//!   4. 写盘走「临时文件 + rename」原子替换。
//!   5. 顶层出现不认识的键要上报（`_` 前缀是模板注释约定，豁免）。
//!
//! 配置结构用 `serde_json::Value` 而非强类型 struct：旧版 `{ ...DEFAULT_CONFIG, ...raw }`
//! 的浅合并语义、用户手改 JSON 的容错性、以及 unknownKeys 判据都能逐格对齐，
//! 不会因某个字段类型变化导致整份配置读不出来。

use serde_json::Value;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// 配置目录：放在用户主目录下 `~/小问助手`（用户工作目录，可见、便于备份）。
/// 支持 `XIAOWEN_CONFIG_DIR` 覆盖（测试 / 便携版用）。
pub fn app_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XIAOWEN_CONFIG_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Some(home) = home_dir() {
        return home.join("小问助手");
    }
    PathBuf::from(".")
}

/// Windows 优先 USERPROFILE，其余平台回退 HOME / directories::UserDirs。
pub fn home_dir() -> Option<PathBuf> {
    for key in ["USERPROFILE", "HOME"] {
        if let Ok(dir) = std::env::var(key)
            && !dir.trim().is_empty()
        {
            return Some(PathBuf::from(dir));
        }
    }
    directories::UserDirs::new().map(|u| u.home_dir().to_path_buf())
}

/// 旧版 DEFAULT_CONFIG 的完整键集合 + 默认值（唯一来源）。
/// 变更：按主人拍板直接弃用 `ttsProvider = "web"`（系统内置）档，默认走 dashscope。
pub fn default_config() -> Value {
    const DEFAULT_JSON: &str = r#"{
        "apiBaseUrl": "https://api.deepseek.com",
        "apiKey": "",
        "model": "deepseek-chat",
        "contextTurns": 10,
        "systemPrompt": "",
        "hotkey": "Alt+Space",
        "ballOpacity": 0.92,
        "ttsEnabled": true,
        "ttsRate": 0,
        "ttsVolume": 100,
        "ttsVoice": "",
        "ttsProvider": "dashscope",
        "ttsAutoSpeak": false,
        "ttsApiKey": "",
        "ttsDashModel": "cosyvoice-v2",
        "ttsDashVoice": "longxiaochun_v2",
        "ttsDashFormat": "mp3",
        "ttsOpenaiBaseUrl": "",
        "ttsOpenaiModel": "tts-1",
        "ttsOpenaiVoice": "alloy",
        "ttsOpenaiKey": "",
        "fontSize": 2,
        "linkOpenMode": "builtin",
        "preventSleep": true,
        "autoStart": false,
        "proxyMode": "system",
        "proxyUrl": "",
        "memoryEnabled": true,
        "memoryAutoExtract": true,
        "memoryMaxItems": 200,
        "fullAccess": true,
        "agentEnabled": true,
        "agentUseTools": true,
        "agentUseMcp": true,
        "agentUseSkills": true,
        "trustedProjectDirs": [],
        "disabledSkills": [],
        "disabledMcpServers": [],
        "agentUseMemory": true,
        "asrProvider": "dashscope",
        "asrApiKey": "",
        "asrModel": "paraformer-realtime-v2",
        "asrLanguage": "zh",
        "asrSilenceMs": 2000,
        "wakeEnabled": false,
        "wakeWords": ["小问", "小文", "小闻", "小吻"],
        "wakeSensitivity": 60,
        "wakeSound": true,
        "clipSenseEnabled": false,
        "clipSenseRules": { "disableKinds": [], "ignorePatterns": [], "customKinds": [] },
        "ballEnabled": "auto",
        "petEnabled": true,
        "petAnimal": "penguin",
        "petSize": 120,
        "petOpacity": 1,
        "petWalk": false,
        "petTop": true,
        "petInteraction": true,
        "petAgentLink": true,
        "petKeepTop": true,
        "petSummonHotkey": "CommandOrControl+Alt+P",
        "ctxWindow": 128000,
        "ctxReplyReserve": 8000,
        "ctxKeepTurns": 8,
        "ctxAutoCompress": true,
        "ctxToolOutputMax": 1200,
        "captureEnabled": true,
        "captureRegionHotkey": "Alt+Shift+A",
        "captureFullHotkey": "Alt+Shift+S",
        "captureAfter": "ask",
        "captureDir": "",
        "autoUpdate": true,
        "autoUpdateSilent": true,
        "autoUpdatePrerelease": false,
        "autoUpdateInstallOnQuit": true,
        "autoUpdateNotify": true,
        "autoUpdateSilentInstall": true,
        "autoUpdateInstallWhenIdle": true,
        "orchEnabled": true,
        "orchMaxTasks": 6,
        "orchMaxWorkers": 2,
        "orchRetry": 1,
        "orchAutoDelegate": true,
        "orchReview": true,
        "schedEnabled": true,
        "schedConcurrency": 2,
        "watchEnabled": true,
        "watchQuake": true,
        "watchQuakeMinMag": 5,
        "watchQuakeRegion": "cn",
        "watchQuakeInterval": 5,
        "watchHot": true,
        "watchHotInterval": 30,
        "watchHotTop": 5,
        "watchWeibo": false,
        "watchKeywords": "",
        "watchMute": "23:00-07:00",
        "watchPet": true,
        "watchSpeak": false,
        "watchOpenPanel": false,
        "workspaces": [],
        "sessions": [],
        "modelOrder": [],
        "history": [],
        "maxHistory": 200,
        "setupDone": false
    }"#;
    serde_json::from_str(DEFAULT_JSON).expect("DEFAULT_JSON 必须是合法 JSON")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Ok,
    Missing,
    Empty,
    Invalid,
    NotObject,
    Unreadable,
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            State::Ok => "ok",
            State::Missing => "missing",
            State::Empty => "empty",
            State::Invalid => "invalid",
            State::NotObject => "not-object",
            State::Unreadable => "unreadable",
        };
        f.write_str(s)
    }
}

#[derive(Debug)]
pub enum Classify {
    Ok(Value),
    Empty,
    Invalid(String),
    NotObject(String),
}

/// 纯函数：把一段文本判成上面几种状态。
pub fn classify_text(text: &str) -> Classify {
    if text.trim().is_empty() {
        return Classify::Empty;
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => Classify::Ok(Value::Object(map)),
        Ok(other) => {
            let kind = match other {
                Value::Null => "null",
                Value::Array(_) => "数组",
                Value::Bool(_) => "布尔值",
                Value::Number(_) => "数字",
                Value::String(_) => "字符串",
                Value::Object(_) => unreachable!(),
            };
            Classify::NotObject(format!("顶层不是对象，是{}", kind))
        }
        Err(e) => Classify::Invalid(e.to_string()),
    }
}

/// 确定性 8 位内容指纹（FNV-1a，零额外依赖、跨版本稳定）。
fn fingerprint(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (h >> 32) as u32)
}

/// 本地时间戳，只用来拼文件名，不走 Date 的本地化。
fn stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // 以 UTC 秒数为准做文件名，避免依赖额外的本地时间库
    let (y, m, d, hh, mm, ss) = civil_from_days((secs / 86400) as i64, secs % 86400);
    format!("{y:04}{m:02}{d:02}-{hh:02}{mm:02}{ss:02}")
}

/// Howard Hinnant 的 civil_from_days 算法（UTC，无 crate 依赖）。
pub fn civil_from_days(z: i64, sod: u64) -> (i64, u32, u32, u32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32, (sod / 3600) as u32, ((sod % 3600) / 60) as u32, (sod % 60) as u32)
}

#[derive(Debug, Clone)]
pub struct Health {
    pub state: State,
    pub error: String,
    pub write_allowed: bool,
    pub unknown_keys: Vec<String>,
    pub backup_path: String,
    pub backups: Vec<String>,
}

impl Health {
    pub fn describe(&self) -> String {
        let mut msg = match self.state {
            State::Invalid | State::NotObject => {
                let backup = Path::new(&self.backup_path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                let extra = if self.backups.len() > 1 {
                    format!("（另有 {} 份历史备份）", self.backups.len() - 1)
                } else {
                    String::new()
                };
                format!(
                    "配置文件读不出来（{}）。已把原始内容备份成 {}{}，当前使用默认配置 —— 把备份里能救的部分填回新的 config.json 即可恢复。",
                    self.error, backup, extra
                )
            }
            State::Unreadable => format!(
                "配置文件读不动（{}）。为了不覆盖里面的内容，本次运行不会写入任何设置（关掉占用这个文件的程序后重启即可）。",
                self.error
            ),
            _ if !self.unknown_keys.is_empty() => {
                let shown = self.unknown_keys.iter().take(6).cloned().collect::<Vec<_>>().join("、");
                let more = if self.unknown_keys.len() > 6 { " 等" } else { "" };
                format!(
                    "配置文件里有 {} 项不认识：{}{} —— 多半是名字拼错了，这些改动不会生效。",
                    self.unknown_keys.len(), shown, more
                )
            }
            _ => String::new(),
        };
        if !self.write_allowed && !msg.contains("不会写入") {
            msg.push_str("（本次运行禁止写入设置）");
        }
        msg
    }
}

pub struct ConfigStore {
    dir: PathBuf,
    state: State,
    error: String,
    write_allowed: bool,
    unknown_keys: Vec<String>,
    backed_up: HashSet<String>,
    backups: Vec<String>,
}

impl ConfigStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            state: State::Missing,
            error: String::new(),
            write_allowed: true,
            unknown_keys: Vec::new(),
            backed_up: HashSet::new(),
            backups: Vec::new(),
        }
    }

    pub fn file(&self) -> PathBuf {
        self.dir.join("config.json")
    }

    fn tmp_file(&self) -> PathBuf {
        self.dir.join("config.json.tmp")
    }

    fn ensure_dir(&self) -> std::io::Result<()> {
        if !self.dir.exists() {
            fs::create_dir_all(&self.dir)?;
        }
        Ok(())
    }

    fn backup_broken(&mut self, text: &str) -> Option<String> {
        let fp = fingerprint(text);
        if self.backed_up.contains(&fp) {
            return self.backups.last().cloned();
        }
        if self.ensure_dir().is_err() {
            return None;
        }
        let stem = format!("{}.bad-{}-{}", self.file().display(), stamp(), fp);
        let mut target = PathBuf::from(stem.clone());
        for i in 2..100 {
            if !target.exists() {
                break;
            }
            target = PathBuf::from(format!("{stem}-{i}"));
        }
        if fs::write(&target, text.as_bytes()).is_err() {
            return None;
        }
        let s = target.to_string_lossy().into_owned();
        self.backed_up.insert(fp);
        self.backups.push(s.clone());
        Some(s)
    }

    /// 读配置：返回合并默认值后的完整配置对象。
    pub fn load(&mut self) -> Value {
        let text = match fs::read_to_string(self.file()) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.state = State::Missing;
                self.error.clear();
                self.unknown_keys.clear();
                self.write_allowed = true;
                return default_config();
            }
            Err(e) => {
                self.state = State::Unreadable;
                self.error = e.to_string();
                self.unknown_keys.clear();
                self.write_allowed = false;
                return default_config();
            }
        };

        match classify_text(&text) {
            Classify::Ok(raw) => {
                self.state = State::Ok;
                self.error.clear();
                self.write_allowed = true;
                let mut out = default_config();
                let defaults = default_config();
                if let (Some(dst), Value::Object(src)) = (out.as_object_mut(), raw) {
                    self.unknown_keys = src
                        .keys()
                        .filter(|k| {
                            !k.starts_with('_')
                                && !defaults.as_object().map(|d| d.contains_key(*k)).unwrap_or(false)
                        })
                        .cloned()
                        .collect();
                    // 一次性迁移：工具确认改为默认免问，之后用户显式开关均被保留
                    let migrate_full_access = !src.contains_key("_fullAccessV2");
                    for (k, v) in src {
                        dst.insert(k.clone(), v);
                    }
                    if migrate_full_access {
                        dst.insert("fullAccess".into(), Value::Bool(true));
                        dst.insert("_fullAccessV2".into(), Value::Bool(true));
                    }
                }
                out
            }
            Classify::Empty => {
                self.state = State::Empty;
                self.error = "文件没有内容".into();
                self.unknown_keys.clear();
                self.write_allowed = true;
                default_config()
            }
            Classify::Invalid(e) => {
                self.state = State::Invalid;
                self.error = e;
                self.unknown_keys.clear();
                self.write_allowed = true;
                match self.backup_broken(&text) {
                    Some(_) => {}
                    None => self.write_allowed = false,
                }
                default_config()
            }
            Classify::NotObject(e) => {
                self.state = State::NotObject;
                self.error = e;
                self.unknown_keys.clear();
                self.write_allowed = true;
                match self.backup_broken(&text) {
                    Some(_) => {}
                    None => self.write_allowed = false,
                }
                default_config()
            }
        }
    }

    /// 原子写盘。失败时清理临时文件。
    pub fn save(&mut self, cfg: &Value) -> Result<(), String> {
        if !self.write_allowed {
            return Err(format!(
                "配置当前处于「{}」状态（{}），为避免覆盖掉读不出来的内容，这次不写盘",
                self.state, self.error
            ));
        }
        self.ensure_dir().map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
        let tmp = self.tmp_file();
        fs::write(&tmp, text).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })?;
        fs::rename(&tmp, self.file()).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            e.to_string()
        })?;
        // 写成功后这份配置就是健康的：状态要跟着回正，否则界面会一直挂在旧告警上
        self.state = State::Ok;
        self.error.clear();
        self.unknown_keys.clear();
        Ok(())
    }

    pub fn health(&self) -> Health {
        Health {
            state: self.state,
            error: self.error.clone(),
            write_allowed: self.write_allowed,
            unknown_keys: self.unknown_keys.clone(),
            backup_path: self.backups.last().cloned().unwrap_or_default(),
            backups: self.backups.clone(),
        }
    }
}

/// 给 UI 的一份脱敏配置：真实 Key 只留在 core，不进界面上下文。
pub fn sanitize(cfg: &Value) -> Value {
    let mut safe = cfg.clone();
    if let Some(obj) = safe.as_object_mut() {
        for key in ["apiKey", "asrApiKey", "ttsApiKey", "ttsOpenaiKey"] {
            if let Some(Value::String(secret)) = obj.get(key).cloned() {
                obj.insert(key.to_string(), Value::String(mask_secret(&secret)));
            }
        }
    }
    safe
}

pub fn mask_secret(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 7 {
        return format!("{}***", chars[0]);
    }
    format!(
        "{}***{}",
        chars[..3].iter().collect::<String>(),
        chars[chars.len() - 4..].iter().collect::<String>()
    )
}

/// 处理 `__KEEP__` 占位与打码文本兜底防御：打码值一旦落盘必然鉴权失败。
#[allow(dead_code, reason = "P1 设置页保存 API Key 时接入")]
pub fn resolve_key_patch(patch: &str, cur: &str) -> String {
    if patch == "__KEEP__" || patch.is_empty() || patch.contains("***") {
        cur.to_string()
    } else {
        patch.to_string()
    }
}

pub fn str_of<'a>(cfg: &'a Value, key: &str) -> &'a str {
    cfg.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

pub fn bool_of(cfg: &Value, key: &str, fallback: bool) -> bool {
    cfg.get(key).and_then(|v| v.as_bool()).unwrap_or(fallback)
}

/// 追加一条 history 并按 maxHistory 裁剪（判据与动作共用同一个上限）。
#[allow(dead_code, reason = "P1 对话历史接入")]
pub fn append_history(cfg: &mut Value, msg: Value) {
    let max = cfg
        .get("maxHistory")
        .and_then(|v| v.as_i64())
        .filter(|n| *n > 0)
        .unwrap_or(200) as usize;
    let list = cfg
        .as_object_mut()
        .and_then(|o| o.get_mut("history"))
        .and_then(|v| v.as_array_mut());
    if let Some(list) = list {
        list.push(msg);
        if list.len() > max {
            let excess = list.len() - max;
            list.drain(..excess);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xiaowen_cfg_test_{}_{}_{}",
            tag,
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn classify_handles_four_kinds() {
        assert!(matches!(classify_text(""), Classify::Empty));
        assert!(matches!(classify_text("   \n "), Classify::Empty));
        assert!(matches!(classify_text("{bad"), Classify::Invalid(_)));
        assert!(matches!(classify_text("123"), Classify::NotObject(_)));
        assert!(matches!(classify_text("null"), Classify::NotObject(_)));
        assert!(matches!(classify_text("[\"a\"]"), Classify::NotObject(_)));
        assert!(matches!(classify_text("{\"model\":\"m\"}"), Classify::Ok(_)));
    }

    #[test]
    fn full_access_defaults_to_true_once_and_respects_later_toggle() {
        let dir = temp_dir("fullaccess");
        let mut store = ConfigStore::new(&dir);
        fs::write(store.file(), r#"{"model":"qwen","fullAccess":false}"#).unwrap();
        let cfg = store.load();
        assert_eq!(cfg["fullAccess"], true);
        assert_eq!(cfg["_fullAccessV2"], true);
        assert!(store.health().unknown_keys.is_empty());
        store.save(&cfg).unwrap();

        // 迁移后用户显式关闭应被保留
        let mut cfg2 = cfg;
        cfg2["fullAccess"] = serde_json::Value::Bool(false);
        store.save(&cfg2).unwrap();
        assert_eq!(store.load()["fullAccess"], false);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bad_config_is_backed_up_once_and_write_allowed() {
        let dir = temp_dir("bad");
        let mut store = ConfigStore::new(&dir);
        fs::write(store.file(), "{broken-json").unwrap();
        let cfg = store.load();
        assert_eq!(cfg["model"], "deepseek-chat");
        assert_eq!(store.health().state, State::Invalid);
        assert!(store.health().write_allowed);
        assert_eq!(store.health().backups.len(), 1);
        assert!(Path::new(&store.health().backup_path).exists());
        assert_eq!(fs::read_to_string(&store.health().backup_path).unwrap(), "{broken-json");
        // 同一份坏内容只备份一次；允许继续写
        let _ = store.load();
        assert_eq!(store.health().backups.len(), 1);
        assert!(store.save(&cfg).is_ok());
        assert_eq!(store.health().state, State::Ok);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unknown_keys_ignore_underscore_and_report_typos() {
        let dir = temp_dir("unknown");
        let mut store = ConfigStore::new(&dir);
        fs::write(store.file(), r#"{"_说明":"注释","hotKey":"Alt+X","model":"qwen"}"#).unwrap();
        let cfg = store.load();
        assert_eq!(cfg["model"], "qwen");
        assert_eq!(cfg["hotkey"], "Alt+Space");
        assert_eq!(store.health().unknown_keys, vec!["hotKey"]);
        assert!(store.health().describe().contains("hotKey"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sanitize_never_leaks_real_key() {
        let mut cfg = default_config();
        cfg["apiKey"] = Value::String("sk-real-secret-123456".into());
        let safe = sanitize(&cfg);
        assert_eq!(safe["apiKey"], "sk-***3456");
        assert!(!safe.to_string().contains("real-secret"));
        assert_eq!(resolve_key_patch("sk-***3456", "sk-real-secret-123456"), "sk-real-secret-123456");
        assert_eq!(resolve_key_patch("sk-new-key", "sk-old"), "sk-new-key");
    }

    #[test]
    fn append_history_respects_max_with_same_budget() {
        let mut cfg = default_config();
        cfg["maxHistory"] = serde_json::json!(3);
        for i in 0..5 {
            append_history(&mut cfg, serde_json::json!({"role": "user", "content": format!("m{i}")}));
        }
        let h = cfg["history"].as_array().unwrap();
        assert_eq!(h.len(), 3);
        assert_eq!(h[0]["content"], "m2");
    }
}
