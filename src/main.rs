#[cfg_attr(not(target_os = "macos"), path = "pdf_linux.rs")]
mod pdf;
mod platform;

use mdview::export;
use mdview::render::{self, Doc, stem};
use mdview::vault::{LinkCache, Prefs, Vault, appearance, can_open, is_note, read_text, root_for};
#[cfg(target_os = "macos")]
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Window, WindowBuilder};
use wry::http::{Request, Response, header};
use wry::{DragDropEvent, WebViewBuilder};

const ORIGIN: &str = "mdview://localhost";

enum Msg {
    Ready,
    Js(String),
    Drag,
    Zoom,
    Title(String),
    PickFolder,
    Quit,
    /// Close the window and all its tabs, so that the next launch starts without any.
    Shut,
    /// Click the window's close button.
    #[cfg(feature = "ui-test")]
    PressClose,
    Open(PathBuf),
    /// Launched again, perhaps with something to open.
    #[cfg(not(target_os = "macos"))]
    Again(PathBuf),
    /// Whether the page takes input; not while a file dialog is open.
    #[cfg(not(target_os = "macos"))]
    Input(bool),
    /// Ask where to save a note, as "pdf" or "html"; the text is its title.
    Export(&'static str, String),
    Print,
}

/// An open vault, or a loose note with its neighbours. Tabs refer to it by id.
struct Space {
    id: u64,
    root: PathBuf,
    loose: bool,
    vault: Mutex<Option<Arc<Vault>>>,
    loaded: Condvar,
    closed: AtomicBool,
    links: LinkCache,
    backlinks: Mutex<HashMap<String, Vec<String>>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
}

impl Space {
    /// Waits until the first index is ready.
    fn vault(&self) -> Arc<Vault> {
        let mut v = self.vault.lock().unwrap();
        loop {
            match &*v {
                Some(v) => return v.clone(),
                None => v = self.loaded.wait(v).unwrap(),
            }
        }
    }

    fn peek(&self) -> Option<Arc<Vault>> {
        self.vault.lock().unwrap().clone()
    }

    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }
}

/// Requests to show something, handed to the page in order.
struct Opens {
    list: Vec<Value>,
    /// The first request is still on its way, so the page should wait for it.
    expected: bool,
}

struct App {
    spaces: Mutex<Vec<Arc<Space>>>,
    next_space: AtomicU64,
    opens: Mutex<Opens>,
    arrived: Condvar,
    docs: Mutex<VecDeque<(u64, Arc<Doc>)>>,
    next_doc: AtomicU64,
    search: AtomicU64,
    /// Tabs open when the app last quit: `{path, y}`.
    tabs: Vec<Value>,
    config: Mutex<Value>,
    config_path: PathBuf,
    nonce: String,
    /// Where the export under way goes.
    target: Mutex<Option<PathBuf>>,
    /// A file dialog is open.
    asking: AtomicBool,
    /// The window was closed with its tabs; what the page still reports about them is too late.
    shut: AtomicBool,
    proxy: Mutex<EventLoopProxy<Msg>>,
}

type Res = Response<Vec<u8>>;

impl App {
    fn send(&self, m: Msg) {
        let _ = self.proxy.lock().unwrap().send_event(m);
    }

    fn space(&self, id: u64) -> Option<Arc<Space>> {
        self.spaces.lock().unwrap().iter().find(|s| s.id == id).cloned()
    }

    /// Open a folder, or a note together with the vault around it. `here` reuses the current tab.
    fn open(self: &Arc<Self>, path: &Path, here: bool) {
        let Ok(path) = path.canonicalize() else { return self.request(None) };
        let (space, note, stale) = self.space_for(&path);
        if !space.loose {
            self.save(|c| c["vault"] = json!(space.root));
        }
        let request = Some(json!({"space": space.id, "note": note, "here": here}));
        if !stale {
            // For a new space the page asks for it right away and waits for the index there.
            return self.request(request);
        }
        let app = self.clone();
        std::thread::spawn(move || {
            app.refresh(&space);
            app.request(request);
        });
    }

    /// The space showing a path, started if needed, and the note's place in it. The flag says
    /// that the note is newer than the space's index.
    fn space_for(self: &Arc<Self>, path: &Path) -> (Arc<Space>, Option<String>, bool) {
        let (root, loose) = root_for(path);
        let note = path.is_file().then(|| path.strip_prefix(&root).unwrap().to_string_lossy().into_owned());
        let has = |v: &Vault| note.as_ref().is_none_or(|n| v.get(n).is_some());
        let mut all = self.spaces.lock().unwrap();
        let known = all.iter().find(|s| s.root == root && s.loose == loose && (!loose || s.peek().is_some_and(|v| has(&v)))).cloned();
        if let Some(space) = known {
            drop(all);
            let stale = space.peek().is_some_and(|v| !has(&v));
            return (space, note, stale);
        }
        let space = Arc::new(Space {
            id: self.next_space.fetch_add(1, Ordering::Relaxed) + 1,
            root: root.clone(),
            loose,
            vault: Mutex::default(),
            loaded: Condvar::new(),
            closed: AtomicBool::new(false),
            links: LinkCache::default(),
            backlinks: Mutex::default(),
            watcher: Mutex::default(),
        });
        all.push(space.clone());
        drop(all);
        let opened = (space.clone(), note.clone(), false);
        let app = self.clone();
        std::thread::spawn(move || {
            let mut v = match &note {
                Some(n) if loose => {
                    let last = app.config.lock().unwrap()["vault"].as_str().map(PathBuf::from);
                    Vault::open_loose(&root, n, last.as_deref().unwrap_or(&root))
                }
                _ => Vault::open(&root),
            };
            v.id = space.id;
            let v = Arc::new(v);
            *space.vault.lock().unwrap() = Some(v.clone());
            space.loaded.notify_all();
            app.watch(&space, &v);
            app.link_index(&space, &v);
        });
        opened
    }

    fn request(&self, open: Option<Value>) {
        let mut o = self.opens.lock().unwrap();
        o.expected = false;
        o.list.extend(open);
        drop(o);
        self.arrived.notify_all();
        self.send(Msg::Js("app.opens()".into()));
    }

