# Script

A small themed terminal for Windows, with little on the screen but text. Written in Rust without any third-party libraries.

    .\build.ps1                         build, also while Script is open
    target\release\script.exe [folder]    run it

The drawing, the glass, the menus and the theme come from libraries in the
`common` repository (`kit`, `theme` and `icon`), so that has to be in a folder next
to this one:

    Repos\common
    Repos\Script

It runs without the Sanctum shell. With it, it is in the menu, has a key, and
uses the default apps chosen there.

## Use

Opens from the menu, with Win+Shift+Enter (see Keybinds), or from a folder in
Satchel. There is only text and a thin strip: the menu, the window buttons and
the + for a new tab appear when the mouse is up there. Tabs show once there are
two. A right click opens the menu, and on the + it asks which shell.

    Ctrl+C               copy when something is selected, otherwise stop
    Ctrl+V               paste; several lines ask first where each would run
    Shift+PgUp, PgDn     scroll; Ctrl+Shift+Home and End go all the way
    Ctrl+Shift+T, W      new tab in the same folder, close tab; Ctrl+Tab switches
    Ctrl and the wheel   text size; Ctrl+0 is the theme's own
    Ctrl+click           open a web address
    double, triple click pick a word, a line; Shift keeps the mouse from programs
                         that use it themselves

All colours are the theme's and change with it, also in what was printed
before. PowerShell gets a prompt with folder, git branch and the time a slow
command took, coloured typing and coloured file lists. That happens only inside
Script; your profile isn't touched, and a prompt of your own is kept. Output
that has no colours of its own gets some for errors, warnings, numbers, paths,
addresses and quotes ("Colour plain text" in the menu).

Settings are in `~/.config/script/config.json`: `shell` (powershell, pwsh, cmd,
bash or wsl), `zoom`, `colour_plain_text`, `look_for_updates`. Not there yet: searching the output,
split views, and pictures. Lines and blocks are drawn by Script itself, so
frames have no gaps; the console behind it is the one built into Windows.

## Updates

Once a day, when it starts, Script looks for a newer release on GitHub and says so.
"Update to ..." in the menu downloads it, checks its signature and puts it in place;
open windows go on, and new ones are the new version. "Look once a day" in the menu
(`look_for_updates`) turns the looking off. A Script built from source is left alone
and doesn't have these lines in its menu.

To make a release:

1. Raise the version in `Cargo.toml`, commit it, and push it with a tag of the same
   version: `git tag v0.2.0`, then `git push origin master v0.2.0`.
2. GitHub tests and builds it and makes a draft under Releases. Download
   `script.exe` from there.
3. `.\release.ps1 <the download>` signs it and writes `update.txt` next to it.
4. Add `update.txt` to the draft and publish it.

## Tests

    cargo test
