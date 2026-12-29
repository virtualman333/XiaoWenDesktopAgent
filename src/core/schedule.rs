//! 定时任务：本地持久存储与到点判定。
//!
//! 时间统一按本地墙上时钟判定（Win32 GetLocalTime），间隔任务用 Unix 秒差值；
//! 到点后由调度器发事件给前端队列，交给 Agent 编排执行。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleItem {
    pub id: String,
    pub title: String,
    pub prompt: String,
    /// once | daily | weekly | interval
    pub kind: String,
    /// once：本地日期 YYYY-MM-DD
    pub date: Option<String>,
    /// once / daily / weekly：本地时间 HH:MM
    pub time: Option<String>,
    /// weekly：1=周一 .. 7=周日
    pub weekdays: Vec<u32>,
    /// interval：间隔分钟数
    pub interval_min: Option<u64>,
    pub enabled: bool,
    pub created_at: u64,
    /// 本地分钟戳，防止同一分钟重复触发
    pub last_fired: Option<String>,
    pub last_fired_epoch: Option<u64>,
    pub fire_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleData {
    #[serde(default)]
    pub items: Vec<ScheduleItem>,
}

/// 调度判定所需的本地时间快照。
#[derive(Debug, Clone)]
pub struct LocalNow {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// 1=周一 .. 7=周日
    pub weekday: u32,
    pub epoch_secs: u64,
}

