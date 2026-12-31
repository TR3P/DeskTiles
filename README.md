# <img width="40" alt="" src="docs/icon.png" /> DeskTiles

Clock, weather, calendar, system and Recycle Bin tiles for the Windows 11 desktop. DeskTiles is a companion to [DeskSpace](https://github.com/TR3P/DeskSpace) and shares its look and its way of drawing behind your desktop icons.

<img width="565" alt="Four tiles with the time, the weather, a calendar and the load of the PC" src="docs/tiles.png" />

The current version is v0.2.0, an early preview that still needs testing on real Windows 11 PCs. The picture is drawn by the app itself, with made-up data. The app is written in Rust and uses Win32 directly, so it is a single small file without a browser or a runtime.

## Tiles

| Tile | Shows | You can choose |
| --- | --- | --- |
| **Clock** | The time and date | 24-hour clock, seconds, date |
| **Weather** | The weather now and in the next hours, for a town you type | Town, Celsius or Fahrenheit, hourly forecast, 24-hour clock |
| **Calendar** | A week or a whole month, and the events of the day you click | Calendar links, events, whole month, first day of the week, 24-hour clock |
| **System** | A number and a graph for each thing you turn on | CPU, RAM, GPU, disk activity, storage used, network, GPU temperature, system temperature, battery |
| **Recycle Bin** | The files you deleted last, how many there are and their size. Takes files you drag onto it | Empty button |

Add as many tiles as you like, also several of one kind. A tile shows more as you make it bigger.

## Download and run

**[Download DeskTiles.exe](https://github.com/TR3P/DeskTiles/releases/latest/download/DeskTiles.exe)** for Windows 11 x64, save it in a permanent folder and double-click it. It is a single file and needs no installation. The first time, it puts a Clock, Weather, Calendar and System tile at the right of your main display. Add a Recycle Bin tile from the menu of the notification-area icon.

The file is not signed, so Windows may show a SmartScreen warning. The [release page](https://github.com/TR3P/DeskTiles/releases/latest) has its SHA-256 checksum, the license notices and older versions.

## Use

| To | Do this |
| --- | --- |
| Move a tile | Drag it. |
| Resize a tile | Drag an edge or corner. |
| Change what a tile shows, or its look | Right-click it, or click its three dots, and choose Customize. |
| Remove a tile | Choose Remove in the same menu. |
| Add a tile | Right-click the notification-area icon and choose the kind. |
| Hide or show all tiles | Press **Ctrl+Alt+T**. Hiding is temporary. |

The menu of the notification-area icon also has Start with Windows, Remove all tiles, the layout folder and Exit.

Tiles snap to display edges and to each other, with the same guides as Spaces in DeskSpace. They can't overlap each other.

### Together with DeskSpace

Both apps can run at the same time. Tiles treat Spaces like other tiles: they snap to them and can't cover them. If a Space is drawn or moved over a tile, the tile moves to the nearest free spot. It becomes smaller if there is no room for its full size, and stays in place if there is no room at all. Starting, closing or updating DeskSpace leaves the tiles in place, though they can blink for a moment when it starts. The two apps have their own hotkeys, settings and icons. DeskTiles is the one with four tiles, one of them yellow.

### Customize

<img width="620" alt="The Customize panel of a System tile" src="docs/customize.png" />

Each change shows on the desktop at once. What a tile shows and its color belong to that tile. The style (**Glass**, **Matte** or **Outline**) and the sliders are shared by all tiles, as in DeskSpace.

### Recycle Bin

<img width="820" alt="A Recycle Bin tile with the files deleted last, with a file dragged onto it, and asking before it empties the bin" src="docs/recycle-bin.png" />

| To | Do this |
| --- | --- |
| Recycle files or folders | Drag them from the desktop, a Space or a folder onto the tile. |
| Put something back | Click the arrow next to its name. |
| Delete everything for good | Click Empty, then “Delete for good”. |
| See everything in the bin | Click anywhere else on the tile. It opens the Recycle Bin of Windows. |

The tile shows the Recycle Bin of Windows for all drives, so it also lists what you delete elsewhere. Windows does the recycling and restoring, with its own questions and limits. For example, files from a network drive or most USB sticks don't go to the Recycle Bin: Windows deletes them for good, and asks first. Turn off the Empty button in Customize if you don't want it on the tile.

### System readings

Click a System tile to choose what it shows, such as only CPU and RAM, or temperatures and network too. Each System tile has its own choice.

### Weather

Click the empty weather tile and type a town, such as `Boulder, Colorado`, `Boulder CO` or a postal code. If the weather can't be had, click the tile: Customize says why. The weather comes from [Open-Meteo](https://open-meteo.com), which needs no account or key and is free for non-commercial use. It is refreshed every 15 minutes. DeskTiles never asks Windows where you are.

### Calendar

Paste the private iCal link of your calendar into Customize. To use several calendars, put a space between the links.

- **Google Calendar:** Settings, then your calendar under “Settings for my calendars”, then “Secret address in iCal format”.
- **Outlook.com:** Settings, Calendar, Shared calendars, “Publish a calendar”, then the ICS link.
- **iCloud:** share the calendar as a public calendar and copy its link.

Anyone who has such a link can read that calendar, so treat it like a password. DeskTiles can only read calendars, not change them. The calendar service decides how soon a new event appears in the link, which can take hours.

### Temperatures

- **GPU temp** comes from the graphics driver, as in Task Manager.
- **System temp** comes from the sensor that the PC itself reports to Windows. It is not the CPU core temperature, and many desktop PCs don't have it. Reading the CPU cores needs a driver with administrator rights, which DeskTiles does not install.

A value that your PC doesn't report shows as “n/a”.

## Requirements and limitations

- Windows 11, x64, with the normal Explorer desktop.
- Desktop icons under a tile can be seen but not clicked, because the tile takes the clicks. Press Ctrl+Alt+T to reach them.
- Tiles are drawn over a still copy of your wallpaper. Animated wallpapers don't show through.
- When a display is disconnected, its tiles move to another one if there is room, and return when it is back.
- The Customize panel works with the keyboard, but not with screen readers.
- If tiles don't show, `diagnostics.log` in the layout folder lists what DeskTiles tried.

## Update and remove

Exit DeskTiles from its notification-area menu before you replace the file. To uninstall, turn off “Start with Windows”, exit, and delete the file. The settings are in `%LOCALAPPDATA%\DeskTiles`.

## Build from source

Install Git, PowerShell, [Rust](https://rustup.rs) and the Visual Studio C++ build tools on Windows.

```powershell
./build.ps1
```

This runs the tests and builds `artifacts/win-x64/DeskTiles.exe`. `cargo test --lib` runs the layout, drawing, weather and calendar tests on any system. `DeskTiles.exe --preview NAME` writes pictures of all tiles, styles and panels to `NAME-*.bmp` without touching the desktop. The pictures on this page are made that way.

To publish a version, set it in `Cargo.toml`, `Cargo.lock` and `assets/app.manifest`, and add it to the changelog. When that reaches `main`, GitHub runs the tests, builds the file and publishes it.

## Project information

- [Changelog](CHANGELOG.md)
- [Privacy](PRIVACY.md)
- [Manual test checklist](docs/TESTING.md)
- [Third-party notices](THIRD-PARTY-NOTICES.md)
- [License](LICENSE) — MIT
