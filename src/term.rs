//! The embedded Claude terminal: draws the parsed screen and turns input back into bytes.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers as M, MouseButton, MouseEvent, MouseEventKind as K};
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Modifier, Style}};
use vt100::{MouseProtocolEncoding as Enc, MouseProtocolMode as Mode, Screen};

fn color(c: vt100::Color) -> Color {
    match c { vt100::Color::Default => Color::Reset, vt100::Color::Idx(i) => Color::Indexed(i), vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b) }
}

pub fn draw(s: &Screen, area: Rect, buf: &mut Buffer) {
    for y in 0..area.height { for x in 0..area.width {
        let Some(c) = s.cell(y, x) else { continue };
        if c.is_wide_continuation() { continue }
        let mut m = Modifier::empty();
        for (on, f) in [(c.bold(), Modifier::BOLD), (c.dim(), Modifier::DIM), (c.italic(), Modifier::ITALIC), (c.underline(), Modifier::UNDERLINED), (c.inverse(), Modifier::REVERSED)] { if on { m |= f } }
        let t = &mut buf[(area.x + x, area.y + y)];
        t.set_symbol(if c.has_contents() { c.contents() } else { " " });
        t.set_style(Style::new().fg(color(c.fgcolor())).bg(color(c.bgcolor())).add_modifier(m));
    } }
}

pub fn key(k: KeyEvent, app_cursor: bool) -> Vec<u8> {
    let (ctrl, alt, shift) = (k.modifiers.contains(M::CONTROL), k.modifiers.contains(M::ALT), k.modifiers.contains(M::SHIFT));
    let m = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;
    let csi = |c: char| if m > 1 { format!("\x1b[1;{m}{c}") } else if app_cursor { format!("\x1bO{c}") } else { format!("\x1b[{c}") };
    let tilde = |n: u8| if m > 1 { format!("\x1b[{n};{m}~") } else { format!("\x1b[{n}~") };
    let s = match k.code {
        KeyCode::Char(c) => {
            let mut s = if ctrl { match c.to_ascii_lowercase() {
                c @ 'a'..='z' => ((c as u8 - b'a' + 1) as char).to_string(), ' ' | '@' => "\0".into(), '[' => "\x1b".into(), '\\' => "\x1c".into(), ']' => "\x1d".into(), '^' => "\x1e".into(), '_' | '/' => "\x1f".into(), c => c.to_string(),
            } } else { c.to_string() };
            if alt { s.insert(0, '\x1b') }
            s
        }
        // Shift+Enter and Alt+Enter both mean "new line" in Claude Code's prompt.
        KeyCode::Enter => if shift || alt { "\x1b\r".into() } else { "\r".into() },
        KeyCode::Tab => "\t".into(), KeyCode::BackTab => "\x1b[Z".into(), KeyCode::Esc => "\x1b".into(),
        KeyCode::Backspace => if alt { "\x1b\x7f".into() } else if ctrl { "\x08".into() } else { "\x7f".into() },
        KeyCode::Up => csi('A'), KeyCode::Down => csi('B'), KeyCode::Right => csi('C'), KeyCode::Left => csi('D'), KeyCode::Home => csi('H'), KeyCode::End => csi('F'),
        KeyCode::Insert => tilde(2), KeyCode::Delete => tilde(3), KeyCode::PageUp => tilde(5), KeyCode::PageDown => tilde(6),
        KeyCode::F(n @ 1..=4) => format!("\x1bO{}", (b'P' + n - 1) as char),
        KeyCode::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        _ => String::new(),
    };
    s.into_bytes()
}

/// Mouse report in the child's own coordinates, only if the child asked for that kind of event.
pub fn mouse(e: MouseEvent, x: u16, y: u16, s: &Screen) -> Option<Vec<u8>> {
    let mode = s.mouse_protocol_mode();
    let b = |b: MouseButton| match b { MouseButton::Left => 0, MouseButton::Middle => 1, MouseButton::Right => 2 };
    let (code, up) = match e.kind {
        K::Down(m) => (b(m), false), K::Up(m) => (b(m), true),
        K::Drag(m) if matches!(mode, Mode::ButtonMotion | Mode::AnyMotion) => (b(m) + 32, false),
        K::Moved if mode == Mode::AnyMotion => (35, false),
        K::ScrollUp => (64, false), K::ScrollDown => (65, false), _ => return None,
    };
    if mode == Mode::None || (mode == Mode::Press && up) { return None }
    Some(match s.mouse_protocol_encoding() {
        Enc::Sgr => format!("\x1b[<{code};{};{}{}", x + 1, y + 1, if up { 'm' } else { 'M' }).into_bytes(),
        _ => vec![0x1b, b'[', b'M', 32 + if up { 3 } else { code }, (33 + x).min(255) as u8, (33 + y).min(255) as u8],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keys() {
        let k = |c, m| key(KeyEvent::new(c, m), false);
        assert_eq!(k(KeyCode::Char('c'), M::CONTROL), [3]);
        assert_eq!(k(KeyCode::Char('ğ'), M::NONE), "ğ".as_bytes());
        assert_eq!(k(KeyCode::Up, M::SHIFT), b"\x1b[1;2A");
        assert_eq!(k(KeyCode::Enter, M::SHIFT), b"\x1b\r");
        assert_eq!(key(KeyEvent::new(KeyCode::Up, M::NONE), true), b"\x1bOA");
    }
}
