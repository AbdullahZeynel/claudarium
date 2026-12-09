//! The residents. Original pixel art in the lineage of Claude Code's block-character mascot, and a Ferris-style crab.
//! Unofficial; not model logos. Movement is frame-based: planted feet stay planted while the body passes over them.
use crate::canvas::{Rgb, mix, CREAM, SAGE, SKY, GOLD};

pub struct Grid { pub w: usize, pub h: usize, pub px: Vec<Option<Rgb>> }
impl Grid {
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        for j in y..y + h { for i in x..x + w { if i >= 0 && j >= 0 && (i as usize) < self.w && (j as usize) < self.h { self.px[j as usize * self.w + i as usize] = Some(c) } } }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who { Opus, Sonnet, Haiku, Fable, Plain, Ferris }

/// Species follows the verified model id; an unknown model gets the plain grey one.
pub fn who(model: Option<&str>) -> Who {
    let m = model.unwrap_or("");
    [("opus", Who::Opus), ("sonnet", Who::Sonnet), ("haiku", Who::Haiku), ("fable", Who::Fable)].iter().find(|x| m.contains(x.0)).map_or(Who::Plain, |x| x.1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Eyes { #[default] Open, Shut, Happy }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Pose { pub legs: [(i8, i8); 4], pub arms: (i8, i8), pub eyes: Eyes, pub look: i8, /// Body lowered by this many pixels.
    pub low: i8, pub zzz: u8 }

pub const W: usize = 24;
pub const H: usize = 18;

pub fn draw(who: Who, p: &Pose) -> Grid {
    let mut g = Grid { w: W, h: H, px: vec![None; W * H] };
    let ink = [38, 28, 24];
    if who == Who::Ferris {
        let (c, dark) = ([222, 84, 44], [168, 54, 28]);
        let y = 7 + p.low as i32;
        for i in 0..5 { g.rect(6 + i * 3, y - 1 - (i % 2), 1, 2, c) } // shell spikes
        g.rect(6, y, 13, 1, c); g.rect(5, y + 1, 15, 1, c); g.rect(4, y + 2, 17, 4, c); g.rect(5, y + 6, 15, 1, c); g.rect(6, y + 7, 13, 1, dark);
        for (x, dy, notch) in [(0, p.arms.0 as i32, 2), (20, p.arms.1 as i32, 1)] { // claws: open pincers on short arms
            let cy = y - 3 + dy;
            g.rect(x, cy, 4, 4, c);
            for k in 0..2 { if cy + k >= 0 { let i = (cy + k) as usize * W + (x + notch - (k * (notch * 2 - 3))) as usize; g.px[i] = None } }
            g.rect(if x == 0 { 2 } else { 21 }, cy + 4, 1, (y - cy).max(1), dark); g.rect(if x == 0 { 2 } else { 20 }, y + 3, 2, 1, dark);
        }
        for (i, x) in [6, 9, 15, 18].iter().enumerate() { let (dx, up) = p.legs[i]; let t = y + 8; g.rect(x + dx as i32, t, 1, (17 - t - up as i32).max(0), dark) }
        for x in [8, 14] { let x = x + p.look as i32; match p.eyes { Eyes::Open => { g.rect(x, y + 2, 3, 3, ink); g.rect(x + 1, y + 2, 1, 1, CREAM) } Eyes::Shut => g.rect(x, y + 4, 3, 1, ink), Eyes::Happy => { g.rect(x, y + 3, 3, 1, ink); g.rect(x, y + 4, 1, 1, ink); g.rect(x + 2, y + 4, 1, 1, ink) } } }
        g.rect(11, y + 6, 3, 1, ink);
    } else {
        let (w, h, c): (i32, i32, Rgb) = match who { Who::Opus => (14, 9, [201, 100, 66]), Who::Fable => (14, 9, [190, 112, 104]), Who::Sonnet => (12, 8, [217, 119, 87]),
            Who::Haiku => (8, 6, [232, 152, 116]), _ => (12, 8, [146, 134, 120]) };
        let (x, leg) = (12 - w / 2, if w > 10 { 2 } else { 1 });
        let y = 17 - leg - h + p.low as i32;
        g.rect(x, y, w, h, c);
        g.rect(x, y + h - 1, w, 1, mix(c, ink, 0.18));
        for (ax, dy) in [(x - 2, p.arms.0), (x + w, p.arms.1)] { g.rect(ax, y + h / 2 - 1 + dy as i32, 2, 2, c) }
        let spots = if w > 10 { [1, 3, w - 4, w - 2] } else { [1, 2, w - 3, w - 2] };
        for (i, s) in spots.iter().enumerate() { let (dx, up) = p.legs[i]; let t = y + h; g.rect(x + s + dx as i32, t, 1, (17 - t - up as i32).max(0), mix(c, ink, 0.12)) }
        for ex in [x + 2, x + w - 3] {
            let ex = ex + p.look as i32;
            match p.eyes { Eyes::Open => g.rect(ex, y + 2, 1, 2, ink), Eyes::Shut => g.rect(ex - 1, y + 3, 3, 1, mix(c, ink, 0.7)), Eyes::Happy => { g.rect(ex, y + 2, 1, 1, ink); g.rect(ex - 1, y + 3, 1, 1, ink); g.rect(ex + 1, y + 3, 1, 1, ink) } }
        }
        match who { // one small thing each owns
            Who::Opus => { g.rect(x, y + h - 3, w, 1, SKY); g.rect(x + w - 3, y + h - 2, 2, 2, SKY) }                       // scarf
            Who::Sonnet => { g.rect(x + w - 2, y - 3, 1, 3, CREAM); g.rect(x + w - 1, y - 4, 1, 2, CREAM) }              // quill behind the ear
            Who::Haiku => { g.rect(12, y - 2, 1, 2, SAGE); g.rect(13, y - 3, 2, 1, SAGE) }                             // sprout
            Who::Fable => { g.rect(x + 3, y - 1, w - 6, 1, GOLD); g.rect(x + 5, y - 2, w - 10, 1, GOLD) }              // storyteller's cap
            _ => {}
        }
    }
    if p.zzz > 0 { let k = p.zzz as i32; g.rect(19, 3 - k, 4, 1, CREAM); g.rect(21, 4 - k, 1, 1, CREAM); g.rect(20, 5 - k, 1, 1, CREAM); g.rect(19, 6 - k, 4, 1, CREAM) }
    g
}

/// Home. The windows are lit while subagents are out working; smoke rises from the chimney.
pub fn house(lit: bool, puff: u8) -> Grid {
    let mut g = Grid { w: W, h: H, px: vec![None; W * H] };
    let (wall, roof, wood, glass) = ([120, 98, 78], [164, 76, 52], [66, 46, 36], if lit { [250, 205, 112] } else { [52, 50, 52] });
    g.rect(17, 3, 2, 5, mix(roof, wood, 0.5));
    if lit { for k in 0..2 { let h = (puff as i32 + k * 2) % 4; g.rect(17 + h % 2, 2 - h, 1 + h / 2, 1, mix(CREAM, wood, 0.25 + 0.15 * h as f32)) } }
    for i in 0..6 { g.rect(11 - i * 2, 3 + i, 2 + i * 4, 1, if i % 2 == 0 { roof } else { mix(roof, wood, 0.2) }) }
    g.rect(2, 9, 20, 9, wall); g.rect(2, 9, 20, 1, mix(wall, wood, 0.4));
    g.rect(10, 11, 5, 7, wood); g.rect(11, 12, 3, 6, if lit { mix(glass, wood, 0.35) } else { mix(wood, wall, 0.2) });
    for x in [4, 17] { g.rect(x, 11, 4, 4, wood); g.rect(x + if x == 4 { 0 } else { 1 }, 12, 3, 2, glass) }
    g
}

/// Walk cycle: two leg pairs, half a cycle apart. `p` in 0..1. A cycle covers 4 sprite pixels.
pub fn walk(p: f32, right: bool) -> Pose {
    let leg = |ph: f32| { let ph = ph.fract(); let dx = if ph < 0.5 { 1.0 - 4.0 * ph } else { 4.0 * ph - 3.0 }; ((if right { dx } else { -dx }).round() as i8, (0.55..0.95).contains(&ph) as i8) };
    let (a, b) = (leg(p), leg(p + 0.5));
    let swing = if p < 0.5 { 1 } else { 0 };
    Pose { legs: [a, b, a, b], arms: (swing, 1 - swing), look: if right { 1 } else { -1 }, ..Pose::default() }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act { Idle, Walk(f32), Sit, Sleep, Wave, Cheer, Sad, Jump { from: (f32, f32), to: (f32, f32), plat: usize } }

/// A ledge to walk on: the top edge of a panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ledge { pub x0: f32, pub x1: f32, pub y: f32 }

pub struct Pet { pub who: Who, pub x: f32, pub y: f32, pub plat: usize, pub act: Act, pub t: f32, until: f32, step: f32, right: bool, seed: u32,
    /// Guests belong to a running subagent and go home when it ends.
    pub agent: Option<String>, /// Where the house door is; set by the window.
    pub door: f32, pub leaving: bool,
    /// Placement id, and the image now shown.
    pub id: u32, pub shown: Option<u32> }

pub const SCALE: f32 = 3.0;

impl Pet {
    pub fn new(who: Who, x: f32, seed: u32) -> Pet { Pet { who, x, y: -1.0, plat: 0, act: Act::Idle, t: 0.0, until: 2.0, step: 0.0, right: true, seed, door: 0.0, agent: None, leaving: false, id: seed, shown: None } }
    fn rnd(&mut self) -> f32 { self.seed ^= self.seed << 13; self.seed ^= self.seed >> 17; self.seed ^= self.seed << 5; (self.seed % 10_000) as f32 / 10_000.0 }
    pub fn set(&mut self, act: Act, secs: f32) { if !matches!(self.act, Act::Jump { .. }) { self.act = act; self.t = 0.0; self.until = secs } }
    /// `quiet`: nobody is working. `night`: residents sleep far more.
    pub fn tick(&mut self, dt: f32, ledges: &[Ledge], quiet: bool, night: bool) {
        if ledges.is_empty() { return }
        if self.plat >= ledges.len() { self.plat = 0; self.y = -1.0 }
        let l = ledges[self.plat];
        let half = W as f32 * SCALE / 2.0;
        let (lo, hi) = (l.x0 + half, (l.x1 - half).max(l.x0 + half));
        self.t += dt;
        match self.act {
            Act::Walk(to) => {
                let to = to.clamp(lo, if self.leaving { self.door.min(hi) } else { hi });
                let v = dt * if self.leaving { 44.0 } else if self.agent.is_some() { 26.0 } else { 18.0 };
                let d = (to - self.x).clamp(-v, v);
                self.right = to > self.x; self.x += d;
                self.step = (self.step + d.abs() / (4.0 * SCALE)).fract();
                if (to - self.x).abs() < 0.5 { self.set(Act::Idle, 2.0) }
            }
            Act::Jump { from, to, plat } => {
                let p = ((self.t - 0.25) / 0.6).clamp(0.0, 1.0); // crouch first, then fly
                self.x = from.0 + (to.0 - from.0) * p;
                self.y = from.1 + (to.1 - from.1) * p - 46.0 * 4.0 * p * (1.0 - p);
                self.right = to.0 > from.0;
                if self.t > 1.0 { self.plat = plat; self.y = to.1; self.act = Act::Idle; self.t = 0.0; self.until = 1.5 }
                return;
            }
            _ if self.t > self.until && self.leaving => self.set(Act::Walk(1e6), 99.0),
            _ if self.t > self.until => {
                let r = self.rnd();
                let near = ledges.iter().enumerate().filter(|(i, n)| *i != self.plat && (n.y - l.y).abs() < 420.0 && n.x1 - n.x0 > 2.0 * half)
                    .map(|(i, n)| (i, self.x.clamp(n.x0 + half, n.x1 - half), n.y)).find(|n| (n.1 - self.x).abs() < 90.0);
                match r {
                    r if r < 0.45 => { let to = lo + self.rnd() * (hi - lo); self.set(Act::Walk((self.x + (to - self.x).clamp(-260.0, 260.0)).clamp(lo, hi)), 99.0) }
                    r if r < 0.55 && near.is_some() && self.agent.is_none() => { let n = near.unwrap_or_default(); self.set(Act::Jump { from: (self.x, self.y), to: (n.1, n.2), plat: n.0 }, 9.0) }
                    r if r < 0.75 => { let s = 8.0 + 10.0 * r; self.set(Act::Sit, s) }
                    r if quiet && r < if night { 0.98 } else { 0.85 } => self.set(Act::Sleep, if night { 120.0 } else { 40.0 }),
                    _ => self.set(Act::Idle, 3.0 + 4.0 * r),
                }
            }
            _ => {}
        }
        self.x = self.x.clamp(lo, hi);
        self.y = l.y;
    }
    /// Height above the ledge while hopping, in screen pixels.
    pub fn lift(&self) -> f32 { if self.act == Act::Cheer { let p = (self.t * 1.7).fract(); (40.0 * p * (1.0 - p)).max(0.0) } else { 0.0 } }
    /// A guest whose work is over has reached the door.
    pub fn home(&self) -> bool { self.leaving && self.plat == 0 && self.x >= self.door - 2.0 && matches!(self.act, Act::Walk(_) | Act::Idle) }
    pub fn moving(&self) -> bool { matches!(self.act, Act::Walk(_) | Act::Jump { .. } | Act::Cheer | Act::Wave) }
    pub fn pose(&self) -> Pose {
        let t = self.t;
        let blink = if t % 3.7 > 3.55 { Eyes::Shut } else { Eyes::Open };
        let d = Pose { eyes: blink, ..Pose::default() };
        let hop = |p: f32| (p.fract() < 0.5) as i8;
        match self.act {
            Act::Walk(_) => walk(self.step, self.right),
            Act::Idle => Pose { look: match (t / 1.6) as u32 % 4 { 1 => 1, 3 => -1, _ => 0 }, ..d },
            Act::Sit => Pose { low: 2, arms: (1, 1), ..d },
            Act::Sleep => Pose { low: 2, arms: (1, 1), eyes: Eyes::Shut, zzz: 1 + (t / 1.2) as u8 % 3, ..d },
            Act::Wave => Pose { arms: (0, -2 - 2 * hop(t * 2.0)), eyes: Eyes::Happy, ..d },
            Act::Cheer => Pose { arms: (-2, -2), eyes: Eyes::Happy, legs: if self.lift() > 2.0 { [(0, 1), (0, 0), (0, 0), (0, 1)] } else { [(0, 0); 4] }, ..d },
            Act::Sad => Pose { low: 1, arms: (2, 2), eyes: Eyes::Shut, ..d },
            Act::Jump { .. } => if t < 0.25 || t > 0.87 { Pose { low: 1, arms: (1, 1), ..d } } else { Pose { arms: (-2, -2), legs: [(-1, 0), (0, 0), (0, 0), (1, 0)], ..d } },
        }
    }
}

/// Two residents that bump into each other stop, greet, then walk apart.
pub fn meet(pets: &mut [Pet]) {
    for i in 1..pets.len() { for j in 0..i {
        let (a, b) = pets.split_at_mut(i);
        let (a, b) = (&mut a[j], &mut b[0]);
        if a.leaving || b.leaving || a.plat != b.plat || (a.x - b.x).abs() > W as f32 * SCALE * 0.95 { continue }
        let side = if a.x <= b.x { 1.0 } else { -1.0 };
        let toward = |p: &Pet, s: f32| matches!(p.act, Act::Walk(to) if (to - p.x) * s > 0.0);
        if toward(a, side) || toward(b, -side) { if a.agent.is_some() || b.agent.is_some() { continue } a.set(Act::Wave, 2.2); b.set(Act::Wave, 2.2) }
        else if !a.moving() && !b.moving() && a.act != Act::Sleep && b.act != Act::Sleep { let (x, y) = (a.x - side * 160.0, b.x + side * 160.0); a.set(Act::Walk(x), 9.0); b.set(Act::Walk(y), 9.0) }
    } }
}

/// One guest per running subagent whose model is known, at most six.
pub fn guests(pets: &mut Vec<Pet>, agents: &[crate::model::Agent], door: f32) {
    for p in pets.iter_mut() { p.door = door }
    use crate::model::St;
    let busy = |a: &crate::model::Agent| matches!(a.st, St::Running | St::Waiting);
    for p in pets.iter_mut().filter(|p| !p.leaving) { if let Some(id) = &p.agent && !agents.iter().any(|a| a.id == *id && busy(a)) { p.leaving = true; p.set(Act::Cheer, 2.4) } }
    for (i, a) in agents.iter().enumerate().skip(1) {
        // One at a time through the door.
        let clear = !pets.iter().any(|p| p.plat == 0 && (p.x - door).abs() < W as f32 * SCALE * 1.1);
        if clear && busy(a) && a.model.is_some() && pets.len() < 8 && !pets.iter().any(|p| p.agent.as_ref() == Some(&a.id)) {
            let mut p = Pet::new(who(a.model.as_deref()), door, 7919 * (i as u32 + 3));
            p.agent = Some(a.id.clone()); p.door = door; p.set(Act::Walk((door - 110.0 * (1 + i % 8) as f32).max(0.0)), 99.0);
            pets.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn planted_feet_do_not_slide() {
        // While a foot is down, body travel (4 px per cycle) plus foot offset stays within rounding.
        for i in 0..10 { let p = i as f32 / 20.0; let world = 4.0 * p + walk(p, true).legs[0].0 as f32; assert!((world - 1.0).abs() <= 0.51, "{p}: {world}") }
    }
    #[test]
    fn guests_come_and_go_home() {
        let mut s = crate::model::State::default();
        let mut go = |k: &str| { s.apply(&crate::proto::Ev { kind: k.into(), agent: Some("a".into()), agent_type: Some("x".into()), model: Some("claude-haiku-5-5".into()), ..Default::default() }); s.agents.clone() };
        let (mut pets, l) = (vec![Pet::new(Who::Ferris, 900.0, 5)], [Ledge { x0: 0.0, x1: 1500.0, y: 60.0 }]);
        go("SubagentStart"); guests(&mut pets, &go("AgentMeta"), 1400.0);
        assert_eq!((pets.len(), pets[1].who), (2, Who::Haiku));
        let done = go("SubagentStop");
        for _ in 0..3000 { guests(&mut pets, &done, 1400.0); for p in &mut pets { p.tick(0.033, &l, false, false) } meet(&mut pets); pets.retain(|p| !p.home()) }
        assert_eq!(pets.len(), 1);
    }
    #[test]
    fn species_follow_the_model() {
        assert_eq!(who(Some("claude-haiku-5-5")), Who::Haiku);
        assert_eq!(who(None), Who::Plain);
    }
    #[test]
    fn pets_stay_on_their_ledges() {
        let l = [Ledge { x0: 0.0, x1: 400.0, y: 40.0 }, Ledge { x0: 0.0, x1: 300.0, y: 300.0 }];
        let mut p = Pet::new(Who::Sonnet, 100.0, 7);
        for _ in 0..60_000 { p.tick(0.033, &l, true, false); if !matches!(p.act, Act::Jump { .. }) { assert!(p.x >= 35.0 && p.x <= l[p.plat].x1 - 35.0) } }
    }
}
