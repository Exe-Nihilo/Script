//! Script: a small themed terminal.
//!
//!   script [folder]

#![windows_subsystem = "windows"]

mod colour;
mod draw;
mod pty;
mod shell;
mod updates;
mod vt;

use kit::{
    fileops,
    gfx::{self, Canvas},
    lens,
    win::{self, *},
};
use pty::Pty;
use shell::{Settings, Shell};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, SyncSender, channel, sync_channel},
    },
    time::{Duration, Instant},
};
use theme::{Live, Store};
use vt::{Place, Screen};

enum Ev {
    Move(i32, i32),
    /// The mouse is on the empty part of the top strip, which is Windows'.
    Strip,
    Leave,
    /// The window is being moved by something that was pressed in the strip.
    Carried,
    Down(i32, i32, bool),
    Up(i32, i32),
    Double(i32, i32),
    Right(i32, i32, bool),
    /// Middle button: down or up.
    Middle(i32, i32, bool),
    Wheel(f32),
    Key(u32, bool),
    /// Half a character, for the few that need two.
    Char(u16, bool),
    Tick(usize),
    Paint,
    Resized,
    Dpi,
    Active(bool),
    Dropped(H),
    Point(Option<i32>),
    Pick(i32),
    ShowPopup,
    CloseMenu,
    StripMenu,
    Wake,
    Close,
}

enum Msg {
    Output(u64, Vec<u8>),
    Ended(u64, u32),
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Do(Cmd),
    Tab(usize),
    Shut(usize),
    Thumb,
    Answer(bool),
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Menu,
    Minimise,
    Maximise,
    Close,
    NewTab,
    Shells,
    NewWith(usize),
    CloseTab,
    Copy,
    Paste,
    PickAll,
    Clear,
    Files,
    ColourPlain,
    SettingsFile,
    Update,
    LookDaily,
    Follow(String),
    CopyText(String),
}

/// What happens after a yes.
enum Act {
    Paste(String),
    CloseTab(u64),
    CloseAll,
}
struct Ask {
    text: String,
    yes: &'static str,
    act: Act,
}

struct Popup {
    hwnd: H,
    canvas: Canvas,
    /// Row height and padding of the last drawing.
    row: (i32, i32),
    styled: String,
    at: Point,
    items: Vec<(&'static str, String, &'static str, Cmd)>,
    sel: usize,
}
impl Popup {
    fn hit(&self, y: i32) -> Option<usize> {
        let (row, pad) = self.row;
        let i = if y < pad || row < 1 { return None } else { ((y - pad) / row) as usize };
        (i < self.items.len()).then_some(i)
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: our own window, on the thread that made it.
        unsafe { DestroyWindow(self.hwnd) };
    }
}

struct Tab {
    id: u64,
    screen: Screen,
    pty: Option<Pty>,
    to: Sender<Vec<u8>>,
    shell: Shell,
    start: PathBuf,
    /// How many lines the view is scrolled back.
    back: usize,
    /// Where a selection started and ends; 1 = characters, 2 = words, 3 = lines.
    sel: Option<(Place, Place, u8)>,
    born: Instant,
    /// The shell has ended, but what it said is still of interest.
    dead: bool,
}

impl Tab {
    fn dir(&self) -> PathBuf {
        self.screen.dir.as_ref().map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(|| self.start.clone())
    }
    fn label(&self) -> String {
        let t = self.screen.title.trim();
        // Windows' own titles are the path of the shell.
        if !t.is_empty() && !t.contains(".exe") && !t.contains('\\') && !t.contains(":/") {
            return t.to_owned();
        }
        let d = self.dir();
        d.file_name().map_or(d.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
    }
    /// The selection from start to end, grown to whole words or lines.
    fn range(&self) -> Option<(Place, Place)> {
        let (a, b, how) = self.sel?;
        let (a, b) = if a <= b { (a, b) } else { (b, a) };
        match how {
            1 => (a != b).then_some((a, b)),
            2 => {
                let word = |p| self.screen.around(p, |c| c.is_alphanumeric() || "_-./\\:~@".contains(c)).unwrap_or((p, (p.0, p.1 + 1)));
                Some((word(a).0, word(b).1))
            }
            _ => Some(((self.screen.whole(a.0).0, 0), (self.screen.whole(b.0).1, self.screen.cols))),
        }
    }
    fn send(&self, b: impl Into<Vec<u8>>) {
        let _ = self.to.send(b.into());
    }
}

struct App {
    w: H,
    scale: f32,
    canvas: Canvas,
    live: Live,
    set: Settings,
    updates: update::Updates,
    shells: Vec<Shell>,
    tabs: Vec<Tab>,
    tab: usize,
    next: u64,
    glyphs: draw::Glyphs,
    /// Where the text is.
    area: Rect,
    post: SyncSender<Msg>,
    from: Receiver<Msg>,
    /// A wake-up is on its way, so readers don't have to send another.
    woken: Arc<AtomicBool>,
    hits: Vec<(Rect, Hit)>,
    hover: Option<Hit>,
    mouse: Point,
    /// The address under the mouse, and where it is.
    link: Option<(String, Place, Place)>,
    selecting: bool,
    /// The button the program in the tab was told about.
    pressed: Option<u8>,
    clicks: (u8, Point, Instant),
    on_strip: bool,
    near_edge: bool,
    thumb: Rect,
    /// Where on the scroll bar the mouse holds it.
    holds: Option<i32>,
    wheel: f32,
    popup: Option<Popup>,
    ask: Option<Ask>,
    notice: Option<(String, Instant)>,
    /// What is behind the window shows through.
    clear: bool,
    active: bool,
    blink: bool,
    typed: Instant,
    /// The character that belongs to a shortcut is not typed.
    eat: bool,
    half: Option<u16>,
    dirty: bool,
    /// Only new output, which can wait a moment for more.
    soon: bool,
    drawn: Instant,
    ticks: u32,
    script: VecDeque<String>,
    script_at: Instant,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static EVENTS: RefCell<VecDeque<Ev>> = RefCell::default();
    /// Height of the strip that moves the window, and the buttons in it.
    static STRIP: Cell<i32> = const { Cell::new(0) };
    static SOLID: RefCell<Vec<Rect>> = RefCell::default();
}

const WAKE: u32 = 0x8001;

/// Does all noted work. When called from inside other work it leaves the
/// notes for the outer call, so nothing ever runs twice at once.
fn pump() {
    APP.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut()
            && let Some(app) = a.as_mut()
        {
            while let Some(e) = EVENTS.with_borrow_mut(|q| q.pop_front()) {
                app.handle(e);
            }
            app.look_behind();
            // A program that draws a whole screen says when it's done.
            let hold = app.tabs.get(app.tab).is_some_and(|t| t.screen.hold) && app.drawn.elapsed().as_millis() < 150;
            if app.dirty || (app.soon && !hold && app.drawn.elapsed().as_millis() >= 12) {
                app.soon = false;
                app.draw();
            } else if app.soon {
                app.later();
            }
        }
    });
}

