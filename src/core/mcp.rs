//! MCP（stdio）客户端与三层作用域配置发现。
//!
//! 用户级来自 config.json.mcpServers，项目级来自已信任工作目录 `.xiaowen/mcp.json`。
//! 协议仅用 tokio::process + serde_json 实现 JSON-RPC 2.0，零额外依赖。

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::core::skill::Scope;

pub const MAX_SERVERS: usize = 5;
pub const MAX_TOOLS_PER_SERVER: usize = 32;
pub const START_TIMEOUT: Duration = Duration::from_secs(10);
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);

fn default_true() -> bool { true }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub scope: Option<Scope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolInfo {
    pub name: String,
    pub public_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerInfo {
    pub id: String,
    pub name: String,
    pub scope: Option<Scope>,
    pub connected: bool,
    pub tool_count: usize,
    pub error: Option<String>,
}

/// 展开 env 中的 `${VAR}` 为进程环境变量；未定义时保留空串。
pub fn expand_env(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find('}') {
            let key = &after[..end];
            out.push_str(&std::env::var(key).unwrap_or_default());
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

fn parse_server_array(v: Option<&Value>, scope: Scope, warnings: &mut Vec<String>) -> Vec<McpServerConfig> {
    let Some(arr) = v.and_then(|x| x.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in arr {
        let Ok(mut cfg) = serde_json::from_value::<McpServerConfig>(item.clone()) else {
            warnings.push("MCP server 配置缺少 id 或 command".into());
            continue;
        };
        if cfg.id.is_empty() || cfg.command.trim().is_empty() {
            warnings.push("MCP server 配置缺少 id 或 command".into());
            continue;
        }
        cfg.scope = Some(scope);
        if scope == Scope::Project {
            let leaked = cfg.env.values().any(|v| {
                !v.contains("${")
                    && (v.len() >= 24 || v.starts_with("sk-") || v.starts_with("ghp_") || v.starts_with("github_pat_"))
            });
            if leaked {
                warnings.push(format!("项目级 MCP server「{}」疑似明文密钥，请使用 ${{VAR}} 环境变量引用，已跳过", cfg.id));
                continue;
            }
        }
        for val in cfg.env.values_mut() {
            *val = expand_env(val);
        }
        out.push(cfg);
    }
    out
}

/// 三层配置发现：用户级 config.json + 已信任工作目录 .xiaowen/mcp.json，同名项目级覆盖。
pub fn discover(
    user_cfg: &Value,
    workspace_dirs: &[PathBuf],
    trusted_dirs: &HashSet<PathBuf>,
    disabled: &HashSet<String>,
) -> (Vec<McpServerConfig>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut merged: HashMap<String, McpServerConfig> = HashMap::new();
    for cfg in parse_server_array(user_cfg.get("mcpServers"), Scope::User, &mut warnings) {
        merged.insert(cfg.id.clone(), cfg);
    }
    for dir in workspace_dirs {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        if !trusted_dirs.contains(&dir) {
            continue;
        }
        let file = dir.join(".xiaowen").join("mcp.json");
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let Ok(doc) = serde_json::from_str::<Value>(&text) else {
            warnings.push(format!("MCP 配置解析失败：{}", file.display()));
            continue;
        };
        let arr = doc
            .get("mcpServers")
            .cloned()
            .or_else(|| doc.as_array().map(|a| Value::Array(a.clone())));
        for cfg in parse_server_array(arr.as_ref(), Scope::Project, &mut warnings) {
            merged.insert(cfg.id.clone(), cfg);
        }
    }
    let mut list: Vec<McpServerConfig> = merged
        .into_values()
        .filter(|c| c.enabled && !disabled.contains(&c.id))
        .collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list.truncate(MAX_SERVERS);
    (list, warnings)
}

pub fn public_tool_name(server_id: &str, tool: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .take(48)
            .collect()
    };
    format!("mcp__{}__{}", clean(server_id), clean(tool))
}

pub fn function_definition(server_id: &str, tool: &McpToolInfo) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.public_name,
            "description": format!("[MCP:{server_id}] {}", tool.description),
            "parameters": if tool.input_schema.is_null() { json!({"type":"object","properties":{}}) } else { tool.input_schema.clone() }
        }
    })
}

