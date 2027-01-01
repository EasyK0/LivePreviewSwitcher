# Coming from an older version

## Keep your settings from an older version

Your profiles, hotkeys, colours and thumbnail positions are in the file `EVE-X-Preview.json` next to the old exe. It works with the new version as it is, whether it comes from High, Systems, Ultimate or the original EVE-X-Preview.

1. Close the old program (right-click its tray icon, Exit).
2. Do one of these:
   - put the new exe into the folder of the old one, or
   - start the new exe anywhere, answer **Yes** when it asks about the settings of an older version, and choose the old `EVE-X-Preview.json`. The file is copied, together with `EVE-X-Preview-Fleet.json` (the groups, layouts and logins of the fleet) if there is one; the old ones stay as they are. If the settings use folders or sounds on another computer, you are asked whether you want them: say yes only if you know that computer.
3. Change your shortcuts and autostart entries to `EVE-X-Preview.exe` and delete the old exe. High, Systems and Ultimate had other file names, so an old shortcut still starts the old program, and the two must not run at the same time.

Files of the [EVE-X-Preview by khivus](https://github.com/khivus/EVE-X-Preview) (settings version 1 to 3) work too. Settings that belong to a whole profile there but to the whole program here (thumbnail snapping, start position, delay before minimizing, "Suspend Hotkeys", the background colour, the smallest size and when switching shortcuts work) are taken from the profile that was active. The file as it was is kept as `EVE-X-Preview.json.original`.

All settings are taken over except the ones for things this program does not have: colour themes, update check, switch counter, debug tooltips and the number of attempts to activate a window.

To move to another PC, copy `EVE-X-Preview.json` next to the exe there, while the program is closed. `EVE-X-Preview-Fleet.json` (groups, layouts and history of the fleet) can be copied too, but the characters have to log in again on the new PC.

## High, Systems and Ultimate

Up to version 1.5.2 there were three AutoHotkey builds. Version 2 replaces them and does everything they did. Their scripts are in [`legacy/`](../legacy), their exes in the [older releases](https://github.com/EasyK0/LivePreviewSwitcher/releases/tag/v1.5.2); they get no more changes.
