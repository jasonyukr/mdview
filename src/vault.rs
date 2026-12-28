//! Vault index: file list, link resolution, backlinks and full-text search.
use crate::fold;
use ignore::{WalkBuilder, WalkState};
use percent_encoding::percent_decode_str;
use rayon::prelude::*;
use regex::{Regex, RegexBuilder};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, mpsc};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq)]
pub struct Stamp {
    pub modified: SystemTime,
    pub created: SystemTime,
    pub len: u64,
}

impl Stamp {
    fn of(m: &std::fs::Metadata) -> Option<Stamp> {
        let modified = m.modified().ok()?;
        // Not every file system records when a file was created.
        Some(Stamp { modified, created: m.created().unwrap_or(modified), len: m.len() })
    }
}

/// What Obsidian's settings say about reading, with Obsidian's defaults for whatever is not set.
#[derive(Clone, PartialEq, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    pub strict_line_breaks: bool,
    pub readable_line_length: bool,
    pub show_inline_title: bool,
    pub show_properties: bool,
    pub show_indent_guide: bool,
    pub right_to_left: bool,
    pub tab_size: u64,
    pub fold_heading: bool,
    pub fold_indent: bool,
    pub show_unsupported_files: bool,
    pub user_ignore_filters: Vec<String>,
    /// The file explorer's order, such as `alphabetical` or `byModifiedTimeReverse`.
    pub sort_order: String,
    /// Whether the Codeblock Customizer plugin numbers the lines of code, and the languages it leaves alone, such as `ad-*`.
    pub line_numbers: bool,
    pub plain_code: Vec<String>,
    /// What the Iconize plugin (obsidian-icon-folder) shows before files and folders: an SVG or an emoji, and its colour.
    pub icons: BTreeMap<String, (String, Option<String>)>,
    /// The colours and icons of the user's own callouts in the Admonition plugin, as CSS.
    pub callouts: String,
    pub bookmarks: Vec<Bookmark>,
}

/// An entry of Obsidian's bookmarks: a "file", "folder", "search" or "group", whose entries follow one level deeper.
#[derive(Clone, PartialEq, Debug, Serialize)]
pub struct Bookmark {
    pub kind: String,
    pub depth: usize,
    pub title: String,
    /// The path or the query.
    pub to: String,
    /// The id of the heading or block.
    pub anchor: String,
}

impl Prefs {
    /// Reads the settings of the vault at `root`, which need not be one.
    pub fn read(root: &Path) -> Prefs {
        let json = |f: &str| -> serde_json::Value {
            std::fs::read(root.join(".obsidian").join(f)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
        };
        let app = json("app.json");
        let flag = |k: &str, d: bool| app[k].as_bool().unwrap_or(d);
        let filters = app["userIgnoreFilters"].as_array().into_iter().flatten().filter_map(|f| f.as_str());
        let plugins = json("community-plugins.json");
        let has = |name: &str| plugins.as_array().is_some_and(|a| a.iter().any(|p| p == name));
        let on = has("codeblock-customizer");
        let plugin = if on { json("plugins/codeblock-customizer/data.json") } else { Default::default() };
        let plain = plugin["ExcludeLangs"].as_str().unwrap_or("dataview, ad-*").split(',');
        Prefs {
            icons: if has("obsidian-icon-folder") { icons(root, &json("plugins/obsidian-icon-folder/data.json")) } else { Default::default() },
            callouts: if has("obsidian-admonition") { callouts(&json("plugins/obsidian-admonition/data.json")) } else { String::new() },
            bookmarks: if json("core-plugins.json")["bookmarks"] == false { vec![] } else { bookmarks(&json("bookmarks.json")["items"], 0) },
            line_numbers: on && plugin["pluginSettings"]["codeblock"]["enableLineNumbers"].as_bool().unwrap_or(true),
            plain_code: plain.map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty()).collect(),
            strict_line_breaks: flag("strictLineBreaks", false),
            readable_line_length: flag("readableLineLength", true),
            show_inline_title: flag("showInlineTitle", true),
            // "source" only concerns the editor.
            show_properties: app["propertiesInDocument"] != "hidden",
            show_indent_guide: flag("showIndentGuide", true),
            right_to_left: flag("rightToLeft", false),
            tab_size: app["tabSize"].as_u64().unwrap_or(4).clamp(1, 16),
            fold_heading: flag("foldHeading", true),
            fold_indent: flag("foldIndent", true),
            show_unsupported_files: flag("showUnsupportedFiles", false),
            user_ignore_filters: filters.map(|f| f.trim().to_owned()).filter(|f| !f.is_empty()).collect(),
            sort_order: explorer_order(&json("workspace.json")).unwrap_or("alphabetical").to_owned(),
        }
    }
}

