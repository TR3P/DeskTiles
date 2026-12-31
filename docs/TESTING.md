# Windows manual test checklist

The automated tests cover the layout file, placement, drawing, weather and calendar files. They do not cover Windows layering, the mouse, or live data. `cargo test live -- --ignored` on Windows gets the live weather through the app's own connection.

## First run
- Without `%LOCALAPPDATA%\DeskTiles`, four tiles appear at the right of the main display. No connection is made.
- Tiles are behind the icons, and other apps are never covered. Try Win+D, a new wallpaper and restarting Explorer.

## Tiles
- An existing layout keeps its tiles after an update, and a Recycle Bin tile can be added from the notification-area menu.
- Drag tiles by any part, and resize them by all edges and corners. They snap, show guides and never overlap.
- Point at a tile: the three dots show, and are gone when the pointer leaves, also when it moves straight to another tile. The dots and a right-click open the menu.
- Calendar: the arrows change the week or month, and a click on a day shows its events.
- Recycle Bin: drag one file, several files and a folder onto it from the desktop, a Space and an Explorer window. Also try a very large file and one from a network drive or USB stick, where Windows asks first, and answer both ways.
- Recycle Bin: put a file back, also one whose place now has a file with the same name. Empty the bin, and cancel once. Delete and restore files in Explorer: the tile follows.
- The clock changes on the minute, or each second. Try another time zone and waking from sleep.

## Customize
- Turn every switch on and off, for each kind of tile. Try light and dark mode, 100% to 200% scaling, Tab, arrows, Space and Esc.
- Check Glass, Matte and Outline on a light, a dark and a busy wallpaper. Text must stay readable.

## Live data
- Weather: try a town, a town with a state, a wrong name, and no internet connection. The tile says what is wrong and recovers.
- Calendar: try links from Google, Outlook.com and iCloud, two links at once, repeating and all-day events, and a wrong link.
- System: compare every number with Task Manager under load. Try a PC with two graphics cards, a laptop, and a PC without a temperature sensor.
- With all tiles hidden, DeskTiles uses no CPU time.

## Next to DeskSpace
- Start either app first, and both at sign-in. New tiles avoid the Spaces.
- Drag a tile against and onto a Space: it snaps, and doesn't cover it. Move, resize and draw a Space over tiles: they move away once the mouse button is up.
- With tiles showing, exit DeskSpace and start it again, also with another version of it. The tiles are back within a second.
- Headers of Spaces, icons in Spaces, and both sets of hotkeys and menus keep working. Hide and show each app.
- Fill the desktop with one Space: tiles stay visible and can still be dragged.

## The rest
- Ctrl+Alt+T, every item of the notification-area menu, and Start with Windows after signing out and in.
- Mixed scaling, and disconnecting and reconnecting a display.
