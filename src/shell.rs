//! The shells on this computer, and the settings.

use std::path::PathBuf;
use theme::json::Json;

const START: &str = include_str!("powershell.ps1");
const FILES: &str = include_str!("files.ps1xml");

#[derive(Clone, Debug, PartialEq)]
pub struct Shell {
    /// Its name in the settings, and on screen.
    pub id: &'static str,
    pub name: &'static str,
    pub command: String,
}

fn on_path(exe: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(exe)).find(|p| p.is_file())
}

pub fn all() -> Vec<Shell> {
    let mut v = vec![];
    let mut add = |id, name, command: String| v.push(Shell { id, name, command });
    let start = "-NoLogo -NoExit -Command \". ([ScriptBlock]::Create($env:SCRIPT_START))\"";
    if let Some(p) = on_path("pwsh.exe") {
        add("pwsh", "PowerShell 7", format!("\"{}\" {start}", p.display()));
    }
    add("powershell", "PowerShell", format!("powershell.exe {start}"));
    add("cmd", "Command Prompt", "cmd.exe /k prompt $E]9;9;$P$E\\$E[94m$P$E[0m $E[1;95m$G$E[0m ".into());
    // Git's own bash, next to wherever git is.
    if let Some(b) = on_path("git.exe").and_then(|g| g.ancestors().skip(2).take(3).map(|d| d.join("bin\\bash.exe")).find(|b| b.is_file() && b.with_file_name("..\\git-bash.exe").exists())) {
        add("bash", "Git Bash", format!("\"{}\" --login -i", b.display()));
    }
    if kit::win::reg_get("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss", "DefaultDistribution").is_some() {
        add("wsl", "Linux", "wsl.exe".into());
    }
    v
}

/// What the shells find in their environment. Before any thread starts.
pub fn prepare() {
    let files = folder().join("files.ps1xml");
    let _ = theme::write(&files, FILES);
    // SAFETY: called first thing in `main`, on the only thread.
    unsafe {
        std::env::set_var("SCRIPT_START", START);
        std::env::set_var("SCRIPT_FILES", &files);
        std::env::set_var("COLORTERM", "truecolor");
        std::env::set_var("TERM_PROGRAM", "Script");
        // Tells the terminal the folder, so a new tab can open there.
        std::env::set_var("PROMPT_COMMAND", "printf '\\033]9;9;%s\\033\\\\' \"$(pwd -W 2>/dev/null)\"");
        // Left by the terminal this one was started from.
        for k in ["WT_SESSION", "WT_PROFILE_ID", "TERM", "NO_COLOR"] {
            std::env::remove_var(k);
        }
    }
}

pub fn folder() -> PathBuf {
    std::env::var_os("SCRIPT_CONFIG").map(PathBuf::from).unwrap_or_else(|| theme::home().join(".config").join("script"))
}
pub fn settings_file() -> PathBuf {
    folder().join("config.json")
}

pub struct Settings {
    pub shell: String,
    /// Added to the font size of the theme.
    pub zoom: i32,
    /// Colours text that comes without any.
    pub colour_plain: bool,
    /// Once a day, at the start.
    pub look_for_updates: bool,
}

impl Settings {
    pub fn load() -> Self {
        let j = std::fs::read_to_string(settings_file()).ok().and_then(|s| Json::parse(s.trim_start_matches('\u{feff}'))).unwrap_or_default();
        Self {
            shell: j.get("shell").str().unwrap_or("powershell").to_owned(),
            zoom: j.get("zoom").float().unwrap_or(0.0).clamp(-8.0, 40.0) as i32,
            colour_plain: j.get("colour_plain_text").bool().unwrap_or(true),
            look_for_updates: j.get("look_for_updates").bool().unwrap_or(true),
        }
    }
    pub fn save(&self) {
        let mut j = std::fs::read_to_string(settings_file()).ok().and_then(|s| Json::parse(s.trim_start_matches('\u{feff}'))).unwrap_or_default();
        j.set(&["shell"], self.shell.as_str().into());
        j.set(&["zoom"], (self.zoom as f64).into());
        j.set(&["colour_plain_text"], self.colour_plain.into());
        j.set(&["look_for_updates"], self.look_for_updates.into());
        let _ = theme::write(&settings_file(), &j.pretty());
    }
}

/// Where to start: the given folder, else where it was started from.
pub fn start_dir(arg: Option<&str>) -> PathBuf {
    if let Some(p) = arg.map(|a| PathBuf::from(a.trim_matches('"'))).and_then(|p| std::path::absolute(p).ok()) {
        if p.is_dir() {
            return p;
        }
        if let Some(d) = p.parent().filter(|_| p.is_file()) {
            return d.to_owned();
        }
    }
    let own = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_owned()));
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
    // Nor in the folder of the program that started this one.
    std::env::current_dir().ok().filter(|d| !d.to_string_lossy().to_lowercase().starts_with(&windows) && Some(d) != own.as_ref() && !d.ends_with("target\\release")).unwrap_or_else(theme::home)
}

#[cfg(test)]
mod tests {
    #[test]
    fn has_the_shells_every_windows_has() {
        let v = super::all();
        println!("{v:?}");
        assert!(["powershell", "cmd"].iter().all(|id| v.iter().any(|s| s.id == *id)));
        // Longer values don't fit in the environment.
        assert!(super::START.len() < 30_000);
    }
}