fn bookmarks(items: &serde_json::Value, depth: usize) -> Vec<Bookmark> {
    let mut out = vec![];
    for i in items.as_array().into_iter().flatten() {
        let text = |k: &str| i[k].as_str().unwrap_or("").to_owned();
        let kind = text("type");
        let to = match kind.as_str() {
            "file" | "folder" => text("path"),
            "search" => text("query"),
            "group" => String::new(),
            _ => continue, // a graph or a web page
        };
        let anchor = Some(text("subpath")).filter(|s| !s.is_empty()).map(|s| crate::render::anchor_id(&s)).unwrap_or_default();
        out.push(Bookmark { kind, depth, title: text("title"), to, anchor });
        if depth < 20 {
            out.extend(bookmarks(&i["items"], depth + 1));
        }
    }
    out
}

fn callouts(data: &serde_json::Value) -> String {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());
    static PICTURE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^data:image/[\w+.;,/=-]+$").unwrap());
    let mut css = String::new();
    for a in data["userAdmonitions"].as_object().into_iter().flatten().map(|(_, a)| a) {
        let Some(kind) = a["type"].as_str().filter(|t| !t.contains(['"', '\\', '<', '\n'])) else { continue };
        css += &format!(".callout[data-callout=\"{}\"]{{", kind.to_lowercase());
        let color: Vec<_> = NUMBER.find_iter(a["color"].as_str().unwrap_or("")).map(|m| m.as_str()).collect();
        if color.len() == 3 && data["injectColor"] != false && a["injectColor"] != false {
            css += &format!("--callout-color:{};", color.join(","));
        }
        let name = a["icon"]["name"].as_str().unwrap_or("");
        if a["icon"]["type"] == "obsidian" && !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            css += &format!("--callout-icon:{name};");
        } else if PICTURE.is_match(name) {
            css += &format!("--callout-icon:\"<svg viewBox='0 0 24 24'><image href='{name}' width='24' height='24'/></svg>\";");
        }
        css += "}\n";
    }
    css
}

/// The icons chosen for paths, from the packs the plugin has unpacked: "SiRust" is `Rust.svg` in `simple-icons`.
fn icons(root: &Path, data: &serde_json::Value) -> BTreeMap<String, (String, Option<String>)> {
    use unicode_normalization::UnicodeNormalization;
    let settings = &data["settings"];
    let packs = root.join(settings["iconPacksPath"].as_str().unwrap_or(".obsidian/icons"));
    // The prefix of a pack is made of the first letters of its words, or the first two of its only one.
    let prefix = |pack: &str| -> String {
        let short: String = if pack.contains('-') { pack.split('-').filter_map(|w| w.chars().next()).collect() } else { pack.chars().take(2).collect() };
        short.char_indices().map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c }).collect()
    };
    let names = std::fs::read_dir(&packs).into_iter().flatten().flatten().filter_map(|d| d.file_name().into_string().ok());
    let packs: Vec<_> = names.map(|n| (prefix(&n), packs.join(n))).collect();
    let picture = |name: &str| -> Option<String> {
        if !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return (!name.contains(|c: char| c.is_ascii_alphabetic())).then(|| name.to_owned()); // an emoji
        }
        let start = name.char_indices().skip(1).find(|(_, c)| !c.is_ascii_lowercase())?.0;
        let (pack, rest) = name.split_at(start);
        if let Some(svg) = packs.iter().filter(|p| p.0 == pack).find_map(|p| std::fs::read_to_string(p.1.join(format!("{rest}.svg"))).ok()) {
            return svg.find("<svg").map(|i| svg[i..].to_owned());
        }
        // Lucide's come with Obsidian, and with this app.
        let mut kebab = String::new();
        for c in rest.chars() {
            if !kebab.is_empty() && !c.is_ascii_lowercase() && !(c.is_ascii_digit() && kebab.ends_with(|d: char| d.is_ascii_digit())) {
                kebab.push('-');
            }
            kebab.push(c.to_ascii_lowercase());
        }
        let body = (pack == "Li").then(|| crate::icon(&kebab))??;
        Some(format!("<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{body}</svg>"))
    };
    let one = |(path, v): (&String, &serde_json::Value)| {
        let icon = picture(v.as_str().or_else(|| v["iconName"].as_str())?)?;
        let color = v["iconColor"].as_str().or_else(|| settings["iconColor"].as_str()).map(str::to_owned);
        Some((path.nfc().collect(), (icon, color)))
    };
    data.as_object().into_iter().flatten().filter(|(path, _)| *path != "settings").filter_map(one).collect()
}