extern "system" fn window_proc(w: H, m: u32, wp: usize, lp: isize) -> isize {
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    // SAFETY: standard message handling; pointers in `lp` are valid for the
    // messages they come with.
    unsafe {
        let e = match m {
            // Our own frame: the whole window is ours to draw.
            0x0083 if wp != 0 => return 0,
            0x0024 => {
                let r = DefWindowProcW(w, m, wp, lp);
                fit_limits(w, &mut *(lp as *mut [[i32; 2]; 5]));
                return r;
            }
            0x0046 if IsZoomed(w) != 0 => {
                let r = DefWindowProcW(w, m, wp, lp);
                fit_maximised(&mut *(lp as *mut WindowPos));
                return r;
            }
            0x0084 => {
                let r = window_rect(w);
                let (x, y) = (x - r.l, y - r.t);
                let edge = if IsZoomed(w) != 0 { 0 } else { 6 };
                let (left, right, top, bottom) = (x < edge, x >= r.w() - edge, y < edge, y >= r.h() - edge);
                return match (left, right, top, bottom) {
                    (true, _, true, _) => 13,
                    (_, true, true, _) => 14,
                    (true, _, _, true) => 16,
                    (_, true, _, true) => 17,
                    (true, ..) => 10,
                    (_, true, ..) => 11,
                    (_, _, true, _) => 12,
                    (.., true) => 15,
                    _ if y < STRIP.get() && !SOLID.with_borrow(|s| s.iter().any(|r| r.has(x, y))) => 2,
                    _ => 1,
                };
            }
            // The pointer inside the window is ours.
            0x0020 if lp as u16 == 1 => return 1,
            // A pressed button or tab of the top strip is dragged.
            0x0200 if wp & 1 != 0 && let Some(from) = moves(w) => {
                EVENTS.with_borrow_mut(|q| q.push_back(Ev::Carried));
                pump();
                move_window(w, from);
                Ev::Leave
            }
            0x0200 => Ev::Move(x, y),
            0x00A0 => {
                EVENTS.with_borrow_mut(|q| q.push_back(Ev::Strip));
                pump();
                return DefWindowProcW(w, m, wp, lp);
            }
            0x02A3 => Ev::Leave,
            0x0201 => {
                pressed();
                Ev::Down(x, y, wp & 4 != 0)
            }
            0x0202 => Ev::Up(x, y),
            0x0203 => {
                pressed();
                Ev::Double(x, y)
            }
            0x0204 => Ev::Right(x, y, true),
            0x0205 => Ev::Right(x, y, false),
            0x0207 => Ev::Middle(x, y, true),
            0x0208 => Ev::Middle(x, y, false),
            0x020A => Ev::Wheel((wp >> 16) as i16 as f32 / 120.0),
            0x0100 => Ev::Key(wp as u32, false),
            0x0104 if wp == 0x73 => Ev::Close,
            // Alt with Space is Windows' own; F10 comes as this too.
            0x0104 if wp != 0x20 && wp != 0x12 => Ev::Key(wp as u32, true),
            0x0102 => Ev::Char(wp as u16, false),
            0x0106 if wp != 0x20 => Ev::Char(wp as u16, true),
            // Grabbing the top strip or an edge closes the menu.
            0x00A1 => {
                EVENTS.with_borrow_mut(|q| q.push_back(Ev::CloseMenu));
                pump();
                if m == 0x00A1 && wp == 2 {
                    drag_empty(w, lp);
                    return 0;
                }
                return DefWindowProcW(w, m, wp, lp);
            }
            0x00A4 => return 0,
            0x00A5 => Ev::StripMenu,
            0x0113 => Ev::Tick(wp),
            0x000F => {
                ValidateRect(w, std::ptr::null());
                Ev::Paint
            }
            0x0014 => return 1,
            0x0005 => Ev::Resized,
            0x02E0 => {
                let r = &*(lp as *const Rect);
                SetWindowPos(w, 0, r.l, r.t, r.w(), r.h(), 0x14);
                Ev::Dpi
            }
            0x0006 => Ev::Active(wp as u16 != 0),
            // Keeps Windows from painting the old-style title bar.
            0x0086 => return 1,
            0x0233 => Ev::Dropped(wp as H),
            WAKE => Ev::Wake,
            0x0010 => Ev::Close,
            0x0002 => {
                PostQuitMessage(0);
                return 0;
            }
            _ => return DefWindowProcW(w, m, wp, lp),
        };
        EVENTS.with_borrow_mut(|q| q.push_back(e));
        pump();
        0
    }
}

extern "system" fn popup_proc(w: H, m: u32, wp: usize, lp: isize) -> isize {
    let y = (lp >> 16) as i16 as i32;
    let e = match m {
        // Clicks without taking the keyboard from the main window.
        0x0021 => return 3,
        0x0014 => return 1,
        0x0200 => {
            track_leave(w);
            Ev::Point(Some(y))
        }
        0x02A3 => Ev::Point(None),
        0x0202 | 0x0205 => Ev::Pick(y),
        0x000F => {
            // SAFETY: marks our window as painted; the loop draws it.
            unsafe { ValidateRect(w, std::ptr::null()) };
            Ev::ShowPopup
        }
        // SAFETY: the default for everything else.
        _ => return unsafe { DefWindowProcW(w, m, wp, lp) },
    };
    EVENTS.with_borrow_mut(|q| q.push_back(e));
    pump();
    0
}

fn held(k: i32) -> bool {
    // SAFETY: a plain query.
    unsafe { GetKeyState(k) < 0 }
}

/// Keys that aren't characters, as terminals have sent them since the VT100.
fn sequence(k: u32, app: bool, shift: bool, alt: bool, ctrl: bool) -> Option<String> {
    let mods = 1 + shift as u8 + alt as u8 * 2 + ctrl as u8 * 4;
    let letter = |c: char| if mods > 1 { format!("\x1b[1;{mods}{c}") } else { format!("\x1b{}{c}", if app { 'O' } else { '[' }) };
    let number = |n: u8| if mods > 1 { format!("\x1b[{n};{mods}~") } else { format!("\x1b[{n}~") };
    Some(match k {
        0x26 => letter('A'),
        0x28 => letter('B'),
        0x27 => letter('C'),
        0x25 => letter('D'),
        0x24 => letter('H'),
        0x23 => letter('F'),
        0x2D => number(2),
        0x2E => number(3),
        0x21 => number(5),
        0x22 => number(6),
        0x70..=0x73 => {
            let c = (b'P' + (k - 0x70) as u8) as char;
            if mods > 1 { format!("\x1b[1;{mods}{c}") } else { format!("\x1bO{c}") }
        }
        0x74..=0x7B => number([15, 17, 18, 19, 20, 21, 23, 24][(k - 0x74) as usize]),
        0x09 if shift => "\x1b[Z".into(),
        _ => return None,
    })
}

