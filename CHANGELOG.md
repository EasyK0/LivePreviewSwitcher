# Changelog

All notable changes to LivePreviewSwitcher. Adding a new version at the top publishes a GitHub release for it.

## [Unreleased]

Documentation only; the program is the same as in 2.1.0.

- `.gitattributes`: the original script in `legacy/upstream/` counts as third-party code, so it is left out of the language statistics on GitHub.
- `CONTRIBUTING.md` says where the changelog line goes and that a new version section publishes a release. `SECURITY.md` names the private report form of GitHub first, for the time it is switched on.
- README: begins with what the program does, a picture and a new section "How it works" with links to the source files. Download, all functions and the notes about older versions come after that.
- New animation and new pictures of the fleet pages and the settings, all from version 2.1. The windows, characters and the fleet in them are made up.
- README: the speed and memory numbers are from an early Rust build of 2026-12-22 and not from a released version 2.x. The text says so now.

## [2.1.0] - 2026-12-24

New options. All of them are off until you turn them on in the settings, and one that is off does no work: nothing is searched for in the logs, nothing is measured and there is no window for it. **Updating:** close the program and replace `EVE-X-Preview.exe`; your settings stay as they are.

New:

- Figures on the thumbnails (page "Figures on the thumbnails"): ISK per hour from bounties, units mined per hour and how much was lost, session time, CPU and memory of the client. On a strip at the bottom or as lines in the picture.
- A client list with the solar system, the figures and the running alert of each client. A click switches to it. It can also take the place of the thumbnails.
- An alert history with the time, the character and what happened. A click switches to that client.
- The thumbnail under the mouse can be shown larger, 110 to 600 %.
- Alerts can be read aloud with the voice of Windows, with or without the name of the character.
- A shortcut to the client with the newest alert, and shortcuts that minimize all clients or one group.
- Three more alerts: "Out of charges", "Capacitor empty" and "Jammed".

## [2.0.1] - 2026-12-24

Fixes, no new functions. **Updating:** close the program and replace `EVE-X-Preview.exe`; your settings stay as they are.

Changed:

- The settings window is in front of the thumbnails while you use it. At the first start they could cover its title bar, its close button and the search. Once you go on to a client, the thumbnails are in front again.
- If the settings you take over at the first start use folders or sounds on another computer, the program asks before it uses them: Windows signs in at that computer, and the file can come from somebody else.

Fixed:

- NPCs that were missing in the list of names, for example Lieutenant Marshal, Renouncer Retribution and Repelling Drekavac, were reported as "Under attack by a player". The list now agrees with the game data of 2026-12-17.
- The damage types of the Academy drones and of the fighters Shadow and Standup Shadow were not known.
- The alert "Officer NPC" did not know the ten officers in frigates and cruisers, for example Ramaku Basta.
- The page "Shared sections" did not say that some sections also hold options of other pages, for example "Keyboard shortcuts, Quick Group" those of the page Switching behavior.
- With "Minimize the other clients after switching" on, fast presses of a group shortcut could end at the wrong client: a client that opens slowly came to the front late, took the front from the one chosen after it, and the next press went on from there or was lost.
- With the same option on, going back to a client right after leaving it could end with that client minimized and another window in front: the command to minimize it was still on its way. The same when the profile was changed in that moment.
- On a slow disk, saving the settings or writing the diagnostic log (`--diag`) could stop the program for a moment.
- With one shortcut on Enter and another one on the Enter of the number pad, the number pad could run the wrong one. The same with Ctrl, Alt or Shift and the key of only one side, like right Ctrl, where both could run.
- Two lines in the lists of other programs whose titles fit the same window, like "Notes" and "Notes old", could both open that window while the other one was left out.
- Taking over the settings of an older version at the first start left the groups, layouts and logins of the fleet behind (`EVE-X-Preview-Fleet.json`).
- "Save Client Positions" in the moment after a client was closed replaced its saved position with an empty one. While a client was still loading after the login, it replaced it with the position of the login screen.
- Closing the settings window cut off the sound of an alert.
- "Save positions and sizes automatically" did not save a move that Windows cut off, for example with Ctrl+Alt+Del.
- With "Other groups start over afterwards" off: when the active client left the Quick Group, the next group shortcut went on from the client before it.
- The first key of a combination like "XButton1 & 1" could count as held after it was let go, when the profile was changed meanwhile.
- With "Remember the place in each group" on, an application group whose list was changed could go to the same program twice.
- "Pause Live Previews" no longer hides the reason when Windows still cannot show the pictures.
- The page Log sources says when there are no logs of the game in the chosen folder. "Recover Off-Screen Thumbnails" no longer says that all thumbnails are on the screen while some are hidden.
- A sound of an alert is only played from a file. An address on the internet in the settings file of somebody else would have been opened.
- An own log folder that was taken out of the settings was still read until the program was closed, when the program could not find the logs by itself.
- After a change of the application ID of the fleet part, the logins of the one before stayed in use for up to 20 minutes and then ended all at once.
- With a fleet file from another PC, the names of the running characters were looked up at the EVE servers before anybody had logged in on this PC.
- A pilot with a name like "Regrouping Bob" could set off "Fleet regroup" instead of "Under attack by a player".
- The exe no longer loads DLLs that lie next to it, for example in the Downloads folder.
- The search in the settings did not find the alerts, mouse actions, tray menu commands and shared sections by the names they have on their pages, for example "Undocked". It also says now when a setting it finds is shared with the profile Default.
- With "Border around inactive clients" on and "Border around the active client" off, the thumbnail of the client used last got its border only some time after leaving EVE.
- Typing only "EVE -" over the name of a character removed its row with the colors or the shortcut.
- A click on another client right after a switch by shortcut could be undone, and a client minimized in that moment came back.
- Clicking "Apply", or "Show Thumbnails Always on Top" in the tray menu, in the moment a character logs in could leave its thumbnail at the place of the login screen.
- Other commands in that moment did not know the character either: "Close all clients" could close one that is on the page Close protection, saving the positions left it out, and after a reload it could have the Quick Group mark of the character before it.
- Scrolling very slowly with a touchpad moved the settings window too little or not at all.
- Texts in the settings that were not exact: when the places of thumbnails are saved, which programs hide the thumbnails, and which shortcuts two options of the page Keyboard shortcuts are about.
- The README says that the solar system on the thumbnails is only tested with the English game client.

## [2.0.0] - 2026-12-24

The whole program is rewritten in Rust, with many new functions. There is one version now instead of High, Systems and Ultimate, and it uses the same settings file.

**Updating:** close the old program and put the new exe into its folder, or start the new exe anywhere, answer "Yes" to the question about older settings and choose your old `EVE-X-Preview.json`. Then change shortcuts and autostart entries to `EVE-X-Preview.exe` and delete the old exe. Profiles, hotkeys, colours and positions are kept, also from the original EVE-X-Preview. The text on the thumbnails is as in Ultimate: white and as large as fits. For the text size and colours you set in High or the original, turn off "Fit the text to the thumbnail" on the page Appearance.

New:

- One small exe that no longer contains AutoHotkey. Less than half the memory, and the border of the active client appears a little sooner. Switching itself takes the same time as before.
- On the first start in a folder without settings the program offers to take over the settings of an older version and opens the settings window.
- Everything Ultimate had, plus the functions of the EVE-X-Preview by khivus: alerts with text, flashing border and sound; incoming DPS with damage types; hotkeys for the previous client, login screens, all logged-in characters and more; Quick Group; mouse actions of your choice; automatic placement; own or random names; other programs; profiles that share settings. No update check.
- A fleet manager with everything PochvenFleetMaker does: members, kick, invite and invite back, saved groups, layouts with wings and squads to drag pilots into, history and shortcuts. The four things the shortcuts do can also be buttons on the screen, in front of the game: in a row, in a column, two by two or separate. One button takes over the logins, groups and layouts of PochvenFleetMaker, which stays as it is. The program uses the internet only for this, and only after you have logged in a character.
- A new settings window with search, light and dark. Changes count after "Apply".
- Settings files of the EVE-X-Preview by khivus are converted, except for the things this program does not have. Before, their profile names were kept but positions, looks and character hotkeys were lost. The README lists what is not taken over.
- `--diag` writes a diagnostic log; it replaces the Test variant.

Fixed:

- Two profiles created one after the other from the default settings shared their settings until the next start.
- A profile or group without a name could be created.
- Lines in the "Inactive Border Color" list were numbered by the length of another list.
- Changing the visibility of one character showed all hidden offline characters again.
- An error appeared when a minimized client without a saved position was restored while "Restore Client Positions" was on.
- A maximized client that was slow to come back from minimized could end up as a small window, and one at the edge of the screen (Win + arrow) lost its place.
- Saved client positions were off by the size of a taskbar at the top or left of the screen.
- Suspending by hotkey and by the tray menu got out of step. Both now use one state, and the tray icon shows it. It stays on after "Reload" and profile changes.
- A corrupted settings file is kept (`EVE-X-Preview.json.<date>.broken`) when a new one is created, and so is the last good copy (`.bak`).
- A save that fails because another program has the file open for a moment is repeated.
- Characters whose name starts with the word "Eve" (like "Eve Smith") now work in groups, custom colours and "Dont Minimize Clients".
- A held hotkey no longer types into the client it has just switched to.
- Hotkeys, also "Suspend Hotkeys", no longer act while you type in the settings window or a name for a new profile or group.
- Holding the key for "Suspend Hotkeys" no longer turns it on and off again and again.
- Of several hotkeys with `*`, the one with the most modifiers counts: with `*Tab` and `*+Tab`, Shift+Tab is the second one.

Changed:

- When a character and a group have the same hotkey, it belongs to the character. Before it was the group.
- Snapping picks the nearest corner, and a right click without moving no longer moves the thumbnail. A moved thumbnail ends where the button was released, also on a busy computer.
- An invalid hotkey or colour gives one clear message, and the rest keeps working.
- The border of the active client goes away one second after another program comes to the front; the time is a setting.
- The DPS are the average of the last 10 seconds instead of the whole fight; the time is a setting.
- High, Systems and Ultimate end with 1.5.2. Their AutoHotkey scripts are in `legacy/` and get no more changes. The repository builds with `build.ps1` (Rust), the tests are new, also those that use the program like a player can run on GitHub (Actions > Tests > Run workflow), and a release is built and tested before it is published.

## [1.5.2] - 2026-12-22

- When the settings file is broken and a new one is created, the last good copy is kept as `EVE-X-Preview.json.<date and time>.bak`. Before, the next save replaced it with the default settings and the profiles were lost. To get them back, close the program and rename that file to `EVE-X-Preview.json`.

## [1.5.1] - 2026-12-19

- Every release now has the High, Systems and Ultimate exes attached, built by the Release workflow from the official EVE-X-Preview 1.0.4 exe (checked by its SHA-256) and the scripts in `src/`. README: "Download" section.

## [1.5.0] - 2026-12-16

- Settings are saved safely: written to `EVE-X-Preview.json.tmp` first and then moved over the real file, with the previous file kept as `EVE-X-Preview.json.bak`. A crash or power cut while saving no longer leaves a broken settings file and lost profiles. When the file is broken anyway, the last good copy stays in the `.bak` file.
- The program always uses the settings file next to the exe (`SetWorkingDir A_ScriptDir`), also when a shortcut has another "Start in" folder.
- System names under the thumbnails: only the game's own `EVE System >` line counts, so a pilot typing "Channel changed to Local : X" in Local can no longer change the shown system. Clients in Polish or Russian are read too (any line with Local, Lokal or Локал).
- README screenshots and a short GIF on demo windows.

## [1.4.0] - 2026-12-09