/// The order is part of the file explorer's pane, somewhere in the saved window layout.
fn explorer_order(v: &serde_json::Value) -> Option<&str> {
    match v {
        serde_json::Value::Object(o) if v["type"] == "file-explorer" => o.get("state")?["sortOrder"].as_str(),
        serde_json::Value::Object(o) => o.values().find_map(explorer_order),
        serde_json::Value::Array(a) => a.iter().find_map(explorer_order),
        _ => None,
    }
}

#[derive(Clone)]
pub struct Vault {
    /// Set by the app; part of file URLs, since several vaults can be open.
    pub id: u64,
    pub root: PathBuf,
    pub name: String,
    /// Set when a single note outside any vault was opened.
    pub loose: Option<String>,
    /// The vault whose `.obsidian` folder applies; differs from `root` only for loose notes.
    pub settings: PathBuf,
    /// Paths relative to the root, `/`-separated, exactly as stored on disk.
    pub files: Vec<String>,
    stamps: Vec<Stamp>,
    by_path: HashMap<String, u32>,
    by_name: HashMap<String, Vec<u32>>,
    pub prefs: Prefs,
}

#[derive(Serialize)]
pub struct Hit {
    pub path: String,
    pub count: usize,
    pub lines: Vec<String>,
}

/// Raw link targets and tags per note, reused across rescans when the file is unchanged.
pub type LinkCache = Mutex<HashMap<String, (Stamp, Scan)>>;

#[derive(Clone, Default)]
pub struct Scan {
    links: Vec<String>,
    tags: Vec<String>,
}

/// One part of a search query. Everything is already case-folded.
enum Term {
    /// A word, or several in quotes.
    Text(Regex, String),
    /// A regular expression between slashes.
    Pattern(Regex),
    Path(String),
    File(String),
    Tag(String),
}

/// `word "exact phrase" /regex/ path:folder file:name tag:#tag -not OR other`, as in Obsidian.
/// Of the groups between each `OR`, one has to match with all its terms.
fn parse_query(q: &str) -> Vec<Vec<(bool, Term)>> {
    use unicode_normalization::UnicodeNormalization;
    // A pattern ends with the word, so that a path such as /usr/bin/ is only text.
    static R: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(-?)(?:((?i)path|file|tag):)?(?:"([^"]*)"?|/((?:[^/\\\s]|\\.)(?:[^/\\]|\\.)*)/(?:\s|$)|(\S+))"#).unwrap());
    let mut groups = vec![vec![]];
    for c in R.captures_iter(&q.nfc().collect::<String>()) {
        let not = !c[1].is_empty();
        let op = c.get(2).map(|m| m.as_str().to_ascii_lowercase());
        if &c[0] == "OR" {
            groups.push(vec![]);
            continue;
        }
        if let (Some(p), None) = (c.get(4), &op)
            && let Ok(r) = matcher(p.as_str())
        {
            groups.last_mut().unwrap().push((not, Term::Pattern(r)));
            continue;
        }
        let v = c.get(3).or(c.get(5)).map(|m| m.as_str().to_owned()).unwrap_or_else(|| format!("/{}/", &c[4]));
        let v = fold(v.trim_end_matches('"'));
        // An operator still being typed must not empty the results.
        if v.is_empty() || matches!(v.as_str(), "path:" | "file:" | "tag:") {
            continue;
        }
        let t = match op.as_deref() {
            Some("path") => Term::Path(v),
            Some("file") => Term::File(v),
            Some("tag") => Term::Tag(v.trim_start_matches('#').to_owned()),
            _ => Term::Text(matcher(&regex::escape(&v)).unwrap(), v),
        };
        groups.last_mut().unwrap().push((not, t));
    }
    groups.retain(|g| !g.is_empty());
    groups
}

