# DeskTiles agent instructions

## Project and scope
- DeskTiles shows information tiles on the Windows 11 desktop with a Win32 app written in Rust. The release target is `x86_64-pc-windows-msvc`. `src/win` holds the Windows code; the rest of `src` is platform-independent and tested on any system.
- It shares its look and technical design with DeskSpace. Keep the two alike, and don't put DeskTiles code into DeskSpace.
- Each tile is a picture behind the icons and a nearly transparent window in front that takes the mouse. Read the comments in `src/win/desktop.rs` before changing how they are layered: Windows builds differ, and calls can succeed without anything appearing.
- DeskTiles finds the Spaces of DeskSpace by the window class `DeskSpaceGrip`, and never changes its windows or files.
- Do not commit build outputs, layout files, calendar links or credentials.

## Documentation
- Update `README.md` with every change that a user can notice, in the same pull request. Keep `CHANGELOG.md`, `PRIVACY.md` and the pictures in `docs` up to date too. `--preview` makes the pictures.

## Build and test
- Run `cargo test --lib` on any system, and `./build.ps1` on Windows.
- Follow `docs/TESTING.md` for changes to the desktop, UI or live data. Report actual results and name the checks not run. A CI pass is not evidence of interactive Windows testing.

## Code review rules
- Calendar links are secrets. Flag anything that could log or show them, or send them anywhere but their own host.
- Flag new connections, or data sent to more places, without a matching change to `PRIVACY.md`.
- Flag changes that lose or corrupt saved layouts, or move or change user files or icons.
- Reading the system must stay cheap: nothing is read while no tile shows it.

## Releases
- Merging a new version in `Cargo.toml` to `main` publishes a release. Say so in the pull request, and only the maintainer merges it. Never move a published tag or replace its files.