/// 解析 tools/list 响应中的工具数组。
pub fn parse_tools_list(response: &Value) -> Vec<McpToolInfo> {
    let Some(arr) = response.pointer("/result/tools").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|t| {
            let name = t.get("name")?.as_str()?.to_string();
            if name.is_empty() { return None; }
            Some(McpToolInfo {
                public_name: public_tool_name("", &name),
                name,
                description: t.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                input_schema: t.get("inputSchema").cloned().unwrap_or(Value::Null),
            })
        })
        .take(MAX_TOOLS_PER_SERVER)
        .collect()
}

/// 解析 tools/call 响应中的文本内容。
pub fn parse_tool_result(response: &Value) -> Result<String, String> {
    if let Some(err) = response.get("error") {
        return Err(err.to_string());
    }
    let content = response
        .pointer("/result/content")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "MCP 工具响应缺少 content".to_string())?;
    let mut parts = Vec::new();
    for item in content {
        if item.get("type").and_then(|v| v.as_str()) == Some("text")
            && let Some(text) = item.get("text").and_then(|v| v.as_str())
        {
            parts.push(text.to_string());
        }
    }
    if parts.is_empty() {
        return Err("MCP 工具未返回文本内容".into());
    }
    let out = parts.join("\n");
    if response.pointer("/result/isError").and_then(|v| v.as_bool()) == Some(true) {
        return Err(out);
    }
    Ok(out)
}

struct Io {
    stdin: Mutex<ChildStdin>,
    stdout: Mutex<ChildStdout>,
    next_id: AtomicU64,
}

impl Io {
    async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let mut line = serde_json::to_string(&msg).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(line.as_bytes()).await.map_err(|e| format!("MCP 写入失败：{e}"))?;
        stdin.flush().await.map_err(|e| e.to_string())?;
        drop(stdin);

        let mut stdout = self.stdout.lock().await;
        let mut reader = BufReader::new(&mut *stdout);
        tokio::time::timeout(timeout, async {
            loop {
                let mut buf = String::new();
                let n = reader.read_line(&mut buf).await.map_err(|e| format!("MCP 读取失败：{e}"))?;
                if n == 0 {
                    return Err("MCP 进程已退出".into());
                }
                let Ok(resp) = serde_json::from_str::<Value>(buf.trim()) else { continue };
                if resp.get("id").and_then(|v| v.as_u64()) == Some(id) {
                    return Ok(resp);
                }
            }
        })
        .await
        .map_err(|_| format!("MCP 请求超时（{} 秒）", timeout.as_secs()))?
    }

    async fn notify(&self, method: &str) -> Result<(), String> {
        let msg = json!({ "jsonrpc": "2.0", "method": method });
        let mut line = serde_json::to_string(&msg).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(line.as_bytes()).await.map_err(|e| e.to_string())?;
        stdin.flush().await.map_err(|e| e.to_string())
    }
}

/// 一个已连接的 stdio MCP server。
pub struct McpClient {
    pub config: McpServerConfig,
    pub tools: Vec<McpToolInfo>,
    child: Mutex<Child>,
    io: Io,
}

