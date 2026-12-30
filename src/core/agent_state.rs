//! Agent 会话状态机：后端单点权威，纯函数转移 + 原子快照。
//!
//! 取代分散在 Agent 循环中的运行态局部变量；前端只投影 agent-state 快照，
//! 不自行派生 phase 或目标状态。旧 todo.json / goal.json 首次读取时迁入默认会话。

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

use crate::core::goal::GoalState;
use crate::core::todo::TodoState;

pub const FINGERPRINT_WINDOW: usize = 8;
/// 连续 N 轮工具签名或正文高度重复且清单不变，判定为原地打转。
pub const STAGNATION_WINDOW: usize = 4;
/// 连续停滞警告达到该次数才允许异常止损；正常结束只认清单全部完成。
const STAGNATION_BREAK_HITS: usize = 6;
const STAGNATION_SIMILARITY: f64 = 0.72;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Running,
    WaitingApproval,
    WaitingWake,
    Completed,
    Blocked,
    Stopped,
}

/// 单轮指纹：用于滑动窗口检测原地打转。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    pub tool_sig: String,
    pub text: String,
    pub todo_sig: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionState {
    pub session_id: String,
    pub revision: u64,
    pub mode: String,
    pub phase: Phase,
    pub round: usize,
    pub completion_retries: usize,
    pub tool_turns: usize,
    pub goal_stall: usize,
    pub stagnation_warned: bool,
    #[serde(default)]
    pub stagnation_hits: usize,
    pub recent_rounds: Vec<Fingerprint>,
    pub todo_writes: usize,
    pub todos: TodoState,
    pub goal: GoalState,
    pub updated_at: u64,
}

impl AgentSessionState {
    pub fn new(session_id: impl Into<String>, mode: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            revision: 0,
            mode: mode.into(),
            phase: Phase::Idle,
            round: 0,
            completion_retries: 0,
            tool_turns: 0,
            goal_stall: 0,
            stagnation_warned: false,
            stagnation_hits: 0,
            recent_rounds: Vec::new(),
            todo_writes: 0,
            todos: TodoState::default(),
            goal: GoalState::default(),
            updated_at: now_secs(),
        }
    }

    fn bump(&mut self) {
        self.revision += 1;
        self.updated_at = now_secs();
    }

    fn push_fingerprint(&mut self, fp: Fingerprint) {
        self.recent_rounds.push(fp);
        if self.recent_rounds.len() > FINGERPRINT_WINDOW {
            self.recent_rounds.remove(0);
        }
    }

    pub fn is_stagnant(&self, cur: &Fingerprint) -> bool {
        is_stagnant_with(
            &self
                .recent_rounds
                .iter()
                .map(|f| (f.tool_sig.as_str(), f.text.as_str(), f.todo_sig.as_str()))
                .collect::<Vec<_>>(),
            (&cur.tool_sig, &cur.text, &cur.todo_sig),
        )
    }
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

/// 纯函数停滞判定：历史窗口内清单不变且工具签名相同或正文高度相似。
pub fn is_stagnant_with(
    recent: &[(&str, &str, &str)],
    cur: (&str, &str, &str),
) -> bool {
    if recent.len() < STAGNATION_WINDOW {
        return false;
    }
    let last = &recent[recent.len() - STAGNATION_WINDOW..];
    if last.iter().any(|h| h.2 != cur.2) {
        return false;
    }
    let tool_repeat = !cur.0.is_empty() && last.iter().all(|h| h.0 == cur.0);
    let text_repeat = last
        .iter()
        .all(|h| text_similarity(h.1, cur.1) >= STAGNATION_SIMILARITY);
    tool_repeat || text_repeat
}

pub fn stagnation_prompt() -> &'static str {
    "<goal_stagnation>\n检测到连续多轮重复相同检查或叙述，且任务清单无变化，属于原地打转。禁止再次执行同样的命令或复述同样的计划；请换一条实质不同的路径、更新任务清单，或在证据充分时调用 goal_update(complete/blocked) 结束。\n</goal_stagnation>"
}

