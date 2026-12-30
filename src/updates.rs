//! Updates of Script itself, in the menu. The work is done by the `update`
//! library in the "common" repository.

use crate::{App, Cmd};
use std::path::PathBuf;
use update::{News, State, Updates};

/// The public half of the key that signs releases. Only someone with the secret
/// half can make an update that is accepted.
const KEY: &str = "cbbb9a12a8fb7535948c70bd012d61c5e516c5e086fec77a133b096f8d12b0615688ca20a6a281230ae30f105d425ee33c0d78ec54dc16d0919eb4f033e2d68b";
/// release.ps1 looks for this in the finished program.
const VERSION: &str = concat!("Version ", env!("CARGO_PKG_VERSION"));

pub fn new(folder: PathBuf) -> Updates {
    let app = update::App { name: "script".into(), version: env!("CARGO_PKG_VERSION").into(), site: "https://github.com/Exe-Nihilo/Script".into(), key: KEY.into() };
    Updates::new(app, folder)
}

impl App {
    pub fn poll_updates(&mut self) {
        let Some(n) = self.updates.poll() else { return };
        self.say(match n {
            News::Found(v) => format!("Script {v} is there. The menu installs it"),
            News::Newest => "This is the newest version".into(),
            News::Installed(v) => format!("Script {v} is installed. New windows use it"),
            News::Failed(e) => e,
        });
    }

    /// For the menu; nothing in a Script that was built here.
    pub fn update_items(&self) -> Vec<(&'static str, String, &'static str, Cmd)> {
        if !self.updates.possible() {
            return vec![];
        }
        let now = match &self.updates.state {
            State::None => "Look for updates".into(),
            State::Looking => "Looking for updates...".into(),
            State::Found(r) => format!("Update to {}", r.version),
            State::Installing(r) => format!("Installing {}...", r.version),
            State::Installed(v) => format!("{v} is in new windows"),
        };
        vec![("\u{E896}", now, VERSION, Cmd::Update), ("\u{E787}", "Look once a day".into(), if self.set.look_for_updates { "on" } else { "off" }, Cmd::LookDaily)]
    }

    pub fn update(&mut self) {
        match self.updates.state {
            State::None => {
                self.say("Looking for updates...");
                self.updates.look(true);
            }
            State::Found(_) => {
                self.say("Downloading the update...");
                self.updates.install();
            }
            _ => {}
        }
    }
}
