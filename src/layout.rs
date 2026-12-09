//! Split tree of panels: resize, hide, maximize, presets. Saved as JSON.
use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Claude, Network, Git, Workspace, Inspector, Timeline, Tasks, Brain, Extensions, Diff, Processes, Tray }

impl Kind {
    pub const ALL: [Kind; 12] = [Kind::Claude, Kind::Network, Kind::Git, Kind::Workspace, Kind::Inspector, Kind::Timeline, Kind::Tasks, Kind::Brain, Kind::Extensions, Kind::Diff, Kind::Processes, Kind::Tray];
    /// Keys that add each panel, in the order of `ALL`.
    pub const KEYS: &str = "0123456789ab";
    pub fn title(self) -> &'static str {
        match self { Kind::Claude => "Claude Code", Kind::Network => "Agents", Kind::Git => "Git", Kind::Workspace => "Workspace", Kind::Inspector => "Inspector",
            Kind::Timeline => "Timeline", Kind::Tasks => "Tasks", Kind::Brain => "Project Brain", Kind::Extensions => "Extensions", Kind::Diff => "Diff", Kind::Processes => "Processes", Kind::Tray => "Tray" }
    }
    pub fn parse(s: &str) -> Option<Kind> { serde_json::from_value(s.to_lowercase().into()).ok() }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Node { Panel(Kind), /// Side by side.
    Row(Vec<(f32, Node)>), /// Stacked.
    Col(Vec<(f32, Node)>), /// Panels sharing one place; the number is the one shown.
    Tabs(Vec<Kind>, usize) }
use Node::*;

/// A draggable border: path to the split, index of the child before it, and where it is.
#[derive(Clone, Debug)]
pub struct Handle { pub path: Vec<usize>, pub i: usize, pub at: Rect, pub horizontal: bool, pub span: Rect }

impl Node {
    pub fn place(&self, r: Rect, path: &mut Vec<usize>, out: &mut Vec<(Kind, Rect)>, handles: &mut Vec<Handle>) {
        let (kids, horizontal) = match self { Panel(k) => { if r.width > 2 && r.height > 2 { out.push((*k, r)) } return } Tabs(t, i) => { if let Some(k) = t.get(*i).filter(|_| r.width > 2 && r.height > 2) { out.push((*k, r)) } return } Row(c) => (c, true), Col(c) => (c, false) };
        let total: f32 = kids.iter().map(|k| k.0).sum();
        let len = if horizontal { r.width } else { r.height };
        let (mut acc, mut pos) = (0.0, 0);
        for (i, (w, n)) in kids.iter().enumerate() {
            acc += w;
            let end = if i + 1 == kids.len() { len } else { (len as f32 * acc / total).round() as u16 };
            let sub = if horizontal { Rect::new(r.x + pos, r.y, end - pos, r.height) } else { Rect::new(r.x, r.y + pos, r.width, end - pos) };
            path.push(i);
            n.place(sub, path, out, handles);
            path.pop();
            if i + 1 < kids.len() && end > 0 {
                let at = if horizontal { Rect::new(r.x + end - 1, r.y, 2, r.height) } else { Rect::new(r.x, r.y + end - 1, r.width, 2) };
                handles.push(Handle { path: path.clone(), i, at, horizontal, span: r });
            }
            pos = end;
        }
    }
    fn kids(&mut self) -> Option<&mut Vec<(f32, Node)>> { match self { Panel(_) | Tabs(..) => None, Row(c) | Col(c) => Some(c) } }
    /// Move the border after child `i` so it sits at `frac` of the split.
    pub fn drag(&mut self, path: &[usize], i: usize, frac: f32) {
        if let Some((p, rest)) = path.split_first() { if let Some(n) = self.kids().and_then(|k| k.get_mut(*p)) { n.1.drag(rest, i, frac) } return }
        let Some(k) = self.kids() else { return };
        let total: f32 = k.iter().map(|x| x.0).sum();
        let before: f32 = k[..i].iter().map(|x| x.0).sum();
        let pair = k[i].0 + k[i + 1].0;
        let w = (frac * total - before).clamp(total * 0.06, (pair - total * 0.06).max(total * 0.06));
        k[i].0 = w; k[i + 1].0 = (pair - w).max(0.01);
    }
    /// Grow or shrink the panel inside its nearest split of that direction.
    pub fn grow(&mut self, kind: Kind, horizontal: bool, by: f32) -> bool {
        let dir = matches!(self, Row(_)) == horizontal;
        let Some(k) = self.kids() else { return false };
        for i in 0..k.len() {
            if k[i].1.grow(kind, horizontal, by) { return true }
            if dir && k.len() > 1 && k[i].1.has(kind) { let t: f32 = k.iter().map(|x| x.0).sum(); k[i].0 = (k[i].0 + by * t).clamp(t * 0.06, t * 2.0); return true }
        }
        false
    }
    pub fn has(&self, kind: Kind) -> bool { match self { Panel(k) => *k == kind, Tabs(t, _) => t.contains(&kind), Row(c) | Col(c) => c.iter().any(|x| x.1.has(kind)) } }
    pub fn remove(&mut self, kind: Kind) {
        if let Tabs(t, i) = self { t.retain(|k| *k != kind); *i = 0; if t.len() == 1 { *self = Panel(t[0]) } return }
        let Some(k) = self.kids() else { return };
        k.retain(|x| x.1 != Panel(kind));
        for x in k.iter_mut() { x.1.remove(kind) }
        k.retain(|x| !matches!(&x.1, Row(c) | Col(c) if c.is_empty()));
        if k.len() == 1 { *self = k.remove(0).1 }
    }
    /// Add a panel as a tab behind the same title bar.
    pub fn stack(&mut self, at: Kind, new: Kind) -> bool {
        match self { Panel(k) if *k == at => { *self = Tabs(vec![at, new], 1); true } Tabs(t, i) if t.contains(&at) => { t.push(new); *i = t.len() - 1; true }
            Panel(_) | Tabs(..) => false, Row(c) | Col(c) => c.iter_mut().any(|x| x.1.stack(at, new)) }
    }
    /// Show a tab, or find the tabs a panel belongs to.
    pub fn show(&mut self, kind: Kind) { match self { Tabs(t, i) => if let Some(n) = t.iter().position(|k| *k == kind) { *i = n }, Panel(_) => {} Row(c) | Col(c) => c.iter_mut().for_each(|x| x.1.show(kind)) } }
    pub fn tabs(&self, kind: Kind) -> Vec<Kind> { match self { Tabs(t, _) if t.contains(&kind) => t.clone(), Panel(_) | Tabs(..) => vec![], Row(c) | Col(c) => c.iter().map(|x| x.1.tabs(kind)).find(|t| !t.is_empty()).unwrap_or_default() } }
    /// Put a panel beside another one.
    pub fn split(&mut self, at: Kind, new: Kind, horizontal: bool) -> bool {
        if *self == Panel(at) || matches!(self, Tabs(t, _) if t.contains(&at)) { let kids = vec![(1.0, self.clone()), (1.0, Panel(new))]; *self = if horizontal { Row(kids) } else { Col(kids) }; return true }
        self.kids().is_some_and(|k| k.iter_mut().any(|x| x.1.split(at, new, horizontal)))
    }
    pub fn swap(&mut self, a: Kind, b: Kind) {
        match self { Panel(k) if *k == a => *k = b, Panel(k) if *k == b => *k = a, Panel(_) => {} Tabs(t, _) => for k in t { if *k == a { *k = b } else if *k == b { *k = a } }, Row(c) | Col(c) => c.iter_mut().for_each(|x| x.1.swap(a, b)) }
    }
}

