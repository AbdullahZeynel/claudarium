//! Session state, rebuilt purely from events. Replay is the same reducer over a prefix of the log.
use crate::proto::Ev;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum St { Idle, Running, Waiting, Done, Failed, Unknown }

impl St {
    pub fn label(self) -> &'static str {
        match self { St::Idle => "idle", St::Running => "running", St::Waiting => "needs you", St::Done => "done",
            St::Failed => "failed", St::Unknown => "unknown" }
    }
    pub fn glyph(self) -> &'static str {
        match self { St::Idle => "○", St::Running => "●", St::Waiting => "◆", St::Done => "✓", St::Failed => "✗", St::Unknown => "?" }
    }
}

#[derive(Clone, Debug)]
pub struct Agent {
    pub id: String,
    pub parent: Option<String>,
    pub title: String,
    pub kind: String,
    pub model: Option<String>,
    pub st: St,
    pub start: u64,
    pub end: Option<u64>,
    /// What it is doing, from the last tool event.
    pub doing: String,
    pub result: Option<String>,
    pub log: Vec<(u64, String)>,
    pub files: Vec<String>,
    /// Last file a tool event named, and when.
    pub at: Option<(u64, String)>,
}

/// Real events that may cause an animation.
#[derive(Clone, Debug, PartialEq)]
pub enum Fx { Delegate(String), Result(String), File { path: String, write: bool }, Prompt, Finished, Failed, NeedsYou }

/// A test, build or lint command Claude ran. `ok` is None when a pipe or a later command hides the exit code.
#[derive(Clone, Debug)]
pub struct Check { pub name: String, pub ok: Option<bool>, pub ts: u64 }

#[derive(Clone, Debug)]
pub struct Task { pub id: String, pub title: String, pub done: bool }

#[derive(Clone, Debug)]
pub struct State {
    pub agents: Vec<Agent>,
    pub tasks: Vec<Task>,
    pub checks: Vec<Check>,
    pub status: serde_json::Value,
    pub timeline: Vec<Ev>,
    /// Prompts waiting for the current turn to end (short forms; the daemon holds the full text).
    pub queue: Vec<String>,
    /// Agent tool calls by tool id: who called, and the description.
    calls: HashMap<String, (Option<String>, String)>,
}

impl Default for State {
    fn default() -> Self {
        let root = Agent { id: String::new(), parent: None, title: "Claude".into(), kind: "main session".into(), model: None, st: St::Idle,
            start: 0, end: None, doing: String::new(), result: None, log: vec![], files: vec![], at: None };
        State { agents: vec![root], tasks: vec![], checks: vec![], status: Default::default(), timeline: vec![], queue: vec![], calls: HashMap::new() }
    }
}