    /// The last tab using a space is gone. Dropping the watcher also ends its thread.
    fn close(&self, id: u64) {
        if self.opens.lock().unwrap().list.iter().any(|o| o["space"] == id) {
            return;
        }
        let mut all = self.spaces.lock().unwrap();
        if let Some(i) = all.iter().position(|s| s.id == id) {
            let s = all.remove(i);
            s.closed.store(true, Ordering::SeqCst);
            s.watcher.lock().unwrap().take();
        }
    }

    fn link_index(&self, space: &Space, v: &Vault) {
        let map = v.backlinks(&space.links);
        *space.backlinks.lock().unwrap() = map;
        self.send(Msg::Js(format!("app.linksReady({})", space.id)));
    }

    /// Index again and tell the page what changed.
    fn refresh(&self, space: &Space) {
        let old = space.vault();
        let new = Arc::new(old.reopen());
        let changed = new.changed_since(&old);
        // An edit moves a note in a sidebar that is sorted by time.
        let files = old.files != new.files || (!changed.is_empty() && new.prefs.sort_order.starts_with("byModified"));
        let prefs = old.prefs != new.prefs;
        if space.closed() || (!files && !prefs && changed.is_empty()) {
            return;
        }
        *space.vault.lock().unwrap() = Some(new.clone());
        if prefs {
            self.send(Msg::Js("app.restyle()".into()));
        }
        self.send(Msg::Js(format!("app.changed({},{},{files})", space.id, json!(changed))));
        self.link_index(space, &new);
    }

    /// Read Obsidian's settings again. Loose notes borrow another vault's, so this covers all spaces.
    fn settings(&self) {
        let mut any = false;
        for space in self.spaces.lock().unwrap().clone() {
            let mut v = space.vault.lock().unwrap();
            if let Some(old) = &*v {
                let prefs = Prefs::read(&old.settings);
                if prefs != old.prefs {
                    let mut new = (**old).clone();
                    new.prefs = prefs;
                    *v = Some(Arc::new(new));
                    any = true;
                }
            }
        }
        // Obsidian saves its window layout all the time; mostly nothing that matters here changed.
        if any {
            self.send(Msg::Js("app.restyle()".into()));
        }
    }

