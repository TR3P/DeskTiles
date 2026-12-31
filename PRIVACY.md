# Privacy

DeskTiles has no account, telemetry or upload feature. It goes online only for what you set up:

- **Weather:** the town you type is sent to `geocoding-api.open-meteo.com` to find it. Its coordinates, rounded to about a kilometer, are then sent to `api.open-meteo.com` every 15 minutes. See the [terms and privacy policy of Open-Meteo](https://open-meteo.com/en/terms).
- **Calendar:** the links you paste are read every 15 minutes from the service that made them. Only `https` links are used.

As with any request, these services see your internet address. Until you type a town or paste a link, DeskTiles makes no connections. It doesn't use the location service of Windows.

The layout, the town and the calendar links are saved as plain text in `%LOCALAPPDATA%\DeskTiles`. A private calendar link gives access to that calendar, so don't share `layout.json` or `layout.backup.json`. If a link gets out, reset it at your calendar service. Events and weather are kept in memory only, and links are never written to `diagnostics.log`.

The load and temperatures of the PC are read from Windows, only while a tile shows them, and stay on the PC. The names and dates of files in the Recycle Bin are also read only while a tile shows them. They stay in memory and are never written to `diagnostics.log`. DeskTiles reads the wallpaper picture to draw tiles over it. The first time it runs on a Windows build, it also compares a few points of the screen in memory to check that a tile is visible. No picture is saved.

“Start with Windows” creates a Task Scheduler task for your account. Turn it off before you delete DeskTiles.
