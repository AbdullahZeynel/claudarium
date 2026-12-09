//! Pixel drawing. Coordinates are terminal pixels; the same calls feed kitty graphics or half-block cells.
use base64::{Engine, prelude::BASE64_STANDARD as B64};
use ratatui::{buffer::Buffer, layout::Rect, style::Color as Cell};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt};
use tiny_skia::*;

pub type Rgb = [u8; 3];
pub const CLAY: Rgb = [217, 119, 87];
pub const CREAM: Rgb = [240, 233, 219];
pub const SAND: Rgb = [176, 160, 138];
pub const SAGE: Rgb = [143, 170, 125];
pub const GOLD: Rgb = [226, 178, 92];
pub const ROSE: Rgb = [205, 92, 84];
pub const SKY: Rgb = [126, 160, 183];
pub const PLUM: Rgb = [172, 130, 160];
pub const DIM: Rgb = [108, 98, 86];
pub const LINE: Rgb = [66, 59, 51];
pub const BG: Rgb = [27, 25, 22];

/// Colours of the window. Sprites keep their own colours in every theme.
#[derive(Clone, Copy, Debug)]
pub struct Pal { pub name: &'static str, pub clay: Rgb, pub cream: Rgb, pub sand: Rgb, pub sage: Rgb, pub gold: Rgb, pub rose: Rgb, pub sky: Rgb, pub plum: Rgb, pub dim: Rgb, pub line: Rgb, pub bg: Rgb, pub sheet: Rgb, pub card: Rgb }
impl Pal { pub fn lanes(&self) -> [Rgb; 6] { [self.clay, self.sky, self.sage, self.gold, self.plum, self.sand] } }
pub const THEMES: [Pal; 4] = [
    Pal { name: "clay", clay: CLAY, cream: CREAM, sand: SAND, sage: SAGE, gold: GOLD, rose: ROSE, sky: SKY, plum: PLUM, dim: DIM, line: LINE, bg: BG, sheet: [36, 32, 28], card: [38, 34, 30] },
    Pal { name: "paper", clay: [190, 88, 56], cream: [44, 38, 32], sand: [104, 92, 78], sage: [74, 122, 62], gold: [160, 110, 24], rose: [178, 58, 50], sky: [52, 104, 146], plum: [134, 82, 124], dim: [150, 138, 122], line: [210, 200, 184], bg: [246, 241, 231], sheet: [236, 228, 214], card: [238, 231, 218] },
    Pal { name: "night", clay: [222, 128, 96], cream: [226, 232, 242], sand: [150, 162, 184], sage: [128, 192, 152], gold: [232, 192, 112], rose: [232, 112, 112], sky: [118, 172, 232], plum: [182, 144, 214], dim: [88, 98, 120], line: [44, 52, 70], bg: [16, 19, 27], sheet: [26, 30, 42], card: [24, 28, 39] },
    Pal { name: "contrast", clay: [255, 140, 92], cream: [255, 255, 255], sand: [222, 222, 222], sage: [120, 232, 120], gold: [255, 212, 80], rose: [255, 104, 104], sky: [112, 192, 255], plum: [232, 152, 255], dim: [176, 176, 176], line: [128, 128, 128], bg: [0, 0, 0], sheet: [18, 18, 18], card: [14, 14, 14] },
];
static THEME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn pal() -> &'static Pal { &THEMES[THEME.load(std::sync::atomic::Ordering::Relaxed) % THEMES.len()] }
pub fn set_theme(name: &str) -> bool { THEMES.iter().position(|t| t.name == name).map(|i| THEME.store(i, std::sync::atomic::Ordering::Relaxed)).is_some() }
pub fn hex(c: Rgb) -> String { format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]) }
pub fn cell(c: Rgb) -> Cell { Cell::Rgb(c[0], c[1], c[2]) }
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb { std::array::from_fn(|i| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t) as u8) }

pub struct Canvas { pub pm: Pixmap, t: Transform, /// False in braille mode, which needs thicker lines and cannot show pixel art.
    fine: bool }
/// Pre-drawn halos by size and colour; redrawing them every frame was the main CPU cost.
pub type Halos = std::collections::HashMap<(u32, u32, Rgb), Pixmap>;

