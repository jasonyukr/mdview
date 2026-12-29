# mdview

A fast, read-only viewer for Obsidian vaults on macOS and Linux. Rust does the indexing, parsing, search, math and highlighting; the system WebKit view draws the page.

**macOS** (14.4 or later)

    ./install-macos.sh          # installs into /Applications, adds it to Finder's "Open With"
    ./bundle.sh                 # or only build mdview.app here
    ./release.sh                # or a zip to hand out, in dist/

**Linux** (X11 or Wayland; tested with WebKitGTK 2.54; needs its 4.1 API; Enterprise Linux 9 does not package that, so use the Flatpak there)

    # Debian/Ubuntu
    sudo apt install build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev
    # Fedora
    sudo dnf install gcc pkgconf gtk3-devel webkit2gtk4.1-devel
    ./install-linux.sh          # installs into ~/.local

    # Any distribution, also those without WebKitGTK 4.1; needs flatpak and flatpak-builder
    ./install-flatpak.sh        # builds and installs a Flatpak for you alone
    ./install-flatpak.sh --bundle   # and writes a .flatpak file to hand out, in dist/

The Flatpak can read your files but not change them; an export may write only the file you choose.

It starts with an empty tab in the last vault, or in Obsidian's most recent one; `mdview <folder or note>` opens another. A note outside any vault opens with its neighbours and the files it links to, using your last vault's look and snippets; the sidebar starts hidden there.
Files opened from Finder or a Linux file manager, or dropped on the window open in tabs, and tabs can show different vaults. ⌘-click or middle-click a note to open it in a new tab; ⌘T, ⌘W, ⇧⌘[ / ⇧⌘], ⌃Tab and ⌘1–9 work as in a browser. The right-click menu has "Close Tab" too. Closing the last tab quits. Tabs are not kept: like a browser, mdview starts with an empty one.
PDFs, images, audio and video appear in the sidebar too and open inside the app; `![[file.pdf#page=3]]` embeds a PDF.

The sliders button at the top right turns Obsidian's look (theme, fonts, text size, accent colour), your CSS snippets and line numbers in code on or off. Line numbers start as the Codeblock Customizer plugin has them, or off without it; `ln:5` after the language starts at 5 and `ln:false` leaves them out.

Very long notes stay smooth because only the part near the screen is drawn. Notes styled with CSS counters or columns are always drawn whole, since they need every block.

⌘P exports a note to a single HTML file and ⇧⌘P to PDF. The PDF is always light, with everything unfolded. The HTML contains all it shows: styles, pictures (also those from the web), audio, video and PDFs, and if you want an outline on the right that marks the section you are reading. PNG pictures go in as lossless WebP, which looks the same and is usually less than half the size. "Compress pictures" goes much further, at the cost of fine detail: PNG, JPEG and WebP pictures keep their width and height but are saved as strongly compressed, lossy WebP; animations, GIF and SVG stay as they are. For both you can choose whether Obsidian's look and your CSS snippets apply, whatever is on screen. In both, links to other notes become plain text. On Linux, links in a PDF cannot be clicked, because WebKitGTK leaves them out.

Search takes several words, `"exact phrases"`, `path:`, `file:`, `tag:`, `-not`, `one OR other` and `/regular expressions/`. Hovering over a link previews the note or section it leads to.

To open notes from Obsidian, add "Open in mdview" to its right-click menu with the small plugin in [`obsidian-plugin/`](obsidian-plugin/README.md).

On Linux the shortcuts use Ctrl instead of Cmd. If the window stays blank (seen with some NVIDIA drivers), start it with `WEBKIT_DISABLE_DMABUF_RENDERER=1`.

**Development**

    cargo test                  # renderer, index and snippet tests
    cargo test --features ui-test --test ui -- --test-threads=1     # drives the real window
    cargo run --release --example bench -- <vault>                  # index, search, render
    MDVIEW_BENCH=<vault> cargo test --release --features ui-test --test ui -- --ignored --nocapture   # open, scroll

## Obsidian support
Wikilinks, embeds, callouts, highlights in all colours, comments, tags, block ids, footnotes, math, properties, tasks (also custom states), inline footnotes, Mermaid diagrams, backlinks, bookmarks.
Lines of code marked with `hl:3,5-7`, as for the Codeblock Customizer plugin, are tinted.
Text that only looks like HTML, such as `<init>` in a stack trace, is shown as in the editor; the reading view leaves it out.
From `.obsidian`: community theme (or the colours of Obsidian's default one) and enabled CSS snippets (live reload), base theme, fonts, text size, accent colour, `cssclasses`, and every setting that affects reading: line width, inline title, properties in document, strict line breaks, indentation guides, tab size, right-to-left, folding of headings and lists, excluded files, all file extensions, and the file explorer's sort order. The sidebar shows the icons of the Iconize plugin, and callouts of your own from the Admonition plugin have their colour and icon. Changes made in Obsidian show up at once. Without Obsidian its defaults apply, with the system fonts at 16 px.
Hover over a heading or a list item for its fold arrow.
The page uses Obsidian's reading-view structure (`.el-*` wrappers, `.markdown-preview-sizer`, `data-href`, `data-heading`) and its CSS variables, so most reading-view snippets work unchanged. Editor-only selectors (`.cm-*`, `.HyperMD-*`) have no effect.
A `<style>` block inside a note applies to that note only. Scripts never run.

Web pages, YouTube videos and posts on X that a note embeds are shown as links, so that opening a note contacts none of them.

Not supported: plugins (Dataview etc.), Bases, Canvas, embedded searches, links inside Mermaid diagrams, editing.

## Layout
`src/vault.rs` index, links, search · `src/render.rs` Markdown to HTML · `src/export.rs` HTML export · `src/pdf.rs`, `src/pdf_linux.rs` PDF · `src/platform.rs` per-OS paths and file opening · `src/main.rs` window and local API · `ui/` interface · `obsidian-plugin/` menu item for Obsidian

## Licence
mdview is under the [MIT licence](LICENSE). It includes [Lucide](https://lucide.dev) icons (ISC), [Mermaid](https://mermaid.js.org) (MIT) and [libwebp](https://developers.google.com/speed/webp) (BSD); their licences are in `assets/`.
