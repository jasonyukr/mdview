# mdview to-do

In priority order. macOS comes first, and CSS support must not regress.

## 1. Daily use

- [x] **Tabs**
  - Files opened from Finder or by drag and drop open in a new tab, so they no longer replace the current note
  - ⌘-click a link opens a new tab; a plain click stays in the current one
  - ⌘T, ⌘W, ⇧⌘[ and ⇧⌘], ⌘1–9; ⌘W closes the window on the last tab
  - Each tab keeps its own history and scroll position, and may belong to a different vault or loose file
- [x] **Remember the window** size and position; fall back safely when that display is gone
- [x] **Restore open tabs** on launch
- [x] **PDFs and other attachments in the sidebar**: PDFs, images, audio and video open inside the app, as in Obsidian; other files open in their own app
- [x] **Callout icons**, including `--callout-icon` and the fold arrow
- [x] **Drag and drop** says what a drop will do, and names files that cannot be opened
- [x] **Export to PDF** (⇧⌘P) and to a single HTML file with everything inside (⌘P), with or without an outline, Obsidian's look and CSS snippets
- [x] **Switches on screen** for Obsidian's look and for CSS snippets
- [x] **Smooth scrolling in very long notes**: only the blocks near the screen are drawn
- [x] **App icon**, and a document icon for `.md` files

## 2. Confidence

- [x] **Back up the code**: on GitHub
- [ ] **Check what has never been tried on screen**
  - [x] Light theme
  - [ ] Drag and drop of files and folders: tested from the point where macOS hands over the files; a real drag from Finder is still to be tried
  - [x] Video and audio embeds
  - [x] Opening PDFs and other attachments from links
  - [x] Collapsed callouts, footnotes, image zoom
- [x] **Automated interface tests**: startup, opening a file, links, back and forward, search, live reload (both startup bugs so far were in the interface, which no test covers)
- [x] **Benchmark for opening and scrolling notes** kept in the repository; so far it only existed in a temporary copy
- [ ] **CI** running the tests on every push: written in `.github/workflows/test.yml`, starts with the first push to GitHub

## 3. Closer to Obsidian

- [x] **Math**: no TeX commands were missing; the failures were all shell and Java text between `$` signs
- [x] **Shell and code text between `$` signs** is shown as text (about 1,870 cases across both vaults)
- [x] **Custom task states** such as `- [/]` and `- [-]`
- [x] **Inline footnotes** `^[text]`
- [x] **Hover preview** of internal links
- [x] **Tag list** in the sidebar
- [x] **Search operators**: `path:`, `file:`, `tag:`, `"exact phrase"`, `-not`
- [x] **Raw HTML blocks** get an `.el-*` wrapper when they close every tag they open
- [x] **Mermaid diagrams**, loaded only for notes that have one
- [x] **Community themes** (checked with Minimal and Adwaita; the latter only styles Linux)
- [x] **Obsidian's reading settings**: all of those that affect how notes look or are listed, updated live

## 4. Linux

- [x] First compile of the port, using `linux/Dockerfile`
- [x] Run the tests there, including the case-sensitive file name test
- [x] Check the window on X11 and Wayland, the Ctrl shortcuts and exporting
- [x] Drag and drop of files
- [x] Flatpak, with the file dialogs and "show in file manager" going through the desktop portal
- [ ] Check on a real desktop: opening web links, attachments and Obsidian from the app
- [x] Test `install-linux.sh`
- [x] Files opened while mdview runs go to its window, as on macOS

## 5. Sharing with others

- [ ] Flatpak: build it in `release.yml`; Flathub needs a licence, metainfo and the crates listed as sources
- [ ] Developer ID signing and notarisation: `release.sh` does both once there is a Developer ID certificate; until then the app is only signed for local use
- [ ] Release builds: `./release.sh` works for macOS (Apple silicon) and Linux; `.github/workflows/release.yml` still needs a first run
- [ ] Choose a licence

## Not planned

- Editing notes: mdview is a viewer; ⌘E opens the note in Obsidian
- Obsidian plugins such as Dataview
- A native toolkit (GPUI, iced, egui, Slint): no CSS engine
- The 0.1 s pause on the first fast scroll of very heavy notes: it is spent in macOS and WebKit graphics, not in this app