/// 状态转移产生的声明式动作，由 Agent 循环执行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// 继续推进下一步（任务模式或目标模式续行）
    Continue {
        next_text: String,
        remaining: usize,
        advance_todo: bool,
        goal_round: bool,
    },
    /// 原地打转警告：注入换路径提示
    StagnationWarning,
    /// 自动熔断，交付如实结论
    CircuitBreak { reason: String },
    /// 等待异步唤醒
    WaitWake,
    /// 正常完成
    Finish,
    /// 用户停止
    Stop,
}

/// 进入状态机的外部事件。
#[derive(Debug, Clone)]
pub enum Event {
    Start {
        todos: TodoState,
        goal: GoalState,
    },
    ToolRound {
        todos: TodoState,
        goal: GoalState,
        fp: Fingerprint,
    },
    /// 模型无工具调用的一轮：按目标与清单决定续跑、熔断或完成
    FinalReply {
        text: String,
        todos: TodoState,
        goal: GoalState,
        goal_mode: bool,
        goal_terminal: bool,
    },
    WaitingWake,
    /// 达到硬轮次上限（异常止损，清单未完成时保留未完成状态）
    Exhausted,
    Stop,
}

/// 正常结束的唯一判据：清单已建立且全部步骤为 completed（空清单表示无清单可追踪）。
pub fn all_todos_completed(todos: &TodoState) -> bool {
    todos.items.iter().all(|i| i.status == "completed")
}

fn unfinished_next(todos: &TodoState) -> Option<(String, usize)> {
    let pending: Vec<&crate::core::todo::TodoItem> = todos
        .items
        .iter()
        .filter(|i| i.status != "completed")
        .collect();
    let count = pending.len();
    let next = pending
        .iter()
        .find(|i| i.status == "in_progress")
        .or_else(|| pending.first())?;
    Some((next.text.clone(), count))
}