impl LocalNow {
    pub fn date_str(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn time_str(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    pub fn minute_stamp(&self) -> String {
        format!("{}T{}", self.date_str(), self.time_str())
    }
}

/// 采集本机本地时间（Win32 GetLocalTime，零额外依赖）。
pub fn local_now() -> LocalNow {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let st = unsafe { GetLocalTime() };
        let weekday = match st.wDayOfWeek {
            0 => 7,
            n => n,
        };
        LocalNow {
            year: st.wYear as u32,
            month: st.wMonth as u32,
            day: st.wDay as u32,
            hour: st.wHour as u32,
            minute: st.wMinute as u32,
            weekday: weekday.into(),
            epoch_secs: now_secs(),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        LocalNow {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            weekday: 4,
            epoch_secs: now_secs(),
        }
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 到点判定：按本地分钟匹配 once/daily/weekly，按 Unix 秒匹配 interval。
pub fn is_due(item: &ScheduleItem, now: &LocalNow) -> bool {
    if !item.enabled {
        return false;
    }
    if item.last_fired.as_deref() == Some(&now.minute_stamp()) {
        return false;
    }
    match item.kind.as_str() {
        "once" => {
            item.date.as_deref() == Some(&now.date_str())
                && item.time.as_deref() == Some(&now.time_str())
        }
        "daily" => item.time.as_deref() == Some(&now.time_str()),
        "weekly" => {
            item.weekdays.contains(&now.weekday)
                && item.time.as_deref() == Some(&now.time_str())
        }
        "interval" => {
            let Some(mins) = item.interval_min else { return false };
            let base = item.last_fired_epoch.unwrap_or(item.created_at);
            now.epoch_secs >= base.saturating_add(mins.saturating_mul(60))
        }
        _ => false,
    }
}

/// 到点后更新防重触发字段；一次性任务自动停用。
pub fn mark_fired(item: &mut ScheduleItem, now: &LocalNow) {
    item.last_fired = Some(now.minute_stamp());
    item.last_fired_epoch = Some(now.epoch_secs);
    item.fire_count += 1;
    if item.kind == "once" {
        item.enabled = false;
    }
}

/// 校验并构造定时任务；非法时间格式直接报错。
pub fn validate_item(raw: ScheduleItem) -> Result<ScheduleItem, String> {
    let title = raw.title.trim().to_string();
    let prompt = raw.prompt.trim().to_string();
    if title.is_empty() {
        return Err("任务标题不能为空".into());
    }
    if prompt.is_empty() {
        return Err("任务执行指令不能为空".into());
    }
    match raw.kind.as_str() {
        "once" => {
            let date = raw.date.as_deref().unwrap_or("");
            if !valid_date(date) {
                return Err("一次性任务需要日期 YYYY-MM-DD".into());
            }
            if !valid_time(raw.time.as_deref().unwrap_or("")) {
                return Err("需要时间 HH:MM".into());
            }
        }
        "daily" => {
            if !valid_time(raw.time.as_deref().unwrap_or("")) {
                return Err("每日任务需要时间 HH:MM".into());
            }
        }
        "weekly" => {
            if !valid_time(raw.time.as_deref().unwrap_or("")) {
                return Err("每周任务需要时间 HH:MM".into());
            }
            if raw.weekdays.is_empty() || raw.weekdays.iter().any(|d| !(1..=7).contains(d)) {
                return Err("每周任务需要星期 1..7（1 为周一）".into());
            }
        }
        "interval" => {
            let mins = raw.interval_min.unwrap_or(0);
            if !(1..=10080).contains(&mins) {
                return Err("间隔分钟数需在 1..10080 之间".into());
            }
        }
        other => return Err(format!("未知任务类型：{other}")),
    }
    let mut item = raw;
    item.title = title.to_string();
    item.prompt = prompt.to_string();
    item.enabled = true;
    item.created_at = now_secs();
    item.fire_count = 0;
    item.last_fired = None;
    item.last_fired_epoch = None;
    Ok(item)
}

fn parse_part(b: &[u8]) -> Option<u32> {
    std::str::from_utf8(b).ok()?.parse::<u32>().ok()
}

fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b[0..4].iter().all(|c| c.is_ascii_digit())
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[8..10].iter().all(|c| c.is_ascii_digit())
        && parse_part(&b[5..7]).is_some_and(|m| (1..=12).contains(&m))
        && parse_part(&b[8..10]).is_some_and(|d| (1..=31).contains(&d))
}

fn valid_time(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && b[0..2].iter().all(|c| c.is_ascii_digit())
        && b[3..5].iter().all(|c| c.is_ascii_digit())
        && parse_part(&b[0..2]).is_some_and(|h| h < 24)
        && parse_part(&b[3..5]).is_some_and(|m| m < 60)
}

/// 面向清单展示的一句话调度描述。
pub fn describe(item: &ScheduleItem) -> String {
    match item.kind.as_str() {
        "once" => format!("{} {}", item.date.as_deref().unwrap_or(""), item.time.as_deref().unwrap_or("")),
        "daily" => format!("每天 {}", item.time.as_deref().unwrap_or("")),
        "weekly" => {
            const DAY: [&str; 8] = ["", "周一", "周二", "周三", "周四", "周五", "周六", "周日"];
            let days = item
                .weekdays
                .iter()
                .filter_map(|d| DAY.get(*d as usize).copied())
                .collect::<Vec<_>>()
                .join("、");
            format!("{days} {}", item.time.as_deref().unwrap_or(""))
        }
        "interval" => format!("每 {} 分钟", item.interval_min.unwrap_or(0)),
        _ => String::new(),
    }
}

/// 统一执行定时任务编排动作，供 Agent 工具与前端命令共用。
pub fn apply_action(args: &serde_json::Value) -> Result<String, String> {
    use serde_json::Value;
    let get = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let action = get("action");
    let mut data = load();
    match action.as_str() {
        "list" => {
            if data.items.is_empty() {
                return Ok("暂无定时任务".into());
            }
            let lines: Vec<String> = data
                .items
                .iter()
                .map(|i| {
                    let preview: String = i.prompt.chars().take(120).collect();
                    format!(
                        "- [{}] {}｜{}｜{}｜{}",
                        i.id,
                        i.title,
                        describe(i),
                        if i.enabled { "启用" } else { "停用" },
                        preview
                    )
                })
                .collect();
            Ok(lines.join("\n"))
        }
        "create" => {
            let item = ScheduleItem {
                id: format!("s{}-{}", now_secs(), data.items.len()),
                title: get("title"),
                prompt: get("prompt"),
                kind: get("kind"),
                date: args.get("date").and_then(|v| v.as_str()).map(str::to_string),
                time: args.get("time").and_then(|v| v.as_str()).map(str::to_string),
                weekdays: args
                    .get("weekdays")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_u64().map(|n| n as u32)).collect())
                    .unwrap_or_default(),
                interval_min: args.get("interval_min").and_then(|v| v.as_u64()),
                created_at: now_secs(),
                ..Default::default()
            };
            let item = validate_item(item)?;
            let desc = describe(&item);
            let title = item.title.clone();
            data.items.push(item);
            save(&data)?;
            Ok(format!("已创建定时任务：{title}（{desc}）"))
        }
        "toggle" | "cancel" => {
            let id = get("id");
            if action == "cancel" {
                let before = data.items.len();
                data.items.retain(|i| i.id != id);
                if data.items.len() == before {
                    return Err(format!("任务不存在：{id}"));
                }
                save(&data)?;
                Ok(format!("已取消定时任务：{id}"))
            } else {
                let item = data
                    .items
                    .iter_mut()
                    .find(|i| i.id == id)
                    .ok_or_else(|| format!("任务不存在：{id}"))?;
                item.enabled = args
                    .get("enabled")
                    .and_then(|v: &Value| v.as_bool())
                    .unwrap_or(!item.enabled);
                let enabled = item.enabled;
                save(&data)?;
                Ok(format!("任务 {id} 已{}", if enabled { "启用" } else { "停用" }))
            }
        }
        other => Err(format!("未知 schedule_task action：{other}")),
    }
}

pub fn schedule_path() -> PathBuf {
    crate::core::config::app_data_dir().join("schedule.json")
}

pub fn load() -> ScheduleData {
    fs::read_to_string(schedule_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(data: &ScheduleData) -> Result<(), String> {
    let dir = crate::core::config::app_data_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("schedule.json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(data).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, schedule_path()).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> LocalNow {
        LocalNow {
            year: 2026,
            month: 12,
            day: 29,
            hour: 9,
            minute: 30,
            weekday: 2, // 周二
            epoch_secs: 1_798_000_000,
        }
    }

    fn base() -> ScheduleItem {
        ScheduleItem {
            id: "s1".into(),
            title: "晨报".into(),
            prompt: "汇总今日待办".into(),
            kind: "daily".into(),
            time: Some("09:30".into()),
            enabled: true,
            created_at: 1_798_000_000,
            ..Default::default()
        }
    }

    #[test]
    fn daily_and_once_fire_once_per_minute() {
        let mut item = base();
        assert!(is_due(&item, &now()));
        mark_fired(&mut item, &now());
        assert!(!is_due(&item, &now()));
        assert_eq!(item.fire_count, 1);

        let mut once = ScheduleItem {
            kind: "once".into(),
            date: Some("2026-12-29".into()),
            ..base()
        };
        assert!(is_due(&once, &now()));
        mark_fired(&mut once, &now());
        assert!(!once.enabled);
        once.date = Some("2026-12-30".into());
        assert!(!is_due(&once, &now()));
    }

    #[test]
    fn weekly_checks_weekday_and_interval_uses_elapsed_seconds() {
        let weekly = ScheduleItem {
            kind: "weekly".into(),
            weekdays: vec![2, 4],
            ..base()
        };
        assert!(is_due(&weekly, &now()));
        let mut other = now();
        other.weekday = 3;
        assert!(!is_due(&weekly, &other));

        let interval = ScheduleItem {
            kind: "interval".into(),
            interval_min: Some(30),
            created_at: 1_798_000_000,
            ..base()
        };
        assert!(!is_due(&interval, &now()));
        let mut later = now();
        later.epoch_secs += 1800;
        assert!(is_due(&interval, &later));
    }

    #[test]
    fn validate_rejects_bad_date_time_and_weekdays() {
        assert!(validate_item(base()).is_ok());
        assert!(validate_item(ScheduleItem { time: Some("25:00".into()), ..base() }).is_err());
        assert!(validate_item(ScheduleItem { date: Some("2026-13-01".into()), kind: "once".into(), ..base() }).is_err());
        assert!(validate_item(ScheduleItem { kind: "weekly".into(), weekdays: vec![9], ..base() }).is_err());
        assert!(validate_item(ScheduleItem { kind: "interval".into(), interval_min: Some(0), ..base() }).is_err());
        assert_eq!(describe(&base()), "每天 09:30");
    }
}
