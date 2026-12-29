# Open in mdview

A small Obsidian plugin that adds "Open in mdview" to the right-click menu of notes and folders. Obsidian's own "Open in default app" opens whatever is set for Markdown files, which is often Obsidian itself.

It works on macOS and Linux, and needs mdview to be installed (see the [main README](../README.md)).

## Install

Each vault needs its own copy.

1. Copy the two files into the vault, from the top folder of this repository:

   ```sh
   VAULT="$HOME/path/to/your vault"
   mkdir -p "$VAULT/.obsidian/plugins/open-in-mdview"
   cp obsidian-plugin/manifest.json obsidian-plugin/main.js "$VAULT/.obsidian/plugins/open-in-mdview/"
   ```

2. Restart Obsidian, or run "Reload app without saving" from its command palette.
3. Open **Settings → Community plugins**. If Restricted mode is on, turn it off.
4. Turn on **Open in mdview** in the list of installed plugins.

To update, copy the files again and reload Obsidian. To remove it, turn the plugin off and delete the `open-in-mdview` folder from the vault.

## Use

- Right-click a note or folder in the file list, or use the menu of a note's tab, and choose **Open in mdview**.
- The command palette has **Open in mdview: Open current note**. Give it a shortcut under **Settings → Hotkeys**. In the other direction, ⌘E (Ctrl+E on Linux) in mdview opens the note in Obsidian.

## What it starts

| System | Command |
|---|---|
| macOS | `open -a mdview <path>` |
| Linux, mdview from `install-linux.sh` | `~/.local/bin/mdview <path>`, or `mdview` from the `PATH` |
| Linux, mdview from `install-flatpak.sh` | `flatpak run io.github.jasonyukr.mdview <path>` |
| Linux, Obsidian is a Flatpak too | the same, through `flatpak-spawn --host` |

If mdview is installed both ways on Linux, the first one is used, not the Flatpak.

## When Obsidian is a Flatpak

Obsidian then needs permission to start programs outside its sandbox. If "Could not open mdview" appears, run this once and restart Obsidian:

```sh
flatpak override --user --talk-name=org.freedesktop.Flatpak md.obsidian.Obsidian
```

This lets Obsidian, and every plugin in it, run any program on your system. To take it back:

```sh
flatpak override --user --no-talk-name=org.freedesktop.Flatpak md.obsidian.Obsidian
```

## If it does not work

- **The menu item is missing:** check that the plugin is turned on in this vault, and that both files are directly inside `open-in-mdview`. It only appears for folders and `.md` files.
- **"Could not open mdview":** run the command from the table above in a terminal; it says what is wrong.
