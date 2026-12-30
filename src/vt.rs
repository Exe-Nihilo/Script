//! Terminal screen: turns what programs print into rows of styled characters.

use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Color {
    #[default]
    Default,
    Ansi(u8),
    Rgb(u8, u8, u8),
}

pub const BOLD: u8 = 1;
pub const DIM: u8 = 2;
pub const ITALIC: u8 = 4;
pub const UNDER: u8 = 8;
pub const STRIKE: u8 = 16;
pub const INVERSE: u8 = 32;
pub const HIDDEN: u8 = 64;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    /// `\0` marks the second half of a wide character.
    pub c: char,
    pub fg: Color,
    pub bg: Color,
    pub look: u8,
    /// Place in `Screen::links`, counted from 1.
    pub link: u16,
}

const BLANK: Cell = Cell { c: ' ', fg: Color::Default, bg: Color::Default, look: 0, link: 0 };
const HISTORY: usize = 10_000;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// The line goes on in the next row.
    pub wrapped: bool,
}

impl Row {
    fn new(cols: usize) -> Self {
        Self { cells: vec![BLANK; cols], wrapped: false }
    }
    fn used(&self) -> usize {
        self.cells.iter().rposition(|c| *c != BLANK).map_or(0, |i| i + 1)
    }
}

#[derive(Default, PartialEq)]
enum Mode {
    #[default]
    Text,
    Esc,
    Csi,
    /// A long message to the terminal; true for the kind that is read.
    Osc(bool),
    OscEsc(bool),
    Charset,
    Skip,
}

/// What a program asked the terminal to do with keys and mouse.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Wants {
    pub app_keys: bool,
    pub paste_marks: bool,
    pub focus: bool,
    /// Keys the way Windows' own console describes them.
    pub windows_keys: bool,
    /// 0 = no mouse, 1 = clicks, 2 = drags too, 3 = all movement.
    pub mouse: u8,
    pub mouse_sgr: bool,
}

/// A place in the text: line counted since the start, and column.
pub type Place = (u64, usize);

pub struct Screen {
    pub cols: usize,
    pub rows: usize,
    pub grid: Vec<Row>,
    pub history: VecDeque<Row>,
    /// Lines that fell out of the history.
    pub gone: u64,
    pub x: usize,
    pub y: usize,
    pub hide_cursor: bool,
    /// 0 = not chosen, 1 and 2 block, 3 and 4 underline, 5 and 6 bar.
    pub cursor: u8,
    pub wants: Wants,
    /// The program is in the middle of drawing.
    pub hold: bool,
    pub title: String,
    /// The folder the shell says it is in.
    pub dir: Option<String>,
    pub links: Vec<String>,
    /// Answers the program asked for, to be sent back to it.
    pub reply: Vec<u8>,
    /// Colours it asked for: 10 = text, 11 = background, 12 = cursor.
    pub asked: Vec<u8>,
    pen: Cell,
    top: usize,
    bottom: usize,
    saved: (usize, usize, Cell),
    other: Option<Vec<Row>>,
    wrap: bool,
    lines: bool,
    mode: Mode,
    params: String,
    utf8: Vec<u8>,
}

pub fn wide(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x115F | 0x231A..=0x231B | 0x23E9..=0x23EC | 0x25FD..=0x25FE | 0x2614..=0x2615 | 0x26A1 | 0x2705 | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55 | 0x2E80..=0x303E | 0x3041..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F680..=0x1F6FF | 0x1F7E0..=0x1F7EB | 0x1F900..=0x1F9FF | 0x1FA70..=0x1FAFF | 0x20000..=0x3FFFD)
}
/// Marks that belong to the letter before them take no room of their own.
fn no_width(c: char) -> bool {
    matches!(c as u32, 0x300..=0x36F | 0x200B..=0x200F | 0x2060 | 0xFE00..=0xFE0F | 0xFEFF | 0x1F3FB..=0x1F3FF)
}