    fn watch(self: &Arc<Self>, space: &Arc<Space>, v: &Vault) {
        let root = v.root.as_path();
        let (tx, rx) = mpsc::channel();
        let base = root.to_path_buf();
        let Ok(mut w) = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            if let Ok(e) = e {
                let hidden = |p: &PathBuf| {
                    p.strip_prefix(&base).is_ok_and(|r| r.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')))
                };
                if e.kind.is_access() {
                    return;
                }
                let config = base.join(".obsidian");
                // Linux reports a new folder, but not always what was put into it right away.
                if e.paths.contains(&config) {
                    let _ = tx.send(Change::Settings);
                    let _ = tx.send(Change::Style);
                }
                let kind = |p: &PathBuf| {
                    if ["app.json", "workspace.json"].iter().any(|f| *p == config.join(f)) {
                        Some(Change::Settings)
                    } else if p.starts_with(config.join("snippets")) || p.starts_with(config.join("themes")) || *p == config.join("appearance.json") {
                        Some(Change::Style)
                    } else {
                        (!hidden(p)).then_some(Change::Files)
                    }
                };
                for k in e.paths.iter().filter_map(kind) {
                    let _ = tx.send(k);
                }
            }
        }) else {
            return;
        };
        if v.loose.is_some() {
            for d in v.folders() {
                let _ = w.watch(&d, RecursiveMode::NonRecursive);
            }
        } else if w.watch(root, RecursiveMode::Recursive).is_err() {
            return;
        }
        *space.watcher.lock().unwrap() = Some(w);
        if space.closed() {
            space.watcher.lock().unwrap().take();
        }
        let (app, space) = (self.clone(), space.clone());
        // Ends when the watcher (and its sender) is dropped.
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut all = vec![first];
                while let Ok(k) = rx.recv_timeout(Duration::from_millis(150)) {
                    if !all.contains(&k) {
                        all.push(k);
                    }
                }
                if all.contains(&Change::Settings) {
                    app.settings();
                }
                if all.contains(&Change::Style) {
                    app.send(Msg::Js("app.restyle()".into()));
                }
                if all.contains(&Change::Files) && !space.closed() {
                    app.refresh(&space);
                }
            }
        });
    }

    /// An export is over. On success the new file is shown in the file manager.
    fn exported(&self, r: Result<&Path, String>, missing: usize) {
        let text = match r {
            Ok(p) => {
                platform::reveal(p);
                (missing > 0).then(|| format!("Saved, but {missing} {} could not be included", if missing == 1 { "file" } else { "files" }))
            }
            Err(e) => Some(format!("The note could not be saved: {e}")),
        };
        self.send(Msg::Js(format!("app.exported({})", json!(text))));
    }

    /// The user chose where to export to.
    fn export_to(&self, kind: &str, p: PathBuf) {
        let full = export::with_extension(p.clone(), kind);
        if full != p && full.exists() {
            // The dialog did not ask about replacing this one.
            self.exported(Err(format!("{} already exists", full.display())), 0);
        } else {
            *self.target.lock().unwrap() = Some(full);
            self.send(Msg::Js(format!("app.export({})", json!(kind))));
        }
    }

    /// Shows a file dialog, one at a time. On macOS that has to happen on the main thread. Elsewhere
    /// waiting there would freeze the window behind the dialog, so it only stops taking input.
    fn dialog(self: &Arc<Self>, f: impl FnOnce(&Arc<Self>) + Send + 'static) {
        if self.asking.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = self.clone();
        let run = move || {
            f(&app);
            app.asking.store(false, Ordering::SeqCst);
        };
        #[cfg(target_os = "macos")]
        run();
        #[cfg(not(target_os = "macos"))]
        {
            self.send(Msg::Input(false));
            let app = self.clone();
            std::thread::spawn(move || {
                run();
                app.send(Msg::Input(true));
            });
        }
    }

    /// Finish the page's HTML with the files it lists and save it.
    fn export_html(&self, m: &Value) {
        use rayon::prelude::*;
        let Some(path) = self.target.lock().unwrap().take() else { return self.exported(Err("no file was chosen".into()), 0) };
        let urls: Vec<&str> = m["urls"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let get = |u: &&str| match u.strip_prefix(ORIGIN) {
            Some(p) => {
                let (id, rel) = p.split(['?', '#']).next()?.strip_prefix("/file/")?.split_once('/')?;
                let v = self.space(id.parse().ok()?)?.vault();
                export::read(&v.abs(v.get(&mdview::vault::decode(rel))?))
            }
            None => export::download(u),
        };
        let files: Vec<_> = urls.par_iter().map(|u| get(u).map(export::compact)).collect();
        let missing = files.iter().filter(|f| f.is_none()).count();
        let r = match (m["html"].as_str(), m["token"].as_str().filter(|t| !t.is_empty())) {
            (Some(html), Some(token)) => export::save(&path, html, token, &files).map_err(|e| e.to_string()),
            _ => Err("the page sent nothing".into()),
        };
        self.exported(r.map(|_| path.as_path()), missing);
    }

    fn save(&self, f: impl FnOnce(&mut Value)) {
        let mut c = self.config.lock().unwrap();
        f(&mut c);
        if let Some(d) = self.config_path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = self.config_path.with_extension("tmp");
        if std::fs::write(&tmp, c.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &self.config_path);
        }
    }

    /// Forgets the open tabs, as closing a browser window does.
    fn shut(&self) {
        self.save(|c| {
            self.shut.store(true, Ordering::SeqCst);
            c["tabs"] = json!({"active": 0, "list": []});
        });
    }

    fn save_window(&self, w: &Window) {
        if w.fullscreen().is_some() || w.is_minimized() {
            return;
        }
        // A zoomed macOS window is just a big one; elsewhere the size to go back to must be kept.
        if !cfg!(target_os = "macos") && w.is_maximized() {
            return self.save(|c| {
                if !c["window"].is_object() {
                    c["window"] = json!({});
                }
                c["window"]["max"] = json!(true);
            });
        }
        let scale = w.scale_factor();
        // On macOS the web view replaces the view `inner_size` measures, which then never changes;
        // the content fills the whole window there, so the outer size is the same thing.
        let size = if cfg!(target_os = "macos") { w.outer_size() } else { w.inner_size() }.to_logical::<f64>(scale);
        let mut v = json!({"w": size.width, "h": size.height});
        if let Ok(p) = w.outer_position() {
            let p = p.to_logical::<f64>(scale);
            v["x"] = json!(p.x);
            v["y"] = json!(p.y);
        }
        self.save(|c| c["window"] = v);
    }

    fn handle(self: &Arc<Self>, req: &Request<Vec<u8>>) -> Res {
        let path = req.uri().path();
        let q: HashMap<&str, String> = req
            .uri()
            .query()
            .unwrap_or("")
            .split('&')
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k, mdview::vault::decode(v)))
            .collect();
        let arg = |k: &str| q.get(k).map_or("", String::as_str);
        let num = |k: &str| arg(k).parse::<u64>().unwrap_or(0);
        if path == "/" {
            return self.page();
        }
        if path == "/api/boot" {
            return ok_json(json!({"vaults": obsidian_vaults(), "ui": self.config.lock().unwrap()["ui"], "tabs": self.tabs.len()}));
        }
        if path == "/api/opens" {
            let mut o = self.opens.lock().unwrap();
            while o.expected {
                o = self.arrived.wait(o).unwrap();
            }
            return ok_json(json!(std::mem::take(&mut o.list)));
        }
        if path == "/mermaid.js" {
            return reply("text/javascript; charset=utf-8", include_str!("../assets/mermaid.min.js"));
        }
        if path == "/api/icon" {
            return mdview::icon(arg("n")).map_or_else(gone, |s| reply("text/plain; charset=utf-8", s));
        }
        if path == "/api/restore" {
            let Some(tab) = self.tabs.get(num("i") as usize) else { return gone() };
            let Ok(path) = Path::new(tab["path"].as_str().unwrap_or("")).canonicalize() else { return gone() };
            let (space, note, stale) = self.space_for(&path);
            if stale {
                self.refresh(&space);
            }
            return ok_json(json!({"space": space.id, "note": note, "y": tab["y"]}));
        }
        if let Some((id, rel)) = path.strip_prefix("/file/").and_then(|p| p.split_once('/')) {
            let space = id.parse().ok().and_then(|id| self.space(id));
            return space.map_or_else(gone, |s| serve_file(&s.vault(), &mdview::vault::decode(rel), req));
        }
        if path == "/api/chunk" {
            return self.doc(num("doc")).and_then(|d| d.chunks.get(num("i") as usize).cloned()).map_or_else(gone, |c| reply("text/html", c));
        }
        if path == "/api/code" {
            let html = self.doc(num("doc")).and_then(|d| {
                let (lang, code) = d.code.get(num("i") as usize)?;
                render::highlight(lang, code)
            });
            return reply("text/html", html.unwrap_or_default());
        }
        let Some(space) = self.space(num("v")) else { return gone() };
        let v = space.vault();
        match path {
            "/api/space" => ok_json(json!({
                "id": space.id, "name": v.name, "root": v.root, "loose": space.loose,
                "files": listing(&v), "look": look(&v),
            })),
            "/api/look" => ok_json(look(&v)),
            "/api/files" => ok_json(listing(&v)),
            "/api/note" => {
                let Some(rel) = v.get(arg("p")).filter(|p| is_note(p)) else { return gone() };
                let Ok(src) = read_text(&v.abs(rel)) else { return gone() };
                let doc = Arc::new(render::render(&v, rel, &src));
                let id = self.next_doc.fetch_add(1, Ordering::Relaxed) + 1;
                {
                    let mut d = self.docs.lock().unwrap();
                    d.push_back((id, doc.clone()));
                    if d.len() > 3 {
                        d.pop_front();
                    }
                }
                ok_json(json!({
                    "path": rel, "title": stem(rel), "doc": id, "html": doc.chunks[0],
                    "chunks": doc.chunks.len(), "toc": doc.toc, "words": doc.words, "classes": doc.classes, "embeds": doc.embeds,
                }))
            }
            "/api/backlinks" => ok_json(json!(space.backlinks.lock().unwrap().get(arg("p")).cloned().unwrap_or_default())),
            "/api/tags" => ok_json(json!(v.tag_counts(&space.links))),
            "/api/preview" => {
                let Some(rel) = v.get(arg("p")).filter(|p| is_note(p)) else { return gone() };
                read_text(&v.abs(rel)).map_or_else(|_| gone(), |src| reply("text/html; charset=utf-8", render::preview(&v, rel, &src, arg("a"))))
            }
            "/api/search" => {
                let ticket = self.search.fetch_add(1, Ordering::Relaxed) + 1;
                ok_json(json!(v.search(arg("q"), &self.search, ticket)))
            }
            _ => gone(),
        }
    }

    fn doc(&self, id: u64) -> Option<Arc<Doc>> {
        self.docs.lock().unwrap().iter().find(|d| d.0 == id).map(|d| d.1.clone())
    }

    fn page(&self) -> Res {
        let html = include_str!("../ui/index.html")
            .replace("/*CSS*/", include_str!("../ui/style.css"))
            .replace("/*JS*/", &format!("{}{}", include_str!("../ui/app.js"), test_script()))
            .replace("PLATFORM", platform::NAME)
            .replace("NONCE", &self.nonce);
        let mut r = reply("text/html; charset=utf-8", html);
        let csp = format!(
            "default-src 'none'; script-src 'nonce-{}'; style-src 'unsafe-inline'; connect-src {ORIGIN}; \
             img-src {ORIGIN} https: http: data:; media-src {ORIGIN} blob: https:; frame-src {ORIGIN}; font-src data:; base-uri 'none'; form-action 'none'",
            self.nonce
        );
        r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, csp.parse().unwrap());
        r
    }

    fn ipc(self: &Arc<Self>, body: &str) {
        let Ok(m) = serde_json::from_str::<Value>(body) else { return };
        let arg = m["arg"].as_str().unwrap_or("");
        let space = m["space"].as_u64().unwrap_or(0);
        let file = || self.space(space).map(|s| s.vault()).and_then(|v| v.get(arg).map(|r| v.abs(r)));
        match m["cmd"].as_str().unwrap_or("") {
            "error" => eprintln!("page: {arg}"),
            "ready" => self.send(Msg::Ready),
            "drag" => self.send(Msg::Drag),
            "zoom" => self.send(Msg::Zoom),
            "title" => self.send(Msg::Title(arg.to_owned())),
            "quit" => self.send(Msg::Quit),
            "shut" => self.send(Msg::Shut),
            #[cfg(feature = "ui-test")]
            "pressclose" => self.send(Msg::PressClose),
            "pick" => self.send(Msg::PickFolder),
            "vault" => self.open(Path::new(arg), true),
            "export" => self.send(Msg::Export(if arg == "pdf" { "pdf" } else { "html" }, m["value"].as_str().unwrap_or("Note").to_owned())),
            "print" => self.send(Msg::Print),
            "html" => {
                let app = self.clone();
                std::thread::spawn(move || app.export_html(&m["value"]));
            }
            #[cfg(feature = "ui-test")]
            "dragged" => {
                let paths = || m["value"]["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect();
                let position = (0, 0);
                let e = match m["value"]["event"].as_str() {
                    Some("enter") => DragDropEvent::Enter { paths: paths(), position },
                    Some("drop") => DragDropEvent::Drop { paths: paths(), position },
                    _ => DragDropEvent::Leave,
                };
                dragged(e).into_iter().for_each(|m| self.send(m));
            }
            "close" => self.close(space),
            "tabs" => self.save(|c| {
                if !self.shut.load(Ordering::SeqCst) {
                    c["tabs"] = m["value"].clone();
                }
            }),
            "ui" => self.save(|c| c["ui"] = m["value"].clone()),
            "url" => {
                let scheme = arg.split(':').next().unwrap_or("").to_ascii_lowercase();
                if matches!(scheme.as_str(), "http" | "https" | "mailto" | "obsidian") {
                    platform::open(arg.as_ref());
                }
            }
            "obsidian" => {
                if let Some(p) = file() {
                    let p = p.to_string_lossy().into_owned();
                    let p = percent_encoding::utf8_percent_encode(&p, percent_encoding::NON_ALPHANUMERIC);
                    platform::open(format!("obsidian://open?path={p}").as_ref());
                }
            }
            "file" => {
                if let Some(p) = file() {
                    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    // Anything that could execute is only shown in the file manager, never launched.
                    if matches!(ext.as_str(), "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "txt" | "csv" | "docx" | "xlsx" | "pptx" | "numbers" | "pages" | "key" | "mp4" | "mov" | "mp3" | "m4a" | "wav" | "webm" | "mkv" | "3gp" | "m4v" | "ogv" | "ogg" | "flac" | "aac") {
                        platform::open(p.as_os_str());
                    } else {
                        platform::reveal(&p);
                    }
                }
            }
            "reveal" => {
                if let Some(p) = file() {
                    platform::reveal(&p);
                }
            }
            _ => {}
        }
    }
}

