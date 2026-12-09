//! The daemon. Owns the one real Claude Code process and the event log; windows only connect to it.
use crate::proto::*;
use anyhow::{Context, Result, bail};
use base64::{Engine, prelude::BASE64_STANDARD as B64};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde_json::{Value, json};
use std::{
    fs, io::{BufRead, BufReader, Read, Write},
    os::unix::{fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt}, net::{UnixListener, UnixStream}},
    num::NonZeroU16, path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc::{Receiver, SyncSender, sync_channel}},
    thread, time::{Duration, SystemTime},
};

/// Hooks we listen to. They only report; they print nothing, so they never decide anything.
/// WorktreeCreate is left out on purpose: hooking it would replace the native behaviour.
const HOOKS: [&str; 18] = ["SessionStart", "SessionEnd", "UserPromptSubmit", "PreToolUse", "PostToolUse", "PostToolUseFailure",
    "PermissionRequest", "PermissionDenied", "SubagentStart", "SubagentStop", "Stop", "StopFailure", "Notification",
    "PreCompact", "PostCompact", "TaskCreated", "TaskCompleted", "CwdChanged"];

/// Event logs kept per project.
const KEEP_LOGS: usize = 20;

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn nz(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN)
}

fn private_dir(p: &Path) -> Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(p)?;
    fs::set_permissions(p, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// Stable id of a project directory (FNV-1a), prefixed with its name.
pub fn project_id(cwd: &Path) -> String {
    let h = cwd.as_os_str().as_encoded_bytes().iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3));
    let name: String = cwd.file_name().unwrap_or_default().to_string_lossy().chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    format!("{name}-{:08x}", h as u32)
}

pub fn run_dir() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    let d = PathBuf::from(base).join("claudarium");
    private_dir(&d)?;
    Ok(d)
}

pub fn state_dir() -> Result<PathBuf> {
    let d = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|h| h.join(".local/state"))).context("no home directory")?.join("claudarium");
    private_dir(&d)?;
    Ok(d)
}

pub fn socket_for(cwd: &Path) -> Result<PathBuf> {
    Ok(run_dir()?.join(project_id(cwd) + ".sock"))
}

pub fn send(sock: &mut UnixStream, m: &ToServer) -> Result<()> {
    let mut s = serde_json::to_string(m)?;
    s.push('\n');
    Ok(sock.write_all(s.as_bytes())?)
}

/// Answers the terminal queries a child process may wait for; vt100 itself only parses.
#[derive(Default)]
struct Replies(Vec<u8>);
impl vt100::Callbacks for Replies {
    fn unhandled_csi(&mut self, screen: &mut vt100::Screen, i1: Option<u8>, _i2: Option<u8>, params: &[&[u16]], c: char) {
        match (i1, c, params.first().and_then(|p| p.first()).copied().unwrap_or(0)) {
            (None, 'c', 0) => self.0.extend(b"\x1b[?62;22c"),
            (None, 'n', 5) => self.0.extend(b"\x1b[0n"),
            (None, 'n', 6) => {
                let (r, c) = screen.cursor_position();
                self.0.extend(format!("\x1b[{};{}R", r + 1, c + 1).bytes());
            }
            _ => {}
        }
    }
}

struct Hub {
    clients: Vec<SyncSender<ToClient>>,
    events: Vec<Ev>,
    seq: u64,
    log: fs::File,
    vt: vt100::Parser<Replies>,
    size: (u16, u16),
    exited: Option<Option<u32>>,
    cwd: String,
    demo: bool,
}

impl Hub {
    /// A window that cannot keep up is dropped; it must not stall Claude or the other windows.
    fn cast(&mut self, m: ToClient) {
        self.clients.retain(|c| c.try_send(m.clone()).is_ok());
    }
    fn event(&mut self, mut e: Ev) {
        self.seq += 1;
        e.seq = self.seq;
        e.ts = now_ms();
        if let Ok(s) = serde_json::to_string(&e) {
            let _ = writeln!(self.log, "{s}");
        }
        self.events.push(e.clone());
        if self.events.len() > 20_000 {
            self.events.drain(..5_000);
        }
        self.cast(ToClient::Ev(e));
    }
    fn join(&mut self) -> Receiver<ToClient> {
        let (tx, rx) = sync_channel(self.events.len() + 4096);
        let (cols, rows) = self.size;
        let mut screen = Vec::new();
        if self.vt.screen().alternate_screen() {
            screen.extend(b"\x1b[?1049h");
        }
        screen.extend(self.vt.screen().state_formatted().bytes());
        let _ = tx.try_send(ToClient::Info { cwd: self.cwd.clone(), cols, rows, demo: self.demo });
        let _ = tx.try_send(ToClient::Pty(B64.encode(screen)));
        for e in &self.events {
            let _ = tx.try_send(ToClient::Ev(e.clone()));
        }
        let _ = tx.try_send(ToClient::Live);
        if let Some(code) = self.exited {
            let _ = tx.try_send(ToClient::Exit(code));
        }
        self.clients.push(tx);
        rx
    }
}

