//! One window: connects to the daemon, draws panels, sends input. Several windows can share a session.
use crate::{brain::{self, Brain, Link, Sort}, canvas::*, ext, git::{self, Repo}, layout::{self, Handle, Kind, Node}, mascot::{self, Act, Ledge, Pet, Pose, Who}, model::*, procs, proto::*, server, term};
use anyhow::{Context, Result};
use base64::{Engine, prelude::BASE64_STANDARD as B64};
use crossterm::{cursor, event::{self, *}, execute, terminal};
use ratatui::{Terminal, backend::CrosstermBackend, buffer::Buffer, layout::{Position, Rect}, style::{Modifier, Style}, text::{Line, Span}, widgets::{Block, BorderType, Clear, Paragraph, Widget, Wrap}};
use std::{collections::{HashMap, HashSet}, io::{BufRead, BufReader, Write, stdout}, os::unix::net::UnixStream, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Arc, atomic::{AtomicU32, Ordering}, mpsc::{Receiver, TryRecvError, channel}}, thread, time::{Duration, Instant}};

const MENU: &[(&str, &str)] = &[("Tab", "next panel"), ("c", "focus Claude"), ("1-7", "layouts: development, agents, git, brain, focus, ambient, overnight"), ("z", "maximize / restore"),
    ("x", "hide panel"), ("a", "add a panel beside this one"), ("A", "add a panel below this one"), ("T", "add a panel as a tab here"), ("[ ]", "previous / next tab"), ("w", "swap with next panel"), ("← →", "narrower / wider"), ("↑ ↓", "shorter / taller"),
    ("d", "detach panel to its own window"), ("s", "save as the start layout"), ("S", "save the layout under a name"), ("L", "load a named layout"), ("t", "colour theme"), ("m", "residents on / off"), ("r", "reduced motion on / off"), ("g", "pixel graphics on / off"),
    ("b", "own background / terminal background"), ("R", "replay this session"), ("H", "replay an earlier session of this project"), ("f", "find a file and mention it to Claude"), ("i", "add a file to the tray"), ("e", "find a file and open it in your editor"),
    ("u", "queue a prompt for when Claude is done"), ("C", "restart Claude, keeping the conversation"), ("P", "switch this window to another project"), ("p", "open another project in a new window"),
    ("l", "prompt library"), ("n", "desktop notifications on / off"), ("q", "close window, session keeps running"), ("Q", "end the session")];