fn reply(mime: &str, body: impl Into<Vec<u8>>) -> Res {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(body.into())
        .unwrap()
}
fn ok_json(v: Value) -> Res {
    reply("application/json", v.to_string())
}
fn gone() -> Res {
    Response::builder().status(404).body(vec![]).unwrap()
}

/// What to do about something dragged over the window or dropped on it.
fn dragged(e: DragDropEvent) -> Vec<Msg> {
    let name = |p: &PathBuf| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
    let hint = |v: Value| Msg::Js(format!("app.dragging({v})"));
    match e {
        // Text or a picture dragged within a note has no paths.
        DragDropEvent::Enter { paths, .. } if !paths.is_empty() => {
            let (good, bad): (Vec<_>, Vec<_>) = paths.iter().partition(|p| can_open(p));
            vec![hint(json!({"open": good.into_iter().map(name).collect::<Vec<_>>(), "refuse": bad.into_iter().map(name).collect::<Vec<_>>()}))]
        }
        DragDropEvent::Leave => vec![hint(Value::Null)],
        DragDropEvent::Drop { paths, .. } => {
            let (good, bad): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| can_open(p));
            let left = json!({"dropped": true, "refuse": bad.iter().map(name).collect::<Vec<_>>()});
            std::iter::once(hint(if bad.is_empty() { Value::Null } else { left })).chain(good.into_iter().map(Msg::Open)).collect()
        }
        _ => vec![],
    }
}

