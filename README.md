# LivePreviewSwitcher

[![Tests](https://github.com/EasyK0/LivePreviewSwitcher/actions/workflows/tests.yml/badge.svg)](https://github.com/EasyK0/LivePreviewSwitcher/actions/workflows/tests.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/EasyK0/LivePreviewSwitcher)](https://github.com/EasyK0/LivePreviewSwitcher/releases)

EVE Online is an online space game, and some players run several characters at the same time, each in its own game window. LivePreviewSwitcher is a small Windows program for them. It shows a live picture (thumbnail) of every game window and brings a window to the front with a click or a keyboard shortcut.

It is written in Rust and is one exe without an installer. It is based on [EVE-X-Preview](https://github.com/g0nzo83/EVE-X-Preview) v1.0.4 by g0nzo83 (AutoHotkey, MIT). All credit for the original program and its design goes to its author.

![Four demo windows are switched one after the other; an orange border marks the thumbnail of the active one](docs/demo.gif)

*The windows are made up, not real game clients.*

## What it does

A "client" is one running game window, an "NPC" an opponent that the game controls, and "DPS" is damage per second.

- Thumbnails show the character name, the solar system and the DPS as text on the live picture. Fonts, colours, places, labels and mouse actions can be changed.
- Switching works with a click, a hotkey per character or a hotkey per group. A Quick Group is picked with the mouse while playing. Clients that are not in use can be minimized.
- Alerts come from the game logs, for example when a character is attacked, is jammed or has a full mining hold. Each one can show a text, flash the border and play a sound, and they can be read aloud.
- Optional extras, off at first: figures such as ISK (the game's money) per hour, CPU and memory on the thumbnails, a client list, an alert history and a larger picture under the mouse.
- Other programs, such as Discord or a browser, can have a thumbnail and hotkeys too.
- Profiles have their own layout and settings and can share parts of them.

DPS, alerts and the figures from the logs understand the log lines of the English game client only, and the solar system is only tested with it.

### Fleet manager

A fleet is a group of players in the game. The fleet pages are for players who lead a fleet of their own characters. They show who is in the fleet and which running clients are not, and kick or invite one, several or all of them. Groups and layouts (who sits in which wing and squad) can be saved and used again with a shortcut or with buttons on the screen.

| Fleet | Layout designer | Settings |
| --- | --- | --- |
| ![Members of the fleet and running clients](docs/fleet.png) | ![Wings and squads with pilots](docs/layout.png) | ![Settings window](docs/settings.png) |

*The characters are made up.*

![The fleet buttons in a row, in a column, two by two and each at its own place](docs/buttons.png)

To start, open the settings, choose "Members" and log in the character that leads the fleet; the others need no login. The login opens the EVE website in your browser. It shows the application name PochvenFleetMaker, because this program uses the same registration as [PochvenFleetMaker](https://github.com/EasyK0/PochvenFleetMaker), a separate program for the same job. One button takes over its logins, groups and layouts. Use only one of the two programs at a time.

Once a character is logged in, these shortcuts work, also in other programs: Ctrl+Alt+F8 kicks the chosen group, Ctrl+Alt+F9 invites it back, Ctrl+Alt+F10 invites all and Ctrl+Alt+F11 arranges the fleet. You can change them on the page "Characters and shortcuts".

The game sets some limits: only the fleet boss can invite and kick, every invited pilot has to press "Accept" in the game, and a character that charges for contact (CSPA charge) cannot be invited this way.

## Fair play

The program does not play for you. There is no key or mouse broadcasting and no automation: one click or hotkey brings one client to the front, and every invite, kick and move in the fleet follows a click or a shortcut of yours.

It uses the internet only for the fleet manager, only after you have logged in a character for it, and only to reach the official servers of EVE Online. There is no update check. Your password never reaches the program. [SECURITY.md](SECURITY.md) lists everything it reads, writes and sends.

## Install

You need Windows 10 or 11, 64-bit. Get `EVE-X-Preview.exe` from the [latest release](https://github.com/EasyK0/LivePreviewSwitcher/releases/latest), put it in a folder of its own and run it. The settings file is created next to the exe. The settings window opens at the first start; later, double-click the tray icon near the clock.

The exe is not code-signed, so Windows SmartScreen may warn the first time: choose "More info", then "Run anyway". Releases after 2.1.0 have a `SHA256SUMS.txt` with the checksum of the exe; `Get-FileHash EVE-X-Preview.exe` in PowerShell shows the one of your download. If EVE runs as administrator, start this program as administrator too; otherwise Windows keeps your hotkeys from it while a client is active.

If you used the AutoHotkey version, the original or the EVE-X-Preview by khivus, your settings can be kept: see [Coming from an older version](docs/upgrading.md). Close the old program first, the two must not run at the same time.

Started with `--diag`, the program writes a diagnostic log (`EVE-X-diag.log`) next to the exe.

## How it works

The program calls the Windows API directly through [`windows-sys`](https://crates.io/crates/windows-sys) and draws its settings window itself. The only other library is [`serde_json`](https://crates.io/crates/serde_json), for the settings file.

The live pictures are drawn by DWM, the part of Windows that draws the desktop; the program only registers a thumbnail for each window and never copies the picture of the game ([`src/app.rs`](src/app.rs)).

Windows waits for a keyboard hook before it passes a key on. The hook therefore has a thread of its own with a very high priority, so a busy window of the program does not delay typing ([`src/hook.rs`](src/hook.rs)). Which hotkey goes off is decided by a state machine without Windows calls, which the tests feed with made-up key events ([`src/hotkeys.rs`](src/hotkeys.rs)).

Windows lets a program change the active window only right after input. The program presses a key that exists on no keyboard, gets it back as its own hotkey and then switches. A timer checks that the window really came to the front and tries again if it did not (`activate`, `own_key` and `ensure` in [`src/app.rs`](src/app.rs)).

The fleet manager logs in with OAuth 2.0 and PKCE in the browser, and Windows encrypts the saved login ([`src/fleet.rs`](src/fleet.rs), [`src/net.rs`](src/net.rs)). Settings files are written to a temporary file first and then moved over the old one, so a crash does not leave half a file (`replace_file` in [`src/settings.rs`](src/settings.rs)).

The AutoHotkey version (up to 1.5.2) is kept in [`legacy/`](legacy).

## Build and test

You need [Rust](https://rustup.rs) 1.88 or newer. This builds `dist\EVE-X-Preview.exe`:

```
powershell -ExecutionPolicy Bypass -File build.ps1
```

The unit tests and the linter also run on GitHub for each push to main and each pull request:

```
cargo test
cargo clippy --all-targets -- -D warnings
```

The end-to-end tests need Python. They start the program with made-up game windows and a made-up game server and use it like a player. They take over the screen, mouse and keyboard for about 25 minutes, so close the game first. `-k <name>` runs only the tests with this name, `-part 0/4` a quarter of them. On GitHub they run only when started by hand (Actions > Tests > Run workflow).

```
cargo build
cargo build --example fake_client
python tests\e2e_all.py
```

`tools/` has scripts for measurements (PowerShell). `loadgen.ps1` writes combat logs for a running preview and removes them afterwards, `monitor.ps1 -ProcId <pid>` logs CPU, memory and hung windows, and `rapid.ps1` clicks random thumbnails and measures how long a switch takes; it needs AutoHotkey v2 and running EVE clients.

Contributions are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md). Security problems: [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE), like the original. The lists of NPC names and damage types come from the [EVE-X-Preview by khivus](https://github.com/khivus/EVE-X-Preview) (MIT), made from [EVE Ref](https://docs.everef.net/datasets/reference-data) data. EVE Online is a trademark of CCP hf. This project is not affiliated with or endorsed by CCP.