impl McpClient {
    pub async fn connect(config: McpServerConfig) -> Result<Self, String> {
        let mut cmd = Command::new(&config.command);
        cmd.args(&config.args)
            .envs(&config.env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        let mut child = cmd.spawn().map_err(|e| format!("启动 MCP server「{}」失败：{e}", config.id))?;
        let stdin = child.stdin.take().ok_or("MCP stdin 不可用")?;
        let stdout = child.stdout.take().ok_or("MCP stdout 不可用")?;
        let io = Io { stdin: Mutex::new(stdin), stdout: Mutex::new(stdout), next_id: AtomicU64::new(1) };
        let init = json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "xiaowen-assistant", "version": env!("CARGO_PKG_VERSION") }
        });
        let resp = io.request("initialize", init, START_TIMEOUT).await?;
        if resp.get("error").is_some() {
            return Err(format!("MCP initialize 失败：{}", resp["error"]));
        }
        io.notify("notifications/initialized").await?;
        let listed = io.request("tools/list", json!({}), START_TIMEOUT).await?;
        if listed.get("error").is_some() {
            return Err(format!("MCP tools/list 失败：{}", listed["error"]));
        }
        let sid = config.id.clone();
        let tools = parse_tools_list(&listed)
            .into_iter()
            .map(|mut t| {
                t.public_name = public_tool_name(&sid, &t.name);
                t
            })
            .collect();
        Ok(Self { config, tools, child: Mutex::new(child), io })
    }

    pub async fn call(&self, tool_name: &str, args: Value) -> Result<String, String> {
        let resp = self
            .io
            .request("tools/call", json!({ "name": tool_name, "arguments": args }), CALL_TIMEOUT)
            .await?;
        parse_tool_result(&resp)
    }

    pub async fn shutdown(&self) {
        let mut child = self.child.lock().await;
        let _ = child.start_kill();
        let _ = child.wait().await;
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        if let Ok(mut child) = self.child.try_lock() {
            let _ = child.start_kill();
        }
    }
}

/// 管理当前工作空间的 MCP 客户端；切换空间时整体重建。
#[derive(Default)]
pub struct McpManager {
    clients: Mutex<Vec<McpClient>>,
    errors: Mutex<Vec<(String, String)>>,
    pub active_dirs: Mutex<Vec<PathBuf>>,
    initialized: AtomicBool,
}

impl McpManager {
    pub async fn reload(
        &self,
        user_cfg: &Value,
        workspace_dirs: &[PathBuf],
        trusted_dirs: &HashSet<PathBuf>,
        disabled: &HashSet<String>,
    ) -> Vec<String> {
        let dirs_changed = *self.active_dirs.lock().await != workspace_dirs.to_vec();
        if self.initialized.load(Ordering::Relaxed) && !dirs_changed {
            return Vec::new();
        }
        // 先停掉旧空间的全部子进程，防止跨空间泄漏
        let old: Vec<McpClient> = self.clients.lock().await.drain(..).collect();
        for client in &old {
            client.shutdown().await;
        }
        let (configs, warnings) = discover(user_cfg, workspace_dirs, trusted_dirs, disabled);
        let mut clients = Vec::new();
        let mut errors = Vec::new();
        for cfg in configs {
            let id = cfg.id.clone();
            match McpClient::connect(cfg).await {
                Ok(c) => clients.push(c),
                Err(e) => errors.push((id, e)),
            }
        }
        *self.errors.lock().await = errors;
        *self.active_dirs.lock().await = workspace_dirs.to_vec();
        self.initialized.store(true, Ordering::Relaxed);
        warnings
    }

    pub fn invalidate(&self) {
        self.initialized.store(false, Ordering::Relaxed);
    }

    pub async fn definitions(&self) -> Vec<(String, McpToolInfo)> {
        let clients = self.clients.lock().await;
        clients
            .iter()
            .flat_map(|c| c.tools.iter().map(move |t| (c.config.id.clone(), t.clone())))
            .collect()
    }

    pub async fn info(&self) -> Vec<McpServerInfo> {
        let clients = self.clients.lock().await;
        let errors = self.errors.lock().await;
        let mut out: Vec<McpServerInfo> = clients
            .iter()
            .map(|c| McpServerInfo {
                id: c.config.id.clone(),
                name: if c.config.name.is_empty() { c.config.id.clone() } else { c.config.name.clone() },
                scope: c.config.scope,
                connected: true,
                tool_count: c.tools.len(),
                error: None,
            })
            .collect();
        for (id, err) in errors.iter() {
            out.push(McpServerInfo {
                id: id.clone(),
                name: id.clone(),
                scope: None,
                connected: false,
                tool_count: 0,
                error: Some(err.clone()),
            });
        }
        out
    }