/// Asks for the file to export to; `None` when the user changed their mind.
fn ask_target(dialog: rfd::FileDialog, kind: &str, title: &str) -> Option<PathBuf> {
    #[cfg(feature = "ui-test")]
    if let Some(d) = std::env::var_os("MDVIEW_EXPORT") {
        return Some(PathBuf::from(d).join(format!("{title}.{kind}")));
    }
    dialog.set_title("Export").set_file_name(format!("{title}.{kind}")).add_filter(kind.to_uppercase(), &[kind]).save_file()
}

/// A dialog that stays in front of the window. macOS places it well by itself.
fn file_dialog(window: &Window) -> rfd::FileDialog {
    let d = rfd::FileDialog::new();
    if cfg!(target_os = "macos") { d } else { d.set_parent(window) }
}

/// What a changed file on disk affects.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    Files,
    Style,
    Settings,
}

/// What the sidebar shows: notes, attachments with their kind, and other files if they are wanted.
/// `times` follows the order of these three, and is only filled when the files are sorted by time.
fn listing(v: &Vault) -> Value {
    let order = v.prefs.sort_order.as_str();
    let time = |f: &String| {
        let s = v.stamp(f)?;
        let t = if order.starts_with("byCreated") { s.created } else { s.modified };
        t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_millis() as u64)
    };
    let all = v.notes().chain(v.attachments().map(|a| a.0)).chain(v.others());
    let times: Vec<_> = if order.starts_with("by") { all.map(|f| time(f).unwrap_or(0)).collect() } else { vec![] };
    let excluded = v.excluded();
    json!({
        "notes": v.notes().collect::<Vec<_>>(),
        "media": v.attachments().map(|(f, k)| (f.clone(), json!(k))).collect::<serde_json::Map<_, _>>(),
        "others": v.others().collect::<Vec<_>>(), "times": times,
        "excluded": v.notes().filter(|f| excluded(f)).collect::<Vec<_>>(),
    })
}

/// How notes look: Obsidian's appearance, and its reading settings as `view`.
fn look(v: &Vault) -> Value {
    let mut a = appearance(&v.settings);
    a["view"] = json!(v.prefs);
    a
}

