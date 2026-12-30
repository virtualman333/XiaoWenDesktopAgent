//! 技能（Skills）三层作用域：用户级 / 项目级 / 会话级禁用。
//!
//! 清单进入 system prompt，完整 SKILL.md 由模型按需通过 load_skill 读取。
//! 项目级技能位于已完成信任的工作目录 `.xiaowen/skills/<id>/SKILL.md`。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const MAX_SKILLS: usize = 30;
pub const MAX_SKILL_CHARS: usize = 8000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    User,
    Project,
    Session,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub path: String,
    pub source_dir: String,
    pub scope: Scope,
    pub enabled: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SkillContext {
    pub user_dir: PathBuf,
    pub workspace_dirs: Vec<PathBuf>,
    pub trusted_dirs: HashSet<PathBuf>,
    pub disabled: HashSet<String>,
}

impl SkillContext {
    pub fn current() -> Self {
        let cfg = crate::core::config::ConfigStore::new(crate::core::config::app_data_dir()).load();
        let disabled: HashSet<String> = cfg
            .get("disabledSkills")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let trusted_dirs: HashSet<PathBuf> = cfg
            .get("trustedProjectDirs")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .map(canonical_or_abs)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            user_dir: crate::core::config::app_data_dir().join("skills"),
            workspace_dirs: Vec::new(),
            trusted_dirs,
            disabled,
        }
    }
}

fn canonical_or_abs(p: impl AsRef<Path>) -> PathBuf {
    let p = p.as_ref();
    fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// 解析 SKILL.md 的名称与描述：优先 frontmatter 的 name / description 两行。
pub fn parse_skill_md(text: &str, fallback_name: &str) -> (String, String) {
    let mut name = fallback_name.to_string();
    let mut description = String::new();
    let mut in_front = false;
    for line in text.lines() {
        let line = line.trim();
        if line == "---" {
            in_front = !in_front;
            continue;
        }
        if in_front {
            if let Some((k, v)) = line.split_once(':') {
                let v = v.trim().trim_matches('"').trim_matches('\'');
                match k.trim() {
                    "name" if !v.is_empty() => name = v.to_string(),
                    "description" if !v.is_empty() => description = v.to_string(),
                    _ => {}
                }
            }
        } else if let Some(rest) = line.strip_prefix("# ")
            && name == fallback_name
            && !rest.trim().is_empty()
        {
            name = rest.trim().to_string();
        }
        if !in_front && !name.is_empty() && !description.is_empty() {
            break;
        }
    }
    if description.is_empty() {
        description = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("---") && !l.starts_with('#') && !l.contains(':'))
            .unwrap_or("")
            .chars()
            .take(120)
            .collect();
    }
    (name, description)
}

/// 扫描单个作用域根目录 `<root>/<id>/SKILL.md`。
fn scan_root(root: &Path, scope: Scope) -> Vec<SkillEntry> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        if !valid_id(&id) {
            continue;
        }
        let file = entry.path().join("SKILL.md");
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let (name, description) = parse_skill_md(&text, &id);
        out.push(SkillEntry {
            id,
            name,
            description,
            path: file.to_string_lossy().into_owned(),
            source_dir: root.to_string_lossy().into_owned(),
            scope,
            enabled: true,
        });
    }
    out
}

/// 发现并合并三层技能：项目级覆盖用户级，禁用名单过滤。
pub fn discover(ctx: &SkillContext) -> Vec<SkillEntry> {
    let mut merged: HashMap<String, SkillEntry> = HashMap::new();
    for entry in scan_root(&ctx.user_dir, Scope::User) {
        merged.insert(entry.id.clone(), entry);
    }
    for dir in &ctx.workspace_dirs {
        let dir = canonical_or_abs(dir);
        if !ctx.trusted_dirs.contains(&dir) {
            continue;
        }
        for entry in scan_root(&dir.join(".xiaowen").join("skills"), Scope::Project) {
            merged.insert(entry.id.clone(), entry);
        }
    }
    let mut list: Vec<SkillEntry> = merged
        .into_values()
        .filter(|e| !ctx.disabled.contains(&e.id))
        .collect();
    list.sort_by(|a, b| b.scope.cmp(&a.scope).then_with(|| a.id.cmp(&b.id)));
    list.truncate(MAX_SKILLS);
    list
}

/// 按需读取技能正文。
pub fn load_skill(ctx: &SkillContext, id: &str) -> Option<String> {
    let entry = discover(ctx).into_iter().find(|e| e.id == id)?;
    let text = fs::read_to_string(&entry.path).ok()?;
    let body: String = text.chars().take(MAX_SKILL_CHARS).collect();
    if text.chars().count() > MAX_SKILL_CHARS {
        Some(format!("{body}\n…[技能正文已截断，共 {} 字符]", text.chars().count()))
    } else {
        Some(body)
    }
}

/// 注入 system prompt 的技能清单（仅摘要）。
pub fn prompt_section(entries: &[SkillEntry]) -> String {
    if entries.is_empty() {
        return String::new();
    }
    let mut s = String::from("# 可用技能\n调用 load_skill(id) 读取完整指令后再执行。\n");
    for e in entries {
        let scope = match e.scope {
            Scope::User => "用户级",
            Scope::Project => "项目级",
            Scope::Session => "会话级",
        };
        s.push_str(&format!("- [{}] {}：{}\n", e.id, scope, e.description));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_skill(root: &Path, id: &str, name: &str, desc: &str) {
        let dir = root.join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: {desc}\n---\n\n正文内容\n"),
        )
        .unwrap();
    }

    #[test]
    fn project_scope_overrides_user_and_untrusted_dirs_are_ignored() {
        let tmp = std::env::temp_dir().join(format!("xw-skill-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let user = tmp.join("user");
        let project = tmp.join("project");
        fs::create_dir_all(&user).unwrap();
        fs::create_dir_all(&project).unwrap();
        make_skill(&user, "review", "用户审查", "用户级描述");
        let project_skills = project.join(".xiaowen").join("skills");
        make_skill(&project_skills, "review", "项目审查", "项目级描述");
        make_skill(&project_skills, "deploy", "部署", "部署描述");

        let mut ctx = SkillContext {
            user_dir: user.clone(),
            workspace_dirs: vec![project.clone()],
            ..Default::default()
        };
        let user_only = discover(&ctx);
        assert_eq!(user_only.len(), 1);
        assert_eq!(user_only[0].scope, Scope::User);

        ctx.trusted_dirs.insert(canonical_or_abs(&project));
        let merged = discover(&ctx);
        assert_eq!(merged.len(), 2);
        let review = merged.iter().find(|e| e.id == "review").unwrap();
        assert_eq!(review.name, "项目审查");
        assert_eq!(review.scope, Scope::Project);

        ctx.disabled.insert("deploy".into());
        assert_eq!(discover(&ctx).len(), 1);
        assert!(load_skill(&ctx, "review").unwrap().contains("正文内容"));
        assert!(prompt_section(&merged).contains("调用 load_skill(id)"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parse_skill_md_reads_frontmatter_and_falls_back_to_heading() {
        let (name, desc) = parse_skill_md("---\nname: 代码审查\ndescription: 按 P0/P1/P2 审查\n---\n正文", "fallback");
        assert_eq!(name, "代码审查");
        assert_eq!(desc, "按 P0/P1/P2 审查");
        let (name2, _) = parse_skill_md("# 标题\n说明文字", "fallback");
        assert_eq!(name2, "标题");
    }
}
