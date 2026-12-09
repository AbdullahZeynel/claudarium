//! What Claude Code can find: skills, agents, commands, MCP servers, plugins, hooks, memory files. Read-only.
//! Only names are read from settings; arguments, env and headers (which may hold secrets) never leave this function.
use serde_json::Value;
use std::{fs, path::{Path, PathBuf}};

#[derive(Clone, Debug, PartialEq)]
pub struct Item { pub group: &'static str, pub name: String, pub scope: &'static str, pub note: String, pub file: Option<PathBuf> }

fn json(p: &Path) -> Value { fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn about(p: &Path) -> String {
    fs::read_to_string(p).unwrap_or_default().lines().take(30).find_map(|l| l.strip_prefix("description:").map(|d| d.trim().trim_matches(['"', '\'', '>', '|']).trim().chars().take(120).collect())).unwrap_or_default()
}

pub fn discover(home: &Path, cwd: &Path) -> Vec<Item> {
    let mut v = vec![];
    for (scope, base) in [("project", cwd.join(".claude")), ("user", home.join(".claude"))] {
        for (group, dir, nested) in [("Skills", "skills", true), ("Agents", "agents", false), ("Commands", "commands", false)] {
            let mut found: Vec<PathBuf> = fs::read_dir(base.join(dir)).into_iter().flatten().flatten().map(|e| if nested { e.path().join("SKILL.md") } else { e.path() }).filter(|p| p.extension().is_some_and(|e| e == "md") && p.is_file()).collect();
            found.sort();
            for p in found { let n = if nested { p.parent().and_then(Path::file_name) } else { p.file_stem() }; v.push(Item { group, name: n.unwrap_or_default().to_string_lossy().into(), scope, note: about(&p), file: Some(p) }) }
        }
    }
    for (scope, p) in [("project", cwd.join("CLAUDE.md")), ("project", cwd.join("AGENTS.md")), ("local", cwd.join("CLAUDE.local.md")), ("user", home.join(".claude/CLAUDE.md"))] {
        if p.is_file() { v.push(Item { group: "Memory", name: p.file_name().unwrap_or_default().to_string_lossy().into(), scope, note: String::new(), file: Some(p) }) }
    }
    let global = json(&home.join(".claude.json"));
    for (scope, m) in [("project", &json(&cwd.join(".mcp.json"))["mcpServers"]), ("local", &global["projects"][&*cwd.to_string_lossy()]["mcpServers"]), ("user", &global["mcpServers"])] {
        for (n, s) in m.as_object().into_iter().flatten() { v.push(Item { group: "MCP servers", name: n.clone(), scope, note: format!("{}, configured", s["type"].as_str().unwrap_or("stdio")), file: None }) }
    }
    for (scope, p) in [("local", cwd.join(".claude/settings.local.json")), ("project", cwd.join(".claude/settings.json")), ("user", home.join(".claude/settings.json"))] {
        let s = json(&p);
        for (n, on) in s["enabledPlugins"].as_object().into_iter().flatten() { v.push(Item { group: "Plugins", name: n.clone(), scope, note: if on == &Value::Bool(false) { "disabled" } else { "enabled" }.into(), file: None }) }
        for (n, h) in s["hooks"].as_object().into_iter().flatten() { v.push(Item { group: "Hooks", name: n.clone(), scope, note: format!("{} rule(s)", h.as_array().map_or(0, Vec::len)), file: Some(p.clone()) }) }
    }
    let order = ["Skills", "Agents", "Commands", "MCP servers", "Plugins", "Hooks", "Memory"];
    v.sort_by_key(|i| order.iter().position(|o| *o == i.group));
    v
}

/// Create a project skill. Refuses odd names and never overwrites.
pub fn new_skill(cwd: &Path, name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || name.len() > 60 || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') { return Err("use lowercase letters, digits and dashes".into()) }
    let d = cwd.join(".claude/skills").join(name);
    if d.exists() { return Err(format!("{name} already exists")) }
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let p = d.join("SKILL.md");
    fs::write(&p, format!("---\nname: {name}\ndescription: Say when Claude should use this skill.\n---\n\nWrite the instructions here.\n")).map_err(|e| e.to_string())?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_without_leaking() {
        let t = std::env::temp_dir().join(format!("claudarium-ext-{}", std::process::id()));
        let (home, cwd) = (t.join("h"), t.join("p"));
        fs::create_dir_all(home.join(".claude")).unwrap(); fs::create_dir_all(&cwd).unwrap();
        fs::write(cwd.join(".mcp.json"), r#"{"mcpServers":{"db":{"command":"x","env":{"KEY":"hunter2"}}}}"#).unwrap();
        assert!(new_skill(&cwd, "my-skill").is_ok()); assert!(new_skill(&cwd, "my-skill").is_err()); assert!(new_skill(&cwd, "../x").is_err());
        let v = discover(&home, &cwd);
        assert_eq!(v.iter().map(|i| (i.group, i.name.as_str())).collect::<Vec<_>>(), [("Skills", "my-skill"), ("MCP servers", "db")]);
        assert!(!format!("{v:?}").contains("hunter2"));
        fs::remove_dir_all(t).unwrap();
    }
}