/// 纯函数状态转移：所有完成判定、续跑次数、停滞与熔断集中于此。
pub fn transition(mut state: AgentSessionState, event: Event) -> (AgentSessionState, Vec<Effect>) {
    let mut effects = Vec::new();
    match event {
        Event::Start { todos, goal } => {
            state.bump();
            state.phase = Phase::Running;
            state.round = 0;
            state.completion_retries = 0;
            state.tool_turns = 0;
            state.goal_stall = 0;
            state.stagnation_warned = false;
            state.stagnation_hits = 0;
            state.recent_rounds.clear();
            state.todo_writes = 0;
            state.todos = todos;
            state.goal = goal;
        }
        Event::ToolRound { todos, goal, fp } => {
            state.bump();
            state.round += 1;
            state.tool_turns += 1;
            state.goal_stall = 0;
            state.phase = Phase::Running;
            state.todos = todos;
            state.goal = goal;
            if state.is_stagnant(&fp) {
                state.stagnation_hits += 1;
                if state.stagnation_hits >= STAGNATION_BREAK_HITS {
                    let remaining = unfinished_next(&state.todos).map(|(_, n)| n).unwrap_or(0);
                    state.phase = Phase::Blocked;
                    effects.push(Effect::CircuitBreak {
                        reason: format!(
                            "任务未收尾：连续 {} 次重复相同工具调用且清单无变化，已停止自动续行；清单仍有 {remaining} 项未完成，请补充信息后继续",
                            state.stagnation_hits
                        ),
                    });
                    return (state, effects);
                }
                state.stagnation_warned = true;
                effects.push(Effect::StagnationWarning);
            } else {
                state.stagnation_warned = false;
                state.stagnation_hits = 0;
            }
            state.push_fingerprint(fp);
        }
        Event::FinalReply {
            text,
            todos,
            goal,
            goal_mode,
            goal_terminal,
        } => {
            state.bump();
            state.round += 1;
            state.todos = todos;
            state.goal = goal;
            let fp = Fingerprint {
                tool_sig: String::new(),
                text: text.clone(),
                todo_sig: crate::commands::todo_snapshot_text(&state.todos).unwrap_or_default(),
            };
            let stagnant = state.is_stagnant(&fp);

            // 目标模式：目标仍 active 时绝不提前交付
            if goal_mode && !goal_terminal && state.goal.is_active() {
                if text.trim().is_empty() {
                    state.goal_stall += 1;
                    if state.goal_stall >= 6 {
                        let reason = format!(
                            "目标未达成：连续 {} 轮没有工具调用或可验证进展，已停止自动续行",
                            state.goal_stall
                        );
                        state.phase = Phase::Blocked;
                        effects.push(Effect::CircuitBreak { reason });
                        return (state, effects);
                    }
                } else {
                    state.goal_stall = 0;
                }
                if stagnant {
                    state.stagnation_hits += 1;
                    if state.stagnation_hits >= STAGNATION_BREAK_HITS {
                        state.phase = Phase::Blocked;
                        effects.push(Effect::CircuitBreak {
                            reason: format!(
                                "目标未达成：连续 {} 次重复相同检查或叙述、清单无变化，已停止自动续行；请补充信息后继续",
                                state.stagnation_hits
                            ),
                        });
                        return (state, effects);
                    }
                    state.stagnation_warned = true;
                    state.push_fingerprint(fp);
                    effects.push(Effect::StagnationWarning);
                    return (state, effects);
                }
                state.stagnation_warned = false;
                state.stagnation_hits = 0;
                state.push_fingerprint(fp);
                effects.push(Effect::Continue {
                    next_text: state.goal.objective.clone(),
                    remaining: 0,
                    advance_todo: false,
                    goal_round: true,
                });
                return (state, effects);
            }

            // 任务模式：只要清单还有未完成步骤，就继续推进，绝不交付阶段性结论
            if let Some((next_text, remaining)) = unfinished_next(&state.todos) {
                if stagnant {
                    state.stagnation_hits += 1;
                    if state.stagnation_hits >= STAGNATION_BREAK_HITS {
                        state.phase = Phase::Blocked;
                        effects.push(Effect::CircuitBreak {
                            reason: format!(
                                "任务未收尾：连续 {} 次重复列举未完成事项且清单无变化，已停止自动续行；清单仍有 {remaining} 项未完成，请补充信息后继续",
                                state.stagnation_hits
                            ),
                        });
                        return (state, effects);
                    }
                    state.stagnation_warned = true;
                    state.push_fingerprint(fp);
                    effects.push(Effect::StagnationWarning);
                    return (state, effects);
                }
                state.stagnation_warned = false;
                state.stagnation_hits = 0;
                state.push_fingerprint(fp);
                state.completion_retries += 1;
                effects.push(Effect::Continue {
                    next_text,
                    remaining,
                    advance_todo: !text.trim().is_empty(),
                    goal_round: false,
                });
                return (state, effects);
            }

            // 正常结束的唯一出口：清单全部完成（空清单表示无清单可追踪）
            if !all_todos_completed(&state.todos) {
                state.phase = Phase::Blocked;
                effects.push(Effect::CircuitBreak {
                    reason: "任务未收尾：清单存在未完成步骤，已停止自动续行，请继续追问以推进".into(),
                });
                return (state, effects);
            }
            state.phase = if state.goal.phase == "blocked" {
                Phase::Blocked
            } else {
                Phase::Completed
            };
            effects.push(Effect::Finish);
        }
        Event::WaitingWake => {
            state.bump();
            state.phase = Phase::WaitingWake;
            effects.push(Effect::WaitWake);
        }
        Event::Exhausted => {
            state.bump();
            state.phase = if all_todos_completed(&state.todos) {
                Phase::Completed
            } else {
                Phase::Blocked
            };
        }
        Event::Stop => {
            state.bump();
            state.phase = Phase::Stopped;
            effects.push(Effect::Stop);
        }
    }
    (state, effects)
}

fn state_path(session_id: &str) -> PathBuf {
    let safe: String = session_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(80)
        .collect();
    crate::core::config::app_data_dir()
        .join("agent-states")
        .join(format!("{safe}.json"))
}

