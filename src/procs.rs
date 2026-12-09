//! Processes under Claude, read from /proc: dev servers, test runs, shells it started. Read-only.
use std::{collections::HashMap, fs, sync::{Arc, atomic::{AtomicU32, Ordering}, mpsc::{Receiver, channel}}, thread, time::{Duration, Instant}};

#[derive(Clone, Debug, PartialEq)]
pub struct Proc { pub pid: u32, pub depth: usize, pub name: String, pub cmd: String, pub cpu: f32, pub mb: f32 }

#[derive(Clone, Debug, Default)]
pub struct Snap { pub procs: Vec<Proc>, pub cpu: f32, pub mb: f32 }

/// pid, parent, name, cpu ticks, resident pages. The name is between the first `(` and the last `)`.
pub fn parse_stat(s: &str) -> Option<(u32, u32, String, u64, u64)> {
    let (open, close) = (s.find('(')?, s.rfind(')')?);
    let pid = s[..open].trim().parse().ok()?;
    let f: Vec<&str> = s[close + 1..].split_whitespace().collect();
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
    Some((pid, n(1)? as u32, s[open + 1..close].to_owned(), n(11)? + n(12)?, n(21)?))
}

/// Depth-first tree below `root`, root included.
pub fn tree(all: &[(u32, u32, String, u64, u64)], root: u32) -> Vec<(usize, usize)> {
    let mut kids: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, p) in all.iter().enumerate() { kids.entry(p.1).or_default().push(i) }
    let mut out = vec![];
    let Some(r) = all.iter().position(|p| p.0 == root) else { return out };
    let mut stack = vec![(r, 0)];
    while let Some((i, d)) = stack.pop() {
        out.push((i, d));
        if d < 12 { for k in kids.get(&all[i].0).into_iter().flatten().rev() { stack.push((*k, d + 1)) } }
    }
    out
}

/// Follows whatever pid `root` holds; 0 means nothing to watch.
pub fn watch(root: Arc<AtomicU32>) -> Receiver<Snap> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let mut last: HashMap<u32, u64> = HashMap::new();
        let mut at = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(1500));
            let r = root.load(Ordering::Relaxed);
            if r == 0 { if tx.send(Snap::default()).is_err() { return } continue }
            let all: Vec<_> = fs::read_dir("/proc").into_iter().flatten().flatten()
                .filter(|e| e.file_name().to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
                .filter_map(|e| parse_stat(&fs::read_to_string(e.path().join("stat")).ok()?)).collect();
            let dt = at.elapsed().as_secs_f32().max(0.1);
            at = Instant::now();
            let mut snap = Snap::default();
            let mut now = HashMap::new();
            for (i, d) in tree(&all, r) {
                let (pid, _, name, ticks, pages) = &all[i];
                let cpu = last.get(pid).map_or(0.0, |l| ticks.saturating_sub(*l) as f32 / dt); // 100 ticks a second on Linux
                now.insert(*pid, *ticks);
                let raw = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
                let cmd = String::from_utf8_lossy(&raw).replace('\0', " ").trim().to_owned();
                let mb = *pages as f32 * 4096.0 / 1048576.0;
                snap.cpu += cpu; snap.mb += mb;
                snap.procs.push(Proc { pid: *pid, depth: d, name: name.clone(), cmd: crate::proto::brief(&cmd, 160), cpu, mb });
            }
            last = now;
            if tx.send(snap).is_err() { return }
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stat_and_tree() {
        let s = "42 (my (odd) name) S 7 42 42 0 -1 4194560 100 0 0 0 30 12 0 0 20 0 1 0 100 1000 250 18446744073709551615";
        assert_eq!(parse_stat(s), Some((42, 7, "my (odd) name".into(), 42, 250)));
        let all = vec![(1, 0, "init".into(), 0, 0), (7, 1, "claude".into(), 0, 0), (9, 7, "bash".into(), 0, 0), (11, 9, "cargo".into(), 0, 0), (12, 7, "node".into(), 0, 0), (13, 1, "other".into(), 0, 0)];
        let t: Vec<(u32, usize)> = tree(&all, 7).into_iter().map(|(i, d)| (all[i].0, d)).collect();
        assert_eq!(t, [(7, 0), (9, 1), (11, 2), (12, 1)]);
        assert!(tree(&all, 99).is_empty());
    }
}
