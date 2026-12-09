//! Project Brain: a graph of real files. Every edge comes from the file system or from a line in a file, and keeps that line as proof.
//! Runs locally; nothing is sent anywhere.
use ignore::WalkBuilder;
use std::{collections::{HashMap, HashSet}, fs, path::{Component, Path, PathBuf}, sync::mpsc::{Receiver, channel}, thread, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort { Dir, Code, Doc, Test, Config, Other }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link { Contains, Import, Mention, Tests }
impl Link { pub fn label(self) -> &'static str { match self { Link::Contains => "folder", Link::Import => "imports", Link::Mention => "links to", Link::Tests => "tests (by file name)" } } }

#[derive(Clone, Debug, PartialEq)]
pub struct Node { pub path: String, pub sort: Sort, pub deg: usize, pub x: f32, pub y: f32 }
#[derive(Clone, Debug, PartialEq)]
pub struct Edge { pub a: usize, pub b: usize, pub link: Link, pub proof: String }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brain { pub nodes: Vec<Node>, pub edges: Vec<Edge>, /// All indexed files, also used by the file picker.
    pub files: Vec<String>, pub hidden: usize }

const MAX_FILES: usize = 6000;
const MAX_NODES: usize = 420;
const VENDOR: [&str; 12] = ["node_modules", "target", "vendor", "dist", "build", "venv", "__pycache__", "Pods", "coverage", "third_party", ".git", "bower_components"];

pub fn is_secret(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with(".env") || n.ends_with(".env") || n.starts_with("id_rsa") || n.starts_with("id_ed25519") || [".pem", ".key", ".p12", ".pfx", ".kdbx", ".keystore", ".jks"].iter().any(|e| n.ends_with(e))
        || ["credential", "secret", "token"].iter().any(|w| n.contains(w) && !n.ends_with(".rs") && !n.ends_with(".ts") && !n.ends_with(".py") && !n.ends_with(".dart") && !n.ends_with(".md"))
}

fn sort(p: &str) -> Sort {
    let (name, ext) = (p.rsplit('/').next().unwrap_or(p).to_lowercase(), p.rsplit('.').next().unwrap_or("").to_lowercase());
    let code = matches!(ext.as_str(), "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "py" | "dart" | "go" | "c" | "h" | "cpp" | "java" | "kt" | "swift" | "qml" | "lua" | "sh" | "fish" | "css" | "html" | "svelte" | "vue" | "php" | "rb" | "cs" | "sql");
    if code && (name.starts_with("test_") || name.contains("_test.") || name.contains(".test.") || name.contains(".spec.") || p.split('/').any(|d| d == "tests" || d == "test")) { Sort::Test }
    else if code { Sort::Code }
    else { match ext.as_str() { "md" | "mdx" | "txt" | "rst" | "pdf" => Sort::Doc, "toml" | "json" | "yaml" | "yml" | "lock" | "ini" | "conf" => Sort::Config, _ => Sort::Other } }
}

fn tidy(p: &Path) -> Option<String> {
    let mut v: Vec<&str> = vec![];
    for c in p.components() { match c { Component::Normal(s) => v.push(s.to_str()?), Component::ParentDir => { v.pop()?; } Component::CurDir => {} _ => return None } }
    Some(v.join("/"))
}

fn quoted(s: &str) -> Option<&str> { let i = s.find(['"', '\''])?; let q = s.as_bytes()[i] as char; let r = &s[i + 1..]; Some(&r[..r.find(q)?]) }

/// Files a line refers to. Only names that resolve to a real indexed file count.
fn refs(file: &str, line: &str, all: &HashSet<String>) -> Vec<(String, Link)> {
    let dir = Path::new(file).parent().unwrap_or(Path::new(""));
    let ext = file.rsplit('.').next().unwrap_or("");
    let t = line.trim_start();
    let find = |base: PathBuf, tries: &[&str]| tries.iter().filter_map(|s| tidy(Path::new(&format!("{}{s}", base.display())))).find(|p| all.contains(p));
    let mut out = vec![];
    match ext {
        "rs" => {
            let word = |s: &str| s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>();
            let t = t.strip_prefix("pub ").or_else(|| t.strip_prefix("pub(crate) ")).unwrap_or(t);
            if let Some(m) = t.strip_prefix("mod ").filter(|m| m.trim_end().ends_with(';')) {
                let stem = Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let m = word(m);
                out.extend(find(dir.join(&m), &[".rs", "/mod.rs"]).or_else(|| find(dir.join(stem).join(&m), &[".rs", "/mod.rs"])).map(|f| (f, Link::Import)));
            } else if let Some(u) = t.strip_prefix("use crate::") {
                let root = file.find("src/").map_or("", |i| &file[..i + 4]);
                let names: Vec<String> = if let Some(g) = u.strip_prefix('{') { let mut d = 0; g.split(|c: char| { if c == '{' { d += 1 } if c == '}' { d -= 1 } c == ',' && d == 0 }).map(|s| word(s.trim())).collect() } else { vec![word(u)] };
                out.extend(names.iter().filter(|n| !n.is_empty()).filter_map(|n| find(Path::new(root).join(n), &[".rs", "/mod.rs"])).map(|f| (f, Link::Import)));
            }
        }
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "svelte" | "vue" => {
            let spec = t.split(" from ").nth(1).filter(|_| t.starts_with("import") || t.starts_with("export") || t.starts_with('}')).or_else(|| t.strip_prefix("import ")).or_else(|| t.split("require(").nth(1)).and_then(quoted);
            if let Some(s) = spec.filter(|s| s.starts_with('.')) { out.extend(find(dir.join(s), &["", ".ts", ".tsx", ".js", ".jsx", ".mjs", "/index.ts", "/index.tsx", "/index.js"]).map(|f| (f, Link::Import))) }
        }
        "py" => {
            let m = t.strip_prefix("from ").or_else(|| t.strip_prefix("import ")).map(|m| m.split([' ', ',', ';']).next().unwrap_or(""));
            if let Some(m) = m.filter(|m| !m.is_empty()) {
                let dots = m.chars().take_while(|c| *c == '.').count();
                let rel = m[dots..].replace('.', "/");
                let mut base = dir.to_path_buf();
                for _ in 1..dots { base.pop(); }
                if !rel.is_empty() { out.extend(find(base.join(&rel), &[".py", "/__init__.py"]).or_else(|| (dots == 0).then(|| find(PathBuf::from(&rel), &[".py", "/__init__.py"])).flatten()).map(|f| (f, Link::Import))) }
            }
        }
        "dart" => if t.starts_with("import ") || t.starts_with("export ") || t.starts_with("part ") {
            if let Some(s) = quoted(t) {
                let root = file.find("lib/").map(|i| &file[..i + 4]);
                out.extend(match s.strip_prefix("package:").and_then(|p| p.split_once('/')) { Some((_, rest)) => root.and_then(|r| find(Path::new(r).join(rest), &[""])), None => find(dir.join(s), &[""]) }.map(|f| (f, Link::Import)));
            }
        },
        "go" | "c" | "h" | "cpp" => if t.starts_with("#include \"") { out.extend(quoted(t).and_then(|s| find(dir.join(s), &[""])).map(|f| (f, Link::Import))) },
        "md" | "mdx" => for (i, _) in line.match_indices("](") {
            let s = line[i + 2..].split([')', '#', ' ']).next().unwrap_or("");
            if !s.is_empty() && !s.contains("://") { out.extend(find(dir.join(s), &[""]).map(|f| (f, Link::Mention))) }
        },
        _ => {}
    }
    if matches!(ext, "md" | "mdx") { for s in line.split('`').skip(1).step_by(2) { if s.contains('.') && !s.contains(' ') { out.extend(find(dir.join(s), &[""]).or_else(|| find(PathBuf::from(s), &[""])).map(|f| (f, Link::Mention))) } } }
    out.retain(|o| o.0 != file);
    out
}

pub fn scan(root: &Path, old: &Brain) -> Brain {
    let mut files = vec![];
    for e in WalkBuilder::new(root).follow_links(false).require_git(false).max_depth(Some(12)).filter_entry(|e| !VENDOR.contains(&e.file_name().to_string_lossy().as_ref())).build().flatten() {
        if e.file_type().is_some_and(|t| t.is_file()) && !is_secret(&e.file_name().to_string_lossy()) { if let Some(p) = e.path().strip_prefix(root).ok().and_then(tidy) { files.push(p) } }
        if files.len() >= MAX_FILES { break }
    }
    files.sort();
    let all: HashSet<String> = files.iter().cloned().collect();
    let mut links: Vec<(String, String, Link, String)> = vec![];
    let mut seen = HashSet::new();
    for f in files.iter().filter(|f| matches!(sort(f), Sort::Code | Sort::Test | Sort::Doc) && !f.ends_with(".pdf")) {
        let p = root.join(f);
        if fs::metadata(&p).map_or(true, |m| m.len() > 400_000) { continue }
        let Ok(text) = fs::read_to_string(&p) else { continue };
        for (n, l) in text.lines().enumerate().take(4000).filter(|l| l.1.len() < 600) {
            for (to, link) in refs(f, l, &all) { if seen.insert((f.clone(), to.clone(), link as u8)) { links.push((f.clone(), to, link, format!("{f}:{}", n + 1))) } }
        }
    }
    for f in files.iter().filter(|f| sort(f) == Sort::Test) { // same base name
        let name = f.rsplit('/').next().unwrap_or(f);
        let base = name.replacen("test_", "", 1).replace("_test.", ".").replace(".test.", ".").replace(".spec.", ".");
        if base != name { if let Some(t) = files.iter().find(|x| *x != f && sort(x) == Sort::Code && x.rsplit('/').next() == Some(&base)) { links.push((f.clone(), t.clone(), Link::Tests, format!("{name} ~ {base}"))) } }
    }
    let mut deg: HashMap<&str, usize> = HashMap::new();
    for l in &links { *deg.entry(&l.0).or_default() += 1; *deg.entry(&l.1).or_default() += 1; }
    // Big projects: keep the best connected files; the rest stays reachable through the file picker.
    let mut keep: Vec<&String> = files.iter().collect();
    keep.sort_by_key(|f| (std::cmp::Reverse(deg.get(f.as_str()).copied().unwrap_or(0)), f.matches('/').count(), f.len()));
    keep.truncate(MAX_NODES * 3 / 4);
    let mut dirs: Vec<String> = keep.iter().flat_map(|f| f.match_indices('/').map(|(i, _)| f[..i].to_owned()).collect::<Vec<_>>()).collect::<HashSet<_>>().into_iter().collect();
    dirs.sort_by_key(|d| (d.matches('/').count(), d.clone()));
    dirs.truncate(MAX_NODES / 4);
    let mut b = Brain { hidden: files.len() - keep.len(), ..Brain::default() };
    let names: Vec<String> = [String::new()].into_iter().chain(dirs.iter().cloned()).chain(keep.iter().map(|k| k.to_string())).collect();
    let at: HashMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (n.as_str(), i)).collect();
    let was: HashMap<&str, (f32, f32)> = old.nodes.iter().map(|n| (n.path.as_str(), (n.x, n.y))).collect();
    for (i, n) in names.iter().enumerate() {
        let (a, r) = (i as f32 * 2.399_963, 26.0 * (i as f32).sqrt()); // sunflower start, so the result is stable
        let (x, y) = was.get(n.as_str()).copied().unwrap_or((r * a.cos(), r * a.sin()));
        b.nodes.push(Node { path: n.clone(), sort: if i <= dirs.len() { Sort::Dir } else { sort(n) }, deg: 0, x, y });
        if i > 0 {
            let mut up = n.as_str();
            let parent = loop { match up.rfind('/') { Some(k) => { up = &up[..k]; if let Some(p) = at.get(up) { break *p } } None => break 0 } };
            b.edges.push(Edge { a: parent, b: i, link: Link::Contains, proof: "file system".into() });
        }
    }
    for (f, t, link, proof) in links { if let (Some(x), Some(y)) = (at.get(f.as_str()), at.get(t.as_str())) { b.edges.push(Edge { a: *x, b: *y, link, proof }) } }
    for e in &b.edges { b.nodes[e.a].deg += 1; b.nodes[e.b].deg += 1 }
    b.files = files;
    settle(&mut b, if old.nodes.is_empty() { 320 } else { 70 });
    b
}

/// Force layout, run to rest off screen. The view eases towards the result, so the graph never shakes.
fn settle(b: &mut Brain, steps: usize) {
    let n = b.nodes.len();
    for s in 0..steps {
        let heat = 14.0 * (1.0 - s as f32 / steps as f32) + 0.4;
        let mut f = vec![(0.0f32, 0.0f32); n];
        for i in 0..n { for j in i + 1..n {
            let (dx, dy) = (b.nodes[i].x - b.nodes[j].x, b.nodes[i].y - b.nodes[j].y);
            let d2 = (dx * dx + dy * dy).max(4.0);
            if d2 < 160_000.0 { let k = 1500.0 / d2; f[i].0 += dx * k; f[i].1 += dy * k; f[j].0 -= dx * k; f[j].1 -= dy * k }
        } }
        for e in &b.edges {
            let (dx, dy) = (b.nodes[e.b].x - b.nodes[e.a].x, b.nodes[e.b].y - b.nodes[e.a].y);
            let d = (dx * dx + dy * dy).sqrt().max(1.0);
            let (rest, k) = if e.link == Link::Contains { (46.0, 0.10) } else { (80.0, 0.025) };
            // Hubs pull softly, or a big project collapses into a ball.
            let soft = if e.link == Link::Contains { 1.0 } else { 6.0 / (b.nodes[e.a].deg.max(b.nodes[e.b].deg) as f32).max(6.0) };
            let k = k * soft * (d - rest) / d;
            f[e.a].0 += dx * k; f[e.a].1 += dy * k; f[e.b].0 -= dx * k; f[e.b].1 -= dy * k;
        }
        for (i, node) in b.nodes.iter_mut().enumerate() {
            let (fx, fy) = (f[i].0 - node.x * 0.006, f[i].1 - node.y * 0.010);
            let d = (fx * fx + fy * fy).sqrt().max(0.01);
            let m = d.min(heat);
            node.x += fx / d * m; node.y += fy / d * m;
        }
    }
}

pub fn watch(root: PathBuf) -> Receiver<Brain> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let mut last = Brain::default();
        loop {
            let t = std::time::Instant::now();
            let b = scan(&root, &last);
            let same = b.files == last.files && b.edges == last.edges;
            if !same { if tx.send(b.clone()).is_err() { return } last = b }
            thread::sleep(Duration::from_secs(12).max(t.elapsed() * 20)); // at most 5% of one core, also on big trees
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_source_has_proven_edges() {
        let b = scan(Path::new(env!("CARGO_MANIFEST_DIR")), &Brain::default());
        let id = |p: &str| b.nodes.iter().position(|n| n.path == p).unwrap();
        let has = |a: &str, c: &str, l: Link| b.edges.iter().any(|e| e.a == id(a) && e.b == id(c) && e.link == l && !e.proof.is_empty());
        assert!(has("src/main.rs", "src/app.rs", Link::Import));
        assert!(has("src/app.rs", "src/canvas.rs", Link::Import));
        assert!(has("README.md", "docs/PROGRESS.md", Link::Mention));
        assert!(b.nodes.iter().all(|n| n.x.is_finite() && !n.path.starts_with("target")));
    }
    #[test]
    fn other_languages() {
        let all: HashSet<String> = ["a/x.ts", "a/b/y.tsx", "p/m.py", "p/n.py", "lib/q.dart", "lib/u/v.dart"].map(String::from).into();
        assert_eq!(refs("a/b/y.tsx", "import { X } from '../x';", &all), [("a/x.ts".into(), Link::Import)]);
        assert_eq!(refs("p/m.py", "from .n import z", &all), [("p/n.py".into(), Link::Import)]);
        assert_eq!(refs("lib/q.dart", "import 'package:app/u/v.dart';", &all), [("lib/u/v.dart".into(), Link::Import)]);
        assert!(refs("a/x.ts", "import react from 'react'", &all).is_empty());
    }
    #[test]
    fn secrets_stay_out() { for n in [".env", "prod.env", "server.key", "credentials.json"] { assert!(is_secret(n), "{n}") } assert!(!is_secret("tokenizer.rs")); }
}