/// 读取会话状态；首次读取时把旧 todo.json / goal.json 迁入该会话。
pub fn load(session_id: &str, mode: &str) -> AgentSessionState {
    let path = state_path(session_id);
    if let Some(state) = fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<AgentSessionState>(&t).ok())
    {
        return state;
    }
    let mut state = AgentSessionState::new(session_id, mode);
    state.todos = crate::core::todo::load();
    state.goal = crate::core::goal::load();
    let _ = save(&state);
    state
}

pub fn save(state: &AgentSessionState) -> Result<(), String> {
    let path = state_path(&state.session_id);
    let dir = path.parent().ok_or("状态目录无效")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_string_pretty(state).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

fn now_secs() -> u64 {
    crate::core::memory::now_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::todo::{TodoItem, TodoState};

    fn todo_with(items: Vec<(&str, &str)>) -> TodoState {
        TodoState {
            items: items
                .into_iter()
                .enumerate()
                .map(|(i, (text, status))| TodoItem {
                    id: format!("t{}", i + 1),
                    text: text.into(),
                    status: status.into(),
                })
                .collect(),
            plan: String::new(),
            updated_at: 0,
        }
    }

    #[test]
    fn final_reply_continues_while_todos_unfinished() {
        let state = AgentSessionState::new("s1", "task");
        let (state, _) = transition(
            state,
            Event::Start {
                todos: todo_with(vec![("读文件", "completed"), ("改代码", "pending")]),
                goal: GoalState::default(),
            },
        );
        let (state, effects) = transition(
            state,
            Event::FinalReply {
                text: "未完成事项：还没改代码".into(),
                todos: todo_with(vec![("读文件", "completed"), ("改代码", "pending")]),
                goal: GoalState::default(),
                goal_mode: false,
                goal_terminal: false,
            },
        );
        assert_eq!(state.phase, Phase::Running);
        assert_eq!(state.completion_retries, 1);
        assert!(matches!(effects.as_slice(), [Effect::Continue { next_text, .. }] if next_text == "改代码"));
    }

    #[test]
    fn repeated_unfinished_lists_circuit_break_instead_of_looping() {
        let mut state = AgentSessionState::new("s1", "task");
        let todos = todo_with(vec![("改代码", "pending")]);
        (state, _) = transition(state, Event::Start { todos: todos.clone(), goal: GoalState::default() });
        for _ in 0..9 {
            (state, _) = transition(
                state,
                Event::FinalReply {
                    text: "未完成事项：还没改代码".into(),
                    todos: todos.clone(),
                    goal: GoalState::default(),
                        goal_mode: false,
                    goal_terminal: false,
                },
            );
        }
        let (state, effects) = transition(
            state,
            Event::FinalReply {
                text: "未完成事项：还没改代码".into(),
                todos: todos.clone(),
                goal: GoalState::default(),
                goal_mode: false,
                goal_terminal: false,
            },
        );
        assert_eq!(state.phase, Phase::Blocked);
        assert!(matches!(effects.as_slice(), [Effect::CircuitBreak { .. }]));
    }

    #[test]
    fn never_finishes_until_every_todo_is_completed() {
        let mut state = AgentSessionState::new("s1", "task");
        let todos = todo_with(vec![("完成一件事", "pending")]);
        (state, _) = transition(
            state,
            Event::Start { todos: todos.clone(), goal: GoalState::default() },
        );
        for i in 0..20 {
            let text = if i % 2 == 0 {
                "核对配置与环境变量后继续编码"
            } else {
                "执行测试并修复失败用例直到通过"
            };
            let (next, effects) = transition(
                state,
                Event::FinalReply {
                    text: text.into(),
                    todos: todos.clone(),
                    goal: GoalState::default(),
                    goal_mode: false,
                    goal_terminal: false,
                },
            );
            assert!(
                !matches!(effects.as_slice(), [Effect::Finish | Effect::CircuitBreak { .. }]),
                "第 {i} 轮不应结束"
            );
            state = next;
        }
        let done = todo_with(vec![("完成一件事", "completed")]);
        let (state, effects) = transition(
            state,
            Event::FinalReply {
                text: "全部完成".into(),
                todos: done,
                goal: GoalState::default(),
                goal_mode: false,
                goal_terminal: false,
            },
        );
        assert_eq!(state.phase, Phase::Completed);
        assert_eq!(effects, vec![Effect::Finish]);
    }

    #[test]
    fn finished_todos_yield_finish_and_revision_monotonic() {
        let mut state = AgentSessionState::new("s1", "task");
        let todos = todo_with(vec![("改代码", "completed")]);
        (state, _) = transition(state, Event::Start { todos: todos.clone(), goal: GoalState::default() });
        let rev = state.revision;
        let (state, effects) = transition(
            state,
            Event::FinalReply {
                text: "已完成".into(),
                todos,
                goal: GoalState::default(),
                goal_mode: false,
                goal_terminal: false,
            },
        );
        assert_eq!(state.phase, Phase::Completed);
        assert!(state.revision > rev);
        assert_eq!(effects, vec![Effect::Finish]);
    }

    #[test]
    fn goal_mode_keeps_continuing_until_goal_complete() {
        let mut state = AgentSessionState::new("s1", "goal");
        let goal = GoalState::start("修好全部测试", 256);
        (state, _) = transition(state, Event::Start { todos: TodoState::default(), goal: goal.clone() });
        let (state, effects) = transition(
            state,
            Event::FinalReply {
                text: "继续推进目标".into(),
                todos: TodoState::default(),
                goal: goal.clone(),
                goal_mode: true,
                goal_terminal: false,
            },
        );
        assert_eq!(state.phase, Phase::Running);
        assert!(matches!(effects.as_slice(), [Effect::Continue { goal_round: true, .. }]));

        let mut done = goal.clone();
        done.complete();
        let (state, effects) = transition(
            state,
            Event::FinalReply {
                text: "目标已达成".into(),
                todos: TodoState::default(),
                goal: done,
                goal_mode: true,
                goal_terminal: true,
            },
        );
        assert_eq!(state.phase, Phase::Completed);
        assert_eq!(effects, vec![Effect::Finish]);
    }

    #[test]
    fn stagnation_with_detects_repeated_tools_and_text_but_not_progress() {
        let sig = "exec_command:{\"command\":\"gh run view\"}";
        let text = "继续跟进 CI 发布流程状态";
        let todo_sig = "1:[in_progress]A|2:[pending]B";
        let mut recent: Vec<(&str, &str, &str)> = vec![(sig, text, todo_sig); 3];
        assert!(!is_stagnant_with(&recent, (sig, text, todo_sig)));
        recent.push((sig, text, todo_sig));
        assert!(is_stagnant_with(&recent, (sig, text, todo_sig)));
        assert!(!is_stagnant_with(&recent, ("read_file:{}", "读新文件", todo_sig)));
        assert!(!is_stagnant_with(&recent, (sig, text, "1:[completed]A|2:[in_progress]B")));
        let text_only: Vec<(&str, &str, &str)> = recent.iter().map(|h| ("", h.1, h.2)).collect();
        assert!(is_stagnant_with(&text_only, ("", text, todo_sig)));
        assert!(!is_stagnant_with(&text_only, ("", "读取 README 并修改托盘实现", todo_sig)));
    }

    #[test]
    fn repeated_tool_rounds_circuit_break() {
        let mut state = AgentSessionState::new("s1", "goal");
        let fp = Fingerprint {
            tool_sig: "exec_command:{\"command\":\"gh run view\"}".into(),
            text: "检查状态".into(),
            todo_sig: String::new(),
        };
        (state, _) = transition(
            state,
            Event::Start {
                todos: TodoState::default(),
                goal: GoalState::start("发布", 256),
            },
        );
        for _ in 0..9 {
            let (next, _) = transition(
                state,
                Event::ToolRound {
                    todos: TodoState::default(),
                    goal: GoalState::start("发布", 256),
                    fp: fp.clone(),
                },
            );
            state = next;
        }
        let (state, effects) = transition(
            state,
            Event::ToolRound {
                todos: TodoState::default(),
                goal: GoalState::start("发布", 256),
                fp,
            },
        );
        assert_eq!(state.phase, Phase::Blocked);
        assert!(matches!(effects.as_slice(), [Effect::CircuitBreak { .. }]));
    }
}
