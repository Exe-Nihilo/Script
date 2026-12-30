//! Draws the window: a thin strip on top, and the text on its grid.

use super::{App, Cmd, Hit, SOLID, STRIP, colour, vt, vt::Color};
use kit::{
    gfx::{Align, Canvas, GLYPHS, panel, window_buttons},
    win::*,
};
use std::{collections::HashMap, rc::Rc};
use theme::{Blur, Rgb, Theme};

/// Size of a character, and the drawn ones.
#[derive(Default)]
pub struct Glyphs {
    font: String,
    size: f32,
    pub w: i32,
    pub h: i32,
    /// Thickness of lines.
    line: i32,
    top: f32,
    made: HashMap<(char, i32), Rc<Vec<u8>>>,
}

impl Glyphs {
    pub fn set(&mut self, font: &str, size: f32) {
        if self.font == font && self.size == size {
            return;
        }
        let c = Canvas::new(1, 1);
        let (w, h) = c.exact(font, size, 0, &"M".repeat(40));
        let w = (w / 40.0).round().max(2.0) as i32;
        // Some air between the lines.
        let tall = (h * 1.12).round().max(4.0) as i32;
        *self = Self { font: font.to_owned(), size, w, h: tall, line: (size / 12.0).round().max(1.0) as i32, top: ((tall as f32 - h) / 2.0).round(), made: HashMap::new() };
    }

    /// Coverage of a character. Style: 1 = bold, 2 = italic.
    fn get(&mut self, c: char, style: i32) -> Rc<Vec<u8>> {
        if let Some(m) = self.made.get(&(c, style)) {
            return m.clone();
        }
        let w = self.w * (1 + vt::wide(c) as i32);
        let m = shape(c, self.w, self.h, self.line).unwrap_or_else(|| {
            let s = c.to_string();
            // Windows doesn't look for these in another font by itself.
            let font = if c as u32 >= 0x1F000 || matches!(c as u32, 0x2600..=0x27BF) && vt::wide(c) { "Segoe UI Emoji" } else { &self.font };
            let real = Canvas::new(1, 1).exact(font, self.size, style, &s).0;
            // From another font it can be too wide, or need centring.
            let fit = if real > w as f32 * 1.08 { w as f32 / real } else { 1.0 };
            let x = ((w as f32 - real * fit) / 2.0).max(0.0);
            let y = self.top + self.size * (1.0 - fit) / 2.0;
            Canvas::mask(font, self.size * fit, style, &s, (if x < 1.0 { 0.0 } else { x }, y), w, self.h)
        });
        let m = Rc::new(m);
        if self.made.len() > 20_000 {
            self.made.clear();
        }
        self.made.insert((c, style), m.clone());
        m
    }
}