fn matcher(pattern: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(pattern).case_insensitive(true).multi_line(true).build()
}

/// `#tags` in the text and `tags:` in the properties, without the `#`.
pub fn tags(text: &str) -> Vec<String> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:^|\s)#((?:[\p{L}\p{N}_/\-]|[\p{S}&&[^\x00-\x7f]])(?:[\p{L}\p{M}\p{N}_/\-\x{200d}]|[\p{S}&&[^\x00-\x7f]])*)").unwrap());
    static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?im)^tags?[ \t]*:[ \t]*(.*(?:\n[ \t]*-[ \t].*)*)").unwrap());
    let (mut out, mut fence) = (vec![], None);
    let mut body = text;
    if let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))
        && let Some(end) = rest.find("\n---")
    {
        body = &rest[end + 4..];
        if let Some(c) = KEY.captures(&rest[..end]) {
            // As in Obsidian, an entry of a list is no tag when it has spaces. Without a list they separate tags.
            let list = c[1].starts_with('[') || c[1].trim_start().starts_with("- ");
            let split = |c: char| matches!(c, '\n' | ',' | '[' | ']') || c == ' ' && !list;
            let entry = |t: &str| t.trim().trim_start_matches("- ").trim().trim_matches(['"', '\'', '#']).to_owned();
            out.extend(c[1].split(split).map(entry).filter(|t| !t.is_empty() && !t.contains(' ')));
        }
    }
    for line in body.lines() {
        let t = line.trim_start_matches([' ', '\t', '>']);
        let mark = ["```", "~~~"].into_iter().find(|m| t.starts_with(m));
        if mark.is_some() && (fence.is_none() || fence == mark) {
            fence = if fence.is_none() { mark } else { None };
        }
        if fence.is_some() || !line.contains('#') {
            continue;
        }
        // Tags in `code` do not count.
        for (i, part) in line.split('`').enumerate() {
            if i % 2 == 0 {
                out.extend(TAG.captures_iter(part).map(|c| c[1].to_owned()).filter(|t| t.chars().any(|c| !c.is_numeric())));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn is_note(p: &str) -> bool {
    p.len() > 3 && p.is_char_boundary(p.len() - 3) && p[p.len() - 3..].eq_ignore_ascii_case(".md")
}

/// Attachments the app can show itself: "image", "pdf", "video" or "audio".
pub fn media(p: &str) -> Option<&'static str> {
    Some(match p.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif" | "heic" | "heif" | "tif" | "tiff" => "image",
        "pdf" => "pdf",
        "mp4" | "mov" | "webm" | "m4v" | "ogv" | "mkv" => "video",
        "mp3" | "wav" | "m4a" | "ogg" | "flac" | "aac" | "3gp" => "audio",
        _ => return None,
    })
}

/// Whether a file or folder from outside can be shown. Hidden parts of a vault, such as its trash,
/// are not in the index, so nothing in them can.
pub fn can_open(p: &Path) -> bool {
    let known = |n: &str| is_note(n) || media(n).is_some();
    let (root, loose) = root_for(p);
    let hidden = |p: &Path| p.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    p.is_dir() || (p.is_file() && p.to_str().is_some_and(known) && (loose || !p.strip_prefix(&root).is_ok_and(hidden)))
}

pub fn read_text(p: &Path) -> std::io::Result<String> {
    use unicode_normalization::UnicodeNormalization;
    let bytes = std::fs::read(p)?;
    let text = String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    // Korean pasted from macOS may consist of single letters (U+1100 to U+11FF), which no search would find.
    let apart = text.as_bytes().windows(2).any(|b| b[0] == 0xe1 && (0x84..=0x87).contains(&b[1]));
    Ok(if apart { text.nfc().collect() } else { text })
}

/// Look and feel chosen in Obsidian: base theme, fonts, accent, community theme and the enabled CSS
/// snippets. `css` holds the theme, if any, and then the snippets, which may override it.
/// `themed` says that there is a community theme, `stock` that Obsidian's
/// default one applies, also below a community theme, which need not set every colour.
pub fn appearance(root: &Path) -> serde_json::Value {
    let dir = root.join(".obsidian");
    let mut a: serde_json::Value = std::fs::read(dir.join("appearance.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let theme = a["cssTheme"].as_str().filter(|n| !n.is_empty() && !n.contains('/'));
    let theme = theme.and_then(|n| read_text(&dir.join(format!("themes/{n}/theme.css"))).ok());
    a["themed"] = theme.is_some().into();
    // Obsidian's own theme is part of the program, so its colours are in style.css.
    a["stock"] = dir.is_dir().into();
    let snippets = a["enabledCssSnippets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str())
        .filter(|n| !n.contains('/'))
        // Snippets that were deleted stay listed in Obsidian's settings.
        .filter_map(|n| read_text(&dir.join(format!("snippets/{n}.css"))).ok());
    let css: Vec<String> = theme.into_iter().chain(snippets).collect();
    a["css"] = css.into();
    a
}

/// Where a path belongs: its vault, or for a note outside any vault, `loose` with the
/// enclosing repository (so `../images` links work) or simply the note's own folder.
pub fn root_for(path: &Path) -> (PathBuf, bool) {
    let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    if let Some(v) = dir.ancestors().find(|d| d.join(".obsidian").is_dir()) {
        return (v.to_path_buf(), false);
    }
    if path.is_dir() {
        return (dir.to_path_buf(), false);
    }
    (dir.ancestors().find(|d| d.join(".git").exists()).unwrap_or(dir).to_path_buf(), true)
}

impl Vault {
    pub fn open(root: &Path) -> Vault {
        let (tx, rx) = mpsc::channel();
        WalkBuilder::new(root).standard_filters(false).hidden(true).follow_links(true).build_parallel().run(|| {
            let tx = tx.clone();
            Box::new(move |e| {
                if let Ok(e) = e
                    && e.file_type().is_some_and(|t| t.is_file())
                    && let Ok(rel) = e.path().strip_prefix(root)
                    && let Some(rel) = rel.to_str()
                {
                    let stamp = e
                        .metadata()
                        .ok()
                        .and_then(|m| Stamp::of(&m))
                        .unwrap_or(Stamp { modified: SystemTime::UNIX_EPOCH, created: SystemTime::UNIX_EPOCH, len: 0 });
                    let _ = tx.send((rel.to_owned(), stamp));
                }
                WalkState::Continue
            })
        });
        drop(tx);
        Self::build(root, rx.into_iter().collect(), None, root)
    }

    /// A single note outside a vault: index the notes beside it and whatever it links to,
    /// never the whole folder tree, which could be someone's home directory. Reading settings
    /// and snippets come from the vault at `settings`.
    pub fn open_loose(root: &Path, note: &str, settings: &Path) -> Vault {
        const LIMIT: usize = 500;
        static SRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)<(?:img|video|audio|source)\b[^>]*?\ssrc\s*=\s*["']([^"']+)"#).unwrap());
        let stamp = |rel: &str| {
            let m = std::fs::metadata(root.join(rel)).ok().filter(|m| m.is_file())?;
            Stamp::of(&m)
        };
        let mut found: HashMap<String, Stamp> = HashMap::new();
        let dir = note.rsplit_once('/').map_or("", |x| x.0);
        for e in std::fs::read_dir(root.join(dir)).into_iter().flatten().flatten() {
            if let Some(n) = e.file_name().to_str()
                && is_note(n)
                && !n.starts_with('.')
                && let Some(rel) = join(dir, n)
                && let Some(s) = stamp(&rel)
            {
                found.insert(rel, s);
            }
        }
        found.extend(stamp(note).map(|s| (note.to_owned(), s)));
        let mut queue = vec![note.to_owned()];
        while let Some(from) = queue.pop() {
            let Ok(text) = read_text(&root.join(&from)) else { continue };
            let dir = from.rsplit_once('/').map_or("", |x| x.0);
            let html = SRC.captures_iter(&text).map(|c| decode(&c[1])).filter(|u| !is_external(u));
            for t in link_targets(&text).into_iter().chain(html) {
                for t in [format!("{t}.md"), t] {
                    if found.len() < LIMIT
                        && let Some(rel) = join(dir, &t)
                        && !rel.split('/').any(|c| c.starts_with('.'))
                        && !found.contains_key(&rel)
                        && let Some(s) = stamp(&rel)
                    {
                        if is_note(&rel) {
                            queue.push(rel.clone());
                        }
                        found.insert(rel, s);
                    }
                }
            }
        }
        Self::build(root, found.into_iter().collect(), Some(note.to_owned()), settings)
    }

    /// Index again the same way it was opened.
    pub fn reopen(&self) -> Vault {
        let v = match &self.loose {
            Some(n) => Self::open_loose(&self.root, n, &self.settings),
            None => Self::open(&self.root),
        };
        Vault { id: self.id, ..v }
    }

    /// Folders holding indexed files, for watching a loose note without its whole tree.
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut v: Vec<_> = self.files.iter().filter_map(|f| self.abs(f).parent().map(Path::to_path_buf)).collect();
        v.sort();
        v.dedup();
        v
    }

    fn build(root: &Path, mut all: Vec<(String, Stamp)>, loose: Option<String>, settings: &Path) -> Vault {
        all.par_sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let (files, stamps): (Vec<_>, Vec<_>) = all.into_iter().unzip();
        let mut by_path = HashMap::with_capacity(files.len());
        let mut by_name: HashMap<String, Vec<u32>> = HashMap::with_capacity(files.len());
        for (i, f) in files.iter().enumerate() {
            let key = fold(f);
            by_name.entry(key.rsplit('/').next().unwrap().to_owned()).or_default().push(i as u32);
            by_path.insert(key, i as u32);
        }
        Vault {
            id: 0,
            name: root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            root: root.to_path_buf(),
            loose,
            settings: settings.to_path_buf(),
            stamps,
            by_path,
            by_name,
            files,
            prefs: Prefs::read(settings),
        }
    }

    pub fn notes(&self) -> impl Iterator<Item = &String> {
        self.files.iter().filter(|f| is_note(f))
    }

    pub fn attachments(&self) -> impl Iterator<Item = (&String, &'static str)> {
        self.files.iter().filter_map(|f| Some((f, media(f)?)))
    }

    /// Files neither the app nor Obsidian can show, listed only when Obsidian lists them too.
    pub fn others(&self) -> impl Iterator<Item = &String> {
        self.files.iter().filter(|f| self.prefs.show_unsupported_files && !is_note(f) && media(f).is_none())
    }

    pub fn stamp(&self, rel: &str) -> Option<Stamp> {
        self.exact(rel).map(|i| self.stamps[i as usize])
    }

    /// Tells which files Obsidian's "Excluded files" leaves out of search and tags. An entry is the
    /// start of a path, or a regular expression between slashes.
    pub fn excluded(&self) -> impl Fn(&str) -> bool + Sync {
        let one = |f: &String| {
            let re = match f.strip_prefix('/').and_then(|f| f.strip_suffix('/')).filter(|f| !f.is_empty()) {
                Some(re) => re.to_owned(),
                None => format!("^{}", regex::escape(&fold(f))),
            };
            RegexBuilder::new(&re).case_insensitive(true).build().ok()
        };
        let all: Vec<Regex> = self.prefs.user_ignore_filters.iter().filter_map(one).collect();
        move |path| !all.is_empty() && all.iter().any(|r| r.is_match(&fold(path)))
    }

    /// Only indexed files can be reached; this is what keeps `..` and absolute paths out.
    pub fn get(&self, rel: &str) -> Option<&str> {
        self.index(rel).map(|i| self.files[i as usize].as_str())
    }

    /// Case-sensitive file systems may hold both `Note.md` and `note.md`: the exact name wins.
    fn exact(&self, rel: &str) -> Option<u32> {
        self.files.binary_search_by(|f| f.as_str().cmp(rel)).ok().map(|i| i as u32)
    }

    fn index(&self, rel: &str) -> Option<u32> {
        if let Some(i) = self.exact(rel) {
            return Some(i);
        }
        self.by_path.get(&fold(rel)).copied()
    }

    pub fn abs(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn changed_since(&self, old: &Vault) -> Vec<&str> {
        self.files
            .iter()
            .zip(&self.stamps)
            .filter(|(f, s)| old.index(f).is_none_or(|i| old.stamps[i as usize] != **s))
            .map(|(f, _)| f.as_str())
            .collect()
    }

    /// Resolve a link target (no `#anchor`) the way Obsidian does: relative to the
    /// note, then from the vault root, then by file name anywhere in the vault.
    pub fn resolve(&self, target: &str, from: &str) -> Option<&str> {
        self.resolve_index(target, from).map(|i| self.files[i as usize].as_str())
    }

    fn resolve_index(&self, target: &str, from: &str) -> Option<u32> {
        let t = fold(target.trim());
        if t.is_empty() {
            return None;
        }
        let raw = target.trim();
        let raw_dir = from.rsplit_once('/').map_or("", |x| x.0);
        for base in [raw_dir, ""] {
            if let Some(p) = join(base, raw)
                && let Some(i) = self.exact(&p).or_else(|| self.exact(&format!("{p}.md")))
            {
                return Some(i);
            }
        }
        let from = fold(from);
        let dir = from.rsplit_once('/').map_or("", |x| x.0);
        let with_ext = format!("{t}.md");
        for t in [&t, &with_ext] {
            for base in [dir, ""] {
                if let Some(p) = join(base, t)
                    && let Some(&i) = self.by_path.get(&p)
                {
                    return Some(i);
                }
            }
        }
        for t in [&t, &with_ext] {
            let t = join("", t.trim_start_matches("../")).unwrap_or_default();
            let Some(c) = self.by_name.get(t.rsplit('/').next().unwrap()) else { continue };
            let tail = format!("/{t}");
            let best = c
                .iter()
                .filter(|&&i| !t.contains('/') || fold(&self.files[i as usize]).ends_with(&tail))
                .min_by_key(|&&i| self.files[i as usize].len());
            if best.is_some() {
                return best.copied();
            }
        }
        None
    }

    /// Map of file -> notes linking to it.
    pub fn backlinks(&self, cache: &LinkCache) -> HashMap<String, Vec<String>> {
        let old = std::mem::take(&mut *cache.lock().unwrap());
        let notes: Vec<usize> = (0..self.files.len()).filter(|&i| is_note(&self.files[i])).collect();
        let scanned: Vec<(String, (Stamp, Scan))> = notes
            .par_iter()
            .map(|&i| {
                let (f, stamp) = (&self.files[i], self.stamps[i]);
                let links = match old.get(f) {
                    Some((s, l)) if *s == stamp => l.clone(),
                    _ => read_text(&self.abs(f)).map(|s| Scan { links: link_targets(&s), tags: tags(&s) }).unwrap_or_default(),
                };
                (f.clone(), (stamp, links))
            })
            .collect();
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for (from, (_, scan)) in &scanned {
            for l in &scan.links {
                if let Some(to) = self.resolve(l, from)
                    && to != from
                {
                    let v = map.entry(to.to_owned()).or_default();
                    if v.last() != Some(from) {
                        v.push(from.clone());
                    }
                }
            }
        }
        for v in map.values_mut() {
            v.sort();
            v.dedup();
        }
        *cache.lock().unwrap() = scanned.into_iter().collect();
        map
    }

    /// Every tag with the number of notes using it, from the last `backlinks` run. Spellings that
    /// differ only in case are one tag.
    pub fn tag_counts(&self, cache: &LinkCache) -> Vec<(String, usize)> {
        let mut map: HashMap<String, (String, usize)> = HashMap::new();
        let excluded = self.excluded();
        for (_, (_, scan)) in cache.lock().unwrap().iter().filter(|(f, _)| !excluded(f)) {
            let mut own: Vec<_> = scan.tags.iter().map(|t| (fold(t), t)).collect();
            own.dedup_by(|a, b| a.0 == b.0);
            for (k, t) in own {
                let e = map.entry(k).or_insert_with(|| (t.clone(), 0));
                e.1 += 1;
                if *t < e.0 {
                    e.0 = t.clone();
                }
            }
        }
        let mut v: Vec<_> = map.into_values().collect();
        v.sort_by_cached_key(|t| fold(&t.0));
        v
    }

    /// Every word must occur in the note's path or text; attachments are found by path. Gives up when `current` moves past `ticket`.
    pub fn search(&self, query: &str, current: &AtomicU64, ticket: u64) -> Vec<Hit> {
        let groups = parse_query(query);
        if groups.is_empty() {
            return vec![];
        }
        // What to count and show: every word or pattern that may have matched.
        let wanted = groups.iter().flatten().filter_map(|(not, t)| match t {
            Term::Text(r, _) | Term::Pattern(r) if !not => Some(format!("(?:{})", r.as_str())),
            _ => None,
        });
        let any = Some(wanted.collect::<Vec<_>>().join("|")).filter(|p| !p.is_empty()).and_then(|p| matcher(&p).ok());
        let by_tag = groups.iter().flatten().any(|(_, t)| matches!(t, Term::Tag(_)));
        let excluded = self.excluded();
        let mut hits: Vec<(bool, Hit)> = self
            .files
            .par_iter()
            .filter(|f| (is_note(f) || media(f).is_some()) && !excluded(f))
            .filter_map(|f| {
                if current.load(Ordering::Relaxed) != ticket {
                    return None;
                }
                let path = fold(f);
                let stem = path.rsplit('/').next().unwrap();
                let words = |g: &[(bool, Term)]| g.iter().filter_map(|(not, t)| if let (false, Term::Text(_, w)) = (not, t) { Some(stem.contains(w)) } else { None }).all(|b| b);
                let named = groups.iter().any(|g| words(g));
                // The cheap conditions first: they save reading most files.
                let cheap = groups.iter().any(|g| {
                    g.iter().all(|(not, t)| match t {
                        Term::Path(w) => path.contains(w.as_str()) != *not,
                        Term::File(w) => stem.contains(w.as_str()) != *not,
                        _ => true,
                    })
                });
                if !cheap {
                    return None;
                }
                let text = if is_note(f) { read_text(&self.abs(f)).ok()? } else { String::new() };
                let own: Vec<String> = if by_tag && is_note(f) { tags(&text).iter().map(|t| fold(t)).collect() } else { vec![] };
                let holds = |(not, t): &(bool, Term)| {
                    *not != match t {
                        Term::Path(w) => path.contains(w.as_str()),
                        Term::File(w) => stem.contains(w.as_str()),
                        Term::Text(r, w) => path.contains(w.as_str()) || r.is_match(&text),
                        Term::Pattern(r) => r.is_match(&path) || r.is_match(&text),
                        // A tag includes those nested below it.
                        Term::Tag(w) => own.iter().any(|t| t.strip_prefix(w.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))),
                    }
                };
                let all = groups.iter().any(|g| g.iter().all(holds));
                if !all {
                    return None;
                }
                let (mut count, mut lines, mut line_end) = (0, vec![], 0);
                for m in any.iter().flat_map(|r| r.find_iter(&text)).filter(|m| !m.is_empty()).take(1000) {
                    count += 1;
                    if lines.len() < 3 && m.start() >= line_end {
                        let start = text[..m.start()].rfind('\n').map_or(0, |i| i + 1);
                        line_end = text[m.end()..].find('\n').map_or(text.len(), |i| m.end() + i);
                        // Keep the match visible inside very long lines.
                        let before: usize = text[start..m.start()].chars().rev().take(40).map(char::len_utf8).sum();
                        let from = m.start() - before;
                        let mut s: String = text[from..line_end].trim_start().chars().take(160).collect();
                        if from > start {
                            s.insert(0, '…');
                        }
                        lines.push(s);
                    }
                }
                Some((named, Hit { path: f.clone(), count, lines }))
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.count.cmp(&a.1.count)).then(a.1.path.cmp(&b.1.path)));
        hits.truncate(200);
        hits.into_iter().map(|h| h.1).collect()
    }
}

/// Lexically join and normalise; `None` if it climbs above the root.
fn join(base: &str, rel: &str) -> Option<String> {
    let mut parts: Vec<&str> = if rel.starts_with('/') { vec![] } else { base.split('/').filter(|s| !s.is_empty()).collect() };
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

pub fn decode(s: &str) -> String {
    percent_decode_str(s).decode_utf8().map(|c| c.into_owned()).unwrap_or_else(|_| s.to_owned())
}

pub fn is_external(url: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?i:[a-z][a-z0-9+.-]+:|//)").unwrap());
    R.is_match(url)
}

fn link_targets(text: &str) -> Vec<String> {
    static R: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[\[([^\]|#\n]+)[^\]\n]*\]\]|\]\(<([^>\n]+)>|\]\(((?:[^()\s]|\([^()\s]*\))+)").unwrap());
    let mut v: Vec<String> = R
        .captures_iter(text)
        .filter_map(|c| {
            if let Some(w) = c.get(1) {
                return Some(w.as_str().trim_end_matches('\\').to_owned());
            }
            let u = c.get(2).or(c.get(3))?.as_str();
            let u = u.split('#').next().unwrap();
            (!u.is_empty() && !is_external(u)).then(|| decode(u))
        })
        .collect();
    v.sort();
    v.dedup();
    v
}
