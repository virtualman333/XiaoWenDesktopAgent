//! Agent 内置工具集（Windows only）。
//!
//! 工具调用一律走「先确认、后执行」：fullAccess 只是免确认开关，
//! 高危破坏性命令即使 fullAccess 开启也会被拦截。

use base64::Engine;
use serde_json::{Value, json};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Risk {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// OpenAI 兼容 tools schema（任务模式注入请求）。
pub fn tools_schema() -> Value {
    json!([
      {
        "type": "function",
        "function": {
          "name": "exec_command",
          "description": "在用户本机 Windows 上执行一条 PowerShell 命令，并返回标准输出/错误（UTF-8）。用于系统查询、诊断、运行脚本等；检索中文文本请用 Get-Content -Encoding UTF8 | Select-String。",
          "parameters": {
            "type": "object",
            "properties": {
              "command": { "type": "string", "description": "要执行的 PowerShell 命令" },
              "timeout_sec": { "type": "integer", "description": "超时秒数，默认 300，最大 600（长任务如编译请调大）" }
            },
            "required": ["command"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "read_file",
          "description": "读取本机文本文件（UTF-8），可指定起始行和行数；输出按整行截断并标明行范围，长文件建议用 limit=25~30 分段读取。",
          "parameters": {
            "type": "object",
            "properties": {
              "path": { "type": "string" },
              "offset": { "type": "integer", "description": "起始行号，从 1 开始" },
              "limit": { "type": "integer", "description": "最多读取行数，默认 60；长文件建议 25~30" }
            },
            "required": ["path"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "write_file",
          "description": "新建或整体覆盖本机文本文件（会自动创建父目录）。局部修改优先使用 edit_file。",
          "parameters": {
            "type": "object",
            "properties": { "path": { "type": "string" }, "content": { "type": "string" } },
            "required": ["path", "content"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "edit_file",
          "description": "对已存在的本机文本文件做精确字符串替换，保留原文件换行风格与其余内容；局部修改首选此工具。",
          "parameters": {
            "type": "object",
            "properties": {
              "path": { "type": "string" },
              "old_string": { "type": "string", "description": "要替换的原文，必须精确匹配；命中多处时补充上下文使其唯一，或设置 replace_all" },
              "new_string": { "type": "string", "description": "替换后的文本" },
              "replace_all": { "type": "boolean", "description": "是否替换全部命中，默认 false" }
            },
            "required": ["path", "old_string", "new_string"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "list_dir",
          "description": "列出本机目录内容（文件名、类型、大小）。",
          "parameters": {
            "type": "object",
            "properties": { "path": { "type": "string" } },
            "required": ["path"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "search_files",
          "description": "按文件名通配符递归搜索文件（最多返回 50 条）。",
          "parameters": {
            "type": "object",
            "properties": {
              "path": { "type": "string" },
              "pattern": { "type": "string", "description": "通配符，如 *.rs" }
            },
            "required": ["path", "pattern"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "get_system_info",
          "description": "获取当前系统信息：操作系统、计算机名、CPU 核数、工作目录、用户主目录、非空网卡 IPv4。",
          "parameters": { "type": "object", "properties": {} }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "screenshot",
          "description": "截取当前主屏幕，返回 PNG 图片（data URL），用于看图问答。",
          "parameters": { "type": "object", "properties": {} }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "todo_write",
          "description": "更新任务清单与执行计划。复杂任务开始前先列出 TODO 步骤，逐步把当前步骤标为 in_progress，完成后标为 completed。",
          "parameters": {
            "type": "object",
            "properties": {
              "plan": { "type": "string", "description": "简短的执行计划说明" },
              "todos": {
                "type": "array",
                "items": {
                  "type": "object",
                  "properties": {
                    "id": { "type": "string" },
                    "text": { "type": "string" },
                    "status": { "type": "string", "enum": ["pending", "in_progress", "completed"] }
                  },
                  "required": ["text"]
                }
              }
            },
            "required": ["todos"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "todo_read",
          "description": "读取当前任务清单，了解已完成与待办步骤。",
          "parameters": { "type": "object", "properties": {} }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "wait_for_wake",
          "description": "挂起当前任务，等待异步工作完成后被 wake_task 唤醒。适合等待后台编译、外部回调或人工处理；唤醒附带的文本会作为工具结果返回，随后继续执行后续步骤。",
          "parameters": {
            "type": "object",
            "properties": {
              "reason": { "type": "string", "description": "说明正在等待的异步工作" },
              "timeout_sec": { "type": "integer", "description": "最长等待秒数，默认 600，最大 3600" }
            },
            "required": ["reason"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "schedule_task",
          "description": "编排本机定时任务：创建一次性、每日、每周或间隔任务，到点后自动把指令交给 Agent 执行；也支持列出、启停与取消任务。",
          "parameters": {
            "type": "object",
            "properties": {
              "action": { "type": "string", "enum": ["create", "list", "toggle", "cancel"] },
              "title": { "type": "string", "description": "任务标题" },
              "prompt": { "type": "string", "description": "到点交给 Agent 执行的完整指令" },
              "kind": { "type": "string", "enum": ["once", "daily", "weekly", "interval"] },
              "date": { "type": "string", "description": "一次性任务日期 YYYY-MM-DD（本地时间）" },
              "time": { "type": "string", "description": "本地时间 HH:MM" },
              "weekdays": { "type": "array", "items": { "type": "integer" }, "description": "每周任务的星期，1=周一 .. 7=周日" },
              "interval_min": { "type": "integer", "description": "间隔分钟数，1..10080" },
              "id": { "type": "string", "description": "toggle 或 cancel 的目标任务 id" },
              "enabled": { "type": "boolean", "description": "toggle 的目标状态，省略则取反" }
            },
            "required": ["action"]
          }
        }
      },
      {
        "type": "function",
        "function": {
          "name": "goal_update",
          "description": "在目标模式下读取或结束当前持久目标：只有收集到目标全部达成的证据后才调用 complete；同一阻塞条件连续 3 轮才可调用 blocked。",
          "parameters": {
            "type": "object",
            "properties": {
              "action": { "type": "string", "enum": ["status", "complete", "blocked"], "description": "status=读取目标状态；complete=目标已达成；blocked=报告具体阻塞条件" },
              "reason": { "type": "string", "description": "action=blocked 时必填，说明具体阻塞条件" }
            },
            "required": ["action"]
          }
        }
      }
    ])
}

/// 高风险破坏性命令特征与别名：命中后始终需显式确认。
const HIGH_RISK_PHRASES: [&str; 11] = [
    "format ", "diskpart", "remove-item", "reg delete", "stop-process", "taskkill",
    "shutdown", "restart-computer", "bcdedit", "clear-disk", "clear-content",
];
const HIGH_RISK_TOKENS: [&str; 9] = [
    "ri", "rm", "rmdir", "rd", "del", "erase", "format-volume", "takeown", "icacls",
];

pub fn is_high_risk_command(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    if HIGH_RISK_PHRASES.iter().any(|p| lower.contains(p)) {
        return true;
    }
    let first = lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .find(|s| !s.is_empty())
        .unwrap_or("");
    HIGH_RISK_TOKENS.contains(&first)
}

pub fn classify_risk(name: &str, args: &Value) -> Risk {
    match name {
        "get_system_info" | "list_dir" | "read_file" | "search_files" | "screenshot"
        | "todo_write" | "todo_read" | "goal_update" | "schedule_task" | "wait_for_wake"
        | "load_skill" => Risk::Low,
        "write_file" | "edit_file" => Risk::Medium,
        name if crate::core::mcp::is_mcp_tool(name) => Risk::Medium,
        "exec_command" => {
            let cmd = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
            if is_high_risk_command(cmd) {
                Risk::High
            } else {
                Risk::Medium
            }
        }
        _ => Risk::High,
    }
}

/// 工具确认卡片上的一句话摘要。
pub fn summarize(name: &str, args: &Value) -> String {
    match name {
        "exec_command" => args
            .get("command")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .chars()
            .take(160)
            .collect(),
        "read_file" | "write_file" | "edit_file" | "list_dir" => args
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        "search_files" => format!(
            "{} 中搜索 {}",
            args.get("path").and_then(|v| v.as_str()).unwrap_or("."),
            args.get("pattern").and_then(|v| v.as_str()).unwrap_or("*")
        ),
        "goal_update" => args
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("status")
            .to_string(),
        "schedule_task" => args
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("list")
            .to_string(),
        "wait_for_wake" => args
            .get("reason")
            .and_then(|v| v.as_str())
            .unwrap_or("等待异步唤醒")
            .chars()
            .take(120)
            .collect(),
        "load_skill" => args
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        name if crate::core::mcp::is_mcp_tool(name) => name.to_string(),
        _ => String::new(),
    }
}

/// 执行工具；权限确认由 Agent 循环负责，高风险命令始终需要显式确认。
pub async fn execute_tool(name: &str, args: &Value, _full_access: bool) -> Result<String, String> {
    execute_tool_with_dirs(name, args, &[]).await
}

/// 带工作空间绑定目录执行工具（相对路径优先以绑定目录为基准）。
pub async fn execute_tool_with_dirs(
    name: &str,
    args: &Value,
    dirs: &[String],
) -> Result<String, String> {
    match name {
        "exec_command" => exec_command_with_dirs(args, dirs).await,
        "read_file" => read_file_with_dirs(args, dirs),
        "write_file" => write_file_with_dirs(args, dirs),
        "edit_file" => edit_file_with_dirs(args, dirs),
        "list_dir" => list_dir_with_dirs(args, dirs),
        "search_files" => search_files_with_dirs(args, dirs),
        "get_system_info" => get_system_info(),
        "screenshot" => screenshot_data_url(),
        "todo_write" => {
            let mut state = crate::core::todo::load();
            crate::core::todo::apply_write(&mut state, args)?;
            crate::core::todo::save(&state)?;
            Ok(format!("已更新 {} 个 TODO 步骤", state.items.len()))
        }
        "todo_read" => {
            let state = crate::core::todo::load();
            Ok(serde_json::to_string_pretty(&state).unwrap_or_default())
        }
        "schedule_task" => crate::core::schedule::apply_action(args),
        "goal_update" => {
            let mut goal = crate::core::goal::load();
            let action = str_arg(args, "action")?;
            match action.as_str() {
                "status" => Ok(serde_json::to_string_pretty(&goal).unwrap_or_default()),
                "complete" => {
                    goal.complete();
                    crate::core::goal::save(&goal)?;
                    Ok("目标已标记完成".into())
                }
                "blocked" => {
                    let reason = str_arg(args, "reason")?;
                    goal.report_blocked(&reason)?;
                    crate::core::goal::save(&goal)?;
                    Ok("已记录阻塞条件".into())
                }
                _ => Err(format!("未知 goal_update action：{action}")),
            }
        }
        _ => Err(format!("未知工具：{name}")),
    }
}

fn str_arg(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("缺少参数：{key}"))
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let head: String = text.chars().take(max).collect();
        format!("{head}\n…（输出已截断，共 {} 字符）", text.chars().count())
    }
}

async fn exec_command_with_dirs(args: &Value, dirs: &[String]) -> Result<String, String> {
    let command = str_arg(args, "command")?;
    let mut cmd = Command::new("powershell");
    // 中文 Windows 的 PowerShell 5.1 默认按 GBK/OEM 写管道，Select-String 等命令输出会变乱码；
    // 强制 stdout/stderr 使用 UTF-8，与 Rust 侧 from_utf8_lossy 对齐
    let ps_command = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8; {command}"
    );
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", &ps_command]);
    // 不弹出黑色控制台窗口
    #[cfg(windows)]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    if let Some(base) = dirs.first() {
        cmd.current_dir(base);
    }
    let timeout_sec = args
        .get("timeout_sec")
        .and_then(|v| v.as_u64())
        .unwrap_or(300)
        .clamp(1, 600);
    let out = tokio::time::timeout(Duration::from_secs(timeout_sec), cmd.output())
    .await
    .map_err(|_| format!("命令执行超时（{timeout_sec} 秒）"))?
    .map_err(|e| format!("启动 PowerShell 失败：{e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !stderr.trim().is_empty() {
        text.push_str("\n[stderr]\n");
        text.push_str(&stderr);
    }
    if !out.status.success() {
        text.push_str(&format!("\n[exit code: {}]", out.status.code().unwrap_or(-1)));
    }
    Ok(truncate(text.trim(), 4000))
}

fn resolve_path_with_dirs(raw: &str, dirs: &[String]) -> Result<PathBuf, String> {
    let p = Path::new(raw);
    if p.is_absolute() {
        return Ok(p.to_path_buf());
    }
    if let Some(base) = dirs.first() {
        return Ok(PathBuf::from(base).join(p));
    }
    let home = crate::core::config::home_dir().unwrap_or_else(|| PathBuf::from("."));
    Ok(home.join(p))
}

fn read_file_with_dirs(args: &Value, dirs: &[String]) -> Result<String, String> {
    let path = resolve_path_with_dirs(&str_arg(args, "path")?, dirs)?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("读取失败：{e}"))?;
    let lines: Vec<&str> = text.lines().collect();
    let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(60).clamp(1, 500) as usize;
    let (body, shown, picked_len) = render_line_range(&lines, offset, limit, 6000);
    let head = format!("[第 {offset}–{} 行，本文件共 {} 行]", offset + shown.saturating_sub(1), lines.len());
    let tail = if shown < picked_len {
        format!(
            "\n…[输出超长，已按整行截断；本次显示前 {shown} 行，还有 {} 行未显示，请用 offset={} 继续读取]",
            picked_len - shown,
            offset + shown
        )
    } else {
        String::new()
    };
    Ok(format!("{head}\n{body}{tail}"))
}

/// 按整行输出预算构建行文本，绝不把最后一行从中间截断。
/// 返回 (正文, 实际输出行数, 本次请求行数)。
fn render_line_range(lines: &[&str], offset: usize, limit: usize, max_chars: usize) -> (String, usize, usize) {
    let picked: Vec<(usize, &str)> = lines
        .iter()
        .enumerate()
        .skip(offset.saturating_sub(1))
        .take(limit)
        .map(|(i, l)| (offset + i, *l))
        .collect();
    let mut out = String::new();
    let mut used = 0usize;
    let mut shown = 0usize;
    for (no, line) in picked.iter() {
        let entry = format!("{no}: {line}");
        let entry_len = entry.chars().count();
        if shown > 0 && used + entry_len + 1 > max_chars {
            break;
        }
        if shown > 0 {
            out.push('\n');
            used += 1;
        }
        if used + entry_len > max_chars {
            let head: String = entry.chars().take(max_chars.saturating_sub(used)).collect();
            out.push_str(&head);
            out.push_str("…[单行过长已截断]");
            shown += 1;
            break;
        }
        out.push_str(&entry);
        used += entry_len;
        shown += 1;
    }
    (out, shown, picked.len())
}

fn write_file_with_dirs(args: &Value, dirs: &[String]) -> Result<String, String> {
    let path = resolve_path_with_dirs(&str_arg(args, "path")?, dirs)?;
    let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
    atomic_write(&path, content)?;
    Ok(format!("已写入 {}（{} 字符）", path.display(), content.chars().count()))
}

/// 精确字符串替换：未命中或多义命中直接报错，绝不猜测修改位置。
fn edit_file_with_dirs(args: &Value, dirs: &[String]) -> Result<String, String> {
    let path = resolve_path_with_dirs(&str_arg(args, "path")?, dirs)?;
    let old = args
        .get("old_string")
        .and_then(|v| v.as_str())
        .ok_or("缺少参数：old_string")?;
    let new = args
        .get("new_string")
        .and_then(|v| v.as_str())
        .ok_or("缺少参数：new_string")?;
    if old.is_empty() {
        return Err("old_string 不能为空".into());
    }
    if old == new {
        return Err("old_string 与 new_string 相同，无需修改".into());
    }
    let replace_all = args
        .get("replace_all")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("读取失败：{e}"))?;
    // 匹配串统一按 \n 规范化后还原为原文件换行风格，避免 CRLF 文件失配或整文件换行被改写
    let crlf = raw.contains("\r\n");
    let old_pat = normalize_newlines(old, crlf);
    let new_text = normalize_newlines(new, crlf);
    let hits = raw.matches(&old_pat).count();
    if hits == 0 {
        return Err(format!(
            "未找到要替换的原文（{} 字符）；请先用 read_file 核对精确内容",
            old.chars().count()
        ));
    }
    if !replace_all && hits > 1 {
        return Err(format!(
            "原文命中 {hits} 处，请补充上下文使其唯一，或设置 replace_all=true"
        ));
    }
    let updated = if replace_all {
        raw.replace(&old_pat, &new_text)
    } else {
        raw.replacen(&old_pat, &new_text, 1)
    };
    atomic_write(&path, &updated)?;
    Ok(format!(
        "已替换 {hits} 处（{} → {} 字符）",
        raw.chars().count(),
        updated.chars().count()
    ))
}

fn normalize_newlines(text: &str, crlf: bool) -> String {
    let lf = text.replace("\r\n", "\n");
    if crlf { lf.replace('\n', "\r\n") } else { lf }
}

/// 同目录临时文件 + rename，避免写入中断留下半截文件。
fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.xiaowen-{}.tmp", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, content) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("写入失败：{e}"));
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换文件失败：{e}"));
    }
    Ok(())
}

fn list_dir_with_dirs(args: &Value, dirs: &[String]) -> Result<String, String> {
    let path = resolve_path_with_dirs(&str_arg(args, "path")?, dirs)?;
    let mut lines = Vec::new();
    for entry in std::fs::read_dir(&path).map_err(|e| format!("列目录失败：{e}"))? {
        let e = entry.map_err(|e| e.to_string())?;
        let meta = e.metadata().map_err(|e| e.to_string())?;
        let kind = if meta.is_dir() { "DIR " } else { "FILE" };
        lines.push(format!("{kind} {:>10}  {}", meta.len(), e.file_name().to_string_lossy()));
    }
    lines.sort();
    Ok(truncate(&lines.join("\n"), 4000))
}

fn search_files_with_dirs(args: &Value, dirs: &[String]) -> Result<String, String> {
    let root = resolve_path_with_dirs(&str_arg(args, "path")?, dirs)?;
    let pattern = str_arg(args, "pattern")?;
    let mut out = Vec::new();
    fn walk(dir: &Path, pattern: &str, out: &mut Vec<String>) {
        if out.len() >= 50 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            if out.len() >= 50 {
                break;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if matches_glob(&name, pattern) {
                out.push(e.path().display().to_string());
            }
            if e.path().is_dir() && !name.starts_with('.') {
                walk(&e.path(), pattern, out);
            }
        }
    }
    walk(&root, &pattern, &mut out);
    if out.is_empty() {
        Ok("没有匹配的文件".into())
    } else {
        Ok(out.join("\n"))
    }
}

fn matches_glob(name: &str, pattern: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    if let Some(rest) = p.strip_prefix('*').and_then(|s| s.strip_suffix('*')) {
        n.contains(rest)
    } else if let Some(rest) = p.strip_prefix('*') {
        n.ends_with(rest)
    } else if let Some(rest) = p.strip_suffix('*') {
        n.starts_with(rest)
    } else {
        n == p
    }
}

fn get_system_info() -> Result<String, String> {
    let home = crate::core::config::home_dir().unwrap_or_default();
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut info = format!(
        "OS: {} {}\nCPU cores: {}\nUser profile: {}\nCWD: {}\nIPv4: ",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        home.display(),
        cwd.display()
    );
    if let Ok(out) = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "(Get-NetIPAddress -AddressFamily IPv4 | Where-Object {$_.IPAddress -ne '127.0.0.1'} | Select-Object -ExpandProperty IPAddress) -join ', '"])
        .output()
    {
        info.push_str(String::from_utf8_lossy(&out.stdout).trim());
    }
    Ok(info)
}

/// Win32 GDI 截取主屏幕并编码 PNG data URL。
#[cfg(target_os = "windows")]
fn screenshot_data_url() -> Result<String, String> {
    use windows::Win32::Graphics::Gdi::{
        BITMAPINFOHEADER, BI_RGB, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
        DeleteDC, DeleteObject, DIB_RGB_COLORS, GetDC, GetDIBits, ReleaseDC, SRCCOPY,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};

    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        let hdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = windows::Win32::Graphics::Gdi::SelectObject(mdc, bmp.into());
        BitBlt(mdc, 0, 0, w, h, Some(hdc), 0, 0, SRCCOPY)
            .map_err(|e| format!("截屏失败：{e}"))?;
        let mut bi = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // 顶向下
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let rows = GetDIBits(
            mdc,
            bmp,
            0,
            h as u32,
            Some(buf.as_mut_ptr().cast()),
            &mut windows::Win32::Graphics::Gdi::BITMAPINFO {
                bmiHeader: bi,
                bmiColors: [Default::default()],
            },
            DIB_RGB_COLORS,
        );
        let _ = &mut bi;
        windows::Win32::Graphics::Gdi::SelectObject(mdc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mdc);
        ReleaseDC(None, hdc);
        if rows == 0 {
            return Err("GetDIBits 读取屏幕像素失败".into());
        }
        for px in buf.as_chunks_mut::<4>().0 {
            px.swap(0, 2); // BGRA -> RGBA
            px[3] = 255;
        }
        let rgba = image::RgbaImage::from_raw(w as u32, h as u32, buf)
            .ok_or("构造图片失败")?;
        let mut cursor = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(rgba)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(cursor.into_inner());
        Ok(format!("data:image/png;base64,{b64}"))
    }
}

#[cfg(not(target_os = "windows"))]
fn screenshot_data_url() -> Result<String, String> {
    Err("截图仅支持 Windows".into())
}

/// 按需加载技能指令的工具声明（受 agentUseSkills 开关控制）。
pub fn skill_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "load_skill",
            "description": "读取某个技能的完整指令（SKILL.md）。先根据系统提示中的技能清单判断适用性，再调用本工具读取并按其要求执行。",
            "parameters": {
                "type": "object",
                "properties": { "id": { "type": "string", "description": "技能 id" } },
                "required": ["id"]
            }
        }
    })
}

/// 聚合内置工具、技能工具与当前工作空间的 MCP 工具定义。
pub fn all_definitions(
    include_skill: bool,
    mcp_defs: &[(String, crate::core::mcp::McpToolInfo)],
) -> Value {
    let mut list = match tools_schema() {
        Value::Array(arr) => arr,
        _ => Vec::new(),
    };
    if include_skill {
        list.push(skill_definition());
    }
    for (server_id, tool) in mcp_defs {
        list.push(crate::core::mcp::function_definition(server_id, tool));
    }
    Value::Array(list)
}

/// 统一执行入口：按工具名前缀分发到技能、MCP 或内置工具。
pub async fn execute_any(
    name: &str,
    args: &Value,
    dirs: &[String],
    session_id: &str,
    skill_ctx: &crate::core::skill::SkillContext,
    mcp: &crate::core::mcp::McpManager,
) -> Result<String, String> {
    if name == "goal_update" {
        let mut goal = crate::core::goal::load_for(session_id);
        match args.get("action").and_then(|v| v.as_str()).unwrap_or("") {
            "status" => return Ok(serde_json::to_string_pretty(&goal).unwrap_or_default()),
            "complete" => {
                goal.complete();
                crate::core::goal::save_for(session_id, &goal)?;
                return Ok("目标已标记完成".into());
            }
            "blocked" => {
                let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("").trim();
                goal.report_blocked(reason)?;
                crate::core::goal::save_for(session_id, &goal)?;
                return Ok("已记录阻塞条件".into());
            }
            other => return Err(format!("未知 goal_update action：{other}")),
        }
    }
    if name == "todo_write" || name == "todo_read" {
        let mut state = crate::core::todo::load_for(session_id);
        if name == "todo_write" {
            crate::core::todo::apply_write(&mut state, args)?;
            crate::core::todo::save_for(session_id, &state)?;
            return Ok(format!("已更新 {} 个 TODO 步骤", state.items.len()));
        }
        return Ok(serde_json::to_string_pretty(&state).unwrap_or_default());
    }
    if name == "load_skill" {
        let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
        if id.is_empty() {
            return Err("缺少参数：id".into());
        }
        return crate::core::skill::load_skill(skill_ctx, id)
            .ok_or_else(|| format!("技能不存在或已被禁用：{id}"));
    }
    if crate::core::mcp::is_mcp_tool(name) {
        let (server_id, original_name) = mcp
            .find_tool(name)
            .await
            .ok_or_else(|| format!("MCP 工具不存在或未连接：{name}"))?;
        return mcp.call(&server_id, &original_name, args.clone()).await;
    }
    execute_tool_with_dirs(name, args, dirs).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_tool_risk() {
        assert_eq!(classify_risk("read_file", &json!({"path":"a.txt"})), Risk::Low);
        assert_eq!(classify_risk("exec_command", &json!({"command":"ipconfig"})), Risk::Medium);
        assert_eq!(
            classify_risk("exec_command", &json!({"command":"Remove-Item -Recurse C:\\"})),
            Risk::High
        );
        assert_eq!(classify_risk("exec_command", &json!({"command":"ri -Recurse ."})), Risk::High);
        assert_eq!(classify_risk("exec_command", &json!({"command":"del /S /Q *.log"})), Risk::High);
        assert_eq!(classify_risk("exec_command", &json!({"command":"ipconfig"})), Risk::Medium);
        assert_eq!(classify_risk("exec_command", &json!({"command":"Get-ChildItem model"})), Risk::Medium);
        assert_eq!(classify_risk("write_file", &json!({"path":"a"})), Risk::Medium);
        assert_eq!(classify_risk("edit_file", &json!({"path":"a"})), Risk::Medium);
        assert_eq!(classify_risk("goal_update", &json!({"action":"complete"})), Risk::Low);
        assert_eq!(classify_risk("schedule_task", &json!({"action":"create"})), Risk::Low);
        assert_eq!(classify_risk("wait_for_wake", &json!({"reason":"等待编译"})), Risk::Low);
    }

    #[test]
    fn matches_simple_globs() {
        assert!(matches_glob("main.rs", "*.rs"));
        assert!(matches_glob("Cargo.lock", "Cargo*"));
        assert!(matches_glob("test_config.json", "*config*"));
        assert!(!matches_glob("main.rs", "*.toml"));
    }

    #[tokio::test]
    async fn exec_command_and_system_info_work() {
        let out = execute_tool("exec_command", &json!({"command":"Write-Output 'agent-ok'"}), true)
            .await
            .unwrap();
        assert!(out.contains("agent-ok"), "unexpected output: {out}");
        let info = execute_tool("get_system_info", &json!({}), true).await.unwrap();
        assert!(info.contains("OS: windows"));
        let zh = execute_tool("exec_command", &json!({"command":"Write-Output '中文注释正常'"}), true)
            .await
            .unwrap();
        assert!(zh.contains("中文注释正常"), "中文输出乱码：{zh}");
    }

    #[test]
    fn read_file_range_truncates_whole_lines_and_reports_offset() {
        let lines: Vec<&str> = (1..=100).map(|_| "中文注释行，长度适中 abcdefghij").collect();
        let (body, shown, picked) = render_line_range(&lines, 1, 60, 200);
        assert!(shown > 0 && shown < picked);
        assert_eq!(body.lines().next().unwrap(), "1: 中文注释行，长度适中 abcdefghij");
        assert!(body.lines().all(|l| l.ends_with("abcdefghij")), "整行被截断：{body}");
    }

    #[tokio::test]
    async fn edit_file_replaces_exact_text_and_preserves_newlines() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join(".qa-config")
            .join("tmp")
            .join(format!("edit-file-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let dirs = vec![root.to_string_lossy().into_owned()];

        execute_tool_with_dirs(
            "write_file",
            &json!({"path": "a.txt", "content": "foo\nbaz\nfoo\n"}),
            &dirs,
        )
        .await
        .unwrap();

        // 多义命中必须报错
        let err = execute_tool_with_dirs(
            "edit_file",
            &json!({"path": "a.txt", "old_string": "foo", "new_string": "bar"}),
            &dirs,
        )
        .await
        .unwrap_err();
        assert!(err.contains("命中 2 处"), "unexpected error: {err}");

        // 补充上下文后唯一命中
        execute_tool_with_dirs(
            "edit_file",
            &json!({"path": "a.txt", "old_string": "baz\nfoo", "new_string": "baz\nbar"}),
            &dirs,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "foo\nbaz\nbar\n");

        // replace_all 替换全部命中
        execute_tool_with_dirs(
            "edit_file",
            &json!({"path": "a.txt", "old_string": "foo", "new_string": "qux", "replace_all": true}),
            &dirs,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "qux\nbaz\nbar\n");

        // 未命中、相同文本、空原文均 fast-fail
        assert!(execute_tool_with_dirs(
            "edit_file",
            &json!({"path": "a.txt", "old_string": "missing", "new_string": "x"}),
            &dirs,
        ).await.unwrap_err().contains("未找到"));
        assert!(execute_tool_with_dirs(
            "edit_file",
            &json!({"path": "a.txt", "old_string": "qux", "new_string": "qux"}),
            &dirs,
        ).await.unwrap_err().contains("无需修改"));
        assert!(execute_tool_with_dirs(
            "edit_file",
            &json!({"path": "a.txt", "old_string": "", "new_string": "x"}),
            &dirs,
        ).await.unwrap_err().contains("不能为空"));

        // CRLF 文件接受 LF 匹配串并保持 CRLF 换行风格
        std::fs::write(root.join("win.txt"), "x\r\ny\r\n").unwrap();
        execute_tool_with_dirs(
            "edit_file",
            &json!({"path": "win.txt", "old_string": "x\ny", "new_string": "a\nb"}),
            &dirs,
        )
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(root.join("win.txt")).unwrap(), "a\r\nb\r\n");

        // 无临时文件残留
        let leftovers: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tools_schema_contains_core_tools() {
        let s = tools_schema().to_string();
        for name in ["exec_command", "read_file", "write_file", "edit_file", "list_dir", "search_files", "get_system_info", "screenshot", "goal_update", "schedule_task", "wait_for_wake"] {
            assert!(s.contains(name), "missing tool {name}");
        }
    }
}
