# Security

## Supported versions

Only the latest release gets fixes. Older releases are not patched; update to the newest one from the [Releases](https://github.com/EasyK0/LivePreviewSwitcher/releases) page.

## What the program touches

LivePreviewSwitcher is a local Windows tool. It:

- reads the EVE Online log files in `Documents\EVE\logs` (Local chat and combat logs), the window titles of running EVE clients, the names and window titles of the other open programs (when you add or list other programs), whether Windows is set to light or dark and, if you choose one on the first start, the settings file of an older version;
- reads how much processor time and memory the EVE clients use, if you turn those figures on, and the sound files you choose for alerts;
- writes only its own `EVE-X-Preview.json` settings file with its backups (names that start with `EVE-X-Preview.json`), `EVE-X-Preview-Fleet.json` with the data of the fleet manager (a damaged one is kept under a name that starts the same), plus `EVE-X-diag.log` when started with `--diag`;
- uses the network only for the fleet manager and only after a character was logged in for it: HTTPS to `login.eveonline.com` and `esi.evetech.net`, with the rights `esi-fleets.read_fleet.v1` and `esi-fleets.write_fleet.v1`. The login happens in your browser (OAuth with PKCE, there is no secret in the program). For up to ten minutes after you click "Log in" the program waits on `127.0.0.1:8766`, which only this PC can reach, for the answer of the browser. The saved login is encrypted by Windows (DPAPI) for your Windows account;
- reads the data of PochvenFleetMaker (`%APPDATA%\PochvenFleetMaker\data.json`), if that program is on the PC, to offer to take it over;
- does not write to the registry, does not start other programs except the browser for the login, and sends no keys or clicks to the game. Windows only lets a program change the active window right after input. For that the program presses a key that exists on no keyboard (code E8) and catches it itself; Windows may pass the release of this key to the active window, where it has no meaning. If a Ctrl, Alt, Shift or Windows key by itself is a shortcut, the program also sends the release of that key and catches it itself.

A report is a security issue if a build does anything outside this list, for example a connection to another server or before a login, writing other files, or reading files other than the ones above.

## Reporting a problem

Please don't post exploit details, log files or settings files in a public issue. If the [Security page](https://github.com/EasyK0/LivePreviewSwitcher/security) of this repository shows the button "Report a vulnerability", use it: such a report is private. If there is no button, open an issue with only a short title such as "Security report" and ask for a private contact; the details can then be shared privately.

## What is never committed

The repository never contains built programs (`*.exe`, `dist/`), the live `EVE-X-Preview.json` settings, the data of the fleet (`EVE-X-Preview-Fleet.json`), logs (`*.log`, `tests/results/`) or real character names. Test fixtures use made-up names. These paths are in `.gitignore`.