type Shared = Arc<Mutex<Hub>>;

/// Claude Code writes `<session>/subagents/agent-<id>.meta.json` beside the transcript. It holds the
/// verified model, description and the Agent call that started it.
fn read_agent_meta(hub: Shared, transcript: String, agent: String) {
    thread::spawn(move || {
        let p = Path::new(&transcript).with_extension("").join(format!("subagents/agent-{agent}.meta.json"));
        for wait in [100, 400, 1500, 4000] {
            thread::sleep(Duration::from_millis(wait));
            let Some(m) = fs::read(&p).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
            let s = |k: &str| m[k].as_str().map(str::to_owned);
            let model = s("model");
            let done = model.is_some();
            hub.lock().unwrap().event(Ev { kind: "AgentMeta".into(), agent: Some(agent.clone()), tool_id: s("toolUseId"),
                text: s("description").map(|d| brief(&d, 120)), agent_type: s("agentType"), model, ..Ev::default() });
            if done { return }
        }
    });
}

fn serve_client(hub: Shared, stream: UnixStream, input: Arc<Mutex<Box<dyn Write + Send>>>, master: Arc<Mutex<Box<dyn MasterPty + Send>>>, stop: SyncSender<()>) {
    let Ok(mut out) = stream.try_clone() else { return };
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let Ok(msg) = serde_json::from_str::<ToServer>(&line) else { continue };
        match msg {
            ToServer::Watch => {
                let rx = hub.lock().unwrap().join();
                let Ok(mut out) = out.try_clone() else { return };
                thread::spawn(move || for m in rx {
                    let Ok(mut s) = serde_json::to_string(&m) else { continue };
                    s.push('\n');
                    if out.write_all(s.as_bytes()).is_err() { return }
                });
            }
            ToServer::Input(b) => if let Ok(b) = B64.decode(b) {
                let mut w = input.lock().unwrap();
                let _ = w.write_all(&b).and_then(|_| w.flush());
            },
            ToServer::Resize(c, r) if c > 1 && r > 1 => {
                let mut h = hub.lock().unwrap();
                if h.size != (c, r) {
                    h.size = (c, r);
                    h.vt.screen_mut().set_size(nz(r), nz(c));
                    h.cast(ToClient::Size(c, r));
                    let _ = master.lock().unwrap().resize(PtySize { rows: r, cols: c, pixel_width: 0, pixel_height: 0 });
                }
            }
            ToServer::Resize(..) => {}
            ToServer::Hook(v) => if let Some(e) = from_hook(&v) {
                let meta = (e.kind == "SubagentStart").then(|| Some((v["transcript_path"].as_str()?.to_owned(), e.agent.clone()?))).flatten();
                hub.lock().unwrap().event(e);
                if let Some((t, a)) = meta { read_agent_meta(hub.clone(), t, a) }
            },
            ToServer::Status(v) => {
                let keep = json!({ "context_window": { "used_percentage": v["context_window"]["used_percentage"] }, "rate_limits": v["rate_limits"], "effort": v["effort"], "model": v["model"] });
                let mut h = hub.lock().unwrap();
                if h.events.iter().rev().find_map(|e| e.status.as_ref()) != Some(&keep) {
                    h.event(Ev { kind: "Status".into(), model: v["model"]["id"].as_str().map(str::to_owned), status: Some(keep), ..Ev::default() });
                }
            }
            ToServer::Stop => { let _ = stop.try_send(()); let _ = out.write_all(b"\n"); }
        }
    }
}