/// Lines and blocks are drawn here, so they meet without gaps.
fn shape(c: char, w: i32, h: i32, line: i32) -> Option<Vec<u8>> {
    let mut px = vec![0u8; (w * h) as usize];
    let mut fill = |l: i32, t: i32, r: i32, b: i32, a: u8| {
        for y in t.max(0)..b.min(h) {
            for x in l.max(0)..r.min(w) {
                px[(y * w + x) as usize] = a;
            }
        }
    };
    let part = |n: i32, of: i32, all: i32| (all * n + of / 2) / of;
    let n = c as i32;
    match n {
        0x2580 => fill(0, 0, w, part(1, 2, h), 255),
        0x2581..=0x2588 => fill(0, h - part(n - 0x2580, 8, h), w, h, 255),
        0x2589..=0x258F => fill(0, 0, part(0x2590 - n, 8, w), h, 255),
        0x2590 => fill(part(1, 2, w), 0, w, h, 255),
        0x2591..=0x2593 => fill(0, 0, w, h, ((n - 0x2590) * 64) as u8),
        0x2594 => fill(0, 0, w, part(1, 8, h), 255),
        0x2595 => fill(part(7, 8, w), 0, w, h, 255),
        0x2596..=0x259F => {
            // Quarters: 1 = top left, 2 = top right, 4 = bottom left, 8 = bottom right.
            let q = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(n - 0x2596) as usize];
            let (x, y) = (part(1, 2, w), part(1, 2, h));
            for (bit, l, t, r, b) in [(1, 0, 0, x, y), (2, x, 0, w, y), (4, 0, y, x, h), (8, x, y, w, h)] {
                if q & bit != 0 {
                    fill(l, t, r, b, 255);
                }
            }
        }
        0x2800..=0x28FF => {
            let d = (w / 4).max(1);
            for (bit, x, y) in [(0, 0, 0), (1, 0, 1), (2, 0, 2), (3, 1, 0), (4, 1, 1), (5, 1, 2), (6, 0, 3), (7, 1, 3)] {
                if (n - 0x2800) >> bit & 1 == 1 {
                    let (l, t) = (w * (1 + 2 * x) / 4 - d / 2, h * (1 + 2 * y) / 8 - d / 2);
                    fill(l, t, l + d, t + d, 255);
                }
            }
        }
        0x256D..=0x2570 => {
            // Round corners: which way they go on, sideways and down.
            let (right, down) = (matches!(n, 0x256D | 0x2570), matches!(n, 0x256D | 0x256E));
            let (cx, cy) = (((w - line) / 2) as f32 + line as f32 / 2.0, ((h - line) / 2) as f32 + line as f32 / 2.0);
            let r = (w as f32 / 2.0).min(h as f32 / 2.0);
            let (ox, oy) = (if right { cx + r } else { cx - r }, if down { cy + r } else { cy - r });
            for y in 0..h {
                for x in 0..w {
                    let (px_, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let (side, along) = (if right { px_ < ox } else { px_ > ox }, if down { py < oy } else { py > oy });
                    let off = match (side, along) {
                        (true, true) => ((px_ - ox).hypot(py - oy) - r).abs(),
                        (true, false) => (px_ - cx).abs(),
                        (false, true) => (py - cy).abs(),
                        _ => continue,
                    };
                    px[(y * w + x) as usize] = ((line as f32 / 2.0 + 0.5 - off).clamp(0.0, 1.0) * 255.0) as u8;
                }
            }
        }
        _ => {
            // Arms to the left, up, right and down: 1 thin, 2 thick, 3 double.
            const ARMS: &str = "─1010 ━2020 │0101 ┃0202 ┌0011 ┏0022 ┐1001 ┓2002 └0110 ┗0220 ┘1100 ┛2200 ├0111 ┣0222 ┤1101 ┫2202 ┬1011 ┳2022 ┴1110 ┻2220 ┼1111 ╋2222 ╴1000 ╵0100 ╶0010 ╷0001 ╸2000 ╹0200 ╺0020 ╻0002 ═3030 ║0303 ╔0033 ╗3003 ╚0330 ╝3300 ╠0333 ╣3303 ╦3033 ╩3330 ╬3333 ╞0131 ╡3101 ╪3131 ╟0313 ╢1303 ╫1313 ┝0121 ┥2101 ┿2121 ┠0212 ┨1202 ╂1212 ";
            let at = ARMS.find(c).filter(|_| (0x2500..0x2580).contains(&n))?;
            let arms: Vec<i32> = ARMS[at + c.len_utf8()..].bytes().take(4).map(|b| (b - b'0') as i32).collect();
            let (cx, cy) = ((w - line) / 2, (h - line) / 2);
            for (i, a) in arms.into_iter().enumerate() {
                // How thick, and how far from the middle the lines are.
                let (thick, offs): (i32, &[i32]) = match a {
                    0 => continue,
                    1 => (line, &[0]),
                    2 => (line * 2 + 1, &[0]),
                    _ => (line, &[-1, 1]),
                };
                for o in offs {
                    let o = o * (line + 1);
                    let reach = if a == 3 { line + 1 } else { 0 };
                    let (x, y) = (cx - (thick - line) / 2, cy - (thick - line) / 2);
                    match i {
                        0 => fill(0, y + o, cx + line + reach, y + o + thick, 255),
                        1 => fill(x + o, 0, x + o + thick, cy + line + reach, 255),
                        2 => fill(cx - reach, y + o, w, y + o + thick, 255),
                        _ => fill(x + o, cy - reach, x + o + thick, h, 255),
                    }
                }
            }
        }
    }
    Some(px)
}