impl Canvas {
    pub fn new(area: Rect, cw: f32, ch: f32, kitty: bool) -> Option<Canvas> {
        let (w, h) = (area.width as f32 * cw, area.height as f32 * ch);
        let (pw, ph) = if kitty { (w as u32, h as u32) } else { (area.width as u32 * 2, area.height as u32 * 4) };
        Some(Canvas { pm: Pixmap::new(pw, ph)?, t: Transform::from_scale(pw as f32 / w, ph as f32 / h), fine: kitty })
    }
    fn paint(c: Rgb, a: f32) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8);
        p
    }
    pub fn curve(&mut self, p: [(f32, f32); 4], width: f32, c: Rgb, a: f32) {
        let (width, a) = if self.fine { (width, a) } else if a < 0.15 { return } else { (width.max(5.0), a.max(0.7)) };
        let mut b = PathBuilder::new();
        b.move_to(p[0].0, p[0].1);
        b.cubic_to(p[1].0, p[1].1, p[2].0, p[2].1, p[3].0, p[3].1);
        if let Some(path) = b.finish() { self.pm.stroke_path(&path, &Self::paint(c, a), &Stroke { width, line_cap: LineCap::Round, ..Stroke::default() }, self.t, None) }
    }
    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, c: Rgb, al: f32) { self.curve([a, a, b, b], width, c, al) }
    pub fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        let r = if self.fine { r } else { r.max(5.0) };
        if let Some(p) = PathBuilder::from_circle(x, y, r) { self.pm.fill_path(&p, &Self::paint(c, a), FillRule::Winding, self.t, None) }
    }
    pub fn ring(&mut self, x: f32, y: f32, r: f32, width: f32, c: Rgb, a: f32) {
        if let Some(p) = PathBuilder::from_circle(x, y, r) { self.pm.stroke_path(&p, &Self::paint(c, a), &Stroke { width, ..Stroke::default() }, self.t, None) }
    }
    pub fn glow(&mut self, x: f32, y: f32, r: f32, c: Rgb, a: f32) {
        let col = |a: f32| Color::from_rgba8(c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0) as u8);
        let stops = vec![GradientStop::new(0.0, col(a)), GradientStop::new(0.45, col(a * 0.35)), GradientStop::new(1.0, col(0.0))];
        let pt = Point::from_xy(x, y);
        if let (Some(shader), Some(p)) = (RadialGradient::new(pt, 0.0, pt, r, stops, SpreadMode::Pad, Transform::identity()), PathBuilder::from_circle(x, y, r)) {
            self.pm.fill_path(&p, &Paint { shader, ..Paint::default() }, FillRule::Winding, self.t, None);
        }
    }
    pub fn card(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, fill: (Rgb, f32), edge: (Rgb, f32)) {
        let mut b = PathBuilder::new();
        b.move_to(x + r, y); b.line_to(x + w - r, y); b.quad_to(x + w, y, x + w, y + r); b.line_to(x + w, y + h - r); b.quad_to(x + w, y + h, x + w - r, y + h);
        b.line_to(x + r, y + h); b.quad_to(x, y + h, x, y + h - r); b.line_to(x, y + r); b.quad_to(x, y, x + r, y); b.close();
        let Some(p) = b.finish() else { return };
        self.pm.fill_path(&p, &Self::paint(fill.0, fill.1), FillRule::Winding, self.t, None);
        self.pm.stroke_path(&p, &Self::paint(edge.0, edge.1), &Stroke { width: if self.fine { 1.6 } else { 5.0 }, ..Stroke::default() }, self.t, None);
    }
    /// Soft light around a card: many thin outlines, so there is no visible banding or hard circle.
    pub fn halo(&mut self, cache: &mut Halos, x: f32, y: f32, w: f32, h: f32, c: Rgb, a: f32) {
        if !self.fine { return }
        const M: f32 = 24.0;
        let key = (w as u32, h as u32, c);
        if !cache.contains_key(&key) {
            let Some(pm) = Pixmap::new((w + 2.0 * M) as u32, (h + 2.0 * M) as u32) else { return };
            let mut cv = Canvas { pm, t: Transform::identity(), fine: true };
            for i in 1..15 { let d = i as f32 * 1.5; let f = 1.0 - i as f32 / 15.0; cv.card(M - d, M - d, w + 2.0 * d, h + 2.0 * d, 9.0 + d, (c, 0.0), (c, 0.20 * f * f)) }
            if cache.len() > 64 { cache.clear() }
            cache.insert(key, cv.pm);
        }
        if let Some(pm) = cache.get(&key) { self.pm.draw_pixmap(0, 0, pm.as_ref(), &PixmapPaint { opacity: a.clamp(0.0, 1.0), ..Default::default() }, self.t.pre_translate(x - M, y - M), None) }
    }
    /// A picture, scaled by `s`, with its top left at x, y.
    pub fn image(&mut self, img: &Pixmap, x: f32, y: f32, s: f32) {
        self.pm.draw_pixmap(0, 0, img.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, self.t.pre_translate(x, y).pre_scale(s, s), None)
    }
    pub fn sprite(&mut self, g: &crate::mascot::Grid, x: f32, y: f32, s: f32, a: f32) {
        if !self.fine { return }
        for (i, c) in g.px.iter().enumerate() { if let Some(c) = c
            && let Some(r) = tiny_skia::Rect::from_xywh(x + (i % g.w) as f32 * s, y + (i / g.w) as f32 * s, s, s) {
                let mut p = Self::paint(*c, a); p.anti_alias = false;
                self.pm.fill_rect(r, &p, self.t, None);
            } }
    }
    /// Without kitty graphics: 2x4 dots per cell in braille, solid areas as background. Only blank cells are used, so text always wins.
    pub fn to_cells(&self, area: Rect, buf: &mut Buffer) {
        const DOT: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
        for y in 0..area.height { for x in 0..area.width {
            let c = &mut buf[(area.x + x, area.y + y)];
            if c.symbol() != " " { continue }
            let (mut mask, mut lit, mut dim, mut n) = (0, [0u32; 3], [0u32; 3], 0);
            for (j, row) in DOT.iter().enumerate() { for (i, bit) in row.iter().enumerate() {
                let Some(p) = self.pm.pixel(x as u32 * 2 + i as u32, y as u32 * 4 + j as u32) else { continue };
                let v: [u32; 3] = std::array::from_fn(|k| [p.red(), p.green(), p.blue()][k] as u32 + pal().bg[k] as u32 * (255 - p.alpha() as u32) / 255);
                if v.iter().zip(pal().bg).map(|(v, b)| v.abs_diff(b as u32)).sum::<u32>() > 70 { mask |= bit; n += 1; for k in 0..3 { lit[k] += v[k] } } else { for k in 0..3 { dim[k] += v[k] } }
            } }
            let avg = |s: [u32; 3], n: u32| cell(s.map(|v| (v / n.max(1)).min(255) as u8));
            if n == 8 { c.set_bg(avg(lit, 8)); }
            else if n > 0 { c.set_char(char::from_u32(0x2800 + mask).unwrap_or(' ')).set_fg(avg(lit, n)); }
        } }
    }
}