/// Per-launch settings passed with `claude --settings`. The user's own files are not touched.
fn write_settings(dir: &Path, exe: &str) -> Result<PathBuf> {
    let q = format!("'{}'", exe.replace('\'', r"'\''"));
    let hooks: serde_json::Map<String, Value> = HOOKS.iter()
        .map(|h| (h.to_string(), json!([{ "hooks": [{ "type": "command", "command": format!("{q} hook"), "timeout": 3 }] }]))).collect();
    let mut s = json!({ "hooks": hooks });
    let user = std::env::home_dir().and_then(|h| fs::read(h.join(".claude/settings.json")).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
    if user["statusLine"].is_null() {
        s["statusLine"] = json!({ "type": "command", "command": format!("{q} statusline") });
    }
    let p = dir.join("claude-settings.json");
    fs::write(&p, serde_json::to_vec_pretty(&s)?)?;
    Ok(p)
}

/// Run the daemon until the child exits and the last window has gone, or until it is told to stop.
pub fn serve(cwd: &Path, program: Option<Vec<String>>, claude_args: Vec<String>) -> Result<()> {
    let sock = socket_for(cwd)?;
    if UnixStream::connect(&sock).is_ok() {
        bail!("a session for {} is already running", cwd.display());
    }
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock)?;
    fs::set_permissions(&sock, fs::Permissions::from_mode(0o600))?;

    let dir = state_dir()?.join(project_id(cwd));
    private_dir(&dir)?;
    let mut old: Vec<PathBuf> = fs::read_dir(&dir)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
    old.sort();
    for p in old.iter().rev().skip(KEEP_LOGS - 1) { let _ = fs::remove_file(p); }
    let log = fs::OpenOptions::new().create(true).append(true).mode(0o600).open(dir.join(format!("events-{}.jsonl", now_ms() / 1000)))?;
    let exe = std::env::current_exe()?.to_string_lossy().into_owned();
    let (cols, rows) = (100, 30);
    let pair = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })?;
    let mut cmd = match &program {
        Some(p) => { let mut c = CommandBuilder::new(&p[0]); c.args(&p[1..]); c }
        None => {
            let mut c = CommandBuilder::new("claude");
            c.arg("--settings"); c.arg(write_settings(&dir, &exe)?); c.args(&claude_args);
            c
        }
    };
    cmd.cwd(cwd);
    // Started from inside another Claude session (or the desktop app)? Don't inherit its identity.
    for (k, _) in std::env::vars().filter(|(k, _)| k == "CLAUDECODE" || k.starts_with("CLAUDE_CODE_") || k.starts_with("CLAUDE_AGENT_") || k == "KITTY_WINDOW_ID") {
        cmd.env_remove(k);
    }
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    cmd.env("CLAUDARIUM_SOCK", &sock);
    let mut child = pair.slave.spawn_command(cmd).context("could not start claude; is it on PATH?")?;
    drop(pair.slave);
    let mut killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader()?;
    let input = Arc::new(Mutex::new(pair.master.take_writer()?));
    let master = Arc::new(Mutex::new(pair.master));
    let hub: Shared = Arc::new(Mutex::new(Hub { clients: vec![], events: vec![], seq: 0, log, size: (cols, rows), exited: None, demo: program.is_some(),
        vt: vt100::Parser::new_with_callbacks(nz(rows), nz(cols), 0, Replies::default()), cwd: cwd.to_string_lossy().into_owned() }));
    let (stop_tx, stop_rx) = sync_channel(4);

    let (h, inp) = (hub.clone(), input.clone());
    thread::spawn(move || {
        let mut buf = [0u8; 16384];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 { break }
            let reply = {
                let mut h = h.lock().unwrap();
                h.vt.process(&buf[..n]);
                h.cast(ToClient::Pty(B64.encode(&buf[..n])));
                std::mem::take(&mut h.vt.callbacks_mut().0)
            };
            if !reply.is_empty() {
                let _ = inp.lock().unwrap().write_all(&reply);
            }
        }
    });
    let h = hub.clone();
    thread::spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        let mut h = h.lock().unwrap();
        h.exited = Some(code);
        h.cast(ToClient::Exit(code));
    });
    let h = hub.clone();
    thread::spawn(move || for s in listener.incoming().flatten() {
        let (h, i, m, t) = (h.clone(), input.clone(), master.clone(), stop_tx.clone());
        thread::spawn(move || serve_client(h, s, i, m, t));
    });
    let mut lonely = 0;
    loop {
        if stop_rx.recv_timeout(Duration::from_secs(1)).is_ok() { break }
        let mut h = hub.lock().unwrap();
        if h.exited.is_some() {
            h.cast(ToClient::Live); // finds windows that have closed
            lonely = if h.clients.is_empty() { lonely + 1 } else { 0 };
            if lonely > 3 { break }
        }
    }
    let _ = killer.kill();
    let _ = fs::remove_file(&sock);
    Ok(())
}