/// The same key the way Windows' console wants it, for the few that the old
/// way can't express.
fn windows_key(k: u32, c: u32, shift: bool, alt: bool, ctrl: bool) -> String {
    let state = shift as u32 * 16 + alt as u32 * 2 + ctrl as u32 * 8;
    format!("\x1b[{k};0;{c};1;{state};1_\x1b[{k};0;{c};0;{state};1_")
}

impl App {
    fn new(w: H, scale: f32, start: PathBuf, script: &str) -> Self {
        let store = Store::new();
        let _ = store.seed();
        // Readers wait when this many pieces are unread, so a program that
        // prints without end can't fill the memory.
        let (post, from) = sync_channel(4096);
        let mut a = Self {
            w,
            scale,
            canvas: Canvas::new(1, 1),
            live: Live::start(store),
            set: Settings::load(),
            updates: updates::new(shell::folder()),
            shells: shell::all(),
            tabs: vec![],
            tab: 0,
            next: 1,
            glyphs: Default::default(),
            area: Rect::default(),
            post,
            from,
            woken: Arc::default(),
            hits: vec![],
            hover: None,
            mouse: Point::default(),
            link: None,
            selecting: false,
            pressed: None,
            clicks: (0, Point::default(), Instant::now()),
            on_strip: false,
            near_edge: false,
            thumb: Rect::default(),
            holds: None,
            wheel: 0.0,
            popup: None,
            ask: None,
            notice: None,
            clear: false,
            active: false,
            blink: true,
            typed: Instant::now(),
            eat: false,
            half: None,
            dirty: true,
            soon: false,
            drawn: Instant::now(),
            ticks: 0,
            script: script.split(';').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect(),
            script_at: Instant::now(),
        };
        a.restyle();
        let first = a.shells.iter().position(|s| s.id == a.set.shell).or_else(|| a.shells.iter().position(|s| s.id == "powershell")).unwrap_or(0);
        a.add_tab(first, start);
        a.updates.start(a.set.look_for_updates);
        a
    }

    fn t(&mut self) -> &mut Tab {
        &mut self.tabs[self.tab]
    }

    fn say(&mut self, s: impl Into<String>) {
        self.notice = Some((s.into(), Instant::now()));
        self.dirty = true;
    }

    /// Asks for another round in a moment, after waiting keys and clicks.
    fn later(&self) {
        // SAFETY: our own window; timer 2 stops itself.
        unsafe { SetTimer(self.w, 2, 10, 0) };
    }

    /// Keeps the glass of the menu in step with what is behind it.
    fn look_behind(&mut self) {
        let news = lens::fresh();
        let glass = self.live.theme.blur == theme::Blur::Glass;
        if let Some(p) = &mut self.popup {
            for b in news.iter().filter(|b| b.window == p.hwnd) {
                p.canvas.behind(b);
            }
        }
        lens::watch(self.popup.iter().filter(|_| glass).map(|p| p.hwnd).collect());
    }

    fn restyle(&mut self) {
        let t = &self.live.theme;
        // Windows' wide blur, like the other large windows.
        if t.blur == theme::Blur::Glass {
            kit::magnify::prepare();
        }
        let blur = if !t.see_through() { theme::Blur::None } else if t.blur == theme::Blur::Glass { theme::Blur::Soft } else { t.blur };
        glass(self.w, blur, 0, Rect::default());
        let border = if t.border <= 0.0 { 0xFFFF_FFFE } else { let c = if self.active { t.accent } else { t.line() }; u32::from_le_bytes([c.0, c.1, c.2, 0]) };
        let corner = if t.radius < 1.0 { 1 } else if t.radius <= 5.0 { 3 } else { 2 };
        self.clear = blur != theme::Blur::None;
        mark_own_edge(self.w, self.clear);
        if !self.clear {
            dwm(self.w, 34, border);
        }
        dwm(self.w, 33, corner);
        self.measure();
    }

    // ---- tabs ----

    fn add_tab(&mut self, shell: usize, dir: PathBuf) {
        let Some(shell) = self.shells.get(shell).cloned() else { return };
        self.measure();
        let (cols, rows) = if self.glyphs.w > 0 && self.area.w() > 0 { ((self.area.w() / self.glyphs.w) as usize, (self.area.h() / self.glyphs.h) as usize) } else { (100, 30) };
        let (to, keys) = channel::<Vec<u8>>();
        let id = self.next;
        self.next += 1;
        let mut screen = Screen::new(cols, rows);
        let pty = match Pty::start(&shell.command, &dir, cols, rows) {
            Ok((pty, mut input, mut output, process)) => {
                // Typing has a thread too: a long paste must never wait for a
                // program that itself waits for its output to be read.
                std::thread::spawn(move || {
                    while let Ok(b) = keys.recv() {
                        if input.write_all(&b).is_err() {
                            break;
                        }
                    }
                });
                let (post, woken, w) = (self.post.clone(), self.woken.clone(), self.w);
                // SAFETY: wakes our window's loop; harmless if it's gone.
                let wake = move |woken: &AtomicBool| if !woken.swap(true, Ordering::SeqCst) { unsafe { PostMessageW(w, WAKE, 0, 0) }; };
                let (post2, woken2) = (post.clone(), woken.clone());
                std::thread::spawn(move || {
                    let mut b = vec![0; 16 * 1024];
                    while let Ok(n @ 1..) = output.read(&mut b) {
                        if post.send(Msg::Output(id, b[..n].to_vec())).is_err() {
                            break;
                        }
                        wake(&woken);
                    }
                });
                std::thread::spawn(move || {
                    let code = pty::wait(process);
                    // The last words may still be under way.
                    std::thread::sleep(Duration::from_millis(80));
                    let _ = post2.send(Msg::Ended(id, code));
                    wake(&woken2);
                });
                Some(pty)
            }
            Err(e) => {
                screen.feed(format!("\x1b[91m{} can't be started:\x1b[0m {e}\r\n", shell.name).as_bytes());
                None
            }
        };
        let at = if self.tabs.is_empty() { 0 } else { self.tab + 1 };
        let dead = pty.is_none();
        self.tabs.insert(at, Tab { id, screen, pty, to, shell, start: dir, back: 0, sel: None, born: Instant::now(), dead });
        self.show_tab(at);
    }

    fn show_tab(&mut self, i: usize) {
        self.tab = i.min(self.tabs.len() - 1);
        (self.selecting, self.pressed, self.link, self.ask) = (false, None, None, None);
        self.retitle();
        self.dirty = true;
    }

    fn retitle(&self) {
        let l = self.tabs[self.tab].label();
        if title(self.w) != l {
            set_title(self.w, &l);
        }
    }