/// The window's pixels, for drawing the grid without a detour.
struct Paper<'a> {
    px: &'a mut [u32],
    w: i32,
    h: i32,
}

impl Paper<'_> {
    fn dot(&mut self, i: usize, c: Rgb, a: u32) {
        let to = &mut self.px[i];
        if a >= 255 {
            *to = u32::from_le_bytes([c.2, c.1, c.0, 255]);
        } else if a > 0 {
            let [b, g, r, was] = to.to_le_bytes();
            let mix = |s: u8, d: u8| ((s as u32 * a + d as u32 * (255 - a) + 127) / 255) as u8;
            *to = u32::from_le_bytes([mix(c.2, b), mix(c.1, g), mix(c.0, r), mix(255, was)]);
        }
    }
    fn fill(&mut self, r: Rect, c: Rgb, a: f32) {
        let a = (a * 255.0) as u32;
        for y in r.t.max(0)..r.b.min(self.h) {
            for x in r.l.max(0)..r.r.min(self.w) {
                self.dot((y * self.w + x) as usize, c, a);
            }
        }
    }
    fn stamp(&mut self, x: i32, y: i32, w: i32, mask: &[u8], c: Rgb, a: u32) {
        for (n, row) in mask.chunks(w as usize).enumerate() {
            let y = y + n as i32;
            if y < 0 || y >= self.h {
                continue;
            }
            for (k, m) in row.iter().enumerate() {
                let x = x + k as i32;
                if *m > 0 && x >= 0 && x < self.w {
                    self.dot((y * self.w + x) as usize, c, *m as u32 * a / 255);
                }
            }
        }
    }
}

pub fn rgb(t: &Theme, c: Color, default: Rgb) -> Rgb {
    match c {
        Color::Default => default,
        // Meant to be faint, but it has to stay readable on glass.
        Color::Ansi(8) => t.quiet().mix(t.ansi[8], 0.45),
        Color::Ansi(n @ 0..=15) => t.ansi[n as usize],
        Color::Ansi(n @ 16..=231) => {
            let step = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            let n = n - 16;
            Rgb(step(n / 36), step(n / 6 % 6), step(n % 6))
        }
        Color::Ansi(n) => Rgb(8 + (n - 232) * 10, 8 + (n - 232) * 10, 8 + (n - 232) * 10),
        Color::Rgb(r, g, b) => Rgb(r, g, b),
    }
}

impl App {
    /// Sizes that depend on font and window. Tells the shells when the number
    /// of columns or rows changed.
    pub fn measure(&mut self) {
        let mut all = Rect::default();
        // SAFETY: fills in one Rect.
        unsafe { GetClientRect(self.w, &mut all) };
        if all.w() < 40 || all.h() < 40 {
            return;
        }
        let t = &self.live.theme;
        let s = self.scale;
        self.glyphs.set(&t.font, ((t.font_size + self.set.zoom as f32).max(5.0) * s).round());
        let strip = (t.font_size * s * 2.4) as i32;
        STRIP.set(strip);
        let pad = (14.0 * s) as i32;
        let (cols, rows) = (((all.w() - pad * 2) / self.glyphs.w).max(4), ((all.h() - strip - (12.0 * s) as i32) / self.glyphs.h).max(1));
        // What is left over goes to both sides, so the text sits in the middle.
        let left = (all.w() - cols * self.glyphs.w) / 2;
        self.area = Rect::new(left, strip + (2.0 * s) as i32, cols * self.glyphs.w, rows * self.glyphs.h);
        for tab in &mut self.tabs {
            if (tab.screen.cols, tab.screen.rows) != (cols as usize, rows as usize) {
                tab.screen.resize(cols as usize, rows as usize);
                if let Some(p) = &tab.pty {
                    p.resize(cols as usize, rows as usize);
                }
                tab.sel = None;
                tab.back = tab.back.min(tab.screen.history.len());
            }
        }
        self.dirty = true;
    }