- `CONTRIBUTING.md`: new changes go to the Test variant (`build/diag_patches.py`) first, checks to run before a pull request, fair-play rule and what is never committed. README: "Contributing" section linking it and `SECURITY.md`.
- Issue templates (`.github/ISSUE_TEMPLATE/`): bug report (variant, release, setup, steps, optional Test log lines, with a reminder to replace character names) and feature request (with the no-input-broadcasting rule); a link to the original EVE-X-Preview for problems that happen there too.
- `SECURITY.md`: supported versions, what the program reads and writes, how to report a security problem without posting details publicly, and what is never committed.
- Tests workflow (`.github/workflows/tests.yml`): on every push and pull request a Windows runner installs AutoHotkey 2.0.21, validates `src/*.ahk`, `tests/dps/gamesim2.ahk`, `tests/dps/replay_new.ahk` and `tools/tester3.ahk`, and runs the DPS counter simulation, whose output must match `tests/dps/fixtures/simgame5/result.txt`. README: Tests badge and a note that CI runs these checks.
- README: switching test command and the 2026-10-11 baseline for Ultimate and Test v1 (time to foreground and border, missed switches).
- `tools/tester3.ahk`: rapid switching tester. It clicks random thumbnails of a running preview at a fixed interval and measures how long until that client is in front and its border is visible (avg, median, p90, max), and reports missed switches with what was in front instead. `tools/rapid.ps1` runs it for several exes in a row with a copy of your settings (settings file, profile and AutoHotkey path are parameters). Tester output is git-ignored.
- README: build section for `build/build.py` (one command, `--target`, `--no-install`, running exe reported) and the new repository layout.
- `build/build.py`: one build script for all variants (`python build\build.py [High Systems Ultimate Test] [--target <folder with the original exe>] [--no-install]`), with English help and messages. Each exe is the original `EVE-X-Preview.exe` with the script from `src/` swapped in and recolored icons; a variant that cannot be replaced because it is running is reported. The Test diagnostic layer is now a list of asserted patches in `build/diag_patches.py`, applied on top of the Ultimate script, so a change in `src/EVE-X-Preview.ahk` reaches Ultimate and Test at once.
- `src/EVE-X-Preview-High.ahk` and `src/EVE-X-Preview-Systems.ahk`: full scripts of those variants. `build/legacy/` and `build/classes/` removed; `exticon.py` moved to `tools/`.
- Test variant (`build/legacy/build_diag7.py`): passing `mono` instead of a hue gives a black X on a white background for every icon group, tray icons included, so the experimental build is easy to tell apart. Its diagnostic log `EVE-X-diag.log` goes to the `EVE-X Build` folder next to the program when that folder exists, otherwise next to the exe.
- README: Test variant added to the variant table; its build command now makes `EVE-X-Preview-Test.exe` with the `mono` icon.
- MIT license for the whole repository (original copyright kept) and the upstream license in `upstream/LICENSE`.
- README rewritten: what each variant adds, how the DPS counter works, fair-play notes.
- `tests/dps/`: tests for the DPS counter. `gamesim2.ahk` writes fake combat logs and checks 13 cases (history skipped, single volley, incoming damage and misses ignored, half-written lines, out-of-order hits, new fight after a 20 s gap, several weapon groups in one second); `replay_new.ahk` replays a recorded fight in real time and prints the DPS shown each second. Fixtures use made-up character names.
- README: build and test sections.
- `tools/`: `validate.ps1` (AutoHotkey syntax check), `loadgen.ps1` (writes fake combat logs for many characters to load-test the log reader; names and log folder are parameters), `monitor.ps1` (CPU, memory, handles and hung/error windows of a running preview), `slowsum.ps1` (summary of SLOW entries in a diagnostic log).

## [1.3.0] - 2026-10-10

- Ultimate variant: live DPS of each character on its thumbnail, read from the EVE combat logs (`Documents\EVE\logs\Gamelogs`). It shows the average over the current fight and hides when the fight ends.
- Faster borders: the active client's border changes its window shape instead of showing and hiding windows (about 0.6 ms instead of 5-23 ms).
- Thumbnail work is spread out: a quarter of the thumbnails every 250 ms, each character still updated once per second.
- `EnsureActivation`: more reliable client activation when switching.
- `build/classes/` and `build/legacy/`: the code and build scripts for this variant.

## [1.2.0] - 2026-10-09

- Systems variant: the current solar system of each character is shown on its thumbnail, read from the EVE Local channel logs (`Documents\EVE\logs\Chatlogs`).
- Thumbnail labels: name on top, system in the middle, always white and scaled to the thumbnail width.
- Optimizations: faster EVE window search, title parsing only when a title changes, no process check or thumbnail list copy on every 50 ms tick.
- Faster switching: reacts to foreground changes at once and brings a client back if a late minimize took it away.
- `build/classes/` and `build/legacy/build8.py`: the code and build script for this variant.

## [1.1.0] - 2026-10-09

- High variant: the program sets its own process priority to High at start, so thumbnails and switching stay smooth while many EVE clients run.
- Purple tray/exe icon to tell it apart from the original.
- `build/legacy/`: first build scripts. `buildexe.py` copies the original exe, swaps in the patched script (RCDATA #1) and recolors the icons; `exticon.py` and `recolor.py` are helpers for the icons.

## [1.0.4] - 2024-07-23

- Original EVE-X-Preview 1.0.4 by g0nzo83 imported as the starting point (`upstream/` and `src/`).
