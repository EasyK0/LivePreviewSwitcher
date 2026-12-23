# Contributing

Issues and pull requests are welcome. A few rules keep the stable builds stable.

## Before opening a pull request

- `cargo test` and `cargo clippy --all-targets -- -D warnings`, also with `--no-default-features` (High), `--no-default-features --features systems` (Systems) and `--features new` (New).
- Run the end-to-end test (see "Tests" in the README). New behaviour gets a test there.
- If you touched switching, run the switching test and put the numbers in the pull request.
- Add a line under `## [Unreleased]` in `CHANGELOG.md`.

Settings files of older versions must keep working: never rename or remove a key in `src/default.json`. The program uses the Windows API directly; please ask before adding a library.

## Keep it fair

No feature that sends keys or mouse clicks to the game (input broadcasting, automation). See "Fair play" in the README.

## Never commit

Built programs (`*.exe`, `dist/`), your `EVE-X-Preview.json`, logs (`*.log`, `tests/results/`) or real character names. Use made-up names in fixtures and examples. See [SECURITY.md](SECURITY.md).
