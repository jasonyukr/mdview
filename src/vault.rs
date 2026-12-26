//! Vault index: file list, link resolution, backlinks and full-text search.
use crate::fold;
use ignore::{WalkBuilder, WalkState};
use percent_encoding::percent_decode_str;
use rayon::prelude::*;
use regex::{Regex, RegexBuilder};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, mpsc};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq)]
pub struct Stamp(pub SystemTime, pub u64);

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
    pub strict_breaks: bool,
    pub readable_width: bool,
    pub inline_title: bool,
}

#[derive(Serialize)]
pub struct Hit {
    pub path: String,
    pub count: usize,
    pub lines: Vec<String>,
}

/// Raw link targets per note, reused across rescans when the file is unchanged.
pub type LinkCache = Mutex<HashMap<String, (Stamp, Vec<String>)>>;

pub fn is_note(p: &str) -> bool {
    p.len() > 3 && p.is_char_boundary(p.len() - 3) && p[p.len() - 3..].eq_ignore_ascii_case(".md")
}

/// Attachments the app can show itself: "image", "pdf", "video" or "audio".
pub fn media(p: &str) -> Option<&'static str> {
    Some(match p.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" | "avif" | "heic" | "heif" | "tif" | "tiff" => "image",
        "pdf" => "pdf",
        "mp4" | "mov" | "webm" | "m4v" | "ogv" => "video",
        "mp3" | "wav" | "m4a" | "ogg" | "flac" | "aac" => "audio",
        _ => return None,
    })
}

pub fn read_text(p: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(p)?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}

/// Look and feel chosen in Obsidian: base theme, fonts, accent and the enabled CSS snippets.
pub fn appearance(root: &Path) -> serde_json::Value {
    let dir = root.join(".obsidian");
    let mut a: serde_json::Value = std::fs::read(dir.join("appearance.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(serde_json::Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    let css: Vec<String> = a["enabledCssSnippets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str())
        .filter(|n| !n.contains('/'))
        // Snippets that were deleted stay listed in Obsidian's settings.
        .filter_map(|n| read_text(&dir.join(format!("snippets/{n}.css"))).ok())
        .collect();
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
                        .and_then(|m| Some(Stamp(m.modified().ok()?, m.len())))
                        .unwrap_or(Stamp(SystemTime::UNIX_EPOCH, 0));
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
            Some(Stamp(m.modified().ok()?, m.len()))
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
        let cfg: serde_json::Value = std::fs::read(settings.join(".obsidian/app.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let flag = |k: &str, d: bool| cfg.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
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
            strict_breaks: flag("strictLineBreaks", false),
            readable_width: flag("readableLineLength", true),
            inline_title: flag("showInlineTitle", true),
        }
    }

    pub fn notes(&self) -> impl Iterator<Item = &String> {
        self.files.iter().filter(|f| is_note(f))
    }

    pub fn attachments(&self) -> impl Iterator<Item = (&String, &'static str)> {
        self.files.iter().filter_map(|f| Some((f, media(f)?)))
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
        let scanned: Vec<(String, (Stamp, Vec<String>))> = notes
            .par_iter()
            .map(|&i| {
                let (f, stamp) = (&self.files[i], self.stamps[i]);
                let links = match old.get(f) {
                    Some((s, l)) if *s == stamp => l.clone(),
                    _ => read_text(&self.abs(f)).map(|s| link_targets(&s)).unwrap_or_default(),
                };
                (f.clone(), (stamp, links))
            })
            .collect();
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for (from, (_, links)) in &scanned {
            for l in links {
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

    /// Every word must occur in the note's path or text; attachments are found by path. Gives up when `current` moves past `ticket`.
    pub fn search(&self, query: &str, current: &AtomicU64, ticket: u64) -> Vec<Hit> {
        let words: Vec<String> = fold(query).split_whitespace().map(str::to_owned).collect();
        if words.is_empty() {
            return vec![];
        }
        let build = |w: &str| RegexBuilder::new(w).case_insensitive(true).build().unwrap();
        let each: Vec<Regex> = words.iter().map(|w| build(&regex::escape(w))).collect();
        let any = build(&words.iter().map(|w| regex::escape(w)).collect::<Vec<_>>().join("|"));
        let mut hits: Vec<(bool, Hit)> = self
            .files
            .par_iter()
            .filter(|f| is_note(f) || media(f).is_some())
            .filter_map(|f| {
                if current.load(Ordering::Relaxed) != ticket {
                    return None;
                }
                let path = fold(f);
                let stem = path.rsplit('/').next().unwrap();
                let named = words.iter().all(|w| stem.contains(w.as_str()));
                let text = if is_note(f) { read_text(&self.abs(f)).ok()? } else { String::new() };
                if !each.iter().zip(&words).all(|(r, w)| path.contains(w.as_str()) || r.is_match(&text)) {
                    return None;
                }
                let (mut count, mut lines, mut line_end) = (0, vec![], 0);
                for m in any.find_iter(&text).take(1000) {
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
        LazyLock::new(|| Regex::new(r"\[\[([^\]|#\n]+)[^\]\n]*\]\]|\]\(<([^>\n]+)>|\]\(([^)\s]+)").unwrap());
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
