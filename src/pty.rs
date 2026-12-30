//! Runs a shell inside Windows' own console host.

use kit::win::{CloseHandle, H, Ptr, WaitForSingleObject, wide};
use std::{
    ffi::c_void,
    fs::File,
    io,
    mem::{size_of, zeroed},
    os::windows::io::FromRawHandle,
    path::Path,
    ptr::{null, null_mut},
};

#[repr(C)]
struct StartupInfo {
    cb: u32,
    reserved: usize,
    desktop: usize,
    title: usize,
    numbers: [u32; 8],
    show: u16,
    cb2: u16,
    reserved2: usize,
    handles: [H; 3],
    attributes: *mut c_void,
}
#[repr(C)]
struct ProcessInfo {
    process: H,
    thread: H,
    pid: u32,
    tid: u32,
}
#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

/// Columns and rows, packed the way Windows takes them.
fn size(cols: usize, rows: usize) -> u32 {
    cols.clamp(1, 1000) as u32 | (rows.clamp(1, 1000) as u32) << 16
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreatePipe(read: *mut H, write: *mut H, attributes: *const c_void, size: u32) -> i32;
    fn CreatePseudoConsole(size: u32, input: H, output: H, flags: u32, out: *mut H) -> i32;
    fn ResizePseudoConsole(console: H, size: u32) -> i32;
    fn ClosePseudoConsole(console: H);
    fn InitializeProcThreadAttributeList(list: Ptr, count: u32, flags: u32, size: *mut usize) -> i32;
    fn UpdateProcThreadAttribute(list: Ptr, flags: u32, attribute: usize, value: H, size: usize, previous: Ptr, returned: *mut usize) -> i32;
    fn DeleteProcThreadAttributeList(list: Ptr);
    fn CreateProcessW(app: *const u16, command: *mut u16, pa: *const c_void, ta: *const c_void, inherit: i32, flags: u32, env: *const c_void, dir: *const u16, info: *const StartupInfo, out: *mut ProcessInfo) -> i32;
    fn GetExitCodeProcess(p: H, code: *mut u32) -> i32;
    fn CreateToolhelp32Snapshot(what: u32, pid: u32) -> H;
    fn Process32FirstW(s: H, e: *mut ProcessEntry) -> i32;
    fn Process32NextW(s: H, e: *mut ProcessEntry) -> i32;
}

pub struct Pty {
    console: H,
    pub pid: u32,
}

/// The console, the pipes to type into and read from, and the program, which
/// belongs to whoever waits for it.
pub type Started = (Pty, File, File, H);

impl Pty {
    pub fn start(command: &str, dir: &Path, cols: usize, rows: usize) -> io::Result<Started> {
        // SAFETY: every pointer refers to a live local, sizes match the
        // declared structs, and handles are closed exactly once.
        unsafe {
            let (mut in_read, mut in_write, mut out_read, mut out_write) = (0, 0, 0, 0);
            if CreatePipe(&mut in_read, &mut in_write, null(), 0) == 0 {
                return Err(io::Error::last_os_error());
            }
            let input = File::from_raw_handle(in_write as _);
            if CreatePipe(&mut out_read, &mut out_write, null(), 0) == 0 {
                let e = io::Error::last_os_error();
                CloseHandle(in_read);
                return Err(e);
            }
            let output = File::from_raw_handle(out_read as _);
            let mut console = 0;
            let hr = CreatePseudoConsole(size(cols, rows), in_read, out_write, 0, &mut console);
            // The console keeps its own copies of these two.
            CloseHandle(in_read);
            CloseHandle(out_write);
            if hr < 0 {
                return Err(io::Error::from_raw_os_error(hr));
            }
            let mut pty = Self { console, pid: 0 };
            let mut bytes = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
            let mut list = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let attributes: Ptr = list.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(attributes, 1, 0, &mut bytes) == 0 {
                return Err(io::Error::last_os_error());
            }
            const PSEUDOCONSOLE: usize = 0x0002_0016;
            let mut info: StartupInfo = zeroed();
            info.cb = size_of::<StartupInfo>() as u32;
            // Use the console's handles even if we were started with redirected ones.
            info.numbers[7] = 0x100;
            info.attributes = attributes;
            let mut made: ProcessInfo = zeroed();
            let mut command = wide(command);
            let dir = wide(&dir.to_string_lossy());
            // 0x80000 = with the attributes.
            let ok = UpdateProcThreadAttribute(attributes, 0, PSEUDOCONSOLE, console, size_of::<H>(), null_mut(), null_mut()) != 0
                && CreateProcessW(null(), command.as_mut_ptr(), null(), null(), 0, 0x0008_0000, null(), dir.as_ptr(), &info, &mut made) != 0;
            let e = io::Error::last_os_error();
            DeleteProcThreadAttributeList(attributes);
            if !ok {
                return Err(e);
            }
            CloseHandle(made.thread);
            pty.pid = made.pid;
            Ok((pty, input, output, made.process))
        }
    }

