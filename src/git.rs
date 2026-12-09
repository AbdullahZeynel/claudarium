//! Read-only view of the real repository, through the git CLI.
use std::{path::{Path, PathBuf}, process::Command, sync::mpsc::{Receiver, channel}, thread, time::Duration};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Commit { pub hash: String, pub parents: Vec<String>, pub author: String, pub time: i64, pub refs: Vec<String>, pub subject: String,
    pub lane: usize, /// Line pieces from this row to the next: (from lane, to lane, colour lane).
    pub edges: Vec<(usize, usize, usize)>, /// Lanes that end at this commit.
    joins: Vec<usize> }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repo { pub branch: String, pub head: String, pub commits: Vec<Commit>, pub staged: usize, pub unstaged: usize, pub untracked: usize,
    pub files: Vec<(String, String)>, pub worktrees: Vec<String>, pub is_repo: bool }

pub fn git(cwd: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git").args(["--no-pager", "-c", "core.quotepath=off"]).args(args).current_dir(cwd).env("GIT_OPTIONAL_LOCKS", "0").output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Assign lanes. Commits must be in topological order, children first.
pub fn lanes(commits: &mut [Commit]) {
    let mut open: Vec<Option<String>> = vec![];
    for c in commits {
        let lane = open.iter().position(|o| o.as_ref() == Some(&c.hash)).unwrap_or_else(|| {
            open.iter().position(Option::is_none).unwrap_or_else(|| { open.push(None); open.len() - 1 })
        });
        c.lane = lane;
        let before = open.clone();
        c.joins = (0..open.len()).filter(|i| open[*i].as_ref() == Some(&c.hash)).collect();
        for o in open.iter_mut().filter(|o| o.as_ref() == Some(&c.hash)) { *o = None }
        for (n, p) in c.parents.iter().enumerate() {
            // The first parent always stays in this lane; lanes waiting for the same commit meet there later.
            let to = if n == 0 { open[lane] = Some(p.clone()); lane }
                else if let Some(i) = open.iter().position(|o| o.as_ref() == Some(p)) { i }
                else { let i = open.iter().enumerate().position(|(i, o)| o.is_none() && i != lane).unwrap_or_else(|| { open.push(None); open.len() - 1 }); open[i] = Some(p.clone()); i };
            c.edges.push((lane, to, if n == 0 { lane } else { to }));
        }
        for (i, b) in before.iter().enumerate() {
            if b.is_some() && b.as_ref() != Some(&c.hash) { c.edges.push((i, i, i)) }
        }
        while open.last() == Some(&None) { open.pop(); }
    }
}

/// Lanes that point at the same commit must bend into it: rewrite the previous row's straight pieces.
fn converge(commits: &mut [Commit]) {
    for i in 1..commits.len() {
        let (lane, joins) = (commits[i].lane, commits[i].joins.clone());
        for e in &mut commits[i - 1].edges { if joins.contains(&e.1) { e.1 = lane } }
    }
}

pub fn read(cwd: &Path) -> Repo {
    let Some(head) = git(cwd, &["rev-parse", "--git-dir"]).map(|_| git(cwd, &["rev-parse", "-q", "--verify", "HEAD"]).unwrap_or_default().trim().to_owned()) else { return Repo::default() };
    let mut r = Repo { is_repo: true, head, ..Repo::default() };
    for l in git(cwd, &["status", "--porcelain=v2", "--branch"]).unwrap_or_default().lines() {
        if let Some(b) = l.strip_prefix("# branch.head ") { r.branch = b.into() }
        else if let Some(p) = l.strip_prefix("? ") { r.untracked += 1; r.files.push(("??".into(), p.into())) }
        else if l.starts_with(['1', '2', 'u']) {
            let xy = l.get(2..4).unwrap_or("..");
            if !xy.starts_with('.') { r.staged += 1 }
            if !xy.ends_with('.') { r.unstaged += 1 }
            let n = match l.as_bytes()[0] { b'1' => 9, b'2' => 10, _ => 11 };
            r.files.push((xy.into(), l.splitn(n, ' ').last().unwrap_or("").split('\t').next().unwrap_or("").into()));
        }
    }
    r.worktrees = git(cwd, &["worktree", "list", "--porcelain"]).unwrap_or_default().lines().filter_map(|l| l.strip_prefix("worktree ").map(Into::into)).collect();
    let log = git(cwd, &["log", "--branches", "--remotes", "--tags", "HEAD", "--topo-order", "-n", "400", "--format=%H%x1f%P%x1f%an%x1f%ct%x1f%D%x1f%s"]).unwrap_or_default();
    r.commits = log.lines().filter_map(|l| {
        let mut f = l.splitn(6, '\x1f');
        Some(Commit { hash: f.next()?.into(), parents: f.next()?.split_whitespace().map(Into::into).collect(), author: f.next()?.into(), time: f.next()?.parse().ok()?,
            refs: f.next()?.split(", ").filter(|s| !s.is_empty()).map(Into::into).collect(), subject: f.next()?.into(), ..Commit::default() })
    }).collect();
    lanes(&mut r.commits);
    converge(&mut r.commits);
    r
}

pub fn watch(cwd: PathBuf) -> Receiver<Repo> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let mut last = None;
        loop {
            let t = std::time::Instant::now();
            let r = read(&cwd);
            if last.as_ref() != Some(&r) {
                if tx.send(r.clone()).is_err() { return }
                last = Some(r);
            }
            thread::sleep(Duration::from_secs(2).max(t.elapsed() * 20)); // stays cheap on huge repositories
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_dag() {
        let c = |h: &str, p: &str| Commit { hash: h.into(), parents: p.split_whitespace().map(Into::into).collect(), ..Commit::default() };
        // m merges b into a; both come from r
        let mut v = vec![c("m", "a b"), c("b", "r"), c("a", "r"), c("r", "")];
        lanes(&mut v); converge(&mut v);
        assert_eq!(v.iter().take(3).map(|c| c.lane).collect::<Vec<_>>(), [0, 1, 0]);
        assert!(v[0].edges.contains(&(0, 0, 0)) && v[0].edges.contains(&(0, 1, 1)));
        assert_eq!(v[3].lane, 0);
        assert!(v[2].edges.iter().all(|e| e.1 == v[3].lane), "{:?}", v[2]);
        assert!(v[3].edges.is_empty());
    }
}