pub fn is_write(tool: &str) -> bool { matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") }

impl State {
    fn idx(&mut self, e: &Ev) -> usize {
        let Some(id) = &e.agent else { return 0 };
        if let Some(i) = self.agents.iter().position(|a| a.id == *id) { return i }
        // First sight can be a late or partial event; it is still evidence that the agent exists.
        let kind = e.agent_type.clone().unwrap_or_else(|| "agent".into());
        self.agents.push(Agent { id: id.clone(), parent: Some(String::new()), title: kind.clone(), kind, model: None, st: St::Running,
            start: e.ts, end: None, doing: String::new(), result: None, log: vec![], files: vec![], at: None });
        self.agents.len() - 1
    }

    fn link(&mut self, child: &str, tool_id: &str) {
        let Some((parent, title)) = self.calls.get(tool_id).cloned() else { return };
        if let Some(a) = self.agents.iter_mut().find(|a| a.id == child) {
            let p = parent.unwrap_or_default();
            if p != a.id { a.parent = Some(p) }
            if !title.is_empty() { a.title = title }
        }
    }

    pub fn apply(&mut self, e: &Ev) -> Vec<Fx> {
        let mut fx = vec![];
        if e.kind == "Status" {
            if let Some(s) = &e.status { self.status = s.clone() }
            if e.model.is_some() { self.agents[0].model = e.model.clone() }
            return fx;
        }
        match e.kind.as_str() {
            "Queued" => { self.queue.push(e.text.clone().unwrap_or_default()); return fx }
            "Unqueued" => { if let Some(i) = e.text.as_deref().and_then(|t| t.parse::<usize>().ok()).filter(|i| *i < self.queue.len()) { self.queue.remove(i); } return fx }
            "QueueSent" => { if !self.queue.is_empty() { self.queue.remove(0); } self.timeline.push(e.clone()); return fx }
            "Restarted" => { self.timeline.push(e.clone()); return fx }
            _ => {}
        }
        // Claude Code's own internal helpers report a stop without a start or a type. They are not agents of the user's work.
        if e.kind == "SubagentStop" && e.agent_type.as_deref().unwrap_or("").is_empty() && !self.agents.iter().any(|a| Some(&a.id) == e.agent.as_ref()) { return fx }
        let i = self.idx(e);
        if self.agents[i].start == 0 { self.agents[i].start = e.ts }
        let tool = e.tool.clone().unwrap_or_default();
        let what = e.text.clone().or_else(|| e.path.as_ref().map(|p| p.rsplit('/').next().unwrap_or(p).to_owned())).unwrap_or_default();
        if let (Some(c), true) = (&e.check, e.kind.starts_with("PostToolUse")) { self.checks.push(Check { name: c.trim_start_matches('?').into(), ok: (!c.starts_with('?')).then_some(e.kind == "PostToolUse"), ts: e.ts }) }
        let a = &mut self.agents[i];
        match e.kind.as_str() {
            "SessionStart" => { a.st = St::Idle; if e.model.is_some() { a.model = e.model.clone() } }
            "UserPromptSubmit" => { a.st = St::Running; a.doing = "thinking about your prompt".into(); a.end = None;
                // Background agents hand their result back as a prompt; that is not the user speaking.
                if what.starts_with('<') { a.doing = "reading an agent's result".into() } else { fx.push(Fx::Prompt) } }
            "PreToolUse" => {
                a.st = St::Running;
                a.doing = format!("{tool} {what}").trim().to_owned();
                a.log.push((e.ts, a.doing.clone()));
                if let Some(p) = &e.path { a.at = Some((e.ts, p.clone())) }
                if matches!(tool.as_str(), "Agent" | "Task")
                    && let Some(t) = &e.tool_id { self.calls.insert(t.clone(), (e.agent.clone(), e.text.clone().unwrap_or_default())); }
            }
            "PostToolUse" => {
                if a.st == St::Waiting { a.st = St::Running }
                if let Some(p) = &e.path {
                    if is_write(&tool) && !a.files.contains(p) { a.files.push(p.clone()) }
                    fx.push(Fx::File { path: p.clone(), write: is_write(&tool) });
                }
                if let (Some(c), Some(t)) = (&e.child, &e.tool_id) { self.link(c, t) }
            }
            "PostToolUseFailure" => { if a.st == St::Waiting { a.st = St::Running } a.log.push((e.ts, format!("{tool} failed: {what}"))); }
            "PermissionRequest" => { a.st = St::Waiting; a.doing = format!("asks to use {tool} {what}").trim().to_owned(); fx.push(Fx::NeedsYou) }
            "PermissionDenied" => { a.st = St::Running; a.log.push((e.ts, format!("{tool} was denied"))) }
            "SubagentStart" => { a.st = St::Running; a.end = None; fx.push(Fx::Delegate(a.id.clone())) }
            "AgentMeta" => {
                if let Some(t) = &e.text { a.title = t.clone() }
                if let Some(k) = &e.agent_type { a.kind = k.clone() }
                if e.model.is_some() { a.model = e.model.clone() }
                let id = a.id.clone();
                if let Some(t) = &e.tool_id { self.link(&id, t) }
            }
            "SubagentStop" => { a.st = St::Done; a.end = Some(e.ts); a.result = e.text.clone(); a.doing.clear(); fx.push(Fx::Result(a.id.clone())) }
            "Stop" => { a.st = St::Idle; a.result = e.text.clone(); a.doing.clear(); fx.push(Fx::Finished) }
            "StopFailure" => { a.st = St::Failed; a.doing = what; fx.push(Fx::Failed) }
            "SessionEnd" => for (n, a) in self.agents.iter_mut().enumerate() {
                // No stop event was seen for these, so their outcome is not known.
                if matches!(a.st, St::Running | St::Waiting) { a.st = St::Unknown; a.end = Some(e.ts) } else if n == 0 { a.st = St::Done }
            },
            "TaskCreated" => if let Some(id) = &e.tool_id { self.tasks.push(Task { id: id.clone(), title: what, done: false }) },
            "TaskCompleted" => if let Some(t) = self.tasks.iter_mut().find(|t| Some(&t.id) == e.tool_id.as_ref()) { t.done = true },
            _ => {}
        }
        self.timeline.push(e.clone());
        fx
    }

    pub fn active(&self) -> usize { self.agents.iter().filter(|a| matches!(a.st, St::Running | St::Waiting)).count() }
    #[cfg(test)]
    pub fn depth(&self, a: &Agent) -> usize {
        let (mut d, mut cur) = (0, a);
        while let Some(p) = cur.parent.as_ref().and_then(|p| self.agents.iter().find(|x| x.id == *p)) {
            d += 1; cur = p;
            if d > 8 { break }
        }
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ev(kind: &str, agent: &str, tool_id: &str) -> Ev {
        let o = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        Ev { ts: 5, kind: kind.into(), agent: o(agent), tool_id: o(tool_id), ..Ev::default() }
    }
    #[test]
    fn recorded_session() {
        let mut s = State::default();
        for l in include_str!("../tests/fixtures/hooks.jsonl").lines() { s.apply(&crate::proto::from_hook(&serde_json::from_str(l).unwrap()).unwrap()); }
        assert_eq!(s.agents.len(), 2);
        assert_eq!((s.agents[1].title.as_str(), s.agents[1].st, s.agents[1].result.as_deref()), ("Say hi", St::Done, Some("hi")));
        assert_eq!(s.agents[0].st, St::Done);
    }
    #[test]
    fn internal_helpers_are_not_agents() {
        let mut s = State::default();
        assert!(s.apply(&Ev { agent_type: Some(String::new()), ..ev("SubagentStop", "x", "") }).is_empty());
        assert_eq!(s.agents.len(), 1);
        assert!(s.apply(&Ev { text: Some("<agent-message from=".into()), ..ev("UserPromptSubmit", "", "") }).is_empty());
    }
    #[test]
    fn queue_follows_events() {
        let mut s = State::default();
        let q = |k: &str, t: &str| Ev { kind: k.into(), text: Some(t.into()), ..Ev::default() };
        for e in [q("Queued", "a"), q("Queued", "b"), q("Queued", "c"), q("Unqueued", "1"), q("QueueSent", "a"), q("Unqueued", "7")] { s.apply(&e); }
        assert_eq!(s.queue, ["c"]);
        assert_eq!(s.agents.len(), 1);
    }
    #[test]
    fn nested_and_partial() {
        let mut s = State::default();
        s.apply(&ev("SubagentStart", "a", ""));
        s.apply(&Ev { tool: Some("Agent".into()), text: Some("inner".into()), ..ev("PreToolUse", "a", "t1") });
        s.apply(&ev("AgentMeta", "b", "t1")); // meta before start
        assert_eq!(s.agents[2].parent.as_deref(), Some("a"));
        assert_eq!(s.depth(&s.agents[2]), 2);
        s.apply(&ev("SessionEnd", "", ""));
        assert_eq!(s.agents[1].st, St::Unknown);
    }
}
