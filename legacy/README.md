# AutoHotkey version (up to 1.5.2)

The program before it was rewritten in Rust. It gets no more changes; it is kept as a reference and because the thumbnails, hotkeys and settings of version 2 follow it.

| Path | Contents |
|---|---|
| `upstream/` | The original EVE-X-Preview 1.0.4 script by g0nzo83, untouched, and its [license](upstream/LICENSE) |
| `src/` | The Ultimate, Systems and High scripts |
| `build/build.py` | Build script: puts a script and recoloured icons into the official `EVE-X-Preview.exe` 1.0.4 (SHA-256 `10E04F3620F7AD3EFD8A21C930E9AE97E7A15FC31D21170C74836DE48A174CB8`). `Test` is a fourth variant: Ultimate plus a diagnostic log. Needs Python with `pefile` and `Pillow`: `python legacy\build\build.py --no-install --target <folder with the original exe>` |
| `tests/dps/` | DPS counter tests (AutoHotkey v2). Both carry a copy of the class `EVE_GameLog` from the Ultimate script, so they test the copy. `dps_simulation.ahk <empty folder>` writes made-up logs and a `result.txt` like the one in `fixtures/simulation/`; `dps_replay.ahk` plays `fixtures/replay/` back in real time |
| `tools/` | Syntax check, icon export, summary of a diagnostic log |

| Thumbnails | Switching |
| --- | --- |
| ![Thumbnails over the desktop](../docs/thumbnails.png) | ![Active-client border moved to another client](../docs/switching.png) |

## Switching baseline (2026-10-11)

60 switches per run; times from the thumbnail click (median / p90 / max, in ms) and missed switches (client not in front, or border not shown, within the interval).

| Build | Interval | Client in front | Missed | Border visible | Missed |
|---|---|---|---|---|---|
| Ultimate | 166 ms (6/s) | 24.9 / 31.1 / 110.1 | 0 | 28.5 / 31.6 / 144.1 | 0 |
| Ultimate | 100 ms (10/s) | 24.6 / 32.0 / 77.0 | 2 | 27.8 / 32.4 / 38.5 | 3 |
| Test v1 | 166 ms (6/s) | 27.0 / 31.7 / 38.0 | 0 | 29.9 / 34.1 / 94.7 | 0 |
| Test v1 | 100 ms (10/s) | 24.3 / 31.7 / 90.1 | 0 | 29.4 / 32.2 / 39.4 | 2 |

Test v1 is a build of the Test variant, which writes a diagnostic log. Both builds bring a client to the front in about 25 ms. At 10 switches per second Ultimate lost 2 of 60 (one arrived 141 ms late, one never).