/// Breaks rows anew for another width. Follows one place, the cursor.
fn reflow(rows: impl Iterator<Item = Row>, cols: usize, at: (usize, usize)) -> (Vec<Row>, (usize, usize)) {
    let (mut out, mut place) = (vec![], (0, 0));
    let (mut line, mut inside): (Vec<Cell>, Option<usize>) = (vec![], None);
    for (y, mut r) in rows.enumerate() {
        if y == at.1 {
            inside = Some(line.len() + at.0);
        }
        if !r.wrapped {
            r.cells.truncate(r.used());
        }
        line.append(&mut r.cells);
        if r.wrapped {
            continue;
        }
        let mut from = 0;
        loop {
            let mut to = (from + cols).min(line.len());
            // Never through the middle of a wide character.
            if to < line.len() && line[to].c == '\0' && to - from > 1 {
                to -= 1;
            }
            let last = to == line.len();
            if let Some(i) = inside.filter(|i| *i < to || last) {
                place = (i.saturating_sub(from).min(cols - 1), out.len());
                inside = None;
            }
            let mut cells = line[from..to].to_vec();
            cells.resize(cols, BLANK);
            out.push(Row { cells, wrapped: !last });
            from = to;
            if last {
                break;
            }
        }
        line.clear();
    }
    if !line.is_empty() {
        out.extend(line.chunks(cols).map(|c| Row { cells: c.to_vec(), wrapped: true }));
    }
    (out, place)
}

