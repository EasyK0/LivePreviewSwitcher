# LivePreviewSwitcher

[![Tests](https://github.com/EasyK0/LivePreviewSwitcher/actions/workflows/tests.yml/badge.svg)](https://github.com/EasyK0/LivePreviewSwitcher/actions/workflows/tests.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/EasyK0/LivePreviewSwitcher)](https://github.com/EasyK0/LivePreviewSwitcher/releases)

EVE Online is an online space game, and some players run several characters at the same time, each in its own game window. LivePreviewSwitcher is a small Windows program for them. It shows a live picture (thumbnail) of every game window and brings a window to the front with a click or a keyboard shortcut. On the thumbnails you can also see each character's **solar system**, **live DPS** (damage per second) and **alerts** from the game logs. It also has a **fleet manager**: kick, invite and arrange your characters in a fleet (a group of players in the game) with a click or a shortcut.

It is written in Rust: one small exe, nothing to install. It is based on **[EVE-X-Preview](https://github.com/g0nzo83/EVE-X-Preview)** v1.0.4 by **g0nzo83** (AutoHotkey, MIT). All credit for the original program and its design goes to its author.

![Four demo windows are switched one after the other; an orange border marks the thumbnail of the active one](docs/demo.gif)

*Recorded in December 2026 with the AutoHotkey version (1.x), before the program was rewritten in Rust. The windows are made up, not real game clients.*

## What it does

- **Live thumbnails** of all game windows, with the character name, solar system and DPS as text on them.
- **Switching** with a click, a hotkey per character or a hotkey per group. Windows that are not in use can be minimized.
- **Alerts** from the game logs, for example when a character is attacked: a text, a flashing border and a sound.
- **Fleet manager**: who is in the fleet, saved groups, and a designer for who sits where.
- **Profiles**, each with its own layout and settings, and a settings window with search, light and dark.

It does not play for you: one click or hotkey brings one window to the front, see [Fair play](#fair-play). The full list is under [All functions](#all-functions).

| Fleet | Layout designer | Settings |
| --- | --- | --- |
| ![Members of the fleet and running clients](docs/fleet.png) | ![Wings and squads with pilots](docs/layout.png) | ![Settings window](docs/settings.png) |

*Version 2.0, with made-up characters. Version 2.1 has more pages in the list on the left.*

## How it works

The program calls the Windows API directly and has no GUI framework; the settings window is drawn by its own code. The program itself uses two libraries: [`windows-sys`](https://crates.io/crates/windows-sys) for the API and [`serde_json`](https://crates.io/crates/serde_json) for the settings file.

- **Live pictures.** The program registers a thumbnail for each game window with DWM, the part of Windows that draws the desktop, and Windows draws the live picture into it. The program itself never copies the picture of the game. ([`src/app.rs`](src/app.rs))
- **Threads.** The main thread has the thumbnails, the settings window and the switching. Windows waits for a keyboard hook before it passes a key on, so the hook runs on a thread of its own with a very high priority: it decides, sends a message to the main thread and returns. A busy window of the program therefore does not delay typing. Reading the game logs and talking to the game's servers have their own threads too. ([`src/hook.rs`](src/hook.rs), [`src/main.rs`](src/main.rs), [`src/fleet.rs`](src/fleet.rs))
- **Hotkeys.** `Engine` is a state machine that makes no Windows calls. It gets one key event at a time and answers two questions: must this key be kept from other programs, and which hotkey goes off? It remembers which keys are down and what they have set off, which covers key repeat, lost releases and combinations of two keys. Tests feed it made-up events. ([`src/hotkeys.rs`](src/hotkeys.rs))
- **Bringing a window to the front.** Windows lets a program do this only right after input, so the program presses a key that exists on no keyboard, gets it back as its own hotkey and then switches. After that it checks with a timer that the window really came to the front, and tries again if it did not. (`activate`, `own_key` and `ensure` in [`src/app.rs`](src/app.rs))
- **Login for the fleet manager.** OAuth 2.0 in the browser with PKCE, because a program on the user's PC cannot keep a secret. The answer comes back to `127.0.0.1` and counts only with the random `state` of a login that was started here. Windows encrypts the saved login (DPAPI). ([`src/fleet.rs`](src/fleet.rs), [`src/net.rs`](src/net.rs))
- **Saving.** A settings file is written to a temporary file, flushed to the disk and then moved over the old one, and the last version is kept as `.bak`. A crash does not leave half a file, and a damaged file is kept under another name. (`replace_file` in [`src/settings.rs`](src/settings.rs))
- **Testing.** The fleet code gets its HTTP function, the list of running clients and the clock from outside, so the unit tests use a made-up game server and a made-up time. The end-to-end tests start the real program with [made-up game windows](examples/fake_client.rs) and a [made-up game server](tests/fleet_server.py) and use it like a player. Version 2.1.0 has 117 unit tests and 246 end-to-end tests. See [Tests](#tests).

## Download

Get `EVE-X-Preview.exe` from the [latest release](https://github.com/EasyK0/LivePreviewSwitcher/releases/latest) and run it; no install is needed. The settings file is created next to the exe, so put the exe in a folder of its own. The settings window opens at the first start; later, double-click the tray icon near the clock (Windows may hide it behind the small arrow there). The exe is not code-signed, so Windows SmartScreen may warn the first time: choose "More info", then "Run anyway".

### Requirements

Windows 10 or 11, 64-bit. If EVE runs as administrator, start this program as administrator too; otherwise Windows keeps your hotkeys from it while a client is active.

## All functions

A "client" is one running game window, an "NPC" an opponent that the game controls, and "DPS" is damage per second.

- **Live thumbnails** with the character name, the current **solar system** (from the Local chat logs) and the **DPS** (from the combat logs). The text is white and sized to fit the thumbnail, or in the font, size and colour you choose.
- **Switching** with a click, a hotkey per character or a hotkey per group.
- **Alerts** from the game logs: attacked by a player or an NPC, faction, officer and capital NPCs, warp disrupted, decloaked, gate jump, fleet invitation, asteroid depleted, mining hold full, out of ammo, jammed, capacitor empty and more. Each one can show a text, flash the border and play a sound (WAV or MP3).
- **DPS** in both directions, with an estimate of the incoming damage types.
- **More hotkeys**: previous client, every logged-in character, login screens, first of a group, hide or pause the thumbnails, click through them, close clients.
- **Quick Group**: pick characters with the mouse while playing, or leave one out of all groups for a while.
- **Extras**, all of them off until you turn them on in the settings:
  - Figures on the thumbnails: ISK per hour from bounties, units mined per hour and how much was lost, session time, CPU and memory of the client. On a strip at the bottom or as lines in the picture.
  - A client list: one line for each client with its solar system, figures and running alert. A click switches to it. It can also take the place of the thumbnails.
  - An alert history with the time and the character. A click switches to that client.
  - The thumbnail under the mouse is shown larger.
  - Alerts read aloud with the voice of Windows.
  - Shortcuts to the client with the newest alert and to minimize all clients or one group.
- **Mouse actions** you choose yourself, automatic placement of new thumbnails, a color for each solar system, own or random names on the thumbnails.
- **Other programs** (Discord, a browser) with a thumbnail, hotkeys and groups.
- **Profiles** that can share parts of their settings and have their own hotkey.
- A **fleet manager**, see below.
- A **settings window** with search, light and dark, where changes count after "Apply".

Started with `--diag`, it writes a diagnostic log (`EVE-X-diag.log`, next to the exe).

### Fleet

For players who lead a fleet of their own characters. It does what [PochvenFleetMaker](https://github.com/EasyK0/PochvenFleetMaker) does, inside the settings window and in the same program as the thumbnails:

- **Members**: who is in the fleet, with ship and system, and which running clients are not. Kick or invite one, several or everybody.
- **Groups**: saved sets of pilots, for example the ones who leave before a payout. Shortcuts kick the group and invite it back.
- **Layouts**: who sits in which wing and squad. Drag the pilots into their seats, or save a fleet as it is. Pilots are invited straight into their seat, and the ones who are there already are moved.
- **History** of everybody the program has seen in your fleets.
- **Shortcuts**, as soon as a character is logged in: Ctrl+Alt+F8 kick the group, F9 invite back, F10 invite all, F11 arrange the fleet. You can change them.
- **Buttons on the screen** for the same four things, if you turn them on (page "Characters and shortcuts", switch "On screen"). They stay in front of the game, never take the focus from it and are the same in all profiles. Put them in a row, in a column, two by two or each at its own place, and move them with the right mouse button ("Lock positions and sizes" holds them too). "Kick" asks for a second click.

  ![The fleet buttons in a row, in a column, two by two and each at its own place](docs/buttons.png)

To start, open the settings, choose "Members" and log in the character that leads the fleet. The login opens the EVE website in your browser; it shows the application name PochvenFleetMaker, because both programs use the same registration. The other characters need no login. If you use PochvenFleetMaker on this PC, one button takes over its logins, groups and layouts. Use only one of the two programs at a time.

The game sets some limits: only the fleet boss can invite and kick, every invited pilot has to press "Accept" in the game, and a character that charges for contact (CSPA charge) cannot be invited this way.

### Live DPS from combat logs

The program reads every character's `Documents\EVE\logs\Gamelogs` file while the game writes it and shows the average damage of the last 10 seconds. The number of seconds, incoming damage and the smallest value to show are settings.

DPS, alerts and the figures from the logs understand the log lines of the English game client only, and the solar system is only tested with it. The program looks only for what you have turned on; when nothing needs the combat logs, it does not open them.

## Fair play

Like the original, this tool **does not play for you**. There is no key or mouse broadcasting and no automation: one click or hotkey brings one client to the front, which is how EVE window-preview tools are expected to work.

Windows only lets a program change the active window right after input. For that the program presses a key that exists on no keyboard (code E8) and catches it itself. Windows may pass the release of this key to the active window; it has no meaning there. If you use a Ctrl, Alt, Shift or Windows key by itself as a shortcut, the program also sends the release of that key and catches it itself. Nothing else is ever sent as a key or mouse click.

The fleet manager uses only the official interface CCP offers for such programs (ESI). It does nothing by itself: every invite, kick and move follows a click or a shortcut of yours, and accepting an invite stays a click in the game.

The program reads only the game's own log files, its settings file and the file of the fleet manager (on the first start also older ones, if you choose them). It also reads the sound files you choose, how much computing time and memory the clients use (if you want to see it), the names and window titles of the open programs (to find the ones you list), whether Windows is set to light or dark and, for the button that takes over its data, the file of PochvenFleetMaker. It does not write to the registry, and the only program it opens is your browser, for the login of the fleet manager. The program only writes its settings file `EVE-X-Preview.json` with its backups, the file of the fleet manager `EVE-X-Preview-Fleet.json` (a damaged one is kept under another name) and, if you ask for it, the diagnostic log.

The program uses the internet only for the fleet manager and only after you have logged in a character for it. Then it talks to the two official servers of EVE Online (`login.eveonline.com` and `esi.evetech.net`) and to nobody else. It asks for two rights: to read your fleet and to change it. Your password never reaches the program, and the saved login is encrypted by Windows for your account on this PC. Without a login there is no network traffic at all, also no update check.

## Coming from an older version

### Keep your settings from an older version

Your profiles, hotkeys, colours and thumbnail positions are in the file `EVE-X-Preview.json` next to the old exe. It works with the new version as it is, whether it comes from High, Systems, Ultimate or the original EVE-X-Preview.

1. Close the old program (right-click its tray icon, Exit).
2. Do one of these:
   - put the new exe into the folder of the old one, or
   - start the new exe anywhere, answer **Yes** when it asks about the settings of an older version, and choose the old `EVE-X-Preview.json`. The file is copied, together with `EVE-X-Preview-Fleet.json` (the groups, layouts and logins of the fleet) if there is one; the old ones stay as they are. If the settings use folders or sounds on another computer, you are asked whether you want them: say yes only if you know that computer.
3. Change your shortcuts and autostart entries to `EVE-X-Preview.exe` and delete the old exe. High, Systems and Ultimate had other file names, so an old shortcut still starts the old program, and the two must not run at the same time.

Files of the [EVE-X-Preview by khivus](https://github.com/khivus/EVE-X-Preview) (settings version 1 to 3) work too. Settings that belong to a whole profile there but to the whole program here (thumbnail snapping, start position, delay before minimizing, "Suspend Hotkeys", the background color, the smallest size and when switching shortcuts work) are taken from the profile that was active. The file as it was is kept as `EVE-X-Preview.json.original`.

All settings are taken over except the ones for things this program does not have: colour themes, update check, switch counter, debug tooltips and the number of attempts to activate a window.

To move to another PC, copy `EVE-X-Preview.json` next to the exe there, while the program is closed. `EVE-X-Preview-Fleet.json` (groups, layouts and history of the fleet) can be copied too, but the characters have to log in again on the new PC.

### High, Systems and Ultimate

Up to version 1.5.2 there were three AutoHotkey builds. Version 2 replaces them and does everything they did. Their scripts are in [`legacy/`](legacy), their exes in the [older releases](https://github.com/EasyK0/LivePreviewSwitcher/releases/tag/v1.5.2); they get no more changes.

| Thumbnails in the AutoHotkey version | Switching |
| --- | --- |
| ![Thumbnails over the desktop](docs/thumbnails.png) | ![Active-client border moved to another client](docs/switching.png) |

## Repository layout

| Path | Contents |
|---|---|
| `src/` | The program |
| `assets/` | Icons and the Windows manifest |
| `examples/fake_client.rs` | A made-up game window for the tests |
| `tests/` | End-to-end tests: use the program like a player, with made-up game windows and a made-up game server for the fleet |
| `tools/` | Switching speed test, load generator for combat logs, process monitor |
| `legacy/` | The AutoHotkey version (up to 1.5.2) with its build script and tests, and the [original script](legacy/upstream) |

## Building

Requires [Rust](https://rustup.rs) 1.88 or newer. This builds `dist\EVE-X-Preview.exe`:

```
powershell -ExecutionPolicy Bypass -File build.ps1
```

## Tests

GitHub Actions runs the unit tests and the linter and builds the exe for each push to main and each pull request (`.github/workflows/tests.yml`). The end-to-end test runs there when it is started by hand (Actions > Tests > Run workflow).

- **Unit tests:** `cargo test`. Settings files, hotkey syntax and behaviour, log reading, DPS, alerts and the fleet.
- **End-to-end test:** `cargo build`, `cargo build --example fake_client`, `python tests\e2e_all.py`. Starts the program with made-up game windows and clicks, drags, types and opens every settings page. Takes over the screen for about 25 minutes; `-k <name>` runs only the tests with this name, `-part 0/4` a quarter of them.
- **Load test** (in PowerShell): `.\tools\loadgen.ps1 -Chars 14 -Names <client names>` writes combat logs for a running preview and removes them afterwards. Meanwhile, `.\tools\monitor.ps1 -ProcId <pid>` logs CPU, memory, handles and hung or error windows.
- **Switching test** (in PowerShell, needs AutoHotkey v2): with the EVE clients of a profile running, `.\tools\rapid.ps1 -Exes <exe>,<exe> -Labels <name>,<name> -Config <path to EVE-X-Preview.json> -PreviewProfile <profile>` clicks 60 random thumbnails at 166 ms and 100 ms intervals and measures how long until the client is in front and its border is visible.

### Switching speed (early build of 2026-12-22)

These numbers are from the first Rust builds, two days before 2.0.0. The fleet manager, the alerts and the sounds did not exist yet, and the program had about a quarter of the code it has now. The released versions 2.x have not been measured.

Measured on 14 made-up windows, 100 switches per interval and version, no switch missed. Time from the thumbnail click, median / slowest in ms. With real game clients the times are longer, because the game itself needs time.

| Version | Interval | Client in front | Border visible |
|---|---|---|---|
| 1.5.2 (AutoHotkey) | 166 ms | 9 / 23 | 32 / 58 |
| Early Rust build | 166 ms | 11 / 19 | 26 / 47 |
| 1.5.2 (AutoHotkey) | 100 ms | 8 / 20 | 32 / 47 |
| Early Rust build | 100 ms | 10 / 20 | 25 / 38 |

In that build switching itself was as fast as in 1.5.2, and the border followed a little sooner. Private memory was 2.2 MB instead of 5.7 MB.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security problems: [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE), like the original. The lists of NPC names and damage types come from the [EVE-X-Preview by khivus](https://github.com/khivus/EVE-X-Preview) (MIT), made from [EVE Ref](https://docs.everef.net/datasets/reference-data) data. EVE Online is a trademark of CCP hf. This project is not affiliated with or endorsed by CCP.