pub const PRESETS: [&str; 7] = ["development", "agents", "git", "brain", "focus", "ambient", "overnight"];

pub fn preset(name: &str) -> Option<Node> {
    use Kind::*;
    let p = |w: f32, k: Kind| (w, Panel(k));
    Some(match name {
        "development" => Row(vec![(0.29, Col(vec![p(0.52, Network), p(0.48, Git)])), p(0.47, Claude), (0.24, Col(vec![p(0.4, Workspace), (0.60, Tabs(vec![Inspector, Tasks, Timeline, Extensions, Tray], 0))]))]),
        "agents" => Row(vec![p(0.64, Network), (0.36, Col(vec![p(0.5, Inspector), p(0.5, Claude)]))]),
        "git" => Row(vec![p(0.42, Git), p(0.58, Diff)]),
        "brain" => Row(vec![p(0.62, Brain), (0.38, Col(vec![p(0.62, Claude), p(0.38, Inspector)]))]),
        "focus" => Panel(Claude),
        "ambient" => Row(vec![(0.5, Col(vec![p(0.6, Network), p(0.4, Git)])), p(0.5, Brain)]),
        "overnight" => Row(vec![(0.4, Col(vec![p(0.62, Timeline), p(0.38, Processes)])), (0.6, Col(vec![p(0.5, Git), (0.5, Row(vec![p(0.5, Tasks), p(0.5, Inspector)]))]))]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_fill_the_area_without_overlap() {
        for name in PRESETS { for (w, h) in [(80, 24), (237, 61), (40, 12)] {
            let (mut out, mut hs) = (vec![], vec![]);
            preset(name).unwrap().place(Rect::new(0, 0, w, h), &mut vec![], &mut out, &mut hs);
            assert_eq!(out.iter().map(|o| o.1.area()).sum::<u32>(), w as u32 * h as u32, "{name} {w}x{h}");
        } }
    }
    #[test]
    fn tabs_work() {
        let mut n = Panel(Kind::Git);
        assert!(n.stack(Kind::Git, Kind::Diff) && n.stack(Kind::Diff, Kind::Tasks)); n.show(Kind::Diff);
        assert_eq!(n, Tabs(vec![Kind::Git, Kind::Diff, Kind::Tasks], 1));
        n.remove(Kind::Git); n.remove(Kind::Tasks); assert_eq!(n, Panel(Kind::Diff));
    }
    #[test]
    fn edit_and_roundtrip() {
        let mut n = preset("development").unwrap();
        n.remove(Kind::Git); assert!(!n.has(Kind::Git));
        assert!(n.split(Kind::Claude, Kind::Brain, false)); assert!(n.has(Kind::Brain));
        n.drag(&[], 0, 0.5); assert!(n.grow(Kind::Claude, true, 0.1));
        let back: Node = serde_json::from_str(&serde_json::to_string(&n).unwrap()).unwrap();
        assert_eq!(n, back);
    }
}
