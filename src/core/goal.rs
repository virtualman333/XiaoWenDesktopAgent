//! 目标模式状态：多轮自主续行的持久目标（对齐 DSH dsh-goal 语义）。
//!
//! 目标保存在 goal.json：objective / phase(active|complete|blocked) / rounds / max_rounds。
//! 只有在证据充分时才由模型调用 goal_update complete 结束；同一阻塞连续达到阈值才允许 blocked。

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// DSH 默认 Goal Round 上限。
pub const DEFAULT_MAX_GOAL_ROUNDS: usize = 256;
/// 自主报告 blocked 所需的连续阻塞轮数（DSH blockedAfterConsecutiveRounds）。
pub const BLOCKED_AFTER_ROUNDS: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalState {
    #[serde(default)]
    pub objective: String,
    #[serde(default = "default_phase")]
    pub phase: String,
    #[serde(default)]
    pub rounds: usize,
    #[serde(default = "default_max_rounds")]
    pub max_rounds: usize,
    #[serde(default)]
    pub blocked_reason: Option<String>,
    #[serde(default)]
    pub consecutive_blocked: usize,
    #[serde(default)]
    pub updated_at: u64,
}

fn default_phase() -> String { "active".into() }
fn default_max_rounds() -> usize { DEFAULT_MAX_GOAL_ROUNDS }

impl Default for GoalState {
    fn default() -> Self {
        Self {
            objective: String::new(),
            phase: "active".into(),
            rounds: 0,
            max_rounds: DEFAULT_MAX_GOAL_ROUNDS,
            blocked_reason: None,
            consecutive_blocked: 0,
            updated_at: 0,
        }
    }
}

impl GoalState {
    pub fn start(objective: impl Into<String>, max_rounds: usize) -> Self {
        Self {
            objective: objective.into(),
            phase: "active".into(),
            rounds: 0,
            max_rounds: max_rounds.max(1),
            blocked_reason: None,
            consecutive_blocked: 0,
            updated_at: now_secs(),
        }
    }

    pub fn is_active(&self) -> bool {
        self.phase == "active" && !self.objective.trim().is_empty()
    }

    /// 准入下一轮（返回轮号）；不设轮数上限，由模型判定目标完成或用户停止。
    pub fn admit_round(&mut self) -> usize {
        self.rounds += 1;
        self.updated_at = now_secs();
        self.rounds
    }

    /// 记录一次同条件阻塞；达到阈值前拒绝报告 blocked。
    pub fn report_blocked(&mut self, reason: &str) -> Result<(), String> {
        if reason.trim().is_empty() {
            return Err("blocked_reason 不能为空".into());
        }
        self.consecutive_blocked += 1;
        if self.consecutive_blocked < BLOCKED_AFTER_ROUNDS {
            let left = BLOCKED_AFTER_ROUNDS - self.consecutive_blocked;
            return Err(format!(
                "同一阻塞条件需连续 {} 轮才允许报告 blocked（还需 {} 轮）；请换一条路径继续执行",
                BLOCKED_AFTER_ROUNDS, left
            ));
        }
        self.phase = "blocked".into();
        self.blocked_reason = Some(reason.trim().to_string());
        self.updated_at = now_secs();
        Ok(())
    }

    pub fn complete(&mut self) {
        self.phase = "complete".into();
        self.blocked_reason = None;
        self.consecutive_blocked = 0;
        self.updated_at = now_secs();
    }

    /// 新一轮出现进展时清零连续阻塞计数。
    pub fn note_progress(&mut self) {
        if self.consecutive_blocked > 0 {
            self.consecutive_blocked = 0;
            self.updated_at = now_secs();
        }
    }
}

fn safe_session(session_id: &str) -> String {
    let s: String = session_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(80)
        .collect();
    if s.is_empty() { "default".into() } else { s }
}

/// 兼容旧版全局 goal.json。
pub fn goal_path() -> PathBuf {
    crate::core::config::app_data_dir().join("goal.json")
}

pub fn goal_path_for(session_id: &str) -> PathBuf {
    crate::core::config::app_data_dir()
        .join("goals")
        .join(format!("{}.json", safe_session(session_id)))
}

pub fn load() -> GoalState {
    fs::read_to_string(goal_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn load_for(session_id: &str) -> GoalState {
    fs::read_to_string(goal_path_for(session_id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// 应用启动时收回全部会话的自动续行权限：active 目标转为 paused。
pub fn disarm_on_startup() {
    let mut state = load();
    if state.phase == "active" {
        state.phase = "paused".into();
        state.updated_at = now_secs();
        let _ = save(&state);
    }
    let dir = crate::core::config::app_data_dir().join("goals");
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let Ok(mut state) = serde_json::from_str::<GoalState>(&text) else { continue };
        if state.phase == "active" {
            state.phase = "paused".into();
            state.updated_at = now_secs();
            let _ = fs::write(&path, serde_json::to_string_pretty(&state).unwrap_or_default());
        }
    }
}

pub fn save(state: &GoalState) -> Result<(), String> {
    let path = goal_path();
    write_atomic(&path, state)
}

pub fn save_for(session_id: &str, state: &GoalState) -> Result<(), String> {
    write_atomic(&goal_path_for(session_id), state)
}

fn write_atomic(path: &PathBuf, state: &GoalState) -> Result<(), String> {
    let dir = path.parent().ok_or("目标目录无效")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(state).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_admits_rounds_without_limit() {
        let mut g = GoalState::start("修好所有测试", 2);
        for i in 1..=300 {
            assert_eq!(g.admit_round(), i);
        }
        assert!(g.is_active());
        g.complete();
        assert!(!g.is_active());
    }

    #[test]
    fn blocked_requires_three_consecutive_rounds() {
        let mut g = GoalState::start("完成迁移", 256);
        assert!(g.report_blocked("接口 429").is_err());
        assert_eq!(g.consecutive_blocked, 1);
        assert!(g.report_blocked("接口 429").is_err());
        assert_eq!(g.consecutive_blocked, 2);
        assert!(g.report_blocked("接口 429").is_ok());
        assert_eq!(g.phase, "blocked");
        assert_eq!(g.blocked_reason.as_deref(), Some("接口 429"));
        assert!(!g.is_active());
    }

    #[test]
    fn progress_resets_blocked_streak_and_complete_terminates() {
        let mut g = GoalState::start("完成迁移", 256);
        assert!(g.report_blocked("网络").is_err());
        g.note_progress();
        assert_eq!(g.consecutive_blocked, 0);
        g.complete();
        assert_eq!(g.phase, "complete");
        assert!(!g.is_active());
    }
}