fn serve_file(v: &Vault, rel: &str, req: &Request<Vec<u8>>) -> Res {
    use std::io::{Read, Seek, SeekFrom};
    let Some(rel) = v.get(rel) else { return gone() };
    let mime = mime_guess::from_path(rel).first_or_octet_stream().to_string();
    let Ok(mut f) = std::fs::File::open(v.abs(rel)) else { return gone() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    // Media players ask for byte ranges.
    let range = req.headers().get(header::RANGE).and_then(|r| r.to_str().ok()).and_then(|r| {
        let (a, b) = r.strip_prefix("bytes=")?.split_once('-')?;
        let a: u64 = a.parse().ok()?;
        let b = b.parse().unwrap_or(u64::MAX).min(len.checked_sub(1)?).min(a.saturating_add(8 << 20));
        (a <= b).then_some((a, b))
    });
    let mut body = vec![];
    let read = match range {
        Some((a, b)) => f.seek(SeekFrom::Start(a)).and_then(|_| f.take(b - a + 1).read_to_end(&mut body)),
        None => f.read_to_end(&mut body),
    };
    if read.is_err() {
        return gone();
    }
    let mut r = reply(&mime, body);
    r.headers_mut().insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
    if let Some((a, b)) = range {
        *r.status_mut() = wry::http::StatusCode::PARTIAL_CONTENT;
        r.headers_mut().insert(header::CONTENT_RANGE, format!("bytes {a}-{b}/{len}").parse().unwrap());
    }
    r
}

/// What to show at launch.
enum Start {
    Path(PathBuf),
    /// The saved tabs, beginning with the one that was in front.
    Tabs(usize),
    /// A vault with an empty tab, after the window was closed.
    Empty(PathBuf),
}

/// Saved tabs whose note still exists, and which of them was in front.
fn saved_tabs(saved: &Value) -> (Vec<Value>, usize) {
    let all = saved["list"].as_array().map_or(&[][..], Vec::as_slice);
    let front = saved["active"].as_u64().unwrap_or(0) as usize;
    let there = |t: &&Value| t["path"].as_str().is_some_and(|p| Path::new(p).is_file());
    let before = all.iter().take(front).filter(there).count();
    let tabs: Vec<Value> = all.iter().filter(there).cloned().collect();
    let front = before.min(tabs.len().saturating_sub(1));
    (tabs, front)
}

const MIN_SIZE: (f64, f64) = (560.0, 360.0);

/// Position and size on screen, in logical points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Fits a saved window to the screens there are now. Returns its size, and its position
/// unless the title bar would be out of reach.
fn fit(saved: Area, screens: &[Area]) -> ((f64, f64), Option<(f64, f64)>) {
    let reachable = |s: &&Area| {
        let across = (saved.x + saved.w).min(s.x + s.w) - saved.x.max(s.x);
        across >= 120.0 && saved.y >= s.y && saved.y <= s.y + s.h - 60.0
    };
    let on = screens.iter().find(reachable);
    let (w, h) = on.or(screens.first()).map_or((f64::MAX, f64::MAX), |s| (s.w, s.h));
    let size = (saved.w.min(w).max(MIN_SIZE.0), saved.h.min(h).max(MIN_SIZE.1));
    (size, on.map(|_| (saved.x, saved.y)))
}

fn place_window(window: &Window, saved: &Value) {
    let get = |k: &str| saved[k].as_f64();
    if let (Some(w), Some(h)) = (get("w"), get("h")) {
        let screens: Vec<Area> = window
            .available_monitors()
            .map(|m| {
                let (p, s) = (m.position().to_logical::<f64>(m.scale_factor()), m.size().to_logical::<f64>(m.scale_factor()));
                Area { x: p.x, y: p.y, w: s.width, h: s.height }
            })
            .collect();
        // Without a saved position (Wayland has none) the system chooses one.
        let (x, y) = (get("x").unwrap_or(f64::MIN), get("y").unwrap_or(f64::MIN));
        let (size, at) = fit(Area { x, y, w, h }, &screens);
        window.set_inner_size(LogicalSize::new(size.0, size.1));
        if let Some((x, y)) = at {
            window.set_outer_position(LogicalPosition::new(x, y));
        }
    }
    if saved["max"] == true {
        window.set_maximized(true);
    }
}

/// Appended to the page by tests/ui.rs.
fn test_script() -> String {
    if !cfg!(feature = "ui-test") {
        return String::new();
    }
    std::env::var_os("MDVIEW_SCRIPT").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// Vaults known to Obsidian, most recently used first.
fn obsidian_vaults() -> Vec<String> {
    let mut v: Vec<(u64, String)> = platform::obsidian_configs()
        .iter()
        .filter_map(|p| serde_json::from_slice::<Value>(&std::fs::read(p).ok()?).ok())
        .flat_map(|v| v["vaults"].as_object().cloned().unwrap_or_default())
        .filter_map(|(_, v)| Some((v["ts"].as_u64().unwrap_or(0), v["path"].as_str()?.to_owned())))
        .filter(|(_, p)| Path::new(p).is_dir())
        .collect();
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter().map(|x| x.1).collect()
}

/// macOS gets a menu bar; elsewhere the page handles the same shortcuts with Ctrl.
#[cfg(target_os = "macos")]
fn menu() -> Menu {
    let item = |id: &str, label: &str, key: &str| MenuItem::with_id(id, label, true, key.parse().ok());
    let sep = PredefinedMenuItem::separator;
    let m = Menu::new();
    let app = Submenu::new("mdview", true);
    let _ = app.append_items(&[&PredefinedMenuItem::about(None, None), &sep(), &PredefinedMenuItem::hide(None), &PredefinedMenuItem::hide_others(None), &sep(), &PredefinedMenuItem::quit(None)]);
    let file = Submenu::new("File", true);
    let _ = file.append_items(&[
        &item("newtab", "New Tab", "cmd+KeyT"),
        &item("quick", "Go to Note…", "cmd+KeyO"),
        &item("pick", "Open Folder…", "cmd+shift+KeyO"),
        &sep(),
        &item("obsidian", "Open in Obsidian", "cmd+KeyE"),
        &item("reveal", "Show in Finder", "cmd+shift+KeyR"),
        &sep(),
        &item("html", "Export to HTML…", "cmd+KeyP"),
        &item("pdf", "Export to PDF…", "cmd+shift+KeyP"),
        &sep(),
        &item("closetab", "Close Tab", "cmd+KeyW"),
    ]);
    let edit = Submenu::new("Edit", true);
    let _ = edit.append_items(&[
        &PredefinedMenuItem::undo(None),
        &PredefinedMenuItem::redo(None),
        &sep(),
        &PredefinedMenuItem::cut(None),
        &PredefinedMenuItem::copy(None),
        &PredefinedMenuItem::paste(None),
        &PredefinedMenuItem::select_all(None),
        &sep(),
        &item("find", "Find in Note", "cmd+KeyF"),
        &item("search", "Search Vault", "cmd+shift+KeyF"),
    ]);
    let view = Submenu::new("View", true);
    let _ = view.append_items(&[
        &item("back", "Back", "cmd+BracketLeft"),
        &item("forward", "Forward", "cmd+BracketRight"),
        &sep(),
        &item("side", "Toggle Sidebar", "cmd+Backslash"),
        &item("aside", "Toggle Outline", "cmd+shift+Backslash"),
        &item("theme", "Switch Light/Dark", "cmd+shift+KeyD"),
        &sep(),
        &item("bigger", "Larger Text", "cmd+Equal"),
        &item("smaller", "Smaller Text", "cmd+Minus"),
        &item("actual", "Default Text Size", "cmd+Digit0"),
        &sep(),
        &PredefinedMenuItem::fullscreen(None),
    ]);
    let window = Submenu::new("Window", true);
    let _ = window.append_items(&[
        &PredefinedMenuItem::minimize(None),
        &sep(),
        &item("nexttab", "Next Tab", "cmd+shift+BracketRight"),
        &item("prevtab", "Previous Tab", "cmd+shift+BracketLeft"),
        &sep(),
    ]);
    for n in 1..=9 {
        let label = if n == 9 { "Last Tab".to_owned() } else { format!("Tab {n}") };
        let _ = window.append(&item(&format!("tab{n}"), &label, &format!("cmd+Digit{n}")));
    }
    let _ = m.append_items(&[&app, &file, &edit, &view, &window]);
    m
}

fn main() {
    let start = std::time::Instant::now();
    let timing = std::env::var_os("MDVIEW_TIMING").is_some();
    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let config_path = std::env::var_os("MDVIEW_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| platform::config_dir().join("mdview/state.json"));
    #[cfg(not(target_os = "macos"))]
    {
        let (p, arg) = (proxy.clone(), std::env::args_os().nth(1).map(PathBuf::from));
        if !platform::first(&config_path, arg.as_deref(), move |path| drop(p.send_event(Msg::Again(path)))) {
            return;
        }
    }
    let config: Value = std::fs::read(&config_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let mut seed = [0u8; 16];
    getrandom::fill(&mut seed).expect("system randomness");
    let (tabs, front) = saved_tabs(&config["tabs"]);
    let first = if let Some(p) = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.exists()) {
        Some(Start::Path(p))
    } else if !tabs.is_empty() {
        Some(Start::Tabs(front))
    } else {
        let last = config["vault"].as_str().map(PathBuf::from).filter(|p| p.is_dir());
        let vault = last.or_else(|| obsidian_vaults().first().map(PathBuf::from));
        // Not when the notes of the saved tabs are just gone, nor on the very first launch.
        let none = config["tabs"]["list"].as_array().is_some_and(Vec::is_empty);
        vault.map(if none { Start::Empty } else { Start::Path })
    };
    let app = Arc::new(App {
        spaces: Mutex::default(),
        next_space: AtomicU64::new(0),
        opens: Mutex::new(Opens { list: vec![], expected: first.is_some() }),
        arrived: Condvar::new(),
        docs: Mutex::default(),
        next_doc: AtomicU64::new(0),
        search: AtomicU64::new(0),
        tabs,
        config: Mutex::new(config.clone()),
        config_path,
        target: Mutex::default(),
        asking: AtomicBool::new(false),
        shut: AtomicBool::new(false),
        nonce: seed.iter().map(|b| format!("{b:02x}")).collect(),
        proxy: Mutex::new(proxy.clone()),
    });

    // Finder hands over a double-clicked file only once the event loop runs, so on macOS the
    // default vault waits for that; a path on the command line can start right away.
    let mut fallback = first;
    let begin = |app: &Arc<App>, s: Start| match s {
        Start::Path(p) => app.open(&p, false),
        Start::Empty(p) => {
            let space = p.canonicalize().ok().map(|p| app.space_for(&p).0);
            app.request(space.map(|s| json!({"space": s.id, "empty": true})));
        }
        Start::Tabs(front) => app.request(Some(json!({"restore": front}))),
    };
    if std::env::args_os().len() > 1 || !cfg!(target_os = "macos") {
        if let Some(s) = fallback.take() {
            begin(&app, s);
        }
    }
    std::thread::spawn(render::warm_up);

    #[cfg(target_os = "macos")]
    let menu = menu();
    #[cfg(target_os = "macos")]
    menu.init_for_nsapp();
    #[cfg(target_os = "macos")]
    let p = proxy.clone();
    #[cfg(target_os = "macos")]
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        let id = e.id.0.as_str();
        let _ = p.send_event(if id == "pick" { Msg::PickFolder } else { Msg::Js(format!("app.cmd({})", json!(id))) });
    })));

    let builder = WindowBuilder::new()
        .with_title("mdview")
        .with_inner_size(LogicalSize::new(1240.0, 820.0))
        .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1))
        .with_visible(false);
    #[cfg(target_os = "macos")]
    let builder = {
        use tao::platform::macos::WindowBuilderExtMacOS;
        builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
            .with_traffic_light_inset(LogicalPosition::new(16.0, 20.0))
    };
    let window = builder.build(&event_loop).expect("create window");
    place_window(&window, &config["window"]);

    let (a, b, p) = (app.clone(), app.clone(), proxy.clone());
    let builder = WebViewBuilder::new()
        .with_asynchronous_custom_protocol("mdview".into(), move |_, req, responder| {
            let app = a.clone();
            std::thread::spawn(move || {
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.handle(&req)));
                responder.respond(r.unwrap_or_else(|_| Response::builder().status(500).body(vec![]).unwrap()));
            });
        })
        .with_ipc_handler(move |r| b.ipc(r.body()))
        // The page never navigates; links go through the ipc handler. PDFs load in frames.
        .with_navigation_handler(|u| {
            let file = u.strip_prefix(ORIGIN).and_then(|p| p.strip_prefix("/file/"));
            u.trim_end_matches('/') == ORIGIN || file.is_some_and(|f| f.split(['#', '?']).next().unwrap().to_ascii_lowercase().ends_with(".pdf"))
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_drag_drop_handler(move |e| {
            for m in dragged(e) {
                let _ = p.send_event(m);
            }
            true
        })
        .with_devtools(cfg!(debug_assertions))
        .with_accept_first_mouse(true)
        .with_url(ORIGIN);
    #[cfg(target_os = "macos")]
    let webview = builder.build(&window).expect("create web view");
    #[cfg(not(target_os = "macos"))]
    let webview = {
        use gtk::prelude::ObjectExt;
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        // WebKitGTK smooths text by subpixels only on some of its layers, and there it comes out
        // heavy and with coloured edges. Plain smoothing looks the same everywhere, as on macOS.
        if let Some(s) = gtk::Settings::default() {
            s.set_property("gtk-xft-rgba", "none");
        }
        // Works on both X11 and Wayland, unlike embedding by window handle.
        let v = builder.build_gtk(window.default_vbox().expect("window container")).expect("create web view");
        add_close_item(&v, proxy.clone());
        v
    };

    // Never leave the user without a window if the page fails to report in.
    let p = proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        let _ = p.send_event(Msg::Ready);
    });

    let mut shown = false;
    let mut _printing = None;
    // Set while a move or resize still has to be saved.
    let mut save_at: Option<Instant> = None;
    event_loop.run(move |event, _, flow| {
        #[cfg(target_os = "macos")]
        let _ = &menu;
        if save_at.is_some_and(|t| t <= Instant::now()) || (save_at.is_some() && matches!(event, Event::LoopDestroyed)) {
            save_at = None;
            app.save_window(&window);
        }
        *flow = save_at.map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        match event {
            Event::WindowEvent { event: WindowEvent::Moved(_) | WindowEvent::Resized(_), .. } if shown => {
                let t = Instant::now() + Duration::from_millis(500);
                save_at = Some(t);
                *flow = ControlFlow::WaitUntil(t);
            }
            Event::NewEvents(StartCause::Init) => {}
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                app.shut();
                *flow = ControlFlow::Exit;
            }
            #[cfg(target_os = "macos")]
            Event::Opened { urls } => {
                for p in urls.iter().filter_map(|u| u.to_file_path().ok()) {
                    fallback = None;
                    app.open(&p, false);
                }
            }
            Event::MainEventsCleared => {
                if let Some(s) = fallback.take() {
                    begin(&app, s);
                }
            }
            Event::UserEvent(m) => match m {
                Msg::Ready if !shown => {
                    shown = true;
                    if timing {
                        eprintln!("first note ready after {:?}", start.elapsed());
                    }
                    window.set_visible(true);
                    if !cfg!(feature = "ui-test") {
                        window.set_focus();
                    }
                    let _ = webview.focus();
                }
                Msg::Ready => {}
                Msg::Quit => *flow = ControlFlow::Exit,
                Msg::Shut => {
                    app.shut();
                    *flow = ControlFlow::Exit;
                }
                #[cfg(all(feature = "ui-test", target_os = "macos"))]
                Msg::PressClose => {
                    use tao::platform::macos::WindowExtMacOS;
                    let w = window.ns_window().cast::<objc2::runtime::AnyObject>();
                    let none: Option<&objc2::runtime::AnyObject> = None;
                    // SAFETY: the window is alive, and this is the main thread.
                    unsafe { objc2::msg_send![&*w, performClose: none] }
                }
                #[cfg(all(feature = "ui-test", not(target_os = "macos")))]
                Msg::PressClose => {
                    use gtk::prelude::GtkWindowExt;
                    use tao::platform::unix::WindowExtUnix;
                    window.gtk_window().close();
                }
                Msg::Js(s) => {
                    let _ = webview.evaluate_script(&format!("window.app&&{s}"));
                }
                Msg::Drag => {
                    let _ = window.drag_window();
                }
                Msg::Zoom => window.set_maximized(!window.is_maximized()),
                Msg::Title(t) => window.set_title(&t),
                Msg::Open(p) => app.open(&p, false),
                #[cfg(not(target_os = "macos"))]
                Msg::Again(p) => {
                    if p.exists() {
                        app.open(&p, false);
                    }
                    if shown {
                        window.set_minimized(false);
                        window.set_focus();
                    }
                }
                #[cfg(not(target_os = "macos"))]
                Msg::Input(on) => {
                    use gtk::prelude::WidgetExt;
                    use wry::WebViewExtUnix;
                    webview.webview().set_sensitive(on);
                    if on {
                        let _ = webview.focus();
                    }
                }
                Msg::Export(kind, title) => {
                    let d = file_dialog(&window);
                    app.dialog(move |app| {
                        if let Some(p) = ask_target(d, kind, &title) {
                            app.export_to(kind, p);
                        }
                    });
                }
                Msg::Print => {
                    if let Some(path) = app.target.lock().unwrap().take() {
                        let a = app.clone();
                        _printing = Some(pdf::save(&webview, &path.clone(), move |ok| {
                            a.exported(if ok { Ok(&path) } else { Err("the system could not write the PDF".into()) }, 0)
                        }));
                    }
                }
                Msg::PickFolder => {
                    let d = file_dialog(&window).set_title("Open a vault or folder");
                    app.dialog(move |app| {
                        if let Some(p) = d.pick_folder() {
                            app.open(&p, true);
                        }
                    });
                }
            },
            _ => {}
        }
    });
}