    fn close_tab(&mut self, i: usize, sure: bool) {
        let Some(t) = self.tabs.get(i) else { return };
        if !sure && !t.dead && let Some(name) = t.pty.as_ref().and_then(|p| p.busy()) {
            self.ask = Some(Ask { text: format!("{name} is still running"), yes: "Close anyway", act: Act::CloseTab(t.id) });
            self.dirty = true;
            return;
        }
        if self.tabs.len() == 1 {
            // SAFETY: our own window, on its own thread.
            unsafe { DestroyWindow(self.w) };
            return;
        }
        self.tabs.remove(i);
        let to = if self.tab > i || self.tab == self.tabs.len() { self.tab - 1 } else { self.tab };
        self.show_tab(to);
    }

    fn close(&mut self) {
        let busy: Vec<String> = self.tabs.iter().filter(|t| !t.dead).filter_map(|t| t.pty.as_ref()?.busy()).collect();
        if busy.is_empty() {
            // SAFETY: our own window, on its own thread.
            unsafe { DestroyWindow(self.w) };
            return;
        }
        let text = if busy.len() == 1 { format!("{} is still running", busy[0]) } else { format!("{} programs are still running", busy.len()) };
        self.ask = Some(Ask { text, yes: "Close anyway", act: Act::CloseAll });
        self.dirty = true;
    }