fn st_color(s: St) -> Rgb { match s { St::Running => pal().clay, St::Waiting => pal().gold, St::Done => pal().sage, St::Failed => pal().rose, St::Idle => pal().sand, St::Unknown => pal().dim } }
fn cut(s: &str, n: usize) -> String { if s.chars().count() <= n { s.into() } else { s.chars().take(n.saturating_sub(1)).chain(['…']).collect() } }
fn ago(s: i64) -> String { match s { s if s < 60 => "now".into(), s if s < 3600 => format!("{}m", s / 60), s if s < 86400 => format!("{}h", s / 3600), s => format!("{}d", s / 86400) } }
fn span(ms: u64) -> String { let s = ms / 1000; if s < 60 { format!("{s}s") } else if s < 3600 { format!("{}m{:02}s", s / 60, s % 60) } else { format!("{}h{:02}m", s / 3600, s / 60 % 60) } }
fn model_name(m: Option<&str>) -> String { m.map_or("no model yet".into(), |m| m.trim_start_matches("claude-").to_owned()) }
fn ease(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

#[derive(PartialEq)]
enum Mode { Normal, Menu, Add(Place), Replay(usize), Pick }
#[derive(Clone, Copy, PartialEq)]
enum Place { Beside, Below, Tab }

#[derive(Clone, Copy, PartialEq)]
enum Use { Mention, Edit, Project, Prompt, BrainNode, Skill, SaveLayout, LoadLayout, History, Theme, Queue, Attach, Switch }
/// A searchable list. `Skill`, `SaveLayout` and `Queue` use the typed text itself.
struct Picker { kind: Use, title: &'static str, query: String, items: Vec<String>, sel: usize }
impl Picker {
    fn hits(&self) -> Vec<&String> {
        let q: Vec<String> = self.query.to_lowercase().split_whitespace().map(Into::into).collect();
        let mut v: Vec<&String> = self.items.iter().filter(|i| { let l = i.to_lowercase(); q.iter().all(|w| l.contains(w)) }).collect();
        if !q.is_empty() { v.sort_by_key(|i| { let name = i.rsplit('/').next().unwrap_or(i).to_lowercase(); (!name.starts_with(&q[0]), !name.contains(&q[0]), i.len()) }) }
        v
    }
}

/// Text Claude copies (OSC 52). Only the focused window passes it on, and only as a write; clipboard reads are not answered.
#[derive(Default)]
struct Copy(Vec<u8>);
impl vt100::Callbacks for Copy {
    fn copy_to_clipboard(&mut self, _: &mut vt100::Screen, ty: &[u8], data: &[u8]) {
        if data != b"?" && data.iter().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(b)) && ty.iter().all(u8::is_ascii_alphanumeric) { self.0 = [b"\x1b]52;", ty, b";", data, b"\x1b\\"].concat() }
    }
}

struct Pulse { agent: String, down: bool, at: f32 }

pub struct App {
    sock: UnixStream, cwd: PathBuf, demo: bool, vt: vt100::Parser<Copy>, live: bool, exited: Option<Option<u32>>,
    state: State, repo: Repo, known: HashSet<String>, born: HashMap<String, f32>, diff: (String, Vec<String>),
    layout: Node, max: Option<Kind>, focus: Kind, mode: Mode, sel: HashMap<&'static str, usize>,
    areas: Vec<(Kind, Rect)>, handles: Vec<Handle>, drag: Option<Handle>, nodes: Vec<(Rect, usize)>,
    pulses: Vec<Pulse>, seen: HashMap<String, f32>, touched: HashMap<String, (f32, bool)>,
    pets: Vec<Pet>, show_pets: bool, calm: bool, kitty: bool, cw: f32, ch: f32, now: f32,
    sprites: HashMap<(Who, Pose), u32>, images: Vec<u32>, frames: HashMap<u32, (Rect, Vec<u8>)>, halos: Halos, n: u64, picker: Option<Picker>, events: Vec<Ev>, tape: Vec<Ev>, tape_name: String, play: bool, play_at: f32, own_bg: bool, house: Option<u32>, brain: Brain, brain_was: Option<String>, pos: Vec<(f32, f32)>, view: (f32, f32, f32), layer: usize, hits: Vec<(Rect, usize)>, grab: Option<(u16, u16)>, exts: Vec<ext::Item>, notify: bool, seen_focus: bool,
    note: (String, f32), detached: bool, quit: bool,
    rx: Receiver<ToClient>, repo_rx: Receiver<Repo>, graph_rx: Receiver<Brain>, fit: Option<(u16, u16)>,
    /// Claude's pid, followed by the process watcher.
    root: Arc<AtomicU32>, procs_rx: Receiver<procs::Snap>, snap: procs::Snap, cpu: Vec<f32>,
    /// A second press of this key confirms: stop a process, restart Claude.
    armed: Option<(char, u32, f32)>,
    tray: Vec<PathBuf>, thumb: Option<(PathBuf, Option<tiny_skia::Pixmap>)>, off: serde_json::Value,
    others: Vec<PathBuf>, others_at: f32, tab_hits: Vec<(u16, u16, PathBuf)>,
}

fn recent() -> Vec<String> { server::state_dir().ok().and_then(|d| std::fs::read_to_string(d.join("recent.txt")).ok()).unwrap_or_default().lines().filter(|l| Path::new(l).is_dir()).map(Into::into).collect() }
fn remember(cwd: &Path) -> Result<()> {
    let me = cwd.to_string_lossy().into_owned();
    let v: Vec<String> = [me.clone()].into_iter().chain(recent().into_iter().filter(|r| *r != me)).take(40).collect();
    Ok(std::fs::write(server::state_dir()?.join("recent.txt"), v.join("\n"))?)
}
fn layouts() -> std::collections::BTreeMap<String, Node> { server::state_dir().ok().and_then(|d| std::fs::read(d.join("layouts.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn prompts() -> Vec<String> { server::state_dir().ok().and_then(|d| std::fs::read_to_string(d.join("prompts.txt")).ok()).unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).map(Into::into).collect() }
fn config() -> Result<PathBuf> { Ok(server::state_dir()?.join("layout.json")) }
fn prefs() -> serde_json::Value { server::state_dir().ok().and_then(|d| std::fs::read(d.join("prefs.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn save_pref(k: &str, v: serde_json::Value) { let mut p = prefs(); if !p.is_object() { p = serde_json::json!({}) } p[k] = v; if let Ok(d) = server::state_dir() { let _ = std::fs::write(d.join("prefs.json"), serde_json::to_vec_pretty(&p).unwrap_or_default()); } }
fn colours(own_bg: bool) -> String { let p = pal(); format!("\x1b]10;{}\x1b\\{}", hex(p.cream), if own_bg { format!("\x1b]11;{}\x1b\\", hex(p.bg)) } else { "\x1b]111\x1b\\".into() }) }
fn tray_file(cwd: &Path) -> Option<PathBuf> { server::state_dir().ok().map(|d| d.join(server::project_id(cwd)).join("tray.txt")) }
fn load_tray(cwd: &Path) -> Vec<PathBuf> { tray_file(cwd).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().lines().map(PathBuf::from).filter(|p| p.is_file()).collect() }
fn load_off(cwd: &Path) -> serde_json::Value { server::overrides_path(cwd).ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::json!({})) }
/// Which off-list an extension group uses; None for groups that cannot be switched off.
fn off_key(group: &str) -> Option<&'static str> { match group { "Skills" => Some("skills"), "Plugins" => Some("plugins"), "MCP servers" => Some("mcp"), _ => None } }
fn size_of(b: u64) -> String { if b < 1024 { format!("{b} B") } else if b < 1 << 20 { format!("{:.0} KB", b as f32 / 1024.0) } else { format!("{:.1} MB", b as f32 / 1048576.0) } }
const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

impl App {
    fn send(&mut self, m: ToServer) { if server::send(&mut self.sock, &m).is_err() { self.say("the session is gone") } }
    fn say(&mut self, s: &str) { self.note = (s.into(), self.now + 4.0) }
    /// True on the second press of `key` within four seconds for the same thing.
    fn confirm(&mut self, key: char, what: u32, ask: &str) -> bool {
        if self.armed.is_some_and(|a| a.0 == key && a.1 == what && self.now < a.2) { self.armed = None; return true }
        self.armed = Some((key, what, self.now + 4.0)); self.say(ask); false
    }
    fn theme(&mut self, name: &str) {
        if !set_theme(name) { return }
        let _ = write!(stdout(), "{}", colours(self.own_bg));
        self.frames.clear(); self.house = None; self.halos.clear();
        save_pref("theme", name.into());
        self.say(&format!("theme {name}"));
    }
    fn add_tray(&mut self, f: PathBuf) {
        let f = if f.is_absolute() { f } else { self.cwd.join(f) };
        if !f.is_file() { return self.say(&format!("not a file: {}", f.display())) }
        if !self.tray.contains(&f) { self.tray.push(f) }
        self.save_tray(); self.say(&format!("{} in the tray", self.tray.len()));
    }
    fn save_tray(&self) { if let Some(t) = tray_file(&self.cwd) { let _ = std::fs::write(t, self.tray.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n")); } }
    /// Put every tray file in Claude's prompt as a mention and empty the tray.
    fn send_tray(&mut self) {
        if self.tray.is_empty() { return self.say("the tray is empty") }
        let t: String = self.tray.iter().map(|p| { let r = p.strip_prefix(&self.cwd).unwrap_or(p).to_string_lossy().into_owned(); if r.contains(' ') { format!("@\"{r}\" ") } else { format!("@{r} ") } }).collect();
        self.tray.clear(); self.save_tray(); self.insert(&t);
    }
    /// Save the image on the Wayland clipboard as a PNG and put it in the tray.
    fn paste_image(&mut self) {
        let Ok(d) = server::state_dir().map(|d| d.join(server::project_id(&self.cwd)).join("clips")) else { return };
        let _ = std::fs::create_dir_all(&d);
        let f = d.join(format!("clip-{}.png", server::now_ms() / 1000));
        match Command::new("wl-paste").args(["--no-newline", "--type", "image/png"]).stderr(Stdio::null()).output() {
            Ok(o) if o.status.success() && o.stdout.starts_with(b"\x89PNG") => { if std::fs::write(&f, &o.stdout).is_ok() { self.add_tray(f) } }
            Ok(_) => self.say("no image on the clipboard"), Err(e) => self.say(&format!("wl-paste: {e}")),
        }
    }
    fn is_off(&self, x: &ext::Item) -> bool { off_key(x.group).is_some_and(|k| self.off[k].as_array().is_some_and(|a| a.iter().any(|n| n.as_str() == Some(&x.name)))) }
    /// Switch a skill, plugin or MCP server off or on for this project. It takes effect when Claude restarts.
    fn toggle_ext(&mut self, x: &ext::Item) {
        let Some(k) = off_key(x.group) else { return self.say("only skills, plugins and MCP servers can be switched off") };
        if !self.off.is_object() { self.off = serde_json::json!({}) }
        let was = self.is_off(x);
        let mut list: Vec<serde_json::Value> = self.off[k].as_array().cloned().unwrap_or_default();
        list.retain(|n| n.as_str() != Some(&x.name));
        if !was { list.push(x.name.clone().into()) }
        self.off[k] = list.into();
        let r = server::overrides_path(&self.cwd).and_then(|p| Ok(std::fs::write(p, serde_json::to_vec_pretty(&self.off)?)?));
        self.say(&match r { Ok(_) => format!("{} {} · Ctrl+Space C restarts Claude to apply", x.name, if was { "on" } else { "off" }), Err(e) => e.to_string() });
    }
    /// Point this window at another project's session, starting one if needed.
    fn switch(&mut self, dir: PathBuf) {
        if dir == self.cwd { return }
        let r = server::ensure(&dir, &[]).and_then(|s| connect(&s));
        let (sock, rx) = match r { Ok(x) => x, Err(e) => return self.say(&format!("could not open {}: {e}", dir.display())) };
        self.sock = sock; self.rx = rx; self.cwd = dir.clone();
        self.vt = vt100::Parser::new_with_callbacks(server::nz(30), server::nz(100), 5000, Copy::default());
        self.state = State::default(); self.repo = Repo::default(); self.known.clear(); self.born.clear(); self.diff = Default::default(); self.sel.clear();
        self.pulses.clear(); self.seen.clear(); self.touched.clear(); self.events.clear(); self.brain = Brain::default(); self.brain_was = None; self.pos.clear();
        self.live = false; self.exited = None; self.demo = false; self.fit = None; self.view = (0.0, 0.0, 1.0); self.mode = Mode::Normal;
        self.repo_rx = git::watch(dir.clone()); self.graph_rx = brain::watch(dir.clone());
        self.exts = ext::discover(&std::env::home_dir().unwrap_or_default(), &dir); self.off = load_off(&dir); self.tray = load_tray(&dir); self.thumb = None;
        self.root.store(0, Ordering::Relaxed); self.snap = Default::default(); self.cpu.clear();
        let _ = remember(&dir); self.others_at = -9.0;
        self.say(&format!("now showing {}", dir.display()));
    }
    /// Recent projects whose session is running, for the header.
    fn refresh_others(&mut self) {
        let run = server::run_dir().ok();
        self.others = recent().into_iter().map(PathBuf::from).filter(|p| run.as_ref().zip(server::socket_for(p).ok()).is_some_and(|(_, s)| s.exists())).take(8).collect();
        if !self.others.contains(&self.cwd) { self.others.insert(0, self.cwd.clone()) }
        self.others_at = self.now;
    }
    /// Put text in Claude's prompt without sending it. The user presses Enter.
    fn insert(&mut self, t: &str) {
        let t = t.replace("\x1b", "");
        let t = if self.vt.screen().bracketed_paste() { format!("\x1b[200~{t}\x1b[201~") } else { t.replace(['\n', '\r'], " ") };
        self.send(ToServer::Input(B64.encode(t)));
        if self.layout.has(Kind::Claude) { self.focus = Kind::Claude; self.max = self.max.map(|_| Kind::Claude) }
    }
    fn edit(&mut self, p: &Path) {
        let quiet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let ed = std::env::var("VISUAL").or_else(|_| std::env::var("EDITOR")).ok().filter(|e| !e.is_empty());
        let done = match &ed { Some(e) => quiet(Command::new("kitty").args(["sh", "-c", &format!("exec {e} \"$1\""), "sh"]).arg(p)), None => quiet(Command::new("xdg-open").arg(p)) };
        self.say(&match done { Ok(_) => format!("opened {}", p.display()), Err(e) => format!("could not open the editor: {e}") });
    }
    fn open_picker(&mut self, kind: Use) {
        let (title, items) = match kind {
            Use::Mention => ("Mention a file to Claude", self.brain.files.clone()), Use::Edit => ("Open a file", self.brain.files.clone()),
            Use::BrainNode => ("Find in Project Brain", self.brain.nodes.iter().skip(1).map(|n| n.path.clone()).collect()),
            Use::Project => ("Open a project in a new window", recent()), Use::Skill => ("New project skill: type a name", vec![]),
            Use::Prompt => ("Prompt library", prompts()), Use::SaveLayout => ("Save layout: type a name", vec![]),
            Use::LoadLayout => ("Load a layout", layouts().into_iter().map(|l| l.0).collect()), Use::History => ("Replay an earlier session", self.logs()),
            Use::Theme => ("Colour theme", THEMES.iter().map(|t| t.name.to_owned()).collect()), Use::Queue => ("Queue a prompt: it is sent when Claude finishes its turn", vec![]),
            Use::Attach => ("Add a file to the tray", self.brain.files.clone()),
            Use::Switch => ("Switch this window to a project (● running)", { self.refresh_others(); recent().into_iter().map(|r| if self.others.contains(&PathBuf::from(&r)) { format!("● {r}") } else { format!("  {r}") }).collect() }),
        };
        self.picker = Some(Picker { kind, title, query: String::new(), items, sel: 0 }); self.mode = Mode::Pick;
    }
    fn picked(&mut self, p: Picker) {
        let typed = matches!(p.kind, Use::Skill | Use::SaveLayout | Use::Queue);
        let Some(t) = (if typed { Some(p.query.clone()) } else { p.hits().get(p.sel).map(|s| s.to_string()) }) else { return };
        match p.kind {
            Use::Mention => self.insert(&if t.contains(' ') { format!("@\"{t}\" ") } else { format!("@{t} ") }), Use::Edit => { let f = self.cwd.join(t); self.edit(&f) }
            Use::BrainNode => if let Some(i) = self.brain.nodes.iter().position(|n| n.path == t) { self.sel.insert(Kind::Brain.title(), i); let side = |f: fn(&brain::Node) -> f32| { let v = self.brain.nodes.iter().map(f); (v.clone().fold(f32::MAX, f32::min) + v.fold(f32::MIN, f32::max)) / 2.0 };
                self.view = (self.brain.nodes[i].x - side(|n| n.x), self.brain.nodes[i].y - side(|n| n.y), self.view.2.max(1.4)) },
            Use::Project => { let r = std::env::current_exe().and_then(|e| Command::new("kitty").arg(e).arg(&t).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()); if let Err(e) = r { self.say(&format!("could not open kitty: {e}")) } }
            Use::Prompt => self.insert(&t),
            Use::SaveLayout => if !t.trim().is_empty() { let mut l = layouts(); l.insert(t.trim().into(), self.layout.clone()); let r = server::state_dir().and_then(|d| Ok(std::fs::write(d.join("layouts.json"), serde_json::to_vec_pretty(&l)?)?)); self.say(&r.map_or_else(|e| e.to_string(), |_| format!("saved layout {}", t.trim()))) },
            Use::LoadLayout => if let Some(l) = layouts().remove(&t) { self.layout = l; self.max = None },
            Use::History => { // names are local times; the file is found by its start second
                let f = t.split_whitespace().last().unwrap_or("").to_owned();
                let text = server::state_dir().ok().and_then(|d| std::fs::read_to_string(d.join(server::project_id(&self.cwd)).join(f)).ok()).unwrap_or_default();
                self.tape = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
                self.tape_name = t.split("   ").next().unwrap_or("").into();
                if !self.layout.has(Kind::Network) && let Some(l) = layout::preset("agents") { self.layout = l }
                self.focus = Kind::Network; self.mode = Mode::Replay(self.tape.len());
            }
            Use::Theme => self.theme(&t),
            Use::Queue => if !t.trim().is_empty() { self.send(ToServer::Queue(t.trim().into())); self.say("queued; it goes in when Claude finishes its turn") },
            Use::Attach => self.add_tray(PathBuf::from(&t)),
            Use::Switch => self.switch(PathBuf::from(t.trim_start_matches(['●', ' ']))),
            Use::Skill => match ext::new_skill(&self.cwd, t.trim()) { Ok(f) => { self.exts = ext::discover(&std::env::home_dir().unwrap_or_default(), &self.cwd); self.edit(&f) } Err(e) => self.say(&e) },
        }
    }
    fn logs(&self) -> Vec<String> {
        let mut v: Vec<(u64, String)> = server::state_dir().ok().and_then(|d| std::fs::read_dir(d.join(server::project_id(&self.cwd))).ok()).into_iter().flatten().flatten().filter_map(|e| {
            let f = e.file_name().to_string_lossy().into_owned();
            let at: u64 = f.strip_prefix("events-")?.strip_suffix(".jsonl")?.parse().ok()?;
            let n = std::fs::read_to_string(e.path()).ok()?.lines().count();
            (n > 2).then(|| (at, format!("{} ago, {n} events   {f}", span(server::now_ms().saturating_sub(at * 1000)))))
        }).collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
        v.into_iter().map(|x| x.1).collect()
    }
    fn edges_on(&self, link: Link) -> bool { match self.layer { 0 => true, 1 => link == Link::Import, 2 => link == Link::Mention, _ => link == Link::Tests } }

    fn sel(&self, k: Kind) -> usize { self.sel.get(k.title()).copied().unwrap_or(0) }
    fn area(&self, k: Kind) -> Option<Rect> { self.areas.iter().find(|a| a.0 == k).map(|a| Rect::new(a.1.x + 1, a.1.y + 1, a.1.width - 2, a.1.height - 2)) }

    fn relayout(&mut self, size: Rect) {
        let body = Rect::new(0, 3, size.width, size.height.saturating_sub(4));
        self.areas.clear(); self.handles.clear();
        match self.max { Some(k) => self.areas.push((k, body)), None => self.layout.place(body, &mut vec![], &mut self.areas, &mut self.handles) }
        if !self.areas.iter().any(|a| a.0 == self.focus) && let Some(a) = self.areas.first() { self.focus = a.0 }
    }
    /// The window that shows Claude decides its size.
    fn fit_claude(&mut self) { if let Some(r) = self.area(Kind::Claude) { self.send(ToServer::Resize(r.width, r.height)) } }

    fn event(&mut self, e: Ev) {
        if self.events.len() > 25_000 { self.events.drain(..5_000); }
        self.events.push(e.clone());
        for fx in self.state.apply(&e) {
            if !self.live { continue }
            let act = match fx {
                Fx::Delegate(id) => { self.pulses.push(Pulse { agent: id, down: true, at: self.now }); None }
                Fx::Result(id) => { self.pulses.push(Pulse { agent: id, down: false, at: self.now }); None }
                Fx::File { path, write } => { self.touched.insert(path, (self.now, write)); None }
                Fx::Finished => Some((Act::Cheer, 2.6)), Fx::Failed => Some((Act::Sad, 5.0)), Fx::NeedsYou => Some((Act::Wave, 6.0)), Fx::Prompt => Some((Act::Wave, 1.4)),
            };
            if self.notify && !self.seen_focus && !self.detached && self.kitty && matches!(act, Some((Act::Wave, 6.0))) { // kitty's documented desktop notification escape
                let _ = write!(stdout(), "\x1b]99;i=claudarium;Claude needs you in {}\x1b\\", self.cwd.file_name().unwrap_or_default().to_string_lossy().replace(|c: char| c.is_control(), ""));
            }
            if let Some((a, s)) = act { for p in &mut self.pets { p.set(a, s) } }
        }
    }

    fn pick(&mut self, down: bool) {
        let len = match self.focus { Kind::Network => self.state.agents.len(), Kind::Git => self.repo.commits.len(), Kind::Timeline => self.state.timeline.len(),
            Kind::Workspace => self.repo.files.len(), Kind::Diff => self.diff.1.len(), Kind::Extensions => self.exts.len(),
            Kind::Tasks => self.state.queue.len(), Kind::Processes => self.snap.procs.len(), Kind::Tray => self.tray.len(), _ => 0 };
        let s = self.sel.entry(self.focus.title()).or_default();
        *s = if down { (*s + 1).min(len.saturating_sub(1)) } else { s.saturating_sub(1) };
        if matches!(self.focus, Kind::Git | Kind::Workspace) { self.load_diff() }
    }
    fn load_diff(&mut self) {
        let (key, out) = if self.focus == Kind::Workspace {
            let Some((xy, f)) = self.repo.files.get(self.sel(Kind::Workspace)).cloned() else { return };
            (format!("{xy} {f}"), git::git(&self.cwd, &["diff", "HEAD", "--", &f]).filter(|d| !d.is_empty()).unwrap_or_else(|| "untracked or no text diff".into()))
        } else {
            let Some(c) = self.repo.commits.get(self.sel(Kind::Git)) else { return };
            (c.hash.clone(), git::git(&self.cwd, &["show", "--stat", "--patch", "--format=%h  %an, %ar%n%n%B", &c.hash]).unwrap_or_default())
        };
        if self.diff.0 != key { self.diff = (key, out.lines().take(3000).map(|l| l.replace('\t', "    ")).collect()); self.sel.insert(Kind::Diff.title(), 0); }
    }

    fn command(&mut self, k: KeyEvent) {
        self.mode = Mode::Normal;
        let code = match k.code { KeyCode::Char(c) if k.modifiers.contains(KeyModifiers::SHIFT) => KeyCode::Char(c.to_ascii_uppercase()), c => c };
        let order: Vec<Kind> = self.areas.iter().map(|a| a.0).collect();
        let next = order.iter().position(|k| *k == self.focus).and_then(|i| order.get((i + 1) % order.len())).copied().unwrap_or(self.focus);
        let f = self.focus;
        match code {
            KeyCode::Tab => self.focus = next,
            KeyCode::Char('c') => { self.focus = Kind::Claude; if !self.layout.has(Kind::Claude) { self.layout = layout::preset("development").unwrap_or(Node::Panel(Kind::Claude)) } self.max = None }
            KeyCode::Char(c @ '1'..='7') => { if let Some(l) = layout::preset(layout::PRESETS[c as usize - '1' as usize]) { self.layout = l; self.max = None } }
            KeyCode::Char('z') => self.max = if self.max.is_some() { None } else { Some(f) },
            KeyCode::Char('x') => if self.areas.len() > 1 { self.layout.remove(f); self.max = None },
            KeyCode::Char('a') => self.mode = Mode::Add(Place::Beside), KeyCode::Char('T') => self.mode = Mode::Add(Place::Tab),
            KeyCode::Char(c @ ('[' | ']')) => { let t = self.layout.tabs(f); if let Some(i) = t.iter().position(|k| *k == f) { let n = t[(i + if c == ']' { 1 } else { t.len() - 1 }) % t.len()]; self.layout.show(n); self.focus = n; self.max = self.max.map(|_| n) } }
            KeyCode::Char('A') => self.mode = Mode::Add(Place::Below),
            KeyCode::Char('w') => self.layout.swap(f, next),
            KeyCode::Left | KeyCode::Right => { self.layout.grow(f, true, if k.code == KeyCode::Right { 0.04 } else { -0.04 }); self.mode = Mode::Menu }
            KeyCode::Up | KeyCode::Down => { self.layout.grow(f, false, if k.code == KeyCode::Down { 0.05 } else { -0.05 }); self.mode = Mode::Menu }
            KeyCode::Char('d') => {
                let r = std::env::current_exe().and_then(|e| Command::new("kitty").arg(e).arg("--panel").arg(format!("{f:?}").to_lowercase()).arg(&self.cwd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn());
                match r { Ok(_) => if self.areas.len() > 1 { self.layout.remove(f); self.max = None }, Err(e) => self.say(&format!("could not open kitty: {e}")) }
            }
            KeyCode::Char('s') => { let r = config().and_then(|p| Ok(std::fs::write(p, serde_json::to_vec_pretty(&self.layout)?)?)); self.say(&r.map_or_else(|e| e.to_string(), |_| "layout saved".into())) }
            KeyCode::Char('m') => self.show_pets = !self.show_pets,
            KeyCode::Char('r') => { self.calm = !self.calm; self.say(if self.calm { "reduced motion on" } else { "reduced motion off" }) }
            KeyCode::Char('g') => self.kitty = !self.kitty,
            KeyCode::Char('S') => self.open_picker(Use::SaveLayout), KeyCode::Char('L') => self.open_picker(Use::LoadLayout), KeyCode::Char('H') => self.open_picker(Use::History),
            KeyCode::Char('b') => { self.own_bg = !self.own_bg; let _ = write!(stdout(), "{}", colours(self.own_bg)); }
            KeyCode::Char('R') => { self.tape = self.events.clone(); self.tape_name = "this session".into(); self.mode = Mode::Replay(self.tape.len()) }
            KeyCode::Char('f') => self.open_picker(Use::Mention), KeyCode::Char('e') => self.open_picker(Use::Edit), KeyCode::Char('p') => self.open_picker(Use::Project), KeyCode::Char('l') => self.open_picker(Use::Prompt),
            KeyCode::Char('t') => self.open_picker(Use::Theme), KeyCode::Char('u') => self.open_picker(Use::Queue), KeyCode::Char('i') => self.open_picker(Use::Attach), KeyCode::Char('P') => self.open_picker(Use::Switch),
            KeyCode::Char('C') => if self.demo { self.say("this is a demo session; there is no Claude to restart") } else if self.state.active() == 0 || self.confirm('C', 0, "Claude is working. Ctrl+Space C again restarts it anyway") { self.send(ToServer::Restart); self.say("restarting Claude with --continue") },
            KeyCode::Char('n') => { self.notify = !self.notify; self.say(if self.notify { "notifications on" } else { "notifications off" }) }
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('Q') => { self.send(ToServer::Stop); self.quit = true }
            _ => {}
        }
    }

    fn input(&mut self, e: Event) {
        match e {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let leader = k.modifiers.contains(KeyModifiers::CONTROL) && matches!(k.code, KeyCode::Char(' '));
                match self.mode {
                    Mode::Menu => return if leader { self.mode = Mode::Normal } else { self.command(k) },
                    Mode::Add(h) => { if let KeyCode::Char(c) = k.code && let Some(i) = Kind::KEYS.find(c) { let new = Kind::ALL[i]; if !self.layout.has(new) { if h == Place::Tab { self.layout.stack(self.focus, new); } else { self.layout.split(self.focus, new, h == Place::Beside); } } self.layout.show(new); self.focus = new; } return self.mode = Mode::Normal }
                    Mode::Replay(n) => return self.mode = match k.code { KeyCode::Left => Mode::Replay(n.saturating_sub(1)), KeyCode::Right => Mode::Replay((n + 1).min(self.tape.len())), KeyCode::Home => Mode::Replay(0), KeyCode::End => Mode::Replay(self.tape.len()), KeyCode::Char(' ') => { self.play = !self.play; Mode::Replay(if n == self.tape.len() { 0 } else { n }) } _ => { self.play = false; Mode::Normal } },
                    Mode::Pick => {
                        let Some(mut p) = self.picker.take() else { return self.mode = Mode::Normal };
                        let n = p.hits().len();
                        match k.code {
                            KeyCode::Esc => return self.mode = Mode::Normal,
                            KeyCode::Enter => { self.mode = Mode::Normal; return self.picked(p) }
                            KeyCode::Down => p.sel = (p.sel + 1).min(n.saturating_sub(1)), KeyCode::Up => p.sel = p.sel.saturating_sub(1),
                            KeyCode::Backspace => { p.query.pop(); p.sel = 0 } KeyCode::Char(c) => { p.query.push(c); p.sel = 0 } _ => {}
                        }
                        return self.picker = Some(p);
                    }
                    Mode::Normal => {}
                }
                if leader { self.mode = Mode::Menu }
                else if self.focus == Kind::Claude { self.vt.screen_mut().set_scrollback(0); let b = term::key(k, self.vt.screen().application_cursor()); self.send(ToServer::Input(B64.encode(b))) }
                else if self.focus == Kind::Brain && self.brain_input(k.code) {}
                else if self.focus == Kind::Extensions && matches!(k.code, KeyCode::Enter | KeyCode::Char('n' | ' ')) {
                    if k.code == KeyCode::Char('n') { return self.open_picker(Use::Skill) }
                    if k.code == KeyCode::Char(' ') { if let Some(i) = self.exts.get(self.sel(Kind::Extensions)).cloned() { self.toggle_ext(&i) } return }
                    let Some(i) = self.exts.get(self.sel(Kind::Extensions)).cloned() else { return };
                    match (i.group, i.file) { (_, Some(f)) => self.edit(&f), ("Plugins", _) => self.insert("/plugin"), _ => self.insert("/mcp") }
                }
                else if self.panel_key(k.code) {}
                else { match k.code {
                    KeyCode::Char('e') if self.focus == Kind::Workspace => if let Some(f) = self.repo.files.get(self.sel(Kind::Workspace)) { let f = git::git(&self.cwd, &["rev-parse", "--show-toplevel"]).map_or(self.cwd.clone(), |t| t.trim().into()).join(&f.1); self.edit(&f) },
                    KeyCode::Down | KeyCode::Char('j') => self.pick(true), KeyCode::Up | KeyCode::Char('k') => self.pick(false),
                    KeyCode::PageDown => (0..15).for_each(|_| self.pick(true)), KeyCode::PageUp => (0..15).for_each(|_| self.pick(false)),
                    KeyCode::Enter if matches!(self.focus, Kind::Git | Kind::Workspace) => { self.load_diff(); if !self.layout.has(Kind::Diff) { self.layout.split(self.focus, Kind::Diff, true); } }
                    KeyCode::Esc => self.focus = Kind::Claude, KeyCode::Char('?') => self.mode = Mode::Menu, _ => {}
                } }
            }
            Event::Paste(s) if self.focus == Kind::Tray => { // dropped files arrive as paths or file:// URLs
                for w in s.split(['\n', '\r']).flat_map(|l| if Path::new(l.trim()).exists() { vec![l.trim()] } else { l.split_whitespace().collect() }) {
                    let w = w.trim_matches(['\'', '"']); let w = w.strip_prefix("file://").unwrap_or(w);
                    if !w.is_empty() { self.add_tray(PathBuf::from(w)) }
                }
            }
            Event::Paste(s) if self.focus == Kind::Claude => {
                let s = if self.vt.screen().bracketed_paste() { format!("\x1b[200~{}\x1b[201~", s.replace("\x1b[201~", "")) } else { s };
                self.send(ToServer::Input(B64.encode(s)));
            }
            Event::Mouse(m) => self.mouse(m),
            Event::FocusGained => { self.seen_focus = true; self.fit_claude() }
            Event::FocusLost => self.seen_focus = false,
            Event::Resize(..) => { self.frames.clear(); for p in &mut self.pets { p.shown = None } self.house = None } // the resize clears the screen, images included
            _ => {}
        }
    }

    /// Keys of Tasks, Processes, Tray, and `+` (add to tray) in Workspace and Brain. True when used.
    fn panel_key(&mut self, k: KeyCode) -> bool {
        match (self.focus, k) {
            (Kind::Tasks, KeyCode::Char('d') | KeyCode::Delete) => { let i = self.sel(Kind::Tasks); if i < self.state.queue.len() { self.send(ToServer::Unqueue(i)) } }
            (Kind::Tasks, KeyCode::Char('u')) => self.open_picker(Use::Queue),
            (Kind::Processes, KeyCode::Char('x')) => {
                let Some(p) = self.snap.procs.get(self.sel(Kind::Processes)).cloned() else { return true };
                if p.depth == 0 { self.say("that is Claude itself; Ctrl+Space Q ends the session") }
                else if self.confirm('x', p.pid, &format!("x again stops {} (pid {})", p.name, p.pid)) {
                    let ok = Command::new("kill").args(["-TERM", &p.pid.to_string()]).status().is_ok_and(|s| s.success());
                    self.say(&if ok { format!("sent TERM to {} ({})", p.name, p.pid) } else { format!("could not stop {}", p.pid) });
                }
            }
            (Kind::Tray, KeyCode::Enter) => self.send_tray(),
            (Kind::Tray, KeyCode::Char('d') | KeyCode::Delete) => { let i = self.sel(Kind::Tray); if i < self.tray.len() { self.tray.remove(i); self.save_tray() } }
            (Kind::Tray, KeyCode::Char('c')) => { self.tray.clear(); self.save_tray() }
            (Kind::Tray, KeyCode::Char('v')) => self.paste_image(),
            (Kind::Tray, KeyCode::Char('a' | 'i')) => self.open_picker(Use::Attach),
            (Kind::Workspace, KeyCode::Char('+' | 'a')) => if let Some(f) = self.repo.files.get(self.sel(Kind::Workspace)).map(|f| f.1.clone()) { let top = git::git(&self.cwd, &["rev-parse", "--show-toplevel"]).map_or(self.cwd.clone(), |t| t.trim().into()); self.add_tray(top.join(f)) },
            (Kind::Brain, KeyCode::Char('a')) => if let Some(n) = self.brain.nodes.get(self.sel(Kind::Brain)).filter(|n| n.sort != Sort::Dir).map(|n| n.path.clone()) { self.add_tray(PathBuf::from(n)) },
            _ => return false,
        }
        true
    }

    fn mouse(&mut self, m: MouseEvent) {
        let at = Position::new(m.column, m.row);
        if let Some(h) = &self.drag {
            match m.kind {
                MouseEventKind::Drag(_) => { let h = h.clone(); let f = if h.horizontal { (m.column - h.span.x.min(m.column)) as f32 / h.span.width as f32 } else { (m.row - h.span.y.min(m.row)) as f32 / h.span.height as f32 }; self.layout.drag(&h.path, h.i, f) }
                MouseEventKind::Up(_) => self.drag = None, _ => {}
            }
            return;
        }
        if let (Some(g), MouseEventKind::Drag(_)) = (self.grab, m.kind) { let z = self.view.2; self.view.0 -= (m.column as f32 - g.0 as f32) * self.cw / z; self.view.1 -= (m.row as f32 - g.1 as f32) * self.ch / z; return self.grab = Some((m.column, m.row)) }
        if matches!(m.kind, MouseEventKind::Up(_)) { self.grab = None }
        if self.area(Kind::Brain).is_some_and(|r| r.contains(at)) { match m.kind {
            MouseEventKind::ScrollUp => return self.view.2 = (self.view.2 * 1.12).min(5.0), MouseEventKind::ScrollDown => return self.view.2 = (self.view.2 / 1.12).max(0.2),
            MouseEventKind::Down(_) => { self.focus = Kind::Brain; if let Some(h) = self.hits.iter().find(|h| h.0.contains(at)) { let i = h.1; self.sel.insert(Kind::Brain.title(), i); } else { self.grab = Some((m.column, m.row)) } return } _ => {}
        } }
        if let MouseEventKind::Down(_) = m.kind {
            if m.row == 0 && let Some(t) = self.tab_hits.iter().find(|t| (t.0..t.1).contains(&m.column)).map(|t| t.2.clone()) { return self.switch(t) }
            if let Some(p) = self.pets.iter_mut().find(|p| self.show_pets && (p.x / self.cw - m.column as f32).abs() < 3.0 && (p.y / self.ch - m.row as f32 - 0.5).abs() < 1.2) { return p.set(Act::Wave, 2.5) }
            let on_tab = self.areas.iter().any(|a| a.1.y == m.row && a.1.contains(at) && self.layout.tabs(a.0).len() > 1 && m.column > a.1.x + 1 && m.column < a.1.x + 3 + self.layout.tabs(a.0).iter().map(|k| k.title().chars().count() as u16 + 2).sum::<u16>());
            if let Some(h) = self.handles.iter().find(|h| h.at.contains(at) && !on_tab) { return self.drag = Some(h.clone()) }
            if let Some(a) = self.areas.iter().find(|a| a.1.contains(at)).copied() {
                self.focus = a.0;
                let (t, mut x) = (self.layout.tabs(a.0), a.1.x + 2); // same widths as the title text
                if t.len() > 1 && m.row == a.1.y && self.max.is_none() { for k in t { let w = k.title().chars().count() as u16 + (k == a.0) as u16; if (x..x + w + 1).contains(&m.column) { self.layout.show(k); return self.focus = k } x += w + 2 } }
            }
            if let Some(n) = self.nodes.iter().find(|n| n.0.contains(at)) { self.sel.insert(Kind::Network.title(), n.1); }
            if let (Kind::Git, Some(r)) = (self.focus, self.area(Kind::Git)) && r.contains(at) { let i = (m.row - r.y) as usize + self.git_top(r) ; if i > 0 { self.sel.insert(Kind::Git.title(), (i - 1).min(self.repo.commits.len().saturating_sub(1))); self.load_diff() } }
        }
        let Some(k) = self.areas.iter().find(|a| a.1.contains(at)).map(|a| a.0) else { return };
        if k == Kind::Claude {
            if let Some(r) = self.area(k).filter(|r| r.contains(at)) {
                if let Some(b) = term::mouse(m, m.column - r.x, m.row - r.y, self.vt.screen()) { self.send(ToServer::Input(B64.encode(b))) }
                else if self.vt.screen().mouse_protocol_mode() == vt100::MouseProtocolMode::None { // inline mode: our own scrollback
                    let n = self.vt.screen().scrollback();
                    match m.kind { MouseEventKind::ScrollUp => self.vt.screen_mut().set_scrollback(n + 3), MouseEventKind::ScrollDown => self.vt.screen_mut().set_scrollback(n.saturating_sub(3)), _ => {} }
                }
            }
        } else if matches!(m.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) { self.focus = k; for _ in 0..3 { self.pick(m.kind == MouseEventKind::ScrollDown) } }
    }
    fn git_top(&self, r: Rect) -> usize { (self.sel(Kind::Git) + 3).saturating_sub(r.height as usize) }

    fn lines(&self, k: Kind, r: Rect) -> Vec<Line<'static>> {
        let w = r.width as usize;
        let s = |t: String, c: Rgb| Span::styled(t, Style::new().fg(cell(c)));
        let mut v: Vec<Line> = vec![];
        match k {
            Kind::Workspace => {
                v.push(Line::from(s(cut(&self.cwd.to_string_lossy(), w), pal().cream)));
                if self.repo.is_repo {
                    v.push(Line::from(vec![s(format!("{} ", self.repo.branch), pal().clay), s(format!("staged {}  changed {}  new {}", self.repo.staged, self.repo.unstaged, self.repo.untracked), pal().sand)]));
                    if self.repo.worktrees.len() > 1 { v.push(Line::from(s(format!("{} worktrees", self.repo.worktrees.len()), pal().sand))) }
                } else { v.push(Line::from(s("not a git repository".into(), pal().dim))) }
                v.push(Line::default());
                if self.repo.is_repo && self.repo.files.is_empty() { v.push(Line::from(s("working tree clean".into(), pal().sage))) }
                let sel = self.sel(k);
                for (i, (xy, f)) in self.repo.files.iter().enumerate().skip((sel + 6).saturating_sub(r.height as usize)) {
                    let hot = self.touched.iter().any(|(p, t)| p.ends_with(f.as_str()) && self.now - t.0 < 4.0);
                    v.push(Line::from(vec![s(if i == sel && self.focus == k { "› ".into() } else { "  ".into() }, pal().clay), s(format!("{xy} "), if xy == "??" { pal().sky } else { pal().gold }), s(cut(f, w.saturating_sub(5)), if hot { pal().clay } else { pal().cream })]));
                }
            }
            Kind::Inspector if self.focus == Kind::Brain => {
                let i = self.sel(Kind::Brain);
                let Some(n) = self.brain.nodes.get(i) else { return v };
                v.push(Line::from(s(if n.path.is_empty() { "project root".into() } else { n.path.clone() }, pal().cream)));
                v.push(Line::from(s(format!("{:?} · {} connections", n.sort, n.deg).to_lowercase(), pal().sand)));
                v.push(Line::default());
                for e in self.brain.edges.iter().filter(|e| (e.a == i || e.b == i) && e.link != Link::Contains).take(r.height as usize) {
                    let (o, way) = if e.a == i { (e.b, e.link.label().to_owned()) } else { (e.a, match e.link { Link::Import => "imported by", Link::Tests => "tested by", _ => "linked from" }.to_owned()) };
                    v.push(Line::from(vec![s(format!("{way} "), pal().sand), s(self.brain.nodes[o].path.clone(), pal().cream), s(format!("  {}", e.proof), pal().dim)]));
                }
            }
            Kind::Extensions => {
                let sel = self.sel(k);
                let mut group = "";
                let mut rows: Vec<(bool, Line)> = vec![];
                for (i, x) in self.exts.iter().enumerate() {
                    if x.group != group { group = x.group; rows.push((false, Line::from(s(group.into(), pal().clay)))) }
                    let on = i == sel && self.focus == k;
                    let off = self.is_off(x);
                    rows.push((on, Line::from(vec![s(if on { "› ".into() } else { "  ".into() }, pal().clay), s(if off_key(x.group).is_some() { if off { "○ ".into() } else { "● ".into() } } else { String::new() }, if off { pal().dim } else { pal().sage }), s(format!("{} ", x.name), if off { pal().dim } else { pal().cream }), s(format!("{} ", x.scope), pal().sky), s(cut(if off { "off for this project" } else { &x.note }, w.saturating_sub(x.name.chars().count() + x.scope.len() + 7)), pal().dim)])));
                }
                let h = (r.height as usize).saturating_sub(2);
                let skip = rows.iter().position(|x| x.0).map_or(0, |p| (p + 3).saturating_sub(h));
                v.extend(rows.into_iter().skip(skip).take(h).map(|x| x.1));
                while v.len() <= h { v.push(Line::default()) }
                v.push(Line::from(s(cut("space on/off (Ctrl+Space C applies) · Enter opens · n new skill", w), pal().dim)));
            }
            Kind::Inspector => {
                let Some(a) = self.state.agents.get(self.sel(Kind::Network)) else { return v };
                let end = a.end.unwrap_or_else(server::now_ms);
                v.push(Line::from(s(a.title.clone(), pal().cream).patch_style(Style::new().add_modifier(Modifier::BOLD))));
                v.push(Line::from(s(format!("{} · {}", a.kind, model_name(a.model.as_deref())), pal().sand)));
                v.push(Line::from(vec![s(format!("{} {}", a.st.glyph(), a.st.label()), st_color(a.st)), s(if a.start > 0 { format!("  {}", span(end.saturating_sub(a.start))) } else { String::new() }, pal().dim)]));
                if !a.doing.is_empty() { v.push(Line::from(s(a.doing.clone(), pal().clay))) }
                if let Some(t) = &a.result { v.push(Line::default()); v.push(Line::from(s(t.clone(), pal().cream))) }
                if !a.files.is_empty() { v.push(Line::default()); v.push(Line::from(s("files it edited".into(), pal().dim))); for f in a.files.iter().rev().take(6) { v.push(Line::from(s(cut(f.strip_prefix(&*self.cwd.to_string_lossy()).unwrap_or(f).trim_start_matches('/'), w), pal().gold))) } }
                if !a.log.is_empty() { v.push(Line::default()); for (_, l) in a.log.iter().rev().take(r.height as usize) { v.push(Line::from(s(cut(l, w), pal().sand))) } }
            }
            Kind::Timeline => {
                let (n, sel) = (self.state.timeline.len(), self.sel(k));
                if n == 0 { v.push(Line::from(s("Events appear here once Claude starts working.".into(), pal().dim))) }
                let t0 = self.state.timeline.first().map_or(0, |e| e.ts);
                for e in self.state.timeline.iter().rev().skip(sel).take(r.height as usize) {
                    let c = match e.kind.as_str() { "PermissionRequest" => pal().gold, "PostToolUseFailure" | "StopFailure" => pal().rose, "SubagentStart" | "SubagentStop" => pal().sky, "Stop" | "TaskCompleted" => pal().sage, "UserPromptSubmit" => pal().clay, _ => pal().sand };
                    let what = e.text.clone().or_else(|| e.path.as_ref().map(|p| p.strip_prefix(&*self.cwd.to_string_lossy()).unwrap_or(p).trim_start_matches('/').to_owned())).unwrap_or_default();
                    v.push(Line::from(vec![s(format!("{:>7} ", span(e.ts - t0)), pal().dim), s(format!("{} ", e.tool.clone().filter(|_| e.kind.contains("Tool")).unwrap_or(e.kind.clone())), c), s(cut(&what, w.saturating_sub(24)), pal().cream)]));
                }
            }
            Kind::Tasks => {
                if !self.state.queue.is_empty() {
                    v.push(Line::from(s(format!("Queued prompts ({}) · d removes · u adds", self.state.queue.len()), pal().gold)));
                    for (i, q) in self.state.queue.iter().enumerate() { let on = i == self.sel(k) && self.focus == k; v.push(Line::from(vec![s(if on { "› ".into() } else { "  ".into() }, pal().clay), s(format!("{}. ", i + 1), pal().dim), s(cut(q, w.saturating_sub(6)), if on { pal().clay } else { pal().cream })])) }
                    v.push(Line::default());
                }
                if self.state.tasks.is_empty() { v.push(Line::from(s("Claude has not created tasks in this session.".into(), pal().dim))) }
                if !self.state.checks.is_empty() { let now = server::now_ms(); for c in self.state.checks.iter().rev().take(6) { v.push(Line::from(vec![{ let (t, col) = match c.ok { Some(true) => ("✓ passed ", pal().sage), Some(false) => ("✗ failed ", pal().rose), None => ("· ran ", pal().sand) }; s(t.into(), col) }, s(format!("{} ", c.name), pal().cream), s(ago((now.saturating_sub(c.ts) / 1000) as i64), pal().dim)])) } v.push(Line::default()) }
                for t in &self.state.tasks { v.push(Line::from(vec![s(if t.done { "✓ ".into() } else { "○ ".into() }, if t.done { pal().sage } else { pal().clay }), s(cut(&t.title, w.saturating_sub(2)), if t.done { pal().dim } else { pal().cream })])) }
            }
            Kind::Diff => {
                if self.diff.1.is_empty() { v.push(Line::from(s("Select a commit in Git or a file in Workspace.".into(), pal().dim))) }
                for l in self.diff.1.iter().skip(self.sel(k)).take(r.height as usize) {
                    let c = if l.starts_with("@@") { pal().sky } else if l.starts_with("diff ") || l.starts_with("+++") || l.starts_with("---") { pal().gold } else if l.starts_with('+') { pal().sage } else if l.starts_with('-') { pal().rose } else { pal().cream };
                    v.push(Line::from(s(cut(l, w), c)));
                }
            }
            Kind::Processes => {
                let sn = &self.snap;
                if sn.procs.is_empty() { v.push(Line::from(s(if self.demo { "Demo session: no Claude process to watch.".into() } else { "Waiting for Claude's process…".into() }, pal().dim))); return v }
                let spark: String = self.cpu.iter().rev().take(w.saturating_sub(24)).rev().map(|c| SPARK[((c / 100.0).min(1.0) * 7.0).round() as usize]).collect();
                v.push(Line::from(vec![s(format!("{} processes  ", sn.procs.len()), pal().cream), s(format!("CPU {:.0}%  ", sn.cpu), pal().clay), s(format!("RAM {:.0} MB", sn.mb), pal().sky)]));
                v.push(Line::from(s(spark, pal().clay)));
                v.push(Line::default());
                let sel = self.sel(k);
                let h = (r.height as usize).saturating_sub(5);
                for (i, p) in sn.procs.iter().enumerate().skip((sel + 3).saturating_sub(h)).take(h) {
                    let on = i == sel && self.focus == k;
                    let pad = "  ".repeat(p.depth.min(6));
                    let hot = if p.cpu > 50.0 { pal().rose } else if p.cpu > 5.0 { pal().gold } else { pal().sand };
                    v.push(Line::from(vec![s(if on { "› ".into() } else { "  ".into() }, pal().clay), s(format!("{:>4.0}% {:>5.0}M ", p.cpu, p.mb), hot), s(format!("{pad}{} ", p.name), if on { pal().clay } else { pal().cream }), s(cut(&p.cmd, w.saturating_sub(16 + pad.len() + p.name.len())), pal().dim)]));
                }
                while v.len() < r.height as usize - 1 { v.push(Line::default()) }
                v.push(Line::from(s(cut("x stops the selected process (asks first) · Claude's own children only", w), pal().dim)));
            }
            Kind::Tray => {
                if self.tray.is_empty() { for l in ["Files and images waiting to go to Claude.", "", "a  add a file      v  paste an image", "drop or paste paths here", "Enter puts them in Claude's prompt", "Also: a in Workspace and Brain"] { v.push(Line::from(s(l.into(), pal().dim))) } return v }
                let sel = self.sel(k);
                for (i, f) in self.tray.iter().enumerate() {
                    let on = i == sel && self.focus == k;
                    let rel = f.strip_prefix(&self.cwd).unwrap_or(f).to_string_lossy().into_owned();
                    let sz = std::fs::metadata(f).map(|m| size_of(m.len())).unwrap_or_default();
                    v.push(Line::from(vec![s(if on { "› ".into() } else { "  ".into() }, pal().clay), s(cut(&rel, w.saturating_sub(12)), if on { pal().clay } else { pal().cream }), s(format!("  {sz}"), pal().dim)]));
                }
                v.push(Line::default());
                v.push(Line::from(s(cut("Enter → Claude's prompt · d remove · c clear · a add · v image", w), pal().dim)));
            }
            Kind::Claude | Kind::Network | Kind::Git | Kind::Brain => {}
        }
        v
    }

    /// Agent cards: tidy tree when it fits, otherwise an indented list.
    fn network(&mut self, r: Rect, buf: &mut Buffer, cv: &mut Canvas, st: &State) {
        let (cw, ch) = (self.cw, self.ch);
        let n = st.agents.len();
        let kids = |id: &str| (0..n).filter(|i| st.agents[*i].parent.as_deref() == Some(id) && st.agents[*i].id != id).collect::<Vec<_>>();
        fn place(i: usize, d: usize, x: &mut f32, st: &State, kids: &dyn Fn(&str) -> Vec<usize>, out: &mut Vec<(usize, f32, usize)>) -> f32 {
            let k = if d < 8 { kids(&st.agents[i].id) } else { vec![] };
            let c = if k.is_empty() { *x += 1.0; *x - 1.0 } else { let v: Vec<f32> = k.iter().map(|k| place(*k, d + 1, x, st, kids, out)).collect(); (v[0] + v[v.len() - 1]) / 2.0 };
            out.push((i, c, d)); c
        }
        let (mut pos, mut leaves) = (vec![], 0.0);
        place(0, 0, &mut leaves, st, &kids, &mut pos);
        let deep = pos.iter().map(|p| p.2).max().unwrap_or(0) as u16 + 1;
        let (bw, bh) = (24u16.min(r.width / (leaves as u16).max(1)).saturating_sub(1), 5u16);
        let tree = bw >= 19 && deep * (bh + 2) <= r.height + 2;
        let top = (self.sel(Kind::Network) as u16 + 1).saturating_sub(r.height / 3);
        pos.sort_by_key(|p| p.0);
        if !tree { // depth-first order for the list
            fn walk(i: usize, d: usize, st: &State, kids: &dyn Fn(&str) -> Vec<usize>, out: &mut Vec<(usize, f32, usize)>) { out.push((i, 0.0, d)); if d < 8 { for k in kids(&st.agents[i].id) { walk(k, d + 1, st, kids, out) } } }
            pos.clear(); walk(0, 0, st, &kids, &mut pos);
        }
        let boxes: Vec<(usize, Rect)> = pos.iter().enumerate().filter_map(|(row, (i, c, d))| {
            let b = if tree {
                let slot = r.width as f32 / leaves;
                let gap = ((r.height + 2 - deep * (bh + 2)) / (deep + 1)).min(3);
                Rect::new(r.x + ((c + 0.5) * slot - bw as f32 / 2.0).max(0.0) as u16, r.y + gap + *d as u16 * (bh + 2 + gap), bw, bh)
            } else { Rect::new(r.x + 1 + (*d as u16).min(5) * 3, (r.y + row as u16 * 3).checked_sub(top * 3)?, r.width.saturating_sub(2 + (*d as u16).min(5) * 3), 2) };
            (b.y >= r.y && b.bottom() <= r.bottom()).then_some((*i, b))
        }).collect();
        let px = |b: &Rect| ((b.x - r.x) as f32 * cw, (b.y - r.y) as f32 * ch, b.width as f32 * cw, b.height as f32 * ch);
        let wire = |a: &Rect, b: &Rect, i: usize| {
            let ((ax, ay, aw, ah), (bx, by, bwid, _)) = (px(a), px(b));
            let sway = if self.calm { 0.0 } else { (self.now * 0.45 + i as f32 * 1.7).sin() * 5.0 };
            if tree { let (x0, y0, x1, y1) = (ax + aw / 2.0, ay + ah, bx + bwid / 2.0, by); let m = (y1 - y0) * 0.6; [(x0, y0), (x0 + sway, y0 + m), (x1 - sway, y1 - m), (x1, y1)] }
            else { let (x0, y0, y1) = (ax + 14.0, ay + ah, by + ch); [(x0, y0), (x0, y1), (x0, y1), (bx, y1)] }
        };
        for (i, b) in &boxes {
            let a = &st.agents[*i];
            let Some(p) = a.parent.as_ref().and_then(|p| boxes.iter().find(|x| st.agents[x.0].id == *p)) else { continue };
            let w = wire(&p.1, b, *i);
            let grow = ease((self.now - self.seen.get(&a.id).copied().unwrap_or(-9.0)) / 0.8);
            let c = mix(pal().line, st_color(a.st), if a.st == St::Running { 0.75 } else { 0.4 });
            let mut last = w[0];
            for s in 1..=24 { let t = s as f32 / 24.0; if t > grow { break } let q = at(w, t); cv.line(last, q, 2.0, c, 1.0); last = q }
            for pulse in self.pulses.iter().filter(|x| x.agent == a.id) { // real delegation or result, travelling in its real direction
                let t = (self.now - pulse.at) / 5.0;
                for tail in 0..7 { let t = t - tail as f32 * 0.018; if (0.0..=1.0).contains(&t) { let e = ease(t); let q = at(w, if pulse.down { e } else { 1.0 - e }); let f = 1.0 - tail as f32 / 7.0; let c = if pulse.down { pal().clay } else { pal().sage };
                    if tail == 0 { cv.glow(q.0, q.1, 13.0, c, 0.7) } cv.dot(q.0, q.1, 1.2 + 2.2 * f, mix(c, pal().cream, 0.5 * f), f) } }
            }
        }
        self.nodes.clear();
        for (i, b) in &boxes {
            let (a, (x, y, w, h)) = (&st.agents[*i], px(b));
            let c = st_color(a.st);
            let grow = ease((self.now - self.seen.get(&a.id).copied().unwrap_or(-9.0)) / 0.8);
            let breath = if self.calm { 0.5 } else { 0.5 + 0.5 * (self.now * 1.57 + *i as f32).sin() };
            if matches!(a.st, St::Running | St::Waiting) { cv.halo(&mut self.halos, x, y, w, h, c, (0.35 + 0.65 * breath) * grow) }
            let on = self.sel(Kind::Network) == *i;
            cv.card(x + 1.0, y + 1.0, w - 2.0, h - 2.0, 9.0, (mix(pal().card, c, if a.st == St::Running { 0.14 } else { 0.05 }), grow), (if on { pal().cream } else { mix(pal().line, c, 0.75) }, grow));
            let t = self.now + *i as f32 * 1.3;
            let pose = match a.st {
                St::Running if !self.calm => Pose { arms: ((t * 2.5) as i8 % 2, ((t * 2.5) as i8 + 1) % 2), look: ((t * 0.6) as i8 % 3) - 1, eyes: if t % 4.1 > 3.95 { mascot::Eyes::Shut } else { mascot::Eyes::Open }, ..Pose::default() },
                St::Waiting => Pose { arms: (0, -2 - 2 * ((t * 2.0) as i8 % 2)), ..Pose::default() },
                St::Done => Pose { low: 2, arms: (1, 1), eyes: mascot::Eyes::Happy, ..Pose::default() },
                St::Failed => Pose { low: 1, arms: (2, 2), eyes: mascot::Eyes::Shut, ..Pose::default() }, _ => Pose::default() };
            let sc = if tree { (h - 22.0) / mascot::H as f32 } else { h / mascot::H as f32 }.min(3.0);
            cv.sprite(&mascot::draw(mascot::who(a.model.as_deref()), &pose), x + 6.0, y + h - sc * mascot::H as f32 - if tree { 12.0 } else { 0.0 }, sc, grow * if a.st == St::Done { 0.75 } else { 1.0 });
            if grow > 0.6 {
                let tx = b.x + ((6.0 + sc * mascot::W as f32) / cw).ceil() as u16;
                let tw = b.right().saturating_sub(tx + 1) as usize;
                let doing = if a.doing.is_empty() { a.st.label().to_owned() } else { a.doing.clone() };
                let rows = if tree { vec![(cut(&a.title, tw), pal().cream), (cut(&model_name(a.model.as_deref()), tw), pal().sand), (cut(&format!("{} {}", a.st.glyph(), doing), tw), c)] } else { vec![(cut(&a.title, tw), pal().cream), (cut(&format!("{} {} · {}", a.st.glyph(), model_name(a.model.as_deref()), doing), tw), c)] };
                for (k, (t, c)) in rows.into_iter().enumerate() { buf.set_string(tx, b.y + k as u16 + tree as u16, t, Style::new().fg(cell(c))); }
            }
            self.nodes.push((*b, *i));
        }
        if n == 1 && r.height > 9 { buf.set_string(r.x + 1, r.bottom() - 1, cut("Subagents will branch out from here when Claude starts them.", r.width as usize - 2), Style::new().fg(cell(pal().dim))); }
    }

    fn brain_input(&mut self, k: KeyCode) -> bool {
        match k {
            KeyCode::Char('+' | '=') => self.view.2 = (self.view.2 * 1.2).min(5.0), KeyCode::Char('-') => self.view.2 = (self.view.2 / 1.2).max(0.2),
            KeyCode::Char('0') => self.view = (0.0, 0.0, 1.0), KeyCode::Char('/') => self.open_picker(Use::BrainNode), KeyCode::Char('t') => self.layer = (self.layer + 1) % 4,
            KeyCode::Enter => if let Some(n) = self.brain.nodes.get(self.sel(Kind::Brain)).filter(|n| n.sort != Sort::Dir) { let f = self.cwd.join(&n.path); self.edit(&f) },
            KeyCode::Char('@') => if let Some(n) = self.brain.nodes.get(self.sel(Kind::Brain)) { let t = format!("@{} ", n.path); self.insert(&t) },
            KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right => {
                let Some(c) = self.brain.nodes.get(self.sel(Kind::Brain)) else { return true };
                let (ux, uy) = match k { KeyCode::Up => (0.0, -1.0), KeyCode::Down => (0.0, 1.0), KeyCode::Left => (-1.0, 0.0), _ => (1.0, 0.0) };
                let best = self.brain.nodes.iter().enumerate().filter_map(|(i, n)| { let (dx, dy) = (n.x - c.x, n.y - c.y); let f = dx * ux + dy * uy; let side = (dx * uy).abs() + (dy * ux).abs(); (f > 1.0).then_some((i, f + 2.2 * side)) }).min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((i, _)) = best { self.sel.insert(Kind::Brain.title(), i); }
            }
            _ => return false,
        }
        true
    }

    /// What the Brain picture depends on. None while something on it is moving.
    fn brain_key(&self) -> Option<String> {
        let busy = self.touched.values().any(|t| self.now - t.0 < 8.2) || self.state.agents.iter().any(|a| a.at.is_some() && matches!(a.st, St::Running | St::Waiting));
        let rest = self.pos.iter().zip(&self.brain.nodes).all(|(p, n)| *p == (n.x, n.y));
        (!busy && rest && !self.pos.is_empty()).then(|| format!("{:?} {} {} {} {}", self.view, self.layer, self.sel(Kind::Brain), self.focus == Kind::Brain, self.brain.nodes.iter().map(|n| n.x + n.y).sum::<f32>()))
    }

    /// With `paint` off only labels are drawn; the picture on screen is still right.
    fn brain(&mut self, r: Rect, buf: &mut Buffer, cv: &mut Canvas, paint: bool) {
        let n = self.brain.nodes.len();
        if n == 0 { buf.set_string(r.x + 1, r.y, "Reading the project…", Style::new().fg(cell(pal().dim))); return }
        let (w, h) = (r.width as f32 * self.cw, r.height as f32 * self.ch);
        // Fit the settled graph, then apply the user's zoom and pan.
        let side = |f: fn(&brain::Node) -> f32| self.brain.nodes.iter().map(f).fold((f32::MAX, f32::MIN), |m, v| (m.0.min(v), m.1.max(v)));
        let ((x0, x1), (y0, y1)) = (side(|n| n.x), side(|n| n.y));
        let z = ((w - 170.0) / (x1 - x0).max(120.0)).min((h - 70.0) / (y1 - y0).max(120.0)).clamp(0.15, 2.4) * self.view.2;
        let (vx, vy) = (self.view.0 + (x0 + x1) / 2.0 + 25.0 / z, self.view.1 + (y0 + y1) / 2.0);
        let p: Vec<(f32, f32)> = self.pos.iter().map(|q| (w / 2.0 + (q.0 - vx) * z, h / 2.0 + (q.1 - vy) * z)).collect();
        let sel = self.sel(Kind::Brain).min(n - 1);
        let root = self.cwd.to_string_lossy().into_owned();
        let rel = |f: &str| f.strip_prefix(&root).unwrap_or(f).trim_start_matches('/').to_owned();
        let hot: HashMap<String, (f32, bool)> = self.touched.iter().map(|(f, t)| (rel(f), (1.0 - (self.now - t.0) / 8.0, t.1))).filter(|x| x.1.0 > 0.0).collect();
        let near: HashSet<usize> = self.brain.edges.iter().filter(|e| (e.a == sel || e.b == sel) && self.edges_on(e.link)).flat_map(|e| [e.a, e.b]).collect();
        let thin = (170.0 / self.brain.edges.len().max(1) as f32).sqrt().clamp(0.28, 1.0);
        if paint { for e in &self.brain.edges {
            let on = (e.a == sel || e.b == sel) && self.focus == Kind::Brain;
            let (c, a) = match e.link { Link::Contains => (pal().line, 0.8), Link::Import => (pal().clay, 0.30), Link::Mention => (pal().sky, 0.34), Link::Tests => (pal().sage, 0.5) };
            if !self.edges_on(e.link) && e.link != Link::Contains { continue }
            let (q, t) = (p[e.a], p[e.b]);
            let m = ((q.0 + t.0) / 2.0 + (t.1 - q.1) * 0.10, (q.1 + t.1) / 2.0 - (t.0 - q.0) * 0.10);
            if e.link == Link::Contains { cv.line(q, t, 1.0, c, if on { 1.0 } else { a }) } else { cv.curve([q, m, m, t], if on { 1.8 } else { 1.1 }, c, if on { 0.95 } else { a * thin }) }
        }
        for (i, q) in self.brain.nodes.iter().enumerate() {
            let c = match q.sort { Sort::Dir => pal().sand, Sort::Code => pal().clay, Sort::Doc => pal().sky, Sort::Test => pal().sage, Sort::Config => pal().gold, Sort::Other => pal().dim };
            let rad = (2.2 + (q.deg as f32).sqrt() * 0.9).min(9.0) * z.clamp(0.7, 1.5);
            if let Some((f, write)) = hot.get(&q.path) { let c = if *write { pal().clay } else { pal().sky }; cv.glow(p[i].0, p[i].1, 16.0 + 22.0 * f, c, 0.85 * f); cv.ring(p[i].0, p[i].1, rad + 5.0 * f, 1.5, pal().cream, *f) }
            if q.sort == Sort::Dir { cv.ring(p[i].0, p[i].1, rad, 1.6, c, 0.9) } else { cv.dot(p[i].0, p[i].1, rad, c, 0.95) }
            if i == sel { cv.ring(p[i].0, p[i].1, rad + 4.0, 1.6, pal().cream, 1.0) }
        }
        // An agent stands at the file its last tool call named.
        for (k, a) in self.state.agents.iter().enumerate().filter(|a| matches!(a.1.st, St::Running | St::Waiting)) {
            let Some(i) = a.at.as_ref().and_then(|(_, f)| { let f = rel(f); self.brain.nodes.iter().position(|q| q.path == f) }) else { continue };
            let t = self.now + k as f32; let sc = 2.0;
            cv.sprite(&mascot::draw(mascot::who(a.model.as_deref()), &Pose { arms: ((t * 2.5) as i8 % 2, (t * 2.5 + 1.0) as i8 % 2), ..Pose::default() }), p[i].0 - mascot::W as f32 * sc / 2.0, p[i].1 - mascot::H as f32 * sc - 5.0, sc, 1.0);
        } }
        // Labels: selection and its neighbours first, then the best connected, only where there is room.
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|i| (*i != sel, !hot.contains_key(&self.brain.nodes[*i].path), !(near.contains(i) && self.focus == Kind::Brain), std::cmp::Reverse(self.brain.nodes[*i].deg)));
        let (mut taken, mut left): (Vec<Rect>, usize) = (vec![Rect::new(r.x, r.bottom() - 1, r.width, 1)], (26.0 * self.view.2 * self.view.2) as usize + near.len().min(24));
        self.hits.clear();
        for i in order {
            let (cx, cy) = ((p[i].0 / self.cw).floor(), (p[i].1 / self.ch).floor());
            if cx < 0.0 || cy < 0.0 || cx >= r.width as f32 || cy >= r.height as f32 { continue }
            let (cx, cy) = (r.x + cx as u16, r.y + cy as u16);
            self.hits.push((Rect::new(cx.saturating_sub(1), cy, 3, 1), i));
            if left == 0 { continue }
            let path = &self.brain.nodes[i].path;
            let name = if path.is_empty() { self.cwd.file_name().unwrap_or_default().to_string_lossy().into_owned() } else { cut(path.rsplit('/').next().unwrap_or(path), 26) };
            let b = Rect::new(cx + 2, cy, name.chars().count() as u16, 1);
            let room = Rect::new(b.x.saturating_sub(1), b.y, b.width + 2, 1);
            if b.right() > r.right() || taken.iter().any(|t| t.intersects(room)) { continue }
            buf.set_string(b.x, b.y, &name, Style::new().fg(cell(if i == sel || (near.contains(&i) && self.focus == Kind::Brain) { pal().cream } else { pal().sand })));
            taken.push(room); left -= 1;
        }
        let hid = if self.brain.hidden > 0 { format!(" · {} more files not drawn", self.brain.hidden) } else { String::new() };
        buf.set_string(r.x + 1, r.bottom() - 1, cut(&format!("{}{hid} · t layer  / find  +- zoom  @ mention  a tray  Enter open", ["all links", "imports", "doc links", "tests"][self.layer]), r.width as usize - 2), Style::new().fg(cell(pal().dim)));
    }

    fn graph(&mut self, r: Rect, buf: &mut Buffer, cv: &mut Canvas) {
        if !self.repo.is_repo { buf.set_string(r.x + 1, r.y, "not a git repository", Style::new().fg(cell(pal().dim))); return }
        let (cw, ch) = (self.cw, self.ch);
        let (top, sel) = (self.git_top(r), self.sel(Kind::Git));
        let lanes = self.repo.commits.iter().skip(top).take(r.height as usize).flat_map(|c| c.edges.iter().map(|e| e.0.max(e.1)).chain([c.lane])).max().unwrap_or(0).min(9);
        let x = |l: usize| 9.0 + l.min(10) as f32 * cw * 1.5;
        let tx = r.x + ((x(lanes) + 10.0) / cw).ceil() as u16;
        let y = |row: usize| (row as f32 + 0.5) * ch - top as f32 * ch;
        let now = server::now_ms() as i64 / 1000;
        let head = self.repo.commits.iter().position(|c| c.hash == self.repo.head);
        let dirty = self.repo.staged + self.repo.unstaged + self.repo.untracked;
        let pulse = if self.calm { 0.5 } else { 0.5 + 0.5 * (self.now * 1.4).sin() };
        if top == 0 { // row 0 is the working tree, never a commit
            let l = head.map_or(0, |h| self.repo.commits[h].lane);
            if dirty > 0 { cv.ring(x(l), y(0), 3.6, 1.5, pal().gold, 0.6 + 0.4 * pulse); if head == Some(0) { for k in 0..3 { let a = y(0) + 5.0 + k as f32 * 4.0; cv.line((x(l), a), (x(l), a + 1.5), 1.5, pal().gold, 0.6) } } }
            let t = if dirty > 0 { format!("{dirty} uncommitted on {}", self.repo.branch) } else { format!("{} · clean", self.repo.branch) };
            buf.set_string(tx, r.y, cut(&t, r.right().saturating_sub(tx) as usize), Style::new().fg(cell(if dirty > 0 { pal().gold } else { pal().sage })));
        }
        for (i, c) in self.repo.commits.iter().enumerate().skip(top.saturating_sub(1)).take(r.height as usize + 1) {
            let yy = y(i + 1);
            for (a, b, l) in &c.edges { let (p, q) = ((x(*a), yy), (x(*b), yy + ch)); cv.curve([p, (p.0, yy + ch * 0.6), (q.0, yy + ch * 0.4), q], 2.0, pal().lanes()[l % 6], 0.8) }
        }
        for (i, c) in self.repo.commits.iter().enumerate().skip(top.saturating_sub(1)) {
            let (yy, row) = (y(i + 1), (i + 1).wrapping_sub(top));
            if row >= r.height as usize { if i + 1 > top { break } continue }
            let (col, xx) = (pal().lanes()[c.lane % 6], x(c.lane));
            let born = self.born.get(&c.hash).map_or(1.0, |t| ease((self.now - t) / 1.3));
            if born < 1.0 { cv.glow(xx, yy, 26.0 * born, col, 1.0 - born); cv.ring(xx, yy, 4.0 + 16.0 * born, 1.5, pal().cream, 1.0 - born) }
            if Some(i) == head { cv.glow(xx, yy, 11.0 + 2.0 * pulse, col, 0.35 + 0.25 * pulse); cv.dot(xx, yy, 5.0 * born, col, 1.0); cv.dot(xx, yy, 2.2 * born, pal().bg, 1.0) }
            else if c.parents.len() > 1 { cv.dot(xx, yy, 4.2 * born, col, 1.0); cv.dot(xx, yy, 2.6 * born, pal().bg, 1.0) } else { cv.dot(xx, yy, 3.7 * born, col, 1.0) }
            let (yc, mut cx) = (r.y + row as u16, tx);
            let when = ago(now - c.time);
            let end = r.right().saturating_sub(when.len() as u16 + 1);
            for f in c.refs.iter().take(2) { let t = cut(&format!(" {} ", f.replace("HEAD -> ", "")), 22); if cx + (t.chars().count() as u16) < end { buf.set_string(cx, yc, &t, Style::new().fg(cell(pal().bg)).bg(cell(if f.starts_with("tag") { pal().gold } else { col }))); cx += t.chars().count() as u16 + 1 } }
            let on = i == sel && self.focus == Kind::Git;
            buf.set_string(cx, yc, cut(&c.subject, end.saturating_sub(cx + 1) as usize), Style::new().fg(cell(if on { pal().clay } else { pal().cream })).add_modifier(if on { Modifier::BOLD } else { Modifier::empty() }));
            buf.set_string(end, yc, when, Style::new().fg(cell(pal().dim)));
        }
    }

    /// Name, then the other running projects as tabs a click switches to.
    fn header(&mut self, buf: &mut Buffer, w: u16) {
        let name = self.cwd.file_name().unwrap_or_default().to_string_lossy().into_owned();
        buf.set_line(1, 0, &Line::from(vec![Span::styled("claudarium", Style::new().fg(cell(pal().clay)).add_modifier(Modifier::BOLD)), Span::styled(format!("  {name}"), Style::new().fg(cell(pal().cream))),
            Span::styled(if self.demo { "  DEMO DATA" } else { "" }, Style::new().fg(cell(pal().gold)))]), w);
        self.tab_hits.clear();
        let mut x = 15 + name.chars().count() as u16 + if self.demo { 11 } else { 0 };
        let others: Vec<PathBuf> = self.others.iter().filter(|p| **p != self.cwd).cloned().collect();
        if others.is_empty() || self.detached { return }
        buf.set_string(x, 0, "│", Style::new().fg(cell(pal().line))); x += 2;
        for o in others {
            let t = format!("● {}", o.file_name().unwrap_or_default().to_string_lossy());
            let n = t.chars().count() as u16;
            if x + n + 2 > w.saturating_sub(16) { break }
            buf.set_string(x, 0, &t, Style::new().fg(cell(pal().sand)));
            buf.set_string(x, 0, "●", Style::new().fg(cell(pal().sage)));
            self.tab_hits.push((x, x + n, o)); x += n + 2;
        }
    }
    fn footer(&self, buf: &mut Buffer, r: Rect) {
        let y = r.height - 1;
        let s = &self.state.status;
        let mut left = vec![];
        if let Some(m) = s["model"]["display_name"].as_str() { left.push(m.to_owned()) }
        if let Some(e) = s["effort"]["level"].as_str() { left.push(e.to_owned()) }
        if let Some(p) = s["context_window"]["used_percentage"].as_f64() { left.push(format!("context {p:.0}%")) }
        for (k, n) in [("five_hour", "5h"), ("seven_day", "week")] { if let Some(p) = s["rate_limits"][k]["used_percentage"].as_f64() { left.push(format!("{n} {p:.0}%")) } }
        let a = self.state.active();
        if a > 0 { left.push(format!("{a} working")) }
        if let Some(c) = self.exited { left = vec![format!("Claude has exited{}. Ctrl+Space then q closes this window.", c.map_or(String::new(), |c| format!(" (code {c})")))] }
        if let Mode::Replay(_) = self.mode { left = vec![format!("Replay of {}: ←/→ step, Home/End jump, space plays, Esc ends", self.tape_name)] }
        if self.now < self.note.1 { left = vec![self.note.0.clone()] }
        let hint = if self.focus == Kind::Claude { "typing goes to Claude   Ctrl+Space menu " } else { "arrows select   Esc Claude   Ctrl+Space menu " };
        buf.set_string(1, y, cut(&left.join("   "), (r.width as usize).saturating_sub(hint.len() + 3)), Style::new().fg(cell(pal().sand)));
        if r.width as usize > hint.len() { buf.set_string(r.width - hint.len() as u16, y, hint, Style::new().fg(cell(pal().dim))); }
    }

    /// Draw cells into `buf` and graphics escapes into `gfx`.
    fn draw(&mut self, buf: &mut Buffer, gfx: &mut Vec<u8>) -> Option<Position> {
        let size = buf.area;
        if size.width < 20 || size.height < 8 { buf.set_string(0, 0, "window too small", Style::new()); return None }
        self.relayout(size);
        self.header(buf, size.width);
        let overlay = !matches!(self.mode, Mode::Normal | Mode::Replay(_));
        let replay = if let Mode::Replay(n) = self.mode { let mut s = State::default(); for e in &self.tape[..n.min(self.tape.len())] { s.apply(e); } Some((n, s)) } else { None };
        for a in &self.state.agents { let t = if self.live && !self.calm { self.now } else { -9.0 }; self.seen.entry(a.id.clone()).or_insert(t); }
        let (mut cur, mut used) = (None, vec![]);
        for (k, r) in self.areas.clone() {
            let on = k == self.focus;
            let title = match (&replay, k) { (Some((n, s)), Kind::Network) => format!(" Agents · REPLAY {n}/{} · {} working ", self.tape.len(), s.active()), _ => { let t = self.layout.tabs(k); if t.len() > 1 && self.max.is_none() { format!(" {} ", t.iter().map(|x| if *x == k { format!("▸{}", x.title()) } else { x.title().into() }).collect::<Vec<_>>().join("  ")) } else { format!(" {} ", k.title()) } } };
            Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(cell(if on { pal().clay } else { pal().line }))).title(Span::styled(title, Style::new().fg(cell(if on { pal().cream } else { pal().sand })))).render(r, buf);
            let inner = Rect::new(r.x + 1, r.y + 1, r.width - 2, r.height - 2);
            match k {
                Kind::Claude => { term::draw(self.vt.screen(), inner, buf); let (y, x) = self.vt.screen().cursor_position(); if on && !overlay && self.vt.screen().scrollback() == 0 && !self.vt.screen().hide_cursor() && x < inner.width && y < inner.height { cur = Some(Position::new(inner.x + x, inner.y + y)) } }
                Kind::Network | Kind::Git | Kind::Brain => if let Some(mut cv) = Canvas::new(inner, self.cw, self.ch, self.kitty) {
                    if k == Kind::Git { self.graph(inner, buf, &mut cv) } else if k == Kind::Brain {
                        let key = self.brain_key();
                        let still = self.kitty && key.is_some() && key == self.brain_was && self.frames.get(&(100 + k as u32)).is_some_and(|f| f.0 == inner);
                        self.brain(inner, buf, &mut cv, !still);
                        self.brain_was = key;
                        if still { used.push(100 + k as u32); continue }
                    } else { let st = replay.as_ref().map_or_else(|| self.state.clone(), |r| r.1.clone()); self.network(inner, buf, &mut cv, &st) }
                    if !self.kitty { cv.to_cells(inner, buf) } else {
                        let id = 100 + k as u32; used.push(id);
                        if self.frames.get(&id).is_some_and(|f| f.0 == inner && f.1 == cv.pm.data()) { continue }
                        self.n += 1;
                        let _ = write!(gfx, "\x1b[{};{}H", inner.y + 1, inner.x + 1);
                        transmit(gfx, &cv.pm, id, self.n, "T,C=1,z=-1073741830,p=1"); self.frames.insert(id, (inner, cv.pm.take()));
                    }
                },
                Kind::Tray => {
                    let t = Rect::new(inner.x + 1, inner.y, inner.width.saturating_sub(2), inner.height);
                    let lines = self.lines(k, t);
                    let rows = lines.len() as u16;
                    Paragraph::new(lines).render(t, buf);
                    let room = Rect::new(t.x, t.y + rows + 1, t.width, t.height.saturating_sub(rows + 1));
                    let Some(f) = self.tray.get(self.sel(Kind::Tray)).cloned().filter(|_| self.kitty && room.height >= 4) else { continue };
                    if self.thumb.as_ref().map(|t| &t.0) != Some(&f) {
                        let png = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) && std::fs::metadata(&f).is_ok_and(|m| m.len() < 30 << 20);
                        self.thumb = Some((f.clone(), png.then(|| tiny_skia::Pixmap::load_png(&f).ok()).flatten()));
                    }
                    let Some((_, Some(img))) = &self.thumb else { continue };
                    let Some(mut cv) = Canvas::new(room, self.cw, self.ch, true) else { continue };
                    let (w, h) = (room.width as f32 * self.cw, room.height as f32 * self.ch);
                    let sc = (w / img.width() as f32).min(h / img.height() as f32).min(1.0);
                    cv.card(0.5, 0.5, img.width() as f32 * sc + 7.0, img.height() as f32 * sc + 7.0, 6.0, (pal().card, 1.0), (pal().line, 1.0));
                    cv.image(img, 4.0, 4.0, (sc * (1.0 - 8.0 / w.max(h))).max(0.01));
                    let id = 100 + k as u32; used.push(id);
                    if self.frames.get(&id).is_some_and(|f| f.0 == room && f.1 == cv.pm.data()) { continue }
                    self.n += 1;
                    let _ = write!(gfx, "\x1b[{};{}H", room.y + 1, room.x + 1);
                    transmit(gfx, &cv.pm, id, self.n, "T,C=1,z=-1073741830,p=1"); self.frames.insert(id, (room, cv.pm.take()));
                }
                _ => { let t = Rect::new(inner.x + 1, inner.y, inner.width.saturating_sub(2), inner.height); Paragraph::new(self.lines(k, t)).wrap(Wrap { trim: false }).render(t, buf) }
            }
        }
        for id in self.images.drain(..) { if !used.contains(&id) { self.frames.remove(&id); let _ = write!(gfx, "\x1b_Ga=d,d=I,q=2,i={id}\x1b\\"); } }
        self.images = used;
        if self.diff.0.is_empty() && self.repo.is_repo && self.areas.iter().any(|a| a.0 == Kind::Diff) { self.load_diff() }
        self.footer(buf, size);
        self.pets_out(gfx);
        if overlay { self.menu(buf, size) }
        cur
    }

    fn menu(&self, buf: &mut Buffer, size: Rect) {
        if let Some(p) = &self.picker {
            let (w, h) = (84.min(size.width), 20.min(size.height));
            let r = Rect::new((size.width - w) / 2, (size.height - h) / 3, w, h);
            let hits = p.hits();
            let room = h as usize - 4;
            let mut v = vec![Line::from(vec![Span::styled("› ", Style::new().fg(cell(pal().clay))), Span::styled(format!("{}▏", p.query), Style::new().fg(cell(pal().cream)))]), Line::default()];
            if hits.is_empty() { v.push(Line::styled(match p.kind { Use::Skill => "lowercase letters, digits and dashes", Use::Prompt => "one prompt per line in ~/.local/state/claudarium/prompts.txt", _ => "nothing matches" }, Style::new().fg(cell(pal().dim)))) }
            for (i, t) in hits.iter().enumerate().skip((p.sel + 1).saturating_sub(room)).take(room) { v.push(Line::styled(cut(t, w as usize - 4), Style::new().fg(cell(if i == p.sel { pal().clay } else { pal().cream })))) }
            Clear.render(r, buf);
            return Paragraph::new(v).style(Style::new().bg(cell(pal().sheet))).block(Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(cell(pal().clay))).title(format!(" {} ", p.title))).render(r, buf);
        }
        let rows: Vec<(String, String)> = if let Mode::Add(_) = self.mode { Kind::ALL.iter().enumerate().map(|(i, k)| (Kind::KEYS[i..i + 1].to_owned(), format!("{}{}", k.title(), if self.layout.has(*k) { "  (open)" } else { "" }))).collect() } else { MENU.iter().map(|m| (m.0.into(), m.1.into())).collect() };
        // Two columns when one would not fit the height.
        let two = rows.len() as u16 + 2 > size.height && size.width >= 110;
        let per = if two { rows.len().div_ceil(2) } else { rows.len() };
        let (w, h) = ((if two { 140 } else { 76 }).min(size.width), (per as u16 + 2).min(size.height));
        let r = Rect::new((size.width - w) / 2, (size.height - h) / 2, w, h);
        Clear.render(r, buf);
        let col = (w as usize - 2) / if two { 2 } else { 1 };
        let item = |(k, t): &(String, String)| vec![Span::styled(format!("{k:>5}  "), Style::new().fg(cell(pal().clay)).add_modifier(Modifier::BOLD)), Span::styled(format!("{:<1$}", cut(t, col.saturating_sub(8)), col.saturating_sub(7)), Style::new().fg(cell(pal().cream)))];
        Paragraph::new((0..per).map(|i| Line::from([rows.get(i), if two { rows.get(i + per) } else { None }].into_iter().flatten().flat_map(item).collect::<Vec<_>>())).collect::<Vec<_>>())
            .style(Style::new().bg(cell(pal().sheet))).block(Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(cell(pal().clay))).title(format!(" {} ", self.focus.title()))).render(r, buf);
    }

    /// Residents walk along panel tops, never on a ledge whose space above belongs to Claude's terminal.
    fn pets_out(&mut self, gfx: &mut Vec<u8>) {
        let show = self.show_pets && !self.detached && self.kitty;
        let lit = self.state.agents.iter().skip(1).any(|a| matches!(a.st, St::Running | St::Waiting));
        let key = if lit && !self.calm { 1 + (self.now * 1.2) as u32 % 4 } else { lit as u32 };
        let want = show.then_some(900 + key);
        if want != self.house {
            if let Some(o) = self.house { let _ = write!(gfx, "\x1b_Ga=d,d=I,q=2,i={o}\x1b\\"); }
            if let Some(id) = want {
                let (w, h) = (mascot::W as f32 * mascot::SCALE, mascot::H as f32 * mascot::SCALE);
                if let Some(mut cv) = Canvas::new(Rect::new(0, 0, 1, 1), w, h, true) {
                    cv.sprite(&mascot::house(lit, key as u8), 0.0, 0.0, mascot::SCALE, 1.0);
                    let (l, t) = ((self.door() - w / 2.0).max(0.0), (3.45 * self.ch - h + 2.0).max(0.0));
                    let (cx, cy) = ((l / self.cw) as u32, (t / self.ch) as u32);
                    self.n += 1;
                    let _ = write!(gfx, "\x1b[{};{}H", cy + 1, cx + 1);
                    transmit(gfx, &cv.pm, id, self.n, &format!("T,C=1,z=-1073741828,p=1,X={},Y={}", (l - cx as f32 * self.cw) as u32, (t - cy as f32 * self.ch) as u32));
                }
            }
            self.house = want;
        }
        let half = mascot::W as f32 * mascot::SCALE / 2.0;
        let hide = !self.show_pets || self.detached;
        for i in 0..self.pets.len() {
            let (who, pose, x, y) = { let p = &self.pets[i]; (p.who, p.pose(), p.x, p.y) };
            let (old, pid) = (self.pets[i].shown, self.pets[i].id);
            if hide || y < 0.0 || !self.kitty {
                if let Some(id) = old { let _ = write!(gfx, "\x1b_Ga=d,d=i,q=2,i={id},p={}\x1b\\", pid); self.pets[i].shown = None }
                continue;
            }
            let next = 1000 + self.sprites.len() as u32;
            let id = *self.sprites.entry((who, pose)).or_insert(next);
            if id == next {
                let k = mascot::SCALE as u32;
                if let Some(pm) = tiny_skia::Pixmap::new(mascot::W as u32 * k, mascot::H as u32 * k) { let mut cv = Canvas::new(Rect::new(0, 0, 1, 1), pm.width() as f32, pm.height() as f32, true).unwrap_or_else(|| unreachable!()); cv.sprite(&mascot::draw(who, &pose), 0.0, 0.0, mascot::SCALE, 1.0); self.n += 1; transmit(gfx, &cv.pm, id, self.n, "t") }
            }
            let (l, t) = ((x - half).max(0.0), (y - self.pets[i].lift() - mascot::H as f32 * mascot::SCALE + 2.0).max(0.0));
            let (cx, cy) = ((l / self.cw) as u32, (t / self.ch) as u32);
            if let Some(o) = old.filter(|o| *o != id) { let _ = write!(gfx, "\x1b_Ga=d,d=i,q=2,i={o},p={}\x1b\\", pid); }
            let _ = write!(gfx, "\x1b[{};{}H\x1b_Ga=p,q=2,i={id},p={},C=1,z=-1073741826,X={},Y={}\x1b\\", cy + 1, cx + 1, pid, (l - cx as f32 * self.cw) as u32, (t - cy as f32 * self.ch) as u32);
            self.pets[i].shown = Some(id);
        }
    }
    fn door(&self) -> f32 { self.areas.iter().map(|a| a.1.right()).max().unwrap_or(0) as f32 * self.cw - mascot::W as f32 * mascot::SCALE * 0.5 - 12.0 }
    fn ledges(&self) -> Vec<Ledge> {
        let cl = self.areas.iter().find(|a| a.0 == Kind::Claude).map(|a| a.1);
let right = self.areas.iter().map(|a| a.1.right()).max().unwrap_or(0) as f32 * self.cw;
        let floor = |y: u16| (y as f32 + 0.45) * self.ch;
        [Ledge { x0: 0.0, x1: right, y: floor(3) }].into_iter().chain(self.areas.iter().filter(|(_, r)| r.y > 3 && cl.is_none_or(|c| r.y != c.bottom() || r.right() <= c.x || r.x >= c.right()))
            .map(|(k, r)| Ledge { x0: (r.x + k.title().len() as u16 + 4) as f32 * self.cw, x1: r.right() as f32 * self.cw, y: floor(r.y) })).collect()
    }
}

fn connect(sock: &Path) -> Result<(UnixStream, Receiver<ToClient>)> {
    let mut s = UnixStream::connect(sock).context("could not reach the session")?;
    server::send(&mut s, &ToServer::Watch)?;
    let (tx, rx) = channel();
    let r = BufReader::new(s.try_clone()?);
    thread::spawn(move || for l in r.lines() { let Ok(l) = l else { return }; if let Ok(m) = serde_json::from_str(&l) && tx.send(m).is_err() { return } });
    Ok((s, rx))
}

pub fn run(cwd: PathBuf, sock: &Path, panel: Option<Kind>, start: Option<Node>) -> Result<()> {
    let (conn, rx) = connect(sock)?;
    if let Some(t) = std::env::var("CLAUDARIUM_THEME").ok().or_else(|| prefs()["theme"].as_str().map(Into::into)) { set_theme(&t); }
    let root = Arc::new(AtomicU32::new(0));
    let kitty = std::env::var_os("KITTY_WINDOW_ID").is_some() && std::env::var_os("SSH_CONNECTION").is_none();
    let saved = config().ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok());
    let layout = panel.map(Node::Panel).or(start).or(saved).or_else(|| layout::preset("development")).unwrap_or(Node::Panel(Kind::Claude));
    let pets = vec![Pet::new(Who::Sonnet, 300.0, 77), Pet::new(Who::Ferris, 1150.0, 4242)];
    let mut app = App { sock: conn, demo: false, vt: vt100::Parser::new_with_callbacks(server::nz(30), server::nz(100), 5000, Copy::default()), live: false, exited: None, state: State::default(), repo: Repo::default(), known: HashSet::new(), born: HashMap::new(),
        diff: Default::default(), layout, max: None, focus: panel.unwrap_or(Kind::Claude), mode: Mode::Normal, sel: HashMap::new(), areas: vec![], handles: vec![], drag: None, nodes: vec![], pulses: vec![], seen: HashMap::new(),
        touched: HashMap::new(), pets, show_pets: true, calm: std::env::var_os("CLAUDARIUM_REDUCED_MOTION").is_some(), kitty, cw: 10.0, ch: 20.0, now: 0.0, sprites: HashMap::new(), images: vec![], frames: HashMap::new(), halos: HashMap::new(), n: 0,
        picker: None, events: vec![], tape: vec![], tape_name: String::new(), play: false, play_at: 0.0, own_bg: true, house: None, brain: Brain::default(), brain_was: None, pos: vec![], view: (0.0, 0.0, 1.0), layer: 0, hits: vec![], grab: None, exts: ext::discover(&std::env::home_dir().unwrap_or_default(), &cwd), notify: true, seen_focus: true,
        note: Default::default(), detached: panel.is_some(), quit: false, cwd: cwd.clone(),
        rx, repo_rx: git::watch(cwd.clone()), graph_rx: brain::watch(cwd.clone()), fit: None, procs_rx: procs::watch(root.clone()), root, snap: Default::default(), cpu: vec![], armed: None,
        tray: load_tray(&cwd), thumb: None, off: load_off(&cwd), others: vec![], others_at: -9.0, tab_hits: vec![] };
    sweep();
    let _ = remember(&cwd);

    let restore = || { let _ = write!(stdout(), "\x1b_Ga=d,d=A,q=2\x1b\\\x1b]110\x1b\\\x1b]111\x1b\\"); let _ = execute!(stdout(), PopKeyboardEnhancementFlags, DisableMouseCapture, DisableBracketedPaste, DisableFocusChange, terminal::LeaveAlternateScreen, cursor::Show); let _ = terminal::disable_raw_mode(); };
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| { restore(); hook(p) }));
    terminal::enable_raw_mode()?;
    execute!(stdout(), terminal::EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste, EnableFocusChange, PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES))?;
    write!(stdout(), "{}", colours(true))?;
    let mut t = Terminal::new(CrosstermBackend::new(stdout()))?;
    let r = main_loop(&mut app, &mut t);
    restore();
    sweep();
    r
}

fn main_loop(app: &mut App, t: &mut Terminal<CrosstermBackend<std::io::Stdout>>) -> Result<()> {
    let hour = Command::new("date").arg("+%H").output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f32>().ok()).unwrap_or(12.0);
    let (t0, mut last) = (Instant::now(), Instant::now());
    while !app.quit {
        app.now = t0.elapsed().as_secs_f32();
        let mut busy = false;
        loop {
            let m = match app.rx.try_recv() { Ok(m) => m, Err(TryRecvError::Empty) => break, Err(TryRecvError::Disconnected) => { if app.exited.is_none() { app.exited = Some(None) } break } };
            busy = true;
            match m {
                ToClient::Info { cols, rows, demo, pid, .. } => { app.demo = demo; app.vt.screen_mut().set_size(server::nz(rows), server::nz(cols)); app.root.store(pid.unwrap_or(0), Ordering::Relaxed) }
                ToClient::Size(c, r) => app.vt.screen_mut().set_size(server::nz(r), server::nz(c)),
                ToClient::Pty(b) => if let Ok(b) = B64.decode(b) {
                    app.vt.process(&b);
                    let c = std::mem::take(&mut app.vt.callbacks_mut().0);
                    if app.live && app.seen_focus && !c.is_empty() { stdout().write_all(&c)? }
                },
                ToClient::Ev(e) => app.event(e), ToClient::Live => app.live = true, ToClient::Exit(c) => app.exited = Some(c),
            }
        }
        let repos: Vec<Repo> = app.repo_rx.try_iter().collect();
        for r in repos {
            if !app.known.is_empty() { for c in &r.commits { if !app.known.contains(&c.hash) { app.born.insert(c.hash.clone(), app.now); } }
                if app.born.values().any(|b| *b == app.now) && let Some(f) = app.pets.iter_mut().find(|p| p.who == Who::Ferris) { f.set(Act::Cheer, 3.0) } }
            app.known.extend(r.commits.iter().map(|c| c.hash.clone())); app.repo = r;
        }
        let graphs: Vec<Brain> = app.graph_rx.try_iter().collect();
        while let Ok(sn) = app.procs_rx.try_recv() { app.cpu.push(sn.cpu); if app.cpu.len() > 240 { app.cpu.remove(0); } app.snap = sn; }
        if app.now - app.others_at > 3.0 { app.refresh_others() }
        for b in graphs {
            let old: HashMap<&str, (f32, f32)> = app.brain.nodes.iter().zip(&app.pos).map(|(n, p)| (n.path.as_str(), *p)).collect();
            let sel = app.brain.nodes.get(app.sel(Kind::Brain)).map(|n| n.path.clone());
            app.pos = b.nodes.iter().map(|n| old.get(n.path.as_str()).copied().unwrap_or((n.x * 0.35, n.y * 0.35))).collect();
            if let Some(i) = b.nodes.iter().position(|n| Some(&n.path) == sel.as_ref()) { app.sel.insert(Kind::Brain.title(), i); }
            app.brain = b;
        }
        let k = if app.calm { 1.0 } else { 0.06 };
        let mut gliding = false;
        for (p, n) in app.pos.iter_mut().zip(&app.brain.nodes) { let d = (n.x - p.0, n.y - p.1); if d.0.abs() + d.1.abs() > 0.4 { p.0 += d.0 * k; p.1 += d.1 * k; gliding = true } else { *p = (n.x, n.y) } }
        let gliding = gliding && app.area(Kind::Brain).is_some();
        if let Ok(s) = terminal::window_size() && s.width > 0 && s.columns > 0 { app.cw = s.width as f32 / s.columns as f32; app.ch = s.height as f32 / s.rows as f32 }
        if let Mode::Replay(n) = app.mode && app.play && app.now - app.play_at > 0.35 { app.play_at = app.now; if n < app.tape.len() { app.mode = Mode::Replay(n + 1) } else { app.play = false } }
        let now = app.now; app.pulses.retain(|p| now - p.at < 5.5);
        let dt = last.elapsed().as_secs_f32().min(0.2); last = Instant::now();
        let night = (hour + app.now / 3600.0) % 24.0 < 6.0;
        let (l, quiet) = (app.ledges(), app.state.active() == 0);
        if !app.calm {
            let door = app.door(); mascot::guests(&mut app.pets, &app.state.agents, door);
            for p in app.pets.iter().filter(|p| p.home()) { if let Some(id) = p.shown { let _ = write!(stdout(), "\x1b_Ga=d,d=i,q=2,i={id},p={}\x1b\\", p.id); } }
            app.pets.retain(|p| !p.home());
        }
        if !app.calm { for p in &mut app.pets { p.tick(dt, &l, quiet, night) } mascot::meet(&mut app.pets) } else if let Some(l) = l.first() { for p in &mut app.pets { p.y = l.y; p.plat = 0; p.act = Act::Sit } }

        let mut gfx = vec![];
        write!(stdout(), "\x1b[?2026h")?;
        t.draw(|f| { if let Some(p) = app.draw(f.buffer_mut(), &mut gfx) { f.set_cursor_position(p) } })?;
        let mut o = stdout().lock();
        o.write_all(b"\x1b7")?; o.write_all(&gfx)?; o.write_all(b"\x1b8\x1b[?2026l")?; o.flush()?;
        drop(o);
        let want = app.area(Kind::Claude).map(|r| (r.width, r.height));
        if want != app.fit { app.fit_claude(); app.fit = want }

        let lively = !app.calm && (busy || gliding || !app.pulses.is_empty() || app.drag.is_some() || (app.show_pets && !app.detached && app.pets.iter().any(Pet::moving)) || app.born.values().any(|b| now - b < 1.5) || app.seen.values().any(|b| now - b < 1.0));
        let wait = if lively { 33 } else if app.calm { 200 } else if app.state.active() > 0 { 66 } else { 100 };
        let until = Instant::now() + Duration::from_millis(wait);
        while event::poll(until.saturating_duration_since(Instant::now()))? { app.input(event::read()?); if !event::poll(Duration::ZERO)? { break } }
    }
    Ok(())
}