/// Bézier point.
pub fn at(p: [(f32, f32); 4], t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
    (f(p[0].0, p[1].0, p[2].0, p[3].0), f(p[0].1, p[1].1, p[2].1, p[3].1))
}

/// Send a pixmap to kitty through a temp file it deletes itself (the documented `t=t` transport).
pub fn transmit(out: &mut Vec<u8>, pm: &Pixmap, id: u32, n: u64, action: &str) {
    let mut raw = pm.data().to_vec();
    for p in raw.as_chunks_mut::<4>().0 { let a = p[3] as u32; if a != 0 && a != 255 { for c in &mut p[..3] { *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8 } } }
    let path = format!("/dev/shm/tty-graphics-protocol-claudarium-{}-{n}", std::process::id());
    let ok = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).and_then(|mut f| f.write_all(&raw));
    if ok.is_ok() { let _ = write!(out, "\x1b_Ga={action},q=2,f=32,t=t,s={},v={},i={id};{}\x1b\\", pm.width(), pm.height(), B64.encode(&path)); }
}

/// Remove frames left by windows that were killed before kitty read them.
pub fn sweep() {
    for e in fs::read_dir("/dev/shm").into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = n.strip_prefix("tty-graphics-protocol-claudarium-").and_then(|r| r.split('-').next()).and_then(|p| p.parse::<u32>().ok()) else { continue };
        if pid == std::process::id() || !std::path::Path::new(&format!("/proc/{pid}")).exists() { let _ = fs::remove_file(e.path()); }
    }
}