/// Adds "Close Tab" to the menu of the right mouse button.
#[cfg(not(target_os = "macos"))]
fn add_close_item(v: &wry::WebView, proxy: EventLoopProxy<Msg>) {
    use webkit2gtk::{ContextMenuExt, ContextMenuItem, WebViewExt};
    use wry::WebViewExtUnix;
    let close = gtk::gio::SimpleAction::new("close-tab", None);
    close.connect_activate(move |_, _| {
        let _ = proxy.send_event(Msg::Js("app.cmd('closetab')".into()));
    });
    v.webview().connect_context_menu(move |_, menu, _, _| {
        if menu.n_items() > 0 {
            menu.append(&ContextMenuItem::new_separator());
        }
        menu.append(&ContextMenuItem::from_gaction(&close, "Close Tab", None));
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area { x, y, w, h }
    }

    #[test]
    fn saved_tabs_skip_missing_notes() {
        let (a, b) = (env!("CARGO_MANIFEST_DIR").to_owned() + "/README.md", env!("CARGO_MANIFEST_DIR").to_owned() + "/todo.md");
        let saved = json!({"active": 2, "list": [{"path": a}, {"path": "/no/such.md"}, {"path": b}, {"y": 1}]});
        let (tabs, front) = saved_tabs(&saved);
        assert_eq!((tabs.len(), front), (2, 1));
        assert_eq!(tabs[front]["path"], b);
        // The front note itself is gone, or nothing usable was saved.
        assert_eq!(saved_tabs(&json!({"active": 1, "list": [{"path": a}, {"path": "/no/such.md"}]})).1, 0);
        assert_eq!(saved_tabs(&json!("junk")), (vec![], 0));
    }

    fn sent(e: DragDropEvent) -> Vec<String> {
        let show = |m| match m {
            Msg::Js(s) => s,
            Msg::Open(p) => format!("open {}", p.file_name().unwrap().to_string_lossy()),
            _ => "other".into(),
        };
        dragged(e).into_iter().map(show).collect()
    }

    #[test]
    fn drags_show_a_hint_and_drops_open() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let paths = |n: &[&str]| n.iter().map(|n| here.join(n)).collect::<Vec<_>>();
        let position = (0, 0);
        assert_eq!(sent(DragDropEvent::Enter { paths: paths(&["README.md", "Cargo.toml"]), position }), [r#"app.dragging({"open":["README.md"],"refuse":["Cargo.toml"]})"#]);
        assert_eq!(sent(DragDropEvent::Drop { paths: paths(&["README.md", "src", "Cargo.toml"]), position }), [r#"app.dragging({"dropped":true,"refuse":["Cargo.toml"]})"#, "open README.md", "open src"]);
        assert_eq!(sent(DragDropEvent::Drop { paths: paths(&["todo.md"]), position }), ["app.dragging(null)", "open todo.md"]);
        assert_eq!(sent(DragDropEvent::Leave), ["app.dragging(null)"]);
        // Not files, or nothing new.
        assert!(sent(DragDropEvent::Enter { paths: vec![], position }).is_empty());
        assert!(sent(DragDropEvent::Over { position }).is_empty());
    }

    #[test]
    fn saved_window_fits_the_screens() {
        let main = area(0.0, 0.0, 1500.0, 900.0);
        let left = area(-2000.0, -100.0, 2000.0, 1200.0);
        let w = area(-1500.0, 50.0, 1600.0, 1000.0);
        assert_eq!(fit(w, &[main, left]), ((1600.0, 1000.0), Some((-1500.0, 50.0))));
        // That screen is gone: not enough of the title bar is left on the other.
        assert_eq!(fit(w, &[main]), ((1500.0, 900.0), None));
        // Partly off the side is fine; a title bar below the bottom or above the top is not.
        assert_eq!(fit(area(1300.0, 10.0, 800.0, 600.0), &[main]).1, Some((1300.0, 10.0)));
        assert_eq!(fit(area(100.0, 880.0, 800.0, 600.0), &[main]).1, None);
        assert_eq!(fit(area(100.0, -50.0, 800.0, 600.0), &[main]).1, None);
        assert_eq!(fit(area(0.0, 0.0, 10.0, 10.0), &[]), ((MIN_SIZE.0, MIN_SIZE.1), None));
    }
}