    pub fn draw(&mut self) {
        self.dirty = false;
        self.drawn = std::time::Instant::now();
        let mut all = Rect::default();
        // SAFETY: fills in one Rect.
        unsafe { GetClientRect(self.w, &mut all) };
        if all.w() < 40 || all.h() < 40 {
            return;
        }
        if (self.canvas.w, self.canvas.h) != (all.w(), all.h()) {
            self.canvas = Canvas::new(all.w(), all.h());
        }
        let t = self.live.theme.seen(self.active);
        let s = self.scale;
        let px = |n: f32| (n * s).round() as i32;
        let (font, glyph) = (t.font_size * s, (t.font_size - 1.0) * s);
        let small = (t.radius * 0.5).min(8.0) * s;
        let mut hits: Vec<(Rect, Hit)> = vec![];
        let hover = self.hover.clone();
        let mut c = std::mem::replace(&mut self.canvas, Canvas::new(1, 1));
        c.clear();
        c.fill(all, 0.0, t.bg, t.window());
        let (picked, over) = (t.picked(), t.hover());

        // ---- text ----
        let (area, gw, gh) = (self.area, self.glyphs.w, self.glyphs.h);
        let tab = &self.tabs[self.tab];
        let screen = &tab.screen;
        let top = screen.base() - tab.back as u64;
        let sel = tab.range();
        let link = self.link.as_ref().map(|l| (l.1, l.2));
        let mut paper = Paper { w: all.w(), h: all.h(), px: c.px() };
        let caret = (tab.back == 0 && !screen.hide_cursor && !tab.dead).then_some((screen.x, screen.y));
        let on = !self.active || self.blink;
        // 1 = block, 3 = underline, 5 = bar; the bar when nothing was asked for.
        let kind = if screen.cursor == 0 { 5 } else { screen.cursor.div_ceil(2) * 2 - 1 };
        for y in 0..screen.rows {
            let Some(row) = screen.row(top + y as u64) else { break };
            let line = top + y as u64;
            let py = area.t + y as i32 * gh;
            let plain = self.set.colour_plain && !screen.full() && row.cells.iter().all(|c| c.fg == Color::Default && c.bg == Color::Default && c.look == 0);
            let own = if plain { colour::paint(&row.cells.iter().map(|c| c.c).collect::<Vec<_>>()) } else { vec![] };
            // Backgrounds first: letters may reach into the next cell.
            for (x, cell) in row.cells.iter().enumerate().take(screen.cols) {
                let r = Rect::new(area.l + x as i32 * gw, py, gw, gh);
                let inverse = cell.look & vt::INVERSE != 0;
                let back = if inverse { Some(rgb(&t, cell.fg, t.fg)) } else { (cell.bg != Color::Default).then(|| rgb(&t, cell.bg, t.bg)) };
                if let Some(b) = back {
                    paper.fill(r, b, 1.0);
                }
            }
            if let Some((a, b)) = sel.filter(|(a, b)| (a.0..=b.0).contains(&line)) {
                let from = if line == a.0 { a.1 } else { 0 };
                let to = if line == b.0 { b.1 } else { row.cells.len().max(from + 1) }.min(screen.cols);
                paper.fill(Rect::new(area.l + from as i32 * gw, py, (to as i32 - from as i32).max(0) * gw, gh), t.selection, 0.75);
            }
            let block = caret.filter(|c| c.1 == y && kind == 1 && on && self.active).map(|c| c.0);
            for (x, cell) in row.cells.iter().enumerate().take(screen.cols) {
                let px = area.l + x as i32 * gw;
                if block == Some(x) {
                    paper.fill(Rect::new(px, py, gw * if vt::wide(cell.c) { 2 } else { 1 }, gh), t.cursor, 1.0);
                }
                if cell.c == '\0' || cell.look & vt::HIDDEN != 0 {
                    continue;
                }
                let mut fg = match own.get(x).copied().flatten() {
                    Some(n) => t.ansi[n as usize],
                    None => rgb(&t, cell.fg, t.fg),
                };
                if cell.look & vt::INVERSE != 0 {
                    fg = rgb(&t, cell.bg, t.bg);
                }
                if block == Some(x) {
                    fg = t.bg;
                }
                let here = link.is_some_and(|(a, b)| (a..b).contains(&(line, x)));
                let a = if cell.look & vt::DIM != 0 { 150 } else { 255 };
                let wide = if vt::wide(cell.c) { 2 } else { 1 };
                if cell.c != ' ' && cell.c != '\u{a0}' {
                    let style = (cell.look & vt::BOLD != 0) as i32 | ((cell.look & vt::ITALIC != 0) as i32) << 1;
                    let m = self.glyphs.get(cell.c, style);
                    paper.stamp(px, py, gw * wide, &m, fg, a);
                }
                let line = self.glyphs.line;
                if cell.look & vt::UNDER != 0 || here || cell.link > 0 {
                    let strong = cell.look & vt::UNDER != 0 || here;
                    paper.fill(Rect::new(px, py + gh - line * 2, gw * wide, line), fg, if strong { 1.0 } else { 0.4 });
                }
                if cell.look & vt::STRIKE != 0 {
                    paper.fill(Rect::new(px, py + gh / 2, gw * wide, line), fg, 1.0);
                }
            }
        }
        if let Some((x, y)) = caret {
            let r = Rect::new(area.l + x as i32 * gw, area.t + y as i32 * gh, gw, gh);
            let line = self.glyphs.line;
            if !self.active {
                for r in [Rect { b: r.t + line, ..r }, Rect { t: r.b - line, ..r }, Rect { r: r.l + line, ..r }, Rect { l: r.r - line, ..r }] {
                    paper.fill(r, t.cursor, 0.6);
                }
            } else if on && kind == 3 {
                paper.fill(Rect { t: r.b - line * 2, ..r }, t.cursor, 1.0);
            } else if on && kind == 5 {
                paper.fill(Rect { r: r.l + line.max(px(2.0)), ..r }, t.cursor, 1.0);
            }
        }

        // ---- scroll bar, while it's of use ----
        let lines = screen.history.len();
        if lines > 0 && (tab.back > 0 || self.near_edge || self.holds.is_some()) {
            let track = Rect { l: all.r - px(12.0), t: area.t, r: all.r, b: area.b };
            let share = screen.rows as f32 / (lines + screen.rows) as f32;
            let tall = ((track.h() as f32 * share) as i32).max(px(28.0));
            let at = track.t + ((track.h() - tall) as f32 * (lines - tab.back) as f32 / lines as f32) as i32;
            let hot = self.holds.is_some() || matches!(hover, Some(Hit::Thumb));
            let w = if hot { px(6.0) } else { px(3.0) };
            c.fill(Rect::new(all.r - px(3.0) - w, at, w, tall), w as f32 / 2.0, if hot { t.accent } else { t.quiet() }, if hot { 0.9 } else { 0.5 });
            self.thumb = Rect::new(track.l, at, track.w(), tall);
            hits.push((track, Hit::Thumb));
        } else {
            self.thumb = Rect::default();
        }

        // ---- top strip ----
        let bar = STRIP.get();
        let button = |c: &Canvas, hits: &mut Vec<(Rect, Hit)>, r: Rect, g: &str, h: Hit| {
            let hot = hover.as_ref() == Some(&h);
            if hot {
                c.fill(r.shrink(px(3.0)), small, over.0, over.1);
            }
            c.text(r, Align::Center, GLYPHS, glyph, if hot { t.fg } else { t.quiet() }, g);
            hits.push((r, h));
        };
        // SAFETY: a plain query.
        let whole = unsafe { IsZoomed(self.w) } != 0;
        let side = px(if whole { 46.0 * 3.0 } else { 30.0 * 3.0 + 6.0 });
        let shown = self.on_strip || self.popup.is_some();
        if shown {
            let ends = [Cmd::Close, Cmd::Maximise, Cmd::Minimise];
            let hot = ends.iter().position(|e| hover == Some(Hit::Do(e.clone())));
            let places = window_buttons(&c, &t, s, Rect { b: bar, ..all }, bar / 2, whole, hot);
            hits.extend(places.into_iter().zip(ends.map(Hit::Do)));
            button(&c, &mut hits, Rect::new(px(4.0), 0, bar, bar), "\u{E700}", Hit::Do(Cmd::Menu));
            if matches!(self.updates.state, update::State::Found(_)) {
                c.fill(Rect::new(px(4.0) + bar - px(11.0), px(6.0), px(6.0), px(6.0)), px(3.0) as f32, t.accent, 1.0);
            }
        }
        let n = self.tabs.len() as i32;
        let room = Rect { l: px(4.0) + bar, t: 0, r: all.r - side, b: bar };
        let mut plus = room.l;
        if n == 1 {
            c.text(Rect { l: side, ..room }, Align::Center, &t.font, font * 0.92, t.quiet(), &self.tabs[0].label());
        } else {
            let w = px(190.0).min((room.w() - bar) / n);
            for i in 0..n {
                let r = Rect::new(room.l + i * w, px(4.0), w - px(4.0), bar - px(6.0));
                let h = Hit::Tab(i as usize);
                let hot = hover.as_ref() == Some(&h) || hover == Some(Hit::Shut(i as usize));
                let now = i as usize == self.tab;
                if now || hot {
                    let (color, a) = if now { picked } else { over };
                    c.fill(r, small, color, a);
                }
                if now {
                    c.fill(Rect::new(r.l + r.w() / 2 - px(8.0), r.b - px(2.0), px(16.0), px(2.0)), 0.0, t.accent2, 1.0);
                }
                let shut = Rect { l: r.r - r.h(), ..r };
                let text = Rect { l: r.l + px(8.0), r: if hot { shut.l } else { r.r - px(8.0) }, ..r };
                c.text(text, if hot { Align::Left } else { Align::Center }, &t.font, font * 0.92, if now { t.fg } else { t.quiet() }, &self.tabs[i as usize].label());
                hits.push((r, h));
                if hot {
                    button(&c, &mut hits, shut, "\u{E8BB}", Hit::Shut(i as usize));
                }
            }
            plus = room.l + n * w;
        }
        if shown {
            button(&c, &mut hits, Rect::new(plus, 0, bar, bar), "\u{E710}", Hit::Do(Cmd::NewTab));
        }

        // ---- a question or a message, at the bottom ----
        let ask = self.ask.as_ref().map(|a| (a.text.clone(), Some(a.yes)));
        if let Some((text, yes)) = ask.or_else(|| self.notice.as_ref().map(|n| (n.0.clone(), None))) {
            let h = (font * 2.6) as i32;
            let widths: Vec<i32> = yes.iter().flat_map(|y| [*y, "Cancel"]).map(|b| c.measure(&t.font, font, b) + px(22.0)).collect();
            let w = (c.measure(&t.font, font, &text) + px(32.0) + widths.iter().map(|w| w + px(8.0)).sum::<i32>()).min(all.w() - px(24.0));
            let r = Rect::new((all.w() - w) / 2, all.b - h - px(14.0), w, h);
            c.fill(r, t.radius * s * 0.8, t.raised(), 0.97);
            c.stroke(r, t.radius * s * 0.8, s.max(1.0), t.line());
            let mut x = r.r - px(8.0);
            for (i, w) in widths.iter().enumerate().rev() {
                let b = Rect::new(x - w, r.t + px(6.0), *w, h - px(12.0));
                let h = Hit::Answer(i == 0);
                let hot = hover.as_ref() == Some(&h);
                if i == 0 {
                    c.fill(b, small, t.accent, if hot { 1.0 } else { 0.85 });
                } else if hot {
                    c.fill(b, small, over.0, over.1);
                }
                c.text(b, Align::Center, &t.font, font, if i == 0 { t.bg } else { t.fg }, if i == 0 { yes.unwrap_or("") } else { "Cancel" });
                hits.push((b, h));
                x -= w + px(8.0);
            }
            c.text(Rect { l: r.l + px(16.0), r: x, ..r }, Align::Left, &t.font, font, t.fg, &text);
        }

        // Windows rounds the window itself, by 8.
        // SAFETY: a plain query.
        if self.clear && t.border > 0.0 && unsafe { IsZoomed(self.w) } == 0 {
            let round = if t.radius < 1.0 { 0.0 } else if t.radius <= 5.0 { 4.0 } else { 8.0 } * s;
            if t.blur == Blur::Glass {
                c.lit(all, round, s, t.line());
            } else {
                c.stroke(all, round, t.border * s, if self.active { t.accent } else { t.line() });
            }
        }
        c.show(self.w);
        self.canvas = c;
        SOLID.set(hits.iter().map(|h| h.0).collect());
        self.hits = hits;
        self.draw_popup(&t);
    }