    pub fn resize(&self, cols: usize, rows: usize) {
        // SAFETY: the console handle is valid until drop.
        unsafe { ResizePseudoConsole(self.console, size(cols, rows)) };
    }

    /// The name of a program that runs in the shell right now.
    pub fn busy(&self) -> Option<String> {
        let mut all = vec![];
        // SAFETY: the entry has the size it says, and the list is closed.
        unsafe {
            let s = CreateToolhelp32Snapshot(2, 0);
            let mut e: ProcessEntry = zeroed();
            e.size = size_of::<ProcessEntry>() as u32;
            let mut more = Process32FirstW(s, &mut e);
            while more != 0 {
                let n = e.exe.iter().position(|c| *c == 0).unwrap_or(260);
                all.push((e.pid, e.parent, String::from_utf16_lossy(&e.exe[..n])));
                more = Process32NextW(s, &mut e);
            }
            CloseHandle(s);
        }
        let mut open = vec![self.pid];
        while let Some(p) = open.pop() {
            for (pid, _, name) in all.iter().filter(|a| a.1 == p && a.0 != p) {
                let name = name.trim_end_matches(".exe");
                match name.to_ascii_lowercase().as_str() {
                    "conhost" | "openconsole" => {}
                    // Git Bash starts itself a second time.
                    "bash" => open.push(*pid),
                    _ => return Some(name.to_owned()),
                }
            }
        }
        None
    }
}

/// Waits until a program ends. Gives its exit code.
pub fn wait(process: H) -> u32 {
    let mut code = 0;
    // SAFETY: the handle is ours and closed here.
    unsafe {
        WaitForSingleObject(process, u32::MAX);
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
    }
    code
}

impl Drop for Pty {
    fn drop(&mut self) {
        let console = self.console;
        // Closing can wait for remaining output, so never on the window's thread.
        // SAFETY: we own the handle and nothing uses it after this.
        // If it can't start, Windows closes the console with this program.
        let _ = std::thread::Builder::new().spawn(move || unsafe { ClosePseudoConsole(console) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// How long a large file takes through Windows' console, and then through
    /// our screen: cargo test --release --bin script speed -- --ignored --nocapture
    #[test]
    #[ignore = "a measurement; SPEED_FILE names a text file"]
    fn speed() {
        let file = std::env::var("SPEED_FILE").unwrap();
        let start = std::time::Instant::now();
        let (pty, _to, mut from, process) = Pty::start(&format!("cmd.exe /d /c type \"{file}\""), Path::new("C:\\"), 119, 32).unwrap();
        let reader = std::thread::spawn(move || {
            let (mut b, mut all, mut n) = (vec![0; 16 * 1024], vec![], 0);
            while let Ok(k @ 1..) = from.read(&mut b) {
                all.extend_from_slice(&b[..k]);
                n += 1;
            }
            (all, n)
        });
        wait(process);
        println!("console: {:?}", start.elapsed());
        drop(pty);
        let (all, n) = reader.join().unwrap();
        let start = std::time::Instant::now();
        crate::vt::Screen::new(119, 32).feed(&all);
        println!("screen: {:?} for {} bytes in {n} pieces", start.elapsed(), all.len());
    }

    #[test]
    fn shows_what_a_program_prints_and_its_exit_code() {
        let (_pty, mut to, mut from, process) = Pty::start("cmd.exe /d /q /k prompt $G", Path::new("C:\\"), 60, 8).unwrap();
        let (send, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut b = [0; 4096];
            while let Ok(n @ 1..) = from.read(&mut b) {
                let _ = send.send(b[..n].to_vec());
            }
        });
        let mut s = crate::vt::Screen::new(60, 8);
        let until = |s: &mut crate::vt::Screen, to: &mut File, what: &str| {
            let start = std::time::Instant::now();
            let mut raw = vec![];
            while start.elapsed().as_secs() < 10 {
                if let Ok(b) = got.recv_timeout(std::time::Duration::from_millis(400)) {
                    raw.extend_from_slice(&b);
                    s.feed(&b);
                    to.write_all(&std::mem::take(&mut s.reply)).unwrap();
                } else if s.text((0, 0), (99, 60)).contains(what) {
                    return String::from_utf8_lossy(&raw).replace('\u{1b}', "^");
                }
            }
            panic!("never saw {what}: {}", s.text((0, 0), (99, 60)));
        };
        println!("start: {}", until(&mut s, &mut to, ">"));
        to.write_all(b"echo 0123456789012345678901234567890123456789end\r").unwrap();
        println!("echo: {}", until(&mut s, &mut to, "9end\n"));
        s.resize(30, 12);
        _pty.resize(30, 12);
        println!("narrow: {}", until(&mut s, &mut to, "9end"));
        println!("{}", s.text((0, 0), (99, 60)));
        s.resize(60, 6);
        _pty.resize(60, 6);
        println!("wide: {}", until(&mut s, &mut to, "9end"));
        println!("{}", s.text((0, 0), (99, 60)));
        assert_eq!(_pty.busy(), None);
        to.write_all(b"exit 7\r").unwrap();
        assert_eq!(wait(process), 7);
    }
}
