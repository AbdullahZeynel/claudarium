//! The daemon. Owns the one real Claude Code process and the event log; windows only connect to it.
use crate::proto::*;
use anyhow::{Context, Result, bail};
use base64::{Engine, prelude::BASE64_STANDARD as B64};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, SlavePty, native_pty_system};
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

/// Where session sockets live. `CLAUDARIUM_RUN_DIR` keeps test and screenshot sessions apart from real ones.
pub fn run_dir() -> Result<PathBuf> {
    let d = match std::env::var_os("CLAUDARIUM_RUN_DIR") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?).join("claudarium"),
    };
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

/// The socket of DIR's session, starting a daemon for it first if none runs.
pub fn ensure(cwd: &Path, claude_args: &[String]) -> Result<PathBuf> {
    use std::os::unix::process::CommandExt;
    let sock = socket_for(cwd)?;
    if UnixStream::connect(&sock).is_err() {
        let mut c = std::process::Command::new(std::env::current_exe()?);
        c.arg("serve").arg(cwd).arg("--").args(claude_args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        c.process_group(0).spawn()?;
        for _ in 0..50 {
            if UnixStream::connect(&sock).is_ok() { break }
            thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(sock)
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
    /// Prompts waiting for Claude to finish its turn.
    queue: Vec<String>,
    /// When the main session last finished a turn; None while it works or before its first turn.
    idle_at: Option<u64>,
    pid: Option<u32>,
    /// Bumped on every launch, so the exit of a replaced Claude is not reported.
    launch_no: u64,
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
    fn info(&self) -> ToClient { ToClient::Info { cwd: self.cwd.clone(), cols: self.size.0, rows: self.size.1, demo: self.demo, pid: self.pid } }
    fn join(&mut self) -> Receiver<ToClient> {
        let (tx, rx) = sync_channel(self.events.len() + 4096);
        let mut screen = Vec::new();
        if self.vt.screen().alternate_screen() {
            screen.extend(b"\x1b[?1049h");
        }
        screen.extend(self.vt.screen().state_formatted().bytes());
        let _ = tx.try_send(self.info());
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

fn serve_client(hub: Shared, stream: UnixStream, input: Arc<Mutex<Box<dyn Write + Send>>>, master: Arc<Mutex<Box<dyn MasterPty + Send>>>, stop: SyncSender<()>, restart: SyncSender<()>) {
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
                let mut h = hub.lock().unwrap();
                if e.agent.is_none() { match e.kind.as_str() { "Stop" => h.idle_at = Some(now_ms()), "UserPromptSubmit" | "PreToolUse" | "PermissionRequest" | "StopFailure" | "SessionEnd" => h.idle_at = None, _ => {} } }
                h.event(e);
                drop(h);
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
            ToServer::Queue(p) => if !p.trim().is_empty() {
                let mut h = hub.lock().unwrap();
                h.event(Ev { kind: "Queued".into(), text: Some(brief(&p, 300)), ..Ev::default() });
                h.queue.push(p);
            },
            ToServer::Unqueue(i) => { let mut h = hub.lock().unwrap(); if i < h.queue.len() { h.queue.remove(i); h.event(Ev { kind: "Unqueued".into(), text: Some(i.to_string()), ..Ev::default() }); } }
            ToServer::Restart => { let _ = restart.try_send(()); }
        }
    }
}

/// Per-launch settings passed with `claude --settings`. The user's own files are not touched.
/// Extensions the user turned off in the app, per project: `{"skills": [..], "plugins": [..], "mcp": [..]}`.
pub fn overrides_path(cwd: &Path) -> Result<PathBuf> { Ok(state_dir()?.join(project_id(cwd)).join("overrides.json")) }

/// Turn the app's off-list into documented settings keys. Seen working with Claude Code 2.1.340
/// for `skillOverrides` and `deniedMcpServers`; `enabledPlugins` and `disabledMcpjsonServers` follow the settings docs.
pub fn override_settings(o: &Value) -> serde_json::Map<String, Value> {
    let names = |k: &str| o[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>();
    let mut s = serde_json::Map::new();
    let (sk, pl, mcp) = (names("skills"), names("plugins"), names("mcp"));
    if !sk.is_empty() { s.insert("skillOverrides".into(), sk.iter().map(|n| (n.clone(), json!("off"))).collect::<serde_json::Map<_, _>>().into()); }
    if !pl.is_empty() { s.insert("enabledPlugins".into(), pl.iter().map(|n| (n.clone(), json!(false))).collect::<serde_json::Map<_, _>>().into()); }
    if !mcp.is_empty() { s.insert("disabledMcpjsonServers".into(), json!(mcp)); s.insert("deniedMcpServers".into(), mcp.iter().map(|n| json!({ "serverName": n })).collect()); }
    s
}

fn write_settings(dir: &Path, exe: &str) -> Result<PathBuf> {
    let q = format!("'{}'", exe.replace('\'', r"'\''"));
    let hooks: serde_json::Map<String, Value> = HOOKS.iter()
        .map(|h| (h.to_string(), json!([{ "hooks": [{ "type": "command", "command": format!("{q} hook"), "timeout": 3 }] }]))).collect();
    let mut s = json!({ "hooks": hooks });
    let o = fs::read(dir.join("overrides.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
    for (k, v) in override_settings(&o) { s[k] = v }
    let user = std::env::home_dir().and_then(|h| fs::read(h.join(".claude/settings.json")).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or_default();
    if user["statusLine"].is_null() {
        s["statusLine"] = json!({ "type": "command", "command": format!("{q} statusline") });
    }
    let p = dir.join("claude-settings.json");
    fs::write(&p, serde_json::to_vec_pretty(&s)?)?;
    Ok(p)
}

/// Start Claude on the shared terminal. The exit of an older launch is ignored.
fn launch(hub: &Shared, slave: &(dyn SlavePty + Send), cmd: CommandBuilder) -> Result<Box<dyn ChildKiller + Send + Sync>> {
    let mut child = slave.spawn_command(cmd)?;
    let killer = child.clone_killer();
    let launch_no = { let mut h = hub.lock().unwrap(); h.launch_no += 1; h.pid = child.process_id(); h.exited = None; h.launch_no };
    let h = hub.clone();
    thread::spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        let mut h = h.lock().unwrap();
        if h.launch_no == launch_no { h.exited = Some(code); h.cast(ToClient::Exit(code)); }
    });
    Ok(killer)
}

/// Arguments for a restart: the same ones, but continuing the latest conversation instead of resuming a fixed one.
pub fn continue_args(args: &[String]) -> Vec<String> {
    let mut v = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() { "--continue" | "-c" => {} "--resume" | "-r" => { it.next(); } a if a.starts_with("--resume=") => {} _ => v.push(a.clone()) }
    }
    v.push("--continue".into());
    v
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
    let claude = |args: &[String]| -> Result<CommandBuilder> {
        let mut c = match &program {
            Some(p) => { let mut c = CommandBuilder::new(&p[0]); c.args(&p[1..]); c }
            None => { let mut c = CommandBuilder::new("claude"); c.arg("--settings"); c.arg(write_settings(&dir, &exe)?); c.args(args); c }
        };
        c.cwd(cwd);
        // Started from inside another Claude session (or the desktop app)? Don't inherit its identity.
        for (k, _) in std::env::vars().filter(|(k, _)| k == "CLAUDECODE" || k.starts_with("CLAUDE_CODE_") || k.starts_with("CLAUDE_AGENT_") || k == "KITTY_WINDOW_ID") { c.env_remove(k); }
        c.env("TERM", "xterm-256color");
        c.env("COLORTERM", "truecolor");
        c.env("CLAUDARIUM_SOCK", &sock);
        Ok(c)
    };
    let hub: Shared = Arc::new(Mutex::new(Hub { clients: vec![], events: vec![], seq: 0, log, size: (cols, rows), exited: None, demo: program.is_some(),
        vt: vt100::Parser::new_with_callbacks(nz(rows), nz(cols), 0, Replies::default()), cwd: cwd.to_string_lossy().into_owned(), queue: vec![], idle_at: None, pid: None, launch_no: 0 }));
    // The slave end stays open so a restarted Claude can use the same terminal.
    let slave = pair.slave;
    let mut killer = launch(&hub, slave.as_ref(), claude(&claude_args).context("could not start claude; is it on PATH?")?)?;
    let mut reader = pair.master.try_clone_reader()?;
    let input = Arc::new(Mutex::new(pair.master.take_writer()?));
    let master = Arc::new(Mutex::new(pair.master));
    let (stop_tx, stop_rx) = sync_channel(4);
    let (restart_tx, restart_rx) = sync_channel(4);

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
    let (h, inp) = (hub.clone(), input.clone());
    let i = input;
    thread::spawn(move || for s in listener.incoming().flatten() {
        let (h, i, m, t, r) = (h.clone(), inp.clone(), master.clone(), stop_tx.clone(), restart_tx.clone());
        thread::spawn(move || serve_client(h, s, i, m, t, r));
    });
    let mut lonely = 0;
    loop {
        if stop_rx.recv_timeout(Duration::from_millis(400)).is_ok() { break }
        if restart_rx.try_recv().is_ok() && program.is_none() {
            let pid = { let mut h = hub.lock().unwrap(); h.launch_no += 1; h.idle_at = None; h.pid };
            // Ask politely first, so Claude can save its transcript.
            if let Some(pid) = pid { let _ = std::process::Command::new("kill").args(["-TERM", &pid.to_string()]).status(); }
            for _ in 0..20 { if pid.is_some_and(|p| !Path::new(&format!("/proc/{p}")).exists()) { break } thread::sleep(Duration::from_millis(100)); }
            let _ = killer.kill();
            let args = continue_args(&claude_args);
            match claude(&args).and_then(|c| launch(&hub, slave.as_ref(), c)) {
                Ok(k) => { killer = k; let mut h = hub.lock().unwrap(); let info = h.info(); h.cast(info);
                    h.event(Ev { kind: "Restarted".into(), text: Some("Claude restarted with --continue".into()), ..Ev::default() }); }
                Err(e) => { let mut h = hub.lock().unwrap(); h.exited = Some(None); h.cast(ToClient::Exit(None)); h.event(Ev { kind: "StopFailure".into(), text: Some(brief(&format!("restart failed: {e}"), 200)), ..Ev::default() }); }
            }
        }
        // A queued prompt goes in once the main session has been idle for a moment after a finished turn.
        let next = {
            let mut h = hub.lock().unwrap();
            match h.idle_at {
                Some(t) if now_ms().saturating_sub(t) > 1500 && !h.queue.is_empty() && h.exited.is_none() => {
                    h.idle_at = None;
                    let p = h.queue.remove(0);
                    h.event(Ev { kind: "QueueSent".into(), text: Some(brief(&p, 300)), ..Ev::default() });
                    Some((p, h.vt.screen().bracketed_paste()))
                }
                _ => None,
            }
        };
        if let Some((p, paste)) = next {
            let body = if paste { format!("\x1b[200~{}\x1b[201~", p.replace("\x1b", "")) } else { p.replace(['\n', '\r'], " ") };
            { let mut w = i.lock().unwrap(); let _ = w.write_all(body.as_bytes()).and_then(|_| w.flush()); }
            thread::sleep(Duration::from_millis(200));
            let mut w = i.lock().unwrap(); let _ = w.write_all(b"\r").and_then(|_| w.flush());
        }
        let mut h = hub.lock().unwrap();
        if h.exited.is_some() {
            h.cast(ToClient::Live); // finds windows that have closed
            lonely = if h.clients.is_empty() { lonely + 1 } else { 0 };
            if lonely > 9 { break }
        }
    }
    let _ = killer.kill();
    let _ = fs::remove_file(&sock);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restart_continues() {
        let v = |a: &[&str]| continue_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(v(&["--resume", "abc", "--model", "opus"]), ["--model", "opus", "--continue"]);
        assert_eq!(v(&["-c"]), ["--continue"]);
        assert_eq!(v(&["--resume=x", "--verbose"]), ["--verbose", "--continue"]);
    }
    #[test]
    fn overrides_become_settings() {
        let s = override_settings(&json!({ "skills": ["a"], "mcp": ["db"], "plugins": [] }));
        assert_eq!(s["skillOverrides"], json!({ "a": "off" }));
        assert_eq!(s["deniedMcpServers"], json!([{ "serverName": "db" }]));
        assert_eq!(s["disabledMcpjsonServers"], json!(["db"]));
        assert!(!s.contains_key("enabledPlugins"));
        assert!(override_settings(&Value::Null).is_empty());
    }
}
