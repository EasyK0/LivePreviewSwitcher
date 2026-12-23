# LivePreviewSwitcher

[![Tests](https://github.com/EasyK0/LivePreviewSwitcher/actions/workflows/tests.yml/badge.svg)](https://github.com/EasyK0/LivePreviewSwitcher/actions/workflows/tests.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Release](https://img.shields.io/github/v/release/EasyK0/LivePreviewSwitcher)](https://github.com/EasyK0/LivePreviewSwitcher/releases)

A small Windows program for playing EVE Online with several clients. It shows a live thumbnail of every game client (through Windows DWM), switches clients with a click or a hotkey, minimizes inactive clients and keeps a layout per profile. On the thumbnails you can also see each character's **solar system** and **live DPS**.

Since version 2.0 it is written in Rust: one exe of about 750 KB, nothing to install. It is based on **[EVE-X-Preview](https://github.com/g0nzo83/EVE-X-Preview)** v1.0.4 by **g0nzo83** (AutoHotkey, MIT). All credit for the original program and its design goes to its author.

## Download

Get `EVE-X-Preview-Ultimate.exe` (or New / High / Systems, see the table below) from the [latest release](https://github.com/EasyK0/LivePreviewSwitcher/releases/latest) and run it; no install is needed. The settings file is created next to the exe, so put the exe in a folder of its own. The exes are not code-signed, so Windows SmartScreen may warn the first time: choose "More info", then "Run anyway".

### Keep your settings from an older version

Your profiles, hotkeys, colours and thumbnail positions are in the file `EVE-X-Preview.json` next to the old exe. It works with the new version as it is, also when it comes from the original EVE-X-Preview.

1. Close the old program (right-click its tray icon, Exit).
2. Do one of these:
   - put the new exe into the folder of the old one, or
   - start the new exe anywhere, answer **Yes** when it asks about the settings of an older version, and choose the old `EVE-X-Preview.json`. The file is copied; the old one stays as it is.

Files of the [EVE-X-Preview by khivus](https://github.com/khivus/EVE-X-Preview) (settings version 1 to 3) work too. Settings that belong to a whole profile there but to the whole program here (thumbnail snapping, start position, delay before minimizing, "Suspend Hotkeys") are taken from the profile that was active. The file as it was is kept as `EVE-X-Preview.json.original`.

- **New** takes over all settings except the ones for things it does not have: colour themes, update check, switch counter, debug tooltips and the number of attempts to activate a window.
- **High, Systems and Ultimate** take over profiles, character and group hotkeys, thumbnail and client positions, colours and text settings. They do not have the login screen hotkey, mouse actions, sounds, alerts and hotkeys for other programs. For these, choose the `.original` file in New.

To move to another PC, copy `EVE-X-Preview.json` next to the exe there.

## Screenshots

Screenshots use made-up demo windows, not real game clients.

![Switching between clients](docs/demo.gif)

| Thumbnails | Switching | Settings |
| --- | --- | --- |
| ![Thumbnails over the desktop](docs/thumbnails.png) | ![Active-client border moved to another client](docs/switching.png) | ![Settings window](docs/settings.png) |

## Variants

| Variant | What it shows |
|---|---|
| **High** | Thumbnails with the character name, in your font, size and colour |
| **Systems** | Also the character's current solar system, read from the Local chat logs |
| **Ultimate** | Also live DPS per character, read from the combat logs |
| **New** | Everything in Ultimate and the functions of the EVE-X-Preview by khivus, with a new settings window |

In High, Systems and Ultimate everything else is the same. In Systems and Ultimate the text is always white and sized to fit the thumbnail; in New you choose. Started with `--diag`, each of them writes a diagnostic log (`EVE-X-diag.log`, next to the exe).

### New

New is for players who come from the EVE-X-Preview by khivus or want more than thumbnails and hotkeys. It adds:

- **Alerts** from the game logs: attacked by a player, an NPC or a capital ship, warp disrupted, decloaked, gate jump, fleet invite, mining stopped and more. Each one can show a text, flash the border and play a sound (WAV or MP3).
- **DPS** in both directions, with an estimate of the incoming damage types.
- **More hotkeys**: previous client, every logged-in character, login screens, first of a group, hide or pause the thumbnails, click through them, close clients.
- **Quick Group**: pick characters with the mouse while playing, or leave one out of all groups for a while.
- **Mouse actions** you choose yourself, automatic placement of new thumbnails, a color for each solar system, own or random names on the thumbnails.
- **Other programs** (Discord, a browser) with a thumbnail, hotkeys and groups.
- **Profiles** that can share parts of their settings and have their own hotkey.
- A **settings window** with search, light and dark, where changes count after "Apply".

### Live DPS from combat logs

The DPS counter tails every character's `Documents\EVE\logs\Gamelogs` file and averages outgoing damage over the current fight. A gap of more than 20 s starts a new fight, and the overlay hides when the fight ends. It handles the awkward parts of tailing a live log: half-written lines, hits logged out of order, several weapon groups landing in the same second, incoming damage and misses (ignored), and skipping old history at startup. Each of these is covered by a test.

DPS and alerts understand the log lines of the English game client only.

## Fair play

Like the original, this tool **does not play for you**. There is no key or mouse broadcasting and no automation: one click or hotkey brings one client to the front, which is how EVE window-preview tools are expected to work.

Windows only lets a program change the active window right after input. For that the program presses a key that exists on no keyboard (code E8) and catches it itself. Windows may pass the release of this key to the active window; it has no meaning there. Nothing else is ever sent as a key or mouse click.

The program reads only the game's own log files and its settings file (on the first start also an older one, if you choose one). New also reads the sound files you choose, the window titles of the other programs you list, and whether Windows is set to light or dark. No variant uses the network, writes to the registry or starts other programs. The program only writes its settings file `EVE-X-Preview.json` with its backups (plus the diagnostic log, if you ask for one).

## Repository layout

| Path | Contents |
|---|---|
| `src/` | The program |
| `assets/` | Icons and the Windows manifest |
| `examples/fake_client.rs` | A made-up game window for the tests |
| `tests/e2e.py`, `tests/e2e_new.py` | End-to-end tests: use the program like a player, with made-up game windows. The second one is for New |
| `tools/` | Switching speed test, load generator for combat logs, process monitor |
| `legacy/` | The AutoHotkey version (up to 1.5.2) with its build script and tests, and the [original script](legacy/upstream) |

## Building

Requires [Rust](https://rustup.rs) 1.88 or newer. This builds all four variants into `dist\`:

```
powershell -ExecutionPolicy Bypass -File build.ps1
```

One variant only: add its name, for example `High`. The variants are the same code with Cargo features: `systems`, `dps` and `new`.

## Tests

GitHub Actions runs the unit tests and the linter and builds all variants for each push to main and each pull request (`.github/workflows/tests.yml`).

- **Unit tests:** `cargo test`. Settings files, hotkey syntax and behaviour, log reading, DPS counter (13 cases and a recorded fight).
- **End-to-end test:** `cargo build`, `cargo build --example fake_client`, `python tests\e2e.py`. Starts the program with made-up game windows and clicks, drags, types and opens every settings page. Takes over the screen for about a minute. For New: `cargo build --features new --target-dir target/new` and `python tests\e2e_new.py`.
- **Load test** (in PowerShell): `.\tools\loadgen.ps1 -Chars 14 -Names <client names>` writes combat logs for a running preview and removes them afterwards. Meanwhile, `.\tools\monitor.ps1 -ProcId <pid>` logs CPU, memory, handles and hung or error windows.
- **Switching test** (in PowerShell, needs AutoHotkey v2): with the EVE clients of a profile running, `.\tools\rapid.ps1 -Exes <exe>,<exe> -Labels <name>,<name> -Config <path to EVE-X-Preview.json> -PreviewProfile <profile>` clicks 60 random thumbnails at 166 ms and 100 ms intervals and measures how long until the client is in front and its border is visible.

### Switching speed (2026-12-22)

Measured on 14 made-up windows, 100 switches per interval and version, no switch missed. Time from the thumbnail click, median / slowest in ms. With real game clients the times are longer, because the game itself needs time.

| Version | Interval | Client in front | Border visible |
|---|---|---|---|
| 1.5.2 (AutoHotkey) | 166 ms | 9 / 23 | 32 / 58 |
| 2.0.0 (Rust) | 166 ms | 11 / 19 | 26 / 47 |
| 1.5.2 (AutoHotkey) | 100 ms | 8 / 20 | 32 / 47 |
| 2.0.0 (Rust) | 100 ms | 10 / 20 | 25 / 38 |

Switching itself is as fast as before; the border follows a little sooner. Private memory is 2.2 MB instead of 5.7 MB.

## Requirements

Windows 10 or 11, 64-bit. If EVE runs as administrator, start this program as administrator too; otherwise Windows keeps your hotkeys from it while a client is active.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security problems: [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE), like the original. The lists of NPC names and damage types in New come from the [EVE-X-Preview by khivus](https://github.com/khivus/EVE-X-Preview) (MIT), made from [EVE Ref](https://docs.everef.net/datasets/reference-data) data. EVE Online is a trademark of CCP hf. This project is not affiliated with or endorsed by CCP.
