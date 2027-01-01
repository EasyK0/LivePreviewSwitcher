# Contributing

Issues and pull requests are welcome.

## Before opening a pull request

- `cargo test` and `cargo clippy --all-targets -- -D warnings`.
- Run the end-to-end test (see "Build and test" in the README). New behaviour gets a test there.
- If you touched switching, run the switching test (`tools/rapid.ps1`) and put the numbers in the pull request.
- Add a line under `## [Unreleased]` at the top of `CHANGELOG.md`, and add that heading if it is not there. Leave the version number to the release: a new `## [x.y.z]` section on main publishes one.
- Before a release, compare the names in `src/data/npc.txt` with the current static data of CCP.

Settings files of older versions must keep working: never rename or remove a key in `src/default.json` or `src/extra.json`. The program uses the Windows API directly; please ask before adding a library.

## Keep it fair

No feature that sends keys or mouse clicks to the game (input broadcasting, automation). See "Fair play" in the README.

## Never commit

Built programs (`*.exe`, `dist/`), your `EVE-X-Preview.json`, logs (`*.log`, `tests/results/`) or real character names. Use made-up names in fixtures and examples. See [SECURITY.md](SECURITY.md).
