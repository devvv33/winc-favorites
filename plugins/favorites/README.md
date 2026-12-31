# Favorites

Keep files and folders you use often, and open them from any workspace.

## Usage

- Right-click a file, folder, tab or the project name and choose **Add / Remove Favorite**.
- Click the star at the top of the sidebar. Click a name to open it or hover to see the full path.
- Use **⋮** to add or edit a note, move a favorite up or down, or remove it. Widen the sidebar if the menu is hidden.
- Notes appear after the name. Submit a blank note to clear it or press Esc to cancel.
- `Ctrl+Alt+O` searches favorites by name, note or directory. `Ctrl+Alt+Shift+O` adds or removes the current file.
- **Settings → Plugins → Favorites** chooses whether folders open in a new window (default) or the current one.

## Data and permissions

Favorites and notes are stored in `plugin-data/favorites/favorites.json` in the Winc configuration folder. Paths under your home folder are saved as `~/…`, so the file can be copied to another device with the same layout.

| System | Configuration folder |
| --- | --- |
| Windows | `%APPDATA%\winc` (portable version: `data` beside `winc.exe`) |
| macOS | `~/Library/Application Support/winc` |
| Linux | `$XDG_CONFIG_HOME/winc` or `~/.config/winc` |

The plugin needs access to all files to open favorites outside the current folder. It reads only its own list and whether listed paths exist, and makes no network requests.

Remote (SSH and WSL) paths are not supported yet.