impl Screen {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            grid: vec![Row::new(cols); rows],
            history: VecDeque::new(),
            gone: 0,
            x: 0,
            y: 0,
            hide_cursor: false,
            cursor: 0,
            wants: Wants::default(),
            hold: false,
            title: String::new(),
            dir: None,
            links: vec![],
            reply: vec![],
            asked: vec![],
            pen: BLANK,
            top: 0,
            bottom: rows - 1,
            saved: (0, 0, BLANK),
            other: None,
            wrap: false,
            lines: false,
            mode: Mode::Text,
            params: String::new(),
            utf8: vec![],
        }
    }

    /// A program with a screen of its own, such as an editor, is running.
    pub fn full(&self) -> bool {
        self.other.is_some()
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        // The console host does the same with its own copy: the visible part
        // is broken anew, and what no longer fits goes off at the top.
        let full = self.full();
        let main = if full { self.other.take().unwrap_or_default() } else { std::mem::take(&mut self.grid) };
        let at = if full { (self.saved.0, self.saved.1) } else { (self.x, self.y) };
        let used = main.iter().rposition(|r| r.used() > 0).unwrap_or(0).max(at.1);
        let (mut new, mut at) = reflow(main.into_iter().take(used + 1), cols, at);
        if cols != self.cols {
            let old = std::mem::take(&mut self.history);
            let n = old.len() as u64;
            self.history = reflow(old.into_iter(), cols, (0, usize::MAX)).0.into();
            self.gone = (self.gone + n).saturating_sub(self.history.len() as u64);
        }
        new.iter_mut().for_each(|r| r.cells.resize(cols, BLANK));
        let over = new.len().saturating_sub(rows).min(at.1);
        for r in new.drain(..over) {
            self.push_history(r);
        }
        at.1 -= over;
        new.resize(rows, Row::new(cols));
        if full {
            self.other = Some(new);
            (self.saved.0, self.saved.1) = at;
            self.grid.resize(rows, Row::new(cols));
            self.grid.iter_mut().for_each(|r| r.cells.resize(cols, BLANK));
            (self.x, self.y) = (self.x.min(cols - 1), self.y.min(rows - 1));
        } else {
            self.grid = new;
            (self.x, self.y) = at;
            (self.saved.0, self.saved.1) = (self.saved.0.min(cols - 1), self.saved.1.min(rows - 1));
        }
        (self.cols, self.rows, self.top, self.bottom, self.wrap) = (cols, rows, 0, rows - 1, false);
    }

    fn push_history(&mut self, mut line: Row) {
        if !line.wrapped {
            line.cells.truncate(line.used());
            line.cells.shrink_to_fit();
        }
        self.history.push_back(line);
        if self.history.len() > HISTORY {
            self.history.pop_front();
            self.gone += 1;
        }
    }

    // ---- reading ----

    /// Number of the first row of the live screen.
    pub fn base(&self) -> u64 {
        self.gone + self.history.len() as u64
    }
    pub fn row(&self, line: u64) -> Option<&Row> {
        let i = line.checked_sub(self.gone)? as usize;
        self.history.get(i).or_else(|| self.grid.get(i.checked_sub(self.history.len())?))
    }
    /// The text from one place up to, not including, another.
    pub fn text(&self, from: Place, to: Place) -> String {
        let mut out = String::new();
        for line in from.0.max(self.gone)..=to.0 {
            let Some(r) = self.row(line) else { break };
            let n = r.cells.len();
            let a = if line == from.0 { from.1.min(n) } else { 0 };
            let b = if line == to.0 { to.1.min(n) } else { n };
            let part: String = r.cells[a.min(b)..b].iter().map(|c| c.c).filter(|c| *c != '\0').collect();
            if r.wrapped && line != to.0 {
                out += &part;
            } else {
                out += part.trim_end();
                if line != to.0 {
                    out.push('\n');
                }
            }
        }
        out
    }
    /// First and last row of the line that `line` is part of.
    pub fn whole(&self, line: u64) -> (u64, u64) {
        let on = |l: u64| self.row(l).is_some_and(|r| r.wrapped);
        let (mut a, mut b) = (line, line);
        while a > self.gone && on(a - 1) && line - a < 200 {
            a -= 1;
        }
        while on(b) && b - line < 200 {
            b += 1;
        }
        (a, b)
    }
    /// The run of characters around a place that `f` accepts.
    pub fn around(&self, at: Place, f: impl Fn(char) -> bool) -> Option<(Place, Place)> {
        let (a, b) = self.whole(at.0);
        let mut all: Vec<(Place, char)> = vec![];
        for l in a..=b {
            all.extend(self.row(l)?.cells.iter().enumerate().map(|(x, c)| ((l, x), c.c)));
        }
        let ok = |c: char| c == '\0' || f(c);
        let i = all.iter().position(|p| p.0 == at).filter(|i| ok(all[*i].1))?;
        let from = all[..i].iter().rposition(|p| !ok(p.1)).map_or(0, |n| n + 1);
        let to = all[i..].iter().position(|p| !ok(p.1)).map_or(all.len(), |n| n + i) - 1;
        Some((all[from].0, (all[to].0.0, all[to].0.1 + 1)))
    }
    /// The web address at a place, and where it is.
    pub fn link_at(&self, at: Place) -> Option<(String, Place, Place)> {
        let cell = self.row(at.0)?.cells.get(at.1)?;
        if cell.link > 0 {
            let r = self.row(at.0)?;
            let from = r.cells[..at.1].iter().rposition(|c| c.link != cell.link).map_or(0, |n| n + 1);
            let to = r.cells[at.1..].iter().position(|c| c.link != cell.link).map_or(r.cells.len(), |n| n + at.1);
            return Some((self.links.get(cell.link as usize - 1)?.clone(), (at.0, from), (at.0, to)));
        }
        let (from, to) = self.around(at, |c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | '`' | '|') && !('\u{2500}'..='\u{259F}').contains(&c))?;
        let word = self.text(from, to);
        let start = word.find("https://").or_else(|| word.find("http://"))?;
        let mut url = &word[start..];
        // Punctuation after an address isn't part of it, nor is a bracket
        // that was opened before it.
        while let Some(c) = url.chars().last().filter(|c| ".,;:!?)]}".contains(*c)) {
            if c == ')' && url.contains('(') {
                break;
            }
            url = &url[..url.len() - c.len_utf8()];
        }
        let step = |n: usize| {
            let i = (from.0 * self.cols as u64) + (from.1 + n) as u64;
            (i / self.cols as u64, (i % self.cols as u64) as usize)
        };
        let before = word[..start].chars().count();
        let (a, last) = (step(before), step(before + url.chars().count() - 1));
        let b = (last.0, last.1 + 1);
        (url.len() > 8 && (a..b).contains(&at)).then(|| (url.to_owned(), a, b))
    }

    // ---- writing ----

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if b < 0x80 {
                if !self.utf8.is_empty() {
                    self.utf8.clear();
                    self.char('\u{FFFD}');
                }
                self.char(b as char);
                continue;
            }
            self.utf8.push(b);
            match std::str::from_utf8(&self.utf8) {
                Ok(s) => {
                    let c = s.chars().next().unwrap_or(' ');
                    self.utf8.clear();
                    self.char(c);
                }
                Err(e) if e.error_len().is_some() => {
                    self.utf8.clear();
                    self.char('\u{FFFD}');
                }
                _ => {}
            }
        }
    }

    fn char(&mut self, c: char) {
        match self.mode {
            Mode::Text => match c {
                '\u{1b}' => self.mode = Mode::Esc,
                '\r' => (self.x, self.wrap) = (0, false),
                '\n' | '\u{b}' | '\u{c}' => self.down(),
                '\u{8}' => (self.x, self.wrap) = (self.x.saturating_sub(1), false),
                '\t' => self.x = ((self.x / 8 + 1) * 8).min(self.cols - 1),
                c if (c as u32) < 32 || c == '\u{7f}' || no_width(c) => {}
                c if self.lines && c.is_ascii() => self.put("jklmnqtuvwx`a".find(c).and_then(|i| "┘┐┌└┼─├┤┴┬│◆▒".chars().nth(i)).unwrap_or(c)),
                c => self.put(c),
            },
            Mode::Esc => {
                self.mode = Mode::Text;
                match c {
                    '[' => {
                        self.params.clear();
                        self.mode = Mode::Csi;
                    }
                    ']' | 'P' | '_' | '^' | 'X' => {
                        self.params.clear();
                        self.mode = Mode::Osc(c == ']');
                    }
                    '(' => self.mode = Mode::Charset,
                    ')' | '*' | '+' | '#' | '%' => self.mode = Mode::Skip,
                    '7' => self.saved = (self.x, self.y, self.pen),
                    '8' => self.restore(),
                    'D' => self.down(),
                    'E' => {
                        self.x = 0;
                        self.down();
                    }
                    'M' if self.y == self.top => self.scroll_down(1),
                    'M' => self.y = self.y.saturating_sub(1),
                    'c' => {
                        let new = Self::new(self.cols, self.rows);
                        let old = std::mem::replace(self, new);
                        (self.history, self.gone, self.links, self.title, self.dir) = (old.history, old.gone, old.links, old.title, old.dir);
                    }
                    _ => {}
                }
            }
            Mode::Charset => (self.lines, self.mode) = (c == '0', Mode::Text),
            Mode::Skip => self.mode = Mode::Text,
            Mode::Osc(read) => match c {
                '\u{7}' => self.message(read),
                '\u{1b}' => self.mode = Mode::OscEsc(read),
                c if read && self.params.len() < 8192 => self.params.push(c),
                _ => {}
            },
            Mode::OscEsc(read) => {
                if c == '\\' {
                    self.message(read);
                } else {
                    self.mode = Mode::Osc(read);
                }
            }
            Mode::Csi => match c {
                '\u{1b}' => self.mode = Mode::Esc,
                '@'..='~' => {
                    self.mode = Mode::Text;
                    self.csi(c);
                }
                c if self.params.len() < 256 => self.params.push(c),
                _ => {}
            },
        }
    }

    fn message(&mut self, read: bool) {
        self.mode = Mode::Text;
        let s = std::mem::take(&mut self.params);
        let Some((kind, rest)) = s.split_once(';').filter(|_| read) else { return };
        match kind {
            "0" | "2" => self.title = rest.chars().filter(|c| !c.is_control()).take(200).collect(),
            "7" => {
                // file://computer/C:/folder
                let p = rest.strip_prefix("file://").and_then(|r| r.split_once('/')).map_or(rest, |r| r.1);
                self.dir = Some(p.replace("%20", " "));
            }
            "9" => self.dir = rest.strip_prefix("9;").map(|d| d.trim_matches('"').to_owned()).or(self.dir.take()),
            "8" => {
                let url = rest.split_once(';').map_or("", |r| r.1);
                self.pen.link = if url.is_empty() {
                    0
                } else {
                    if self.links.last().is_none_or(|l| l != url) && self.links.len() < 60_000 {
                        self.links.push(url.to_owned());
                    }
                    self.links.iter().rposition(|l| l == url).map_or(0, |i| i as u16 + 1)
                };
            }
            "10" | "11" | "12" if rest == "?" => self.asked.push(kind.parse().unwrap_or(10)),
            _ => {}
        }
    }

    fn restore(&mut self) {
        let (x, y, pen) = self.saved;
        (self.x, self.y, self.pen, self.wrap) = (x.min(self.cols - 1), y.min(self.rows - 1), pen, false);
    }

    fn put(&mut self, c: char) {
        let w = 1 + wide(c) as usize;
        if self.wrap || self.x + w > self.cols {
            self.grid[self.y].wrapped = true;
            self.x = 0;
            self.down();
        }
        let (x, y) = (self.x, self.y);
        let r = &mut self.grid[y].cells;
        // Half a wide character must not stay behind.
        if r[x].c == '\0' && x > 0 {
            r[x - 1].c = ' ';
        }
        if x + w < self.cols && r[x + w].c == '\0' {
            r[x + w].c = ' ';
        }
        r[x] = Cell { c, ..self.pen };
        if w == 2 && x + 1 < self.cols {
            r[x + 1] = Cell { c: '\0', ..self.pen };
        }
        self.wrap = x + w >= self.cols;
        if self.wrap {
            // Something new may follow on the next row.
            self.grid[y].wrapped = false;
        }
        self.x = (x + w).min(self.cols - 1);
    }

    fn down(&mut self) {
        self.wrap = false;
        if self.y == self.bottom {
            self.scroll_up(1);
        } else if self.y + 1 < self.rows {
            self.y += 1;
        }
    }
    fn blank(&self) -> Cell {
        Cell { bg: self.pen.bg, ..BLANK }
    }
    fn empty(&self) -> Row {
        Row { cells: vec![self.blank(); self.cols], wrapped: false }
    }
    fn scroll_up(&mut self, n: usize) {
        for _ in 0..n.min(self.rows) {
            let line = self.grid.remove(self.top);
            if self.top == 0 && !self.full() {
                self.push_history(line);
            }
            let e = self.empty();
            self.grid.insert(self.bottom, e);
        }
    }
    fn scroll_down(&mut self, n: usize) {
        for _ in 0..n.min(self.rows) {
            self.grid.remove(self.bottom);
            let e = self.empty();
            self.grid.insert(self.top, e);
        }
    }

    fn csi(&mut self, end: char) {
        let raw = std::mem::take(&mut self.params);
        let private = raw.starts_with(['?', '>', '=', '<']);
        let p: Vec<usize> = raw.trim_start_matches(['?', '>', '=', '<']).split(';').map(|x| x.trim_end_matches([' ', '!', '$', '"']).parse().unwrap_or(0)).collect();
        let n = p[0].clamp(1, 10_000);
        let arg = |i: usize| p.get(i).copied().unwrap_or(0).max(1) - 1;
        let blank = self.blank();
        if end != 'm' {
            self.wrap = false;
        }
        match end {
            'm' if !private => self.style(&raw),
            'A' => self.y = self.y.saturating_sub(n),
            'B' | 'e' => self.y = (self.y + n).min(self.rows - 1),
            'C' | 'a' => self.x = (self.x + n).min(self.cols - 1),
            'D' => self.x = self.x.saturating_sub(n),
            'E' => (self.x, self.y) = (0, (self.y + n).min(self.rows - 1)),
            'F' => (self.x, self.y) = (0, self.y.saturating_sub(n)),
            'G' | '`' => self.x = arg(0).min(self.cols - 1),
            'd' => self.y = arg(0).min(self.rows - 1),
            'H' | 'f' => (self.y, self.x) = (arg(0).min(self.rows - 1), arg(1).min(self.cols - 1)),
            'I' => self.x = ((self.x / 8 + n) * 8).min(self.cols - 1),
            'Z' => self.x = (self.x.div_ceil(8).saturating_sub(n)) * 8,
            'J' => {
                let (x, y) = (self.x, self.y);
                let all = |g: &mut [Row]| g.iter_mut().for_each(|r| (r.wrapped, _) = (false, r.cells.fill(blank)));
                match p[0] {
                    0 => {
                        self.grid[y].cells[x..].fill(blank);
                        self.grid[y].wrapped = false;
                        all(&mut self.grid[y + 1..]);
                    }
                    1 => {
                        all(&mut self.grid[..y]);
                        self.grid[y].cells[..=x].fill(blank);
                    }
                    2 => all(&mut self.grid),
                    _ => {
                        self.gone += self.history.len() as u64;
                        self.history.clear();
                    }
                }
            }
            'K' => {
                let x = self.x;
                let r = &mut self.grid[self.y];
                match p[0] {
                    0 => r.cells[x..].fill(blank),
                    1 => r.cells[..=x].fill(blank),
                    _ => r.cells.fill(blank),
                }
                r.wrapped &= p[0] == 1;
            }
            'X' => {
                let to = (self.x + n).min(self.cols);
                self.grid[self.y].cells[self.x..to].fill(blank);
            }
            'P' | '@' => {
                let n = n.min(self.cols - self.x);
                let part = &mut self.grid[self.y].cells[self.x..];
                if end == 'P' {
                    part.rotate_left(n);
                    let k = part.len() - n;
                    part[k..].fill(blank);
                } else {
                    part.rotate_right(n);
                    part[..n].fill(blank);
                }
            }
            'L' | 'M' if (self.top..=self.bottom).contains(&self.y) => {
                let top = std::mem::replace(&mut self.top, self.y);
                for _ in 0..n.min(self.rows) {
                    // Deleted lines are gone, not scrolled into the history.
                    let (from, to) = if end == 'L' { (self.bottom, self.top) } else { (self.top, self.bottom) };
                    self.grid.remove(from);
                    let e = self.empty();
                    self.grid.insert(to, e);
                }
                self.top = top;
            }
            'S' if !private => self.scroll_up(n),
            'T' if !private && p.len() == 1 => self.scroll_down(n),
            'r' if !private => {
                let bottom = p.get(1).copied().filter(|b| *b > 0).unwrap_or(self.rows).min(self.rows) - 1;
                if arg(0) < bottom {
                    (self.top, self.bottom, self.x, self.y) = (arg(0), bottom, 0, 0);
                }
            }
            's' if !private => self.saved = (self.x, self.y, self.pen),
            'u' if !private => self.restore(),
            'q' if raw.ends_with(' ') => self.cursor = p[0].min(6) as u8,
            'p' if raw.ends_with('!') => (self.pen, self.top, self.bottom, self.hide_cursor, self.wants.app_keys) = (BLANK, 0, self.rows - 1, false, false),
            'n' if p[0] == 6 => self.reply.extend(format!("\x1b[{};{}R", self.y + 1, self.x + 1).bytes()),
            'n' if p[0] == 5 => self.reply.extend(b"\x1b[0n"),
            'c' if raw.is_empty() || raw == "0" => self.reply.extend(b"\x1b[?61;6;7;22;23;24;28;32;42c"),
            'c' if raw.starts_with('>') => self.reply.extend(b"\x1b[>0;10;1c"),
            'h' | 'l' if raw.starts_with('?') => {
                let on = end == 'h';
                for m in p {
                    match m {
                        1 => self.wants.app_keys = on,
                        25 => self.hide_cursor = !on,
                        1000 => self.wants.mouse = on as u8,
                        1002 => self.wants.mouse = on as u8 * 2,
                        1003 => self.wants.mouse = on as u8 * 3,
                        1004 => self.wants.focus = on,
                        1006 => self.wants.mouse_sgr = on,
                        2004 => self.wants.paste_marks = on,
                        2026 => self.hold = on,
                        9001 => self.wants.windows_keys = on,
                        47 | 1047 | 1049 if on && !self.full() => {
                            self.saved = (self.x, self.y, self.pen);
                            self.other = Some(std::mem::replace(&mut self.grid, vec![Row::new(self.cols); self.rows]));
                        }
                        47 | 1047 | 1049 if !on => {
                            if let Some(g) = self.other.take() {
                                self.grid = g;
                                (self.top, self.bottom) = (0, self.rows - 1);
                                self.restore();
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn style(&mut self, raw: &str) {
        let num = |s: Option<&&str>| s.and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
        let p: Vec<&str> = raw.split(';').collect();
        let mut i = 0;
        while i < p.len() {
            // Both "38;2;1;2;3" and "38:2::1:2:3" are in use.
            let sub: Vec<&str> = p[i].split(':').collect();
            let color = |i: &mut usize| {
                if sub.len() > 2 {
                    let last = |n: usize| num(sub.get(sub.len() - n)) as u8;
                    return Some(if sub[1] == "5" { Color::Ansi(last(1)) } else { Color::Rgb(last(3), last(2), last(1)) });
                }
                match num(p.get(*i + 1)) {
                    5 => {
                        *i += 2;
                        p.get(*i).map(|n| Color::Ansi(num(Some(n)) as u8))
                    }
                    2 => {
                        *i += 4;
                        (*i < p.len()).then(|| Color::Rgb(num(p.get(*i - 2)) as u8, num(p.get(*i - 1)) as u8, num(p.get(*i)) as u8))
                    }
                    _ => None,
                }
            };
            let mut look = |bit: u8, on: bool| if on { self.pen.look |= bit } else { self.pen.look &= !bit };
            match num(sub.first()) {
                0 => self.pen = Cell { link: self.pen.link, ..BLANK },
                1 => look(BOLD, true),
                2 => look(DIM, true),
                3 => look(ITALIC, true),
                4 => look(UNDER, sub.get(1) != Some(&"0")),
                7 => look(INVERSE, true),
                8 => look(HIDDEN, true),
                9 => look(STRIKE, true),
                21 => look(UNDER, true),
                22 => look(BOLD | DIM, false),
                23 => look(ITALIC, false),
                24 => look(UNDER, false),
                27 => look(INVERSE, false),
                28 => look(HIDDEN, false),
                29 => look(STRIKE, false),
                n @ 30..=37 => self.pen.fg = Color::Ansi(n as u8 - 30),
                n @ 40..=47 => self.pen.bg = Color::Ansi(n as u8 - 40),
                n @ 90..=97 => self.pen.fg = Color::Ansi(n as u8 - 82),
                n @ 100..=107 => self.pen.bg = Color::Ansi(n as u8 - 92),
                38 => self.pen.fg = color(&mut i).unwrap_or_default(),
                48 => self.pen.bg = color(&mut i).unwrap_or_default(),
                // The colour of the underline; ours has the text's.
                58 => drop(color(&mut i)),
                39 => self.pen.fg = Color::Default,
                49 => self.pen.bg = Color::Default,
                _ => {}
            }
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &Screen) -> String {
        s.text((s.base(), 0), (s.base() + s.rows as u64 - 1, s.cols)).trim_end().into()
    }

    #[test]
    fn moves_erases_scrolls_and_colors() {
        let mut s = Screen::new(10, 3);
        s.feed(b"one\r\ntwo\r\nthree\r\nfour");
        assert_eq!(text(&s), "two\nthree\nfour");
        assert_eq!(s.history.len(), 1);
        s.feed(b"\x1b[1;1H\x1b[2K\x1b[31mred\x1b[0m\x1b[6n");
        assert_eq!(s.grid[0].cells[0].fg, Color::Ansi(1));
        assert_eq!(s.reply, b"\x1b[1;4R");
        s.feed(b"\x1b[?1049hfull\x1b[?1049l");
        assert_eq!(text(&s), "red\nthree\nfour");
        s.feed("\x1b]0;title\x07\x1b[3;1Hé日x".as_bytes());
        assert_eq!((s.x, s.title.as_str()), (4, "title"));
        s.feed(b"\x1b[3;1H\x1b[K0123456789ab");
        assert_eq!(text(&s), "three\n0123456789ab");
    }

    #[test]
    fn styles() {
        let mut s = Screen::new(20, 2);
        s.feed(b"\x1b[1;3;4;38;2;1;2;3ma\x1b[22;24mb\x1b[38:2::9:8:7;48;5;200mc\x1b[4:0;58;5;3;9md\x1b[me");
        let c = &s.grid[0].cells;
        assert_eq!((c[0].look, c[0].fg), (BOLD | ITALIC | UNDER, Color::Rgb(1, 2, 3)));
        assert_eq!(c[1].look, ITALIC);
        assert_eq!((c[2].fg, c[2].bg), (Color::Rgb(9, 8, 7), Color::Ansi(200)));
        assert_eq!(c[3].look, ITALIC | STRIKE);
        assert_eq!(c[4], Cell { c: 'e', ..BLANK });
    }

    #[test]
    fn long_lines_follow_the_width() {
        let mut s = Screen::new(10, 4);
        s.feed(b"0123456789abcdef\r\n> ab");
        s.resize(20, 4);
        assert_eq!(s.grid[0].cells[15].c, 'f');
        assert_eq!((s.x, s.y), (4, 1));
        s.resize(5, 4);
        assert_eq!((s.history.len(), s.x, s.y), (1, 4, 3));
        assert_eq!(s.text((0, 0), (9, 5)).trim_end(), "0123456789abcdef\n> ab");
        s.resize(20, 4);
        assert_eq!(s.text((0, 0), (9, 5)).replace('\n', "").trim_end(), "0123456789abcdef> ab");
    }

    #[test]
    fn finds_words_and_addresses() {
        let mut s = Screen::new(20, 4);
        s.feed(b"see (https://a.example/path?q=1), ok");
        let (url, a, b) = s.link_at((1, 2)).unwrap();
        assert_eq!((url.as_str(), a, b), ("https://a.example/path?q=1", (0, 5), (1, 11)));
        assert!(s.link_at((0, 1)).is_none() && s.link_at((1, 12)).is_none());
        let (a, b) = s.around((0, 1), char::is_alphanumeric).unwrap();
        assert_eq!(s.text(a, b), "see");
        s.feed(b"\r\n\x1b]8;;https://b.example\x1b\\here\x1b]8;;\x1b\\ no");
        assert_eq!(s.link_at((2, 3)).unwrap().0, "https://b.example");
        assert!(s.link_at((2, 5)).is_none());
    }

    #[test]
    fn garbage_and_resizing_never_break_it() {
        let mut seed = 99u64;
        let mut r = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut s = Screen::new(20, 6);
        let alphabet = b"\x1b[;:? !0123459ABCDEFGHIJKLMPSTXZdfhlmnpqrsu@78c()\r\n\t\x08ab\xe6\x97\xa5\xff";
        for _ in 0..80_000 {
            s.feed(&[alphabet[r(alphabet.len())]]);
            if r(300) == 0 {
                s.feed([&b"\x1b[?1049h"[..], b"\x1b[?1049l", b"\x1b[3J"][r(3)]);
            }
            if r(400) == 0 {
                s.resize(1 + r(40), 1 + r(12));
                let at = (s.gone + r(30) as u64, r(40));
                let _ = (s.link_at(at), s.around(at, |c| c != ' '), s.text(at, (at.0 + 5, 9)));
            }
            assert!(s.x < s.cols && s.y < s.rows && s.grid.len() == s.rows && s.grid.iter().all(|l| l.cells.len() == s.cols));
        }
    }
}