    pub async fn find_tool(&self, public_name: &str) -> Option<(String, String)> {
        let clients = self.clients.lock().await;
        for c in clients.iter() {
            if let Some(tool) = c.tools.iter().find(|t| t.public_name == public_name) {
                return Some((c.config.id.clone(), tool.name.clone()));
            }
        }
        None
    }

    pub async fn call(&self, server_id: &str, tool_name: &str, args: Value) -> Result<String, String> {
        let clients = self.clients.lock().await;
        let client = clients
            .iter()
            .find(|c| c.config.id == server_id)
            .ok_or_else(|| format!("MCP server 未连接：{server_id}"))?;
        client.call(tool_name, args).await
    }

    pub async fn shutdown_all(&self) {
        let clients: Vec<McpClient> = self.clients.lock().await.drain(..).collect();
        for c in clients {
            c.shutdown().await;
        }
    }
}

pub fn is_mcp_tool(name: &str) -> bool {
    name.starts_with("mcp__")
}

pub fn server_from_tool(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__")?.split_once("__").map(|(s, _)| s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_env_resolves_variables_and_keeps_literals() {
        unsafe { std::env::set_var("XW_MCP_TEST_VAR", "resolved-value") };
        assert_eq!(expand_env("Bearer ${XW_MCP_TEST_VAR}"), "Bearer resolved-value");
        assert_eq!(expand_env("plain"), "plain");
        unsafe { std::env::remove_var("XW_MCP_TEST_VAR") };
    }

    #[test]
    fn discover_merges_scopes_respects_trust_and_disabled() {
        let tmp = std::env::temp_dir().join(format!("xw-mcp-test-{}", std::process::id()));
        let project = tmp.join("project");
        std::fs::create_dir_all(project.join(".xiaowen")).unwrap();
        let user = json!({ "mcpServers": [
            { "id": "fs", "command": "user-fs" },
            { "id": "old", "command": "old-cmd" }
        ]});
        std::fs::write(
            project.join(".xiaowen").join("mcp.json"),
            r#"{"mcpServers":[{"id":"fs","command":"project-fs"},{"id":"secret","command":"x","env":{"KEY":"sk-abcdefghijklmnopqrstuvwx"}}]}"#,
        )
        .unwrap();
        let mut trusted = HashSet::new();
        let disabled: HashSet<String> = ["old".into()].into_iter().collect();
        let (list, warns) = discover(&user, std::slice::from_ref(&project), &trusted, &disabled);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].command, "user-fs");
        assert!(warns.is_empty());

        trusted.insert(std::fs::canonicalize(&project).unwrap_or(project.clone()));
        let (list, warns) = discover(&user, std::slice::from_ref(&project), &trusted, &disabled);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].command, "project-fs");
        assert_eq!(list[0].scope, Some(Scope::Project));
        assert!(warns.iter().any(|w| w.contains("明文密钥")));
    }

    #[test]
    fn parses_tools_list_and_call_result() {
        let mut tools = parse_tools_list(&json!({"result":{"tools":[
            {"name":"read","description":"读文件","inputSchema":{"type":"object"}}
        ]}}));
        assert_eq!(tools.len(), 1);
        tools[0].public_name = public_tool_name("local", &tools[0].name);
        assert_eq!(tools[0].public_name, "mcp__local__read");
        assert_eq!(function_definition("local", &tools[0])["function"]["name"], "mcp__local__read");
        assert_eq!(
            parse_tool_result(&json!({"result":{"content":[{"type":"text","text":"hello"}]}})).unwrap(),
            "hello"
        );
        assert!(parse_tool_result(&json!({"result":{"isError":true,"content":[{"type":"text","text":"bad"}]}})).is_err());
        assert_eq!(server_from_tool("mcp__local__read"), Some("local"));
    }
}