    fn draw_popup(&mut self, t: &Theme) {
        let Some(p) = &mut self.popup else { return };
        let at = p.at;
        let Some(m) = monitor_at(at) else { return };
        let s = self.scale;
        let px = |n: f32| (n * s).round() as i32;
        let (font, glyph) = (t.font_size * s, (t.font_size + 1.0) * s);
        let radius = t.radius * s;
        let row = (font * 2.1) as i32;
        let pad = px(6.0) + (radius * 0.3) as i32;
        let (label, keys) = p.items.iter().fold((0, 0), |a, i| (a.0.max(p.canvas.measure(&t.font, font, &i.1)), a.1.max(p.canvas.measure(&t.font, font, i.2))));
        let (w, h) = (row + label + keys + px(36.0) + pad * 2, p.items.len() as i32 * row + pad * 2);
        let r = Rect::new(at.x.min(m.area.r - w).max(m.area.l), at.y.min(m.area.b - h).max(m.area.t), w, h);
        if (p.canvas.w, p.canvas.h) != (w, h) {
            p.canvas = Canvas::new(w, h);
        }
        p.row = (row, pad);
        let c = &mut p.canvas;
        c.clear();
        panel(c, t, s, t.accent);
        for (i, (g, name, key, _)) in p.items.iter().enumerate() {
            let r = Rect::new(pad, pad + i as i32 * row, w - pad * 2, row);
            if p.sel == i {
                let (color, a) = t.picked();
                c.fill(r, (t.radius * 0.5).min(8.0) * s, color, a);
            }
            c.text(Rect::new(r.l, r.t, row, row), Align::Center, GLYPHS, glyph, t.accent, g);
            c.text(Rect { l: r.l + row + px(4.0), ..r }, Align::Left, &t.font, font, t.fg, name);
            c.text(Rect { r: r.r - px(6.0), ..r }, Align::Right, &t.font, font, t.quiet(), key);
        }
        let style = format!("{r:?} {} {:?}", t.radius, t.blur);
        if style != p.styled {
            p.styled = style;
            glass(p.hwnd, t.blur, radius as i32, r);
            // SAFETY: our own window. 0x50 = show, don't activate.
            unsafe { SetWindowPos(p.hwnd, TOPMOST, r.l, r.t, w, h, 0x50) };
        }
        p.canvas.show(p.hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_meet_and_blocks_fill() {
        for (w, h, line) in [(8, 17, 1), (13, 27, 2), (2, 4, 1)] {
            for n in (0x2500..0x25A0).chain(0x2800..0x2900) {
                shape(char::from_u32(n).unwrap(), w, h, line);
            }
            assert!(shape('█', w, h, line).unwrap().iter().all(|p| *p == 255));
        }
        // Where a round corner ends is where the straight line begins.
        let (round, flat) = (shape('╭', 9, 18, 1).unwrap(), shape('─', 9, 18, 1).unwrap());
        for y in 0..18 {
            assert_eq!(round[y * 9 + 8] > 127, flat[y * 9 + 8] > 127, "{y}");
        }
        assert!(shape('a', 8, 17, 1).is_none());
    }
}