    fn answer(&mut self, yes: bool) {
        let Some(a) = self.ask.take() else { return };
        self.dirty = true;
        match a.act {
            _ if !yes => {}
            Act::Paste(s) => self.paste(&s, true),
            Act::CloseTab(id) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.close_tab(i, true);
                }
            }
            // SAFETY: our own window, on its own thread.
            Act::CloseAll => drop(unsafe { DestroyWindow(self.w) }),
        }
    }

    /// Takes in what the programs printed, but never for long: keys and
    /// clicks have to get their turn, or Ctrl+C couldn't stop a flood.
    fn receive(&mut self) {
        let start = Instant::now();
        self.woken.store(false, Ordering::SeqCst);
        loop {
            if start.elapsed().as_millis() > 12 {
                // No wake-ups until the timer; it comes after keys and clicks.
                self.woken.store(true, Ordering::SeqCst);
                return self.later();
            }
            let Ok(m) = self.from.try_recv() else { return };
            match m {
                Msg::Output(id, b) => {
                    let Some(i) = self.tabs.iter().position(|t| t.id == id) else { continue };
                    let theme = &self.live.theme;
                    let colours = [theme.fg, theme.bg, theme.cursor];
                    let t = &mut self.tabs[i];
                    let before = (t.screen.base(), t.screen.title.clone(), t.screen.dir.clone());
                    t.screen.feed(&b);
                    for n in std::mem::take(&mut t.screen.asked) {
                        let c = colours[(n - 10).min(2) as usize];
                        t.screen.reply.extend(format!("\x1b]{n};rgb:{0:02x}{0:02x}/{1:02x}{1:02x}/{2:02x}{2:02x}\x1b\\", c.0, c.1, c.2).bytes());
                    }
                    let reply = std::mem::take(&mut t.screen.reply);
                    if !reply.is_empty() {
                        t.send(reply);
                    }
                    // Someone reading further up keeps their place.
                    if t.back > 0 {
                        t.back = (t.back + (t.screen.base() - before.0) as usize).min(t.screen.history.len());
                    }
                    let renamed = before.1 != t.screen.title || before.2 != t.screen.dir;
                    if renamed && i == self.tab {
                        self.retitle();
                    }
                    self.dirty |= renamed;
                    self.soon |= i == self.tab;
                }
                Msg::Ended(id, code) => {
                    let Some(i) = self.tabs.iter().position(|t| t.id == id) else { continue };
                    let t = &mut self.tabs[i];
                    // A shell that fails at once has something to say.
                    if code != 0 && t.born.elapsed().as_secs() < 3 {
                        t.screen.feed(format!("\r\n\x1b[93m{} ended with code {code}. Any key closes this tab.\x1b[0m", t.shell.name).as_bytes());
                        t.dead = true;
                        self.dirty = true;
                    } else {
                        self.close_tab(i, true);
                    }
                }
            }
        }
    }

    // ---- commands ----

    fn run(&mut self, c: Cmd) {
        self.popup = None;
        self.dirty = true;
        match c {
            Cmd::Menu => self.menu(None),
            // SAFETY: plain calls on our own window.
            Cmd::Minimise => drop(unsafe { ShowWindow(self.w, 6) }),
            Cmd::Maximise => unsafe {
                ShowWindow(self.w, if IsZoomed(self.w) != 0 { 9 } else { 3 });
            },
            Cmd::Close => self.close(),
            Cmd::NewTab => {
                let (id, dir) = (self.t().shell.id, self.t().dir());
                self.add_tab(self.shells.iter().position(|s| s.id == id).unwrap_or(0), dir);
            }
            Cmd::Shells => {
                let v = self.shells.iter().enumerate().map(|(i, s)| ("\u{E756}", s.name.to_owned(), if s.id == self.set.shell { "usual" } else { "" }, Cmd::NewWith(i))).collect();
                self.popup(cursor(), v);
            }
            Cmd::NewWith(i) => {
                let dir = self.t().dir();
                self.add_tab(i, dir);
            }
            Cmd::CloseTab => self.close_tab(self.tab, false),
            Cmd::Copy => drop(self.copy()),
            Cmd::Paste => {
                if let Some(s) = fileops::clipped_text(self.w).filter(|s| !s.is_empty()) {
                    self.paste(&s, false);
                } else if let Some((files, _)) = fileops::clipped_files(self.w) {
                    self.paste_files(&files);
                }
            }
            Cmd::PickAll => {
                let s = &self.tabs[self.tab].screen;
                let end = (s.base() + s.rows as u64 - 1, s.cols);
                let gone = s.gone;
                self.t().sel = Some(((gone, 0), end, 1));
            }
            Cmd::Clear => {
                let t = self.t();
                t.screen.feed(b"\x1b[3J");
                (t.back, t.sel) = (0, None);
                // The shell clears its own screen, or the two would disagree.
                if t.pty.as_ref().is_some_and(|p| p.busy().is_none()) {
                    t.send(if t.shell.id == "cmd" { "\x1bcls\r" } else { "\x0c" });
                }
            }
            Cmd::Files => {
                let dir = self.t().dir();
                let ok = match kit::program("Satchel") {
                    Some(s) => win::open_in(&s.to_string_lossy(), &format!("\"{}\"", dir.display()), &dir),
                    None => win::open(&dir.to_string_lossy(), ""),
                };
                if !ok {
                    self.say("The folder can't be opened");
                }
            }
            Cmd::ColourPlain => {
                self.set.colour_plain ^= true;
                self.set.save();
            }
            Cmd::Update => self.update(),
            Cmd::LookDaily => {
                self.set.look_for_updates ^= true;
                self.set.save();
            }
            Cmd::SettingsFile => {
                self.set.save();
                let file = shell::settings_file();
                let editor = kit::default_app("editor").map(|e| e.1).unwrap_or_else(|| "notepad.exe".into());
                if !win::open(&editor, &format!("\"{}\"", file.display())) {
                    self.say("The editor can't be started");
                }
            }
            Cmd::Follow(url) => {
                // Only web pages: a program could print anything here.
                if !(url.starts_with("https://") || url.starts_with("http://")) || !win::open(&url, "") {
                    self.say("This link can't be opened");
                }
            }
            Cmd::CopyText(s) => fileops::clip_text(self.w, &s),
        }
    }

    fn copy(&mut self) -> bool {
        let t = &mut self.tabs[self.tab];
        let Some((a, b)) = t.range() else { return false };
        let s = t.screen.text(a, b);
        t.sel = None;
        fileops::clip_text(self.w, &s.replace('\n', "\r\n"));
        self.dirty = true;
        true
    }

    fn paste(&mut self, s: &str, sure: bool) {
        let marks = self.t().screen.wants.paste_marks;
        // An escape in the text could end the paste early and run the rest.
        let clean: String = s.replace("\r\n", "\r").replace('\n', "\r").chars().filter(|c| !c.is_control() || matches!(c, '\r' | '\t')).collect();
        let text = if marks { &clean[..] } else { clean.trim_end_matches('\r') };
        let lines = text.matches('\r').count() + 1;
        if lines > 1 && !marks && !sure {
            self.ask = Some(Ask { text: format!("Paste {lines} lines? They run right away"), yes: "Paste", act: Act::Paste(s.to_owned()) });
            self.dirty = true;
            return;
        }
        let out = if marks { format!("\x1b[200~{text}\x1b[201~") } else { text.to_owned() };
        self.type_in(out);
    }

    fn paste_files(&mut self, files: &[PathBuf]) {
        let v: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).map(|f| if f.contains([' ', '&', '(', ')', ',', ';']) { format!("\"{f}\"") } else { f }).collect();
        self.paste(&v.join(" "), false);
    }

    /// Sends keys, and goes back to where they appear.
    fn type_in(&mut self, s: impl Into<Vec<u8>>) {
        let t = self.t();
        if t.dead {
            return self.close_tab(self.tab, true);
        }
        let away = t.back > 0 || t.sel.is_some();
        (t.back, t.sel) = (0, None);
        t.send(s);
        self.dirty |= away;
        self.typed = Instant::now();
        if !self.blink {
            (self.blink, self.dirty) = (true, true);
        }
    }

    fn scroll(&mut self, by: i64) {
        let t = self.t();
        let to = (t.back as i64 + by).clamp(0, t.screen.history.len() as i64) as usize;
        if to != t.back {
            t.back = to;
            self.dirty = true;
        }
    }

    fn zoom(&mut self, by: i32) {
        self.set.zoom = if by == 0 { 0 } else { (self.set.zoom + by).clamp(-8, 40) };
        self.set.save();
        self.measure();
    }

    // ---- menus ----

    fn popup(&mut self, at: Point, items: Vec<(&'static str, String, &'static str, Cmd)>) {
        // Topmost, no taskbar button, never takes the keyboard.
        let hwnd = create("ScriptPopup", "", 0x0800_0088, Rect::default());
        self.popup = Some(Popup { hwnd, canvas: Canvas::new(1, 1), row: (0, 0), styled: String::new(), at, items, sel: usize::MAX });
        self.dirty = true;
    }

    fn menu(&mut self, at: Option<Point>) {
        let mut m: Vec<(&'static str, String, &'static str, Cmd)> = vec![];
        let mut add = |g, l: &str, k, c| m.push((g, l.to_owned(), k, c));
        if let Some((url, ..)) = self.link.as_ref().filter(|_| at.is_some()) {
            add("\u{E71B}", "Open the link", "Ctrl+click", Cmd::Follow(url.clone()));
            add("\u{E8C8}", "Copy the link", "", Cmd::CopyText(url.clone()));
        }
        let t = &self.tabs[self.tab];
        if t.range().is_some() {
            add("\u{E8C8}", "Copy", "Ctrl+C", Cmd::Copy);
        }
        add("\u{E77F}", "Paste", "Ctrl+V", Cmd::Paste);
        add("\u{E8B3}", "Select all", "Ctrl+Shift+A", Cmd::PickAll);
        add("\u{E75C}", "Clear", "", Cmd::Clear);
        add("\u{E710}", "New tab", "Ctrl+Shift+T", Cmd::NewTab);
        add("\u{E756}", "New tab with...", "", Cmd::Shells);
        if self.tabs.len() > 1 {
            add("\u{E8BB}", "Close tab", "Ctrl+Shift+W", Cmd::CloseTab);
        }
        add("\u{E8B7}", "Show the folder", "", Cmd::Files);
        add("\u{E790}", "Colour plain text", if self.set.colour_plain { "on" } else { "off" }, Cmd::ColourPlain);
        add("\u{E713}", "Settings file", "", Cmd::SettingsFile);
        m.extend(self.update_items());
        self.popup(at.unwrap_or_else(cursor), m);
    }

    // ---- keys ----

    /// True when the key was used, so no character should follow.
    fn key(&mut self, k: u32, alt: bool, ctrl: bool, shift: bool) -> bool {
        if self.popup.is_some() && k != 0x10 && k != 0x11 {
            let p = self.popup.as_mut().expect("checked");
            let n = p.items.len();
            self.dirty = true;
            match k {
                0x26 => p.sel = if p.sel == 0 || p.sel >= n { n - 1 } else { p.sel - 1 },
                0x28 => p.sel = if p.sel >= n - 1 { 0 } else { p.sel + 1 },
                0x0D => {
                    let c = p.items.get(p.sel).map(|i| i.3.clone());
                    self.popup = None;
                    if let Some(c) = c {
                        self.run(c);
                    }
                }
                _ => self.popup = None,
            }
            return true;
        }
        if self.ask.is_some() {
            if k == 0x0D || k == 0x1B {
                self.answer(k == 0x0D);
            }
            return true;
        }
        let page = self.tabs[self.tab].screen.rows as i64 - 1;
        let picked = self.tabs[self.tab].range().is_some();
        match (ctrl, shift, alt, k) {
            (true, true, false, 0x43) => drop(self.copy()),
            // Without a selection it stays what stops a program.
            (true, false, false, 0x43) if picked => drop(self.copy()),
            (true, _, false, 0x56) | (false, true, false, 0x2D) => {
                if fileops::clipped_text(self.w).is_none() && fileops::clipped_files(self.w).is_none() {
                    // Perhaps a picture, which some programs take themselves.
                    return false;
                }
                self.run(Cmd::Paste);
            }
            (true, true, false, 0x41) => self.run(Cmd::PickAll),
            (true, true, false, 0x54) => self.run(Cmd::NewTab),
            (true, true, false, 0x57) => self.run(Cmd::CloseTab),
            (true, _, false, 0x09) => {
                let n = self.tabs.len();
                self.show_tab((self.tab + if shift { n - 1 } else { 1 }) % n);
            }
            (true, _, false, 0xBB | 0x6B) => self.zoom(1),
            (true, false, false, 0xBD | 0x6D) => self.zoom(-1),
            (true, false, false, 0x30 | 0x60) => self.zoom(0),
            (false, true, false, 0x21) => self.scroll(page),
            (false, true, false, 0x22) => self.scroll(-page),
            (true, true, false, 0x24) => self.scroll(i64::MAX / 2),
            (true, true, false, 0x23) => self.scroll(i64::MIN / 2),
            (false, false, false, 0x1B) if picked => {
                self.t().sel = None;
                self.dirty = true;
            }
            _ => {
                let wants = self.t().screen.wants;
                let s = match k {
                    // New line without running it, where the shell knows that.
                    0x0D if (shift || ctrl) && wants.windows_keys => windows_key(k, if ctrl { 10 } else { 13 }, shift, alt, ctrl),
                    0x1B if wants.windows_keys && !alt => windows_key(k, 27, shift, alt, ctrl),
                    0x20 if ctrl && !alt => if wants.windows_keys { windows_key(k, 32, shift, alt, ctrl) } else { "\0".into() },
                    _ => match sequence(k, wants.app_keys, shift, alt, ctrl) {
                        Some(s) => s,
                        None => return false,
                    },
                };
                self.type_in(s);
            }
        }
        true
    }

    fn char(&mut self, unit: u16, alt: bool) {
        let c = match (self.half.take(), unit) {
            (_, 0xD800..=0xDBFF) => return self.half = Some(unit),
            (Some(a), b) => char::decode_utf16([a, b]).next().and_then(|c| c.ok()),
            (None, b) => char::from_u32(b as u32),
        };
        let Some(c) = c else { return };
        if self.ask.is_some() || self.popup.is_some() {
            return;
        }
        // Backspace and Ctrl+Backspace are the other way round in terminals.
        let c = match c {
            '\u{8}' => '\u{7f}',
            '\u{7f}' => '\u{8}',
            c => c,
        };
        self.type_in(if alt { format!("\x1b{c}") } else { c.to_string() });
    }

    // ---- mouse ----

    /// The cell under a point; also for points outside of the text.
    fn cell(&self, x: i32, y: i32) -> (usize, usize) {
        let s = &self.tabs[self.tab].screen;
        let at = |v: i32, size: i32, n: usize| (v.max(0) / size.max(1)).min(n as i32 - 1) as usize;
        (at(x - self.area.l, self.glyphs.w, s.cols), at(y - self.area.t, self.glyphs.h, s.rows))
    }
    fn place(&self, x: i32, y: i32) -> Place {
        let (cx, cy) = self.cell(x, y);
        let t = &self.tabs[self.tab];
        (t.screen.base() - t.back as u64 + cy as u64, cx)
    }
    /// The gap between two characters that is closest.
    fn gap(&self, x: i32, y: i32) -> Place {
        let p = self.place(x, y);
        let half = (x - self.area.l).max(0) % self.glyphs.w.max(1) > self.glyphs.w / 2;
        (p.0, p.1 + (half || x >= self.area.r) as usize)
    }
    fn hit(&self, x: i32, y: i32) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| r.has(x, y)).map(|h| h.1.clone())
    }

    /// Tells the program in the tab about the mouse, if it wants to know.
    /// Shift keeps the mouse for selecting.
    fn report(&mut self, x: i32, y: i32, button: u8, down: bool, moved: bool) -> bool {
        let wants = self.t().screen.wants;
        if wants.mouse == 0 || self.t().back > 0 || (held(0x10) && self.pressed.is_none()) {
            return false;
        }
        let (cx, cy) = self.cell(x, y);
        let code = button as usize + if moved { 32 } else { 0 } + if held(0x12) { 8 } else { 0 } + if held(0x11) { 16 } else { 0 };
        let s = if wants.mouse_sgr {
            format!("\x1b[<{code};{};{}{}", cx + 1, cy + 1, if down { 'M' } else { 'm' }).into_bytes()
        } else {
            let b = |n: usize| (n + 32).min(255) as u8;
            vec![0x1b, b'[', b'M', b(if down { code } else { 3 }), b(cx + 1), b(cy + 1)]
        };
        self.t().send(s);
        true
    }

    fn moved(&mut self, x: i32, y: i32) {
        let was = std::mem::replace(&mut self.mouse, Point { x, y });
        if self.holds.is_some() {
            return self.drag_thumb(y);
        }
        if self.selecting {
            if y < self.area.t {
                self.scroll(1);
            } else if y >= self.area.b {
                self.scroll(-1);
            }
            let to = if self.t().sel.is_some_and(|s| s.2 > 1) { self.place(x, y) } else { self.gap(x, y) };
            if let Some(s) = &mut self.t().sel {
                s.1 = to;
            }
            return self.dirty = true;
        }
        let strip = y < STRIP.get();
        let edge = x > self.area.r - self.glyphs.w && !strip;
        let hover = self.hit(x, y);
        if (strip, edge) != (self.on_strip, self.near_edge) || hover != self.hover {
            (self.on_strip, self.near_edge, self.hover, self.dirty) = (strip, edge, hover, true);
        }
        let text = self.hover.is_none() && self.area.has(x, y);
        let link = if text { self.tabs[self.tab].screen.link_at(self.place(x, y)) } else { None };
        if link != self.link {
            (self.link, self.dirty) = (link, true);
        }
        pointer(match &self.hover {
            _ if self.link.is_some() && held(0x11) => 32649,
            None if !strip && self.tabs[self.tab].screen.wants.mouse == 0 => 32513,
            _ => ARROW,
        });
        if self.cell(x, y) != self.cell(was.x, was.y) && (text || self.pressed.is_some()) {
            let wants = self.t().screen.wants.mouse;
            match self.pressed {
                Some(b) if wants >= 2 => drop(self.report(x, y, b, true, true)),
                None if wants == 3 => drop(self.report(x, y, 3, true, true)),
                _ => {}
            }
        }
    }

    fn drag_thumb(&mut self, y: i32) {
        let Some(at) = self.holds else { return };
        let room = (self.area.h() - self.thumb.h()).max(1) as f32;
        let lines = self.t().screen.history.len();
        let share = ((y - at - self.area.t) as f32 / room).clamp(0.0, 1.0);
        self.t().back = lines - (lines as f32 * share).round() as usize;
        self.dirty = true;
    }

    fn down(&mut self, x: i32, y: i32, shift: bool) {
        self.dirty |= self.popup.take().is_some();
        // SAFETY: our own window: the drag goes on outside of it.
        unsafe { SetCapture(self.w) };
        let hit = self.hit(x, y);
        if y < STRIP.get() && hit.is_some() {
            may_move();
        }
        match hit {
            Some(Hit::Tab(i)) => return self.show_tab(i),
            Some(Hit::Thumb) => {
                self.holds = Some(if self.thumb.has(x, y) { y - self.thumb.t } else { self.thumb.h() / 2 });
                return self.drag_thumb(y);
            }
            // The rest acts when the button is let go.
            Some(_) => return,
            None => {}
        }
        if y < STRIP.get() {
            return;
        }
        if held(0x11) && let Some((url, ..)) = self.link.clone() {
            return self.run(Cmd::Follow(url));
        }
        if self.report(x, y, 0, true, false) {
            return self.pressed = Some(0);
        }
        // SAFETY: a plain query.
        let quick = self.clicks.2.elapsed().as_millis() < 450 && (self.clicks.1.x - x).abs() < 5 && (self.clicks.1.y - y).abs() < 5;
        let n = if quick { self.clicks.0 % 3 + 1 } else { 1 };
        self.clicks = (n, Point { x, y }, Instant::now());
        let at = if n == 1 { self.gap(x, y) } else { self.place(x, y) };
        let t = self.t();
        t.sel = match t.sel {
            Some((a, _, how)) if shift => Some((a, at, how)),
            _ => Some((at, at, n)),
        };
        (self.selecting, self.dirty) = (true, true);
    }

    fn up(&mut self, x: i32, y: i32) {
        // SAFETY: gives back what `down` took.
        unsafe { ReleaseCapture() };
        self.selecting = false;
        if self.holds.take().is_some() {
            return self.dirty = true;
        }
        if let Some(b) = self.pressed {
            self.report(x, y, b, false, false);
            self.pressed = None;
            return;
        }
        if self.t().range().is_none() {
            self.t().sel = None;
        }
        match self.hit(x, y) {
            Some(Hit::Do(c)) => self.run(c),
            Some(Hit::Shut(i)) => self.close_tab(i, false),
            Some(Hit::Answer(yes)) => self.answer(yes),
            _ => {}
        }
    }

    fn turned(&mut self, by: f32) {
        if held(0x11) {
            return self.zoom(if by > 0.0 { 1 } else { -1 });
        }
        self.dirty |= self.popup.take().is_some();
        self.wheel += by * 3.0;
        let n = self.wheel.trunc() as i64;
        self.wheel -= n as f32;
        if n == 0 {
            return;
        }
        let Point { x, y } = self.mouse;
        if self.t().screen.wants.mouse > 0 && !held(0x10) && self.t().back == 0 {
            for _ in 0..(n.abs() + 2) / 3 {
                self.report(x, y, if n > 0 { 64 } else { 65 }, true, false);
            }
        } else if self.t().screen.full() {
            // Such programs have no history here; the arrow keys do the same.
            let app = self.t().screen.wants.app_keys;
            let s = sequence(if n > 0 { 0x26 } else { 0x28 }, app, false, false, false).unwrap_or_default();
            self.t().send(s.repeat(n.unsigned_abs().min(60) as usize));
        } else {
            self.scroll(n);
        }
    }

    // ---- events ----

    fn handle(&mut self, e: Ev) {
        match e {
            Ev::Move(x, y) => {
                track_leave(self.w);
                self.moved(x, y);
            }
            Ev::Carried => (self.hover, self.dirty) = (None, true),
            Ev::Strip => {
                if !self.on_strip || self.hover.is_some() {
                    (self.on_strip, self.hover, self.dirty) = (true, None, true);
                }
            }
            Ev::Leave => {
                // It may only have gone to the empty part of the strip.
                self.on_strip &= self.in_strip();
                (self.hover, self.near_edge, self.link, self.dirty) = (None, false, None, true);
            }
            Ev::Down(x, y, shift) => {
                self.moved(x, y);
                self.down(x, y, shift);
            }
            Ev::Double(x, y) => self.down(x, y, false),
            Ev::Up(x, y) => self.up(x, y),
            Ev::Right(x, y, down) => {
                self.moved(x, y);
                if down {
                    if self.hit(x, y).is_none() && self.report(x, y, 2, true, false) {
                        self.pressed = Some(2);
                    }
                } else if self.pressed == Some(2) {
                    self.report(x, y, 2, false, false);
                    self.pressed = None;
                } else if self.hit(x, y) == Some(Hit::Do(Cmd::NewTab)) {
                    self.run(Cmd::Shells);
                } else {
                    self.menu(Some(cursor()));
                }
            }
            Ev::Middle(x, y, down) => {
                if let Some(Hit::Tab(i) | Hit::Shut(i)) = self.hit(x, y) {
                    if !down {
                        self.close_tab(i, false);
                    }
                } else if self.report(x, y, 1, down, false) {
                    self.pressed = down.then_some(1);
                }
            }
            Ev::Wheel(by) => self.turned(by),
            Ev::Key(k, alt) => {
                // The right Alt key types characters on many keyboards; it
                // arrives together with Ctrl.
                self.eat = self.key(k, alt || held(0x12), held(0x11), held(0x10));
            }
            Ev::Char(c, alt) => {
                if !std::mem::take(&mut self.eat) {
                    self.char(c, alt);
                }
            }
            Ev::Tick(2) => {
                // SAFETY: our own timer, which runs once.
                unsafe { KillTimer(self.w, 2) };
                self.receive();
            }
            Ev::Tick(_) => self.tick(),
            Ev::Paint => self.canvas.show(self.w),
            Ev::Resized => {
                // SAFETY: a plain query.
                if unsafe { IsIconic(self.w) } == 0 {
                    self.popup = None;
                    self.measure();
                }
            }
            Ev::Dpi => {
                // SAFETY: a plain query.
                self.scale = unsafe { GetDpiForWindow(self.w) } as f32 / 96.0;
                self.measure();
            }
            Ev::Active(on) => {
                if on != self.active {
                    self.active = on;
                    if !on {
                        self.popup = None;
                    }
                    let t = self.t();
                    if t.screen.wants.focus {
                        t.send(if on { "\x1b[I" } else { "\x1b[O" });
                    }
                    self.typed = Instant::now();
                    self.restyle();
                }
            }
            Ev::Dropped(d) => self.paste_files(&fileops::dropped(d).0),
            Ev::Wake => self.receive(),
            Ev::CloseMenu => self.dirty |= self.popup.take().is_some(),
            Ev::StripMenu => self.menu(Some(cursor())),
            Ev::Point(y) => {
                if let Some(p) = &mut self.popup {
                    let sel = y.and_then(|y| p.hit(y)).unwrap_or(usize::MAX);
                    self.dirty |= sel != p.sel;
                    p.sel = sel;
                }
            }
            Ev::Pick(y) => {
                if let Some(c) = self.popup.as_ref().and_then(|p| Some(p.items[p.hit(y)?].3.clone())) {
                    self.run(c);
                }
            }
            Ev::ShowPopup => {
                if let Some(p) = &mut self.popup {
                    p.canvas.show(p.hwnd);
                }
            }
            Ev::Close => self.close(),
        }
    }

    fn in_strip(&self) -> bool {
        let (p, r) = (cursor(), window_rect(self.w));
        r.has(p.x, p.y) && p.y - r.t < STRIP.get()
    }

    fn tick(&mut self) {
        self.ticks += 1;
        if self.live.poll() {
            self.restyle();
        }
        if self.on_strip && self.script.is_empty() && !self.in_strip() {
            (self.on_strip, self.hover, self.dirty) = (false, None, true);
        }
        if self.notice.as_ref().is_some_and(|n| n.1.elapsed().as_secs() > 5) {
            (self.notice, self.dirty) = (None, true);
        }
        // The cursor rests after a while, and then nothing is drawn at all.
        let blink = !self.active || self.typed.elapsed().as_secs() > 12 || self.typed.elapsed().as_millis() / 530 % 2 == 0;
        if blink != self.blink {
            (self.blink, self.dirty) = (blink, true);
        }
        // Holding a selection outside of the text keeps scrolling.
        if self.selecting && (self.mouse.y < self.area.t || self.mouse.y >= self.area.b) {
            self.moved(self.mouse.x, self.mouse.y);
        }
        self.poll_updates();
        self.steps();
    }

    /// Follows the script of a test.
    fn steps(&mut self) {
        while Instant::now() >= self.script_at {
            let Some(s) = self.script.pop_front() else { return };
            let (what, arg) = s.split_once(' ').unwrap_or((&s, ""));
            let v: Vec<i32> = arg.split(' ').filter_map(|a| a.parse().ok()).collect();
            match what {
                "wait" => self.script_at = Instant::now() + Duration::from_millis(arg.parse().unwrap_or(300)),
                "type" => arg.replace('¦', ";").encode_utf16().for_each(|c| self.char(c, false)),
                "run" => {
                    arg.replace('¦', ";").encode_utf16().for_each(|c| self.char(c, false));
                    self.char(13, false);
                }
                "paste" => self.paste(&arg.replace("\\n", "\n"), false),
                // "key 13", with c, s and a for Ctrl, Shift and Alt.
                "key" => {
                    let k: u32 = arg.trim_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0);
                    let ctrl = arg.contains('c');
                    if !self.key(k, arg.contains('a'), ctrl, arg.contains('s')) {
                        self.char(if ctrl && k > 0x40 { k as u16 - 0x40 } else { k as u16 }, arg.contains('a'));
                    }
                }
                "hover" if v.len() == 2 => self.moved(v[0], v[1]),
                "click" if v.len() == 2 => {
                    self.moved(v[0], v[1]);
                    self.down(v[0], v[1], false);
                    self.up(v[0], v[1]);
                }
                "drag" if v.len() == 4 => {
                    self.moved(v[0], v[1]);
                    self.down(v[0], v[1], false);
                    self.moved(v[2], v[3]);
                    self.up(v[2], v[3]);
                }
                "wheel" => self.turned(arg.parse().unwrap_or(1.0)),
                "size" if v.len() == 2 => {
                    // SAFETY: our own window. 0x16 = keep place, order and focus.
                    unsafe { SetWindowPos(self.w, 0, 0, 0, v[0], v[1], 0x16) };
                }
                "menu" => {
                    let r = window_rect(self.w);
                    self.menu(Some(Point { x: r.l + v.first().unwrap_or(&200), y: r.t + v.get(1).unwrap_or(&200) }));
                }
                "tab" => self.run(Cmd::NewTab),
                "with" => self.run(Cmd::NewWith(self.shells.iter().position(|s| s.id == arg).unwrap_or(0))),
                "clear" => self.run(Cmd::Clear),
                "maximise" => self.run(Cmd::Maximise),
                "colour" => self.run(Cmd::ColourPlain),
                "update" => self.run(Cmd::Update),
                // Everything in the tab as text, and what is selected.
                "dump" => {
                    let t = &self.tabs[self.tab];
                    let all = t.screen.text((0, 0), (u64::MAX - 1, 0));
                    let picked = t.range().map(|(a, b)| t.screen.text(a, b));
                    let ask = self.ask.as_ref().map(|a| &a.text);
                    let _ = std::fs::write(arg, format!("{all}\n==== {} tabs, title {:?}, dir {:?}, picked {picked:?}, back {}, ask {ask:?}, size {}x{}, at {},{}", self.tabs.len(), t.label(), t.dir(), t.back, t.screen.cols, t.screen.rows, t.screen.x, t.screen.y));
                }
                "quit" => {
                    // SAFETY: our own window, on its own thread.
                    unsafe { DestroyWindow(self.w) };
                }
                _ => {}
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let script = args.iter().position(|a| a == "--do");
    let start = shell::start_dir(args.first().filter(|_| script != Some(0)).map(|s| s.as_str()));
    shell::prepare();
    dpi_aware();
    // SAFETY: start-up calls, once, on the only thread that has windows.
    unsafe { fileops::OleInitialize(std::ptr::null_mut()) };
    gfx::start();
    register("ScriptWindow", window_proc);
    register("ScriptPopup", popup_proc);
    let Some(m) = monitor_at(cursor()) else { return };
    let (w, h) = ((980.0 * m.scale) as i32, (600.0 * m.scale) as i32);
    let r = Rect::new(m.area.l + (m.area.w() - w).max(0) / 2, m.area.t + (m.area.h() - h).max(0) / 2, w.min(m.area.w()), h.min(m.area.h()));
    let w = create_app("ScriptWindow", "Script", r);
    // SAFETY: our own window. 0x37 = apply the new frame, keep all else.
    unsafe { SetWindowPos(w, 0, 0, 0, 0, 0, 0x37) };
    APP.set(Some(App::new(w, m.scale, start, script.map_or("", |i| args.get(i + 1).map_or("", |s| s)))));
    // SAFETY: our own window.
    unsafe {
        fileops::DragAcceptFiles(w, 1);
        SetTimer(w, 1, 125, 0);
        // A test must not take the keyboard from anyone.
        ShowWindow(w, if script.is_some() { 4 } else { 5 });
    }
    pump();
    run_loop(pump);
    // Here and not at the very end, where Windows allows no new threads.
    drop(APP.take());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(sequence(0x26, false, false, false, false).unwrap(), "\x1b[A");
        assert_eq!(sequence(0x26, true, false, false, false).unwrap(), "\x1bOA");
        assert_eq!(sequence(0x25, true, false, false, true).unwrap(), "\x1b[1;5D");
        assert_eq!(sequence(0x2E, false, true, false, false).unwrap(), "\x1b[3;2~");
        assert_eq!(sequence(0x7B, false, false, false, false).unwrap(), "\x1b[24~");
        assert!(sequence(0x41, false, false, false, false).is_none());
        assert_eq!(windows_key(13, 13, true, false, false), "\x1b[13;0;13;1;16;1_\x1b[13;0;13;0;16;1_");
    }
}
