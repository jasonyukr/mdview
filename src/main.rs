mod platform;

use mdview::render::{self, Doc, stem};
use mdview::vault::{LinkCache, Vault, appearance, read_text, root_for};
#[cfg(target_os = "macos")]
use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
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
    Open(PathBuf),
}

enum Slot {
    Empty,
    Loading,
    Ready(Arc<Vault>),
}

struct App {
    slot: Mutex<Slot>,
    loaded: Condvar,
    /// Counts vault switches, so work started for an older vault is dropped.
    epoch: AtomicU64,
    /// Note requested by path (command line, Finder); handed out once.
    pending: Mutex<Option<(PathBuf, String)>>,
    docs: Mutex<VecDeque<(u64, Arc<Doc>)>>,
    next_doc: AtomicU64,
    search: AtomicU64,
    links: LinkCache,
    backlinks: Mutex<HashMap<String, Vec<String>>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    config: Mutex<Value>,
    config_path: PathBuf,
    nonce: String,
    proxy: Mutex<EventLoopProxy<Msg>>,
}

type Res = Response<Vec<u8>>;

impl App {
    fn send(&self, m: Msg) {
        let _ = self.proxy.lock().unwrap().send_event(m);
    }

    fn vault(&self) -> Option<Arc<Vault>> {
        let mut s = self.slot.lock().unwrap();
        loop {
            match &*s {
                Slot::Empty => return None,
                Slot::Ready(v) => return Some(v.clone()),
                Slot::Loading => s = self.loaded.wait(s).unwrap(),
            }
        }
    }

    /// Open a folder, or a note together with the vault around it.
    fn open(self: &Arc<Self>, path: &Path, notify_page: bool) {
        let Ok(path) = path.canonicalize() else { return };
        let (root, loose) = root_for(&path);
        let note = path.is_file().then(|| path.strip_prefix(&root).unwrap().to_string_lossy().into_owned());
        *self.pending.lock().unwrap() = note.clone().map(|n| (root.clone(), n));
        let epoch = {
            let mut s = self.slot.lock().unwrap();
            if let Slot::Ready(v) = &*s
                && v.root == root
                && v.loose.is_some() == loose
                && note.as_ref().is_none_or(|n| v.get(n).is_some())
            {
                drop(s);
                return self.send(Msg::Js("app.boot()".into()));
            }
            *s = Slot::Loading;
            self.epoch.fetch_add(1, Ordering::SeqCst) + 1
        };
        if !loose {
            self.save(|c| c["vault"] = json!(root));
        }
        let app = self.clone();
        std::thread::spawn(move || {
            let v = Arc::new(match &note {
                Some(n) if loose => {
                    let last = app.config.lock().unwrap()["vault"].as_str().map(PathBuf::from);
                    Vault::open_loose(&root, n, last.as_deref().unwrap_or(&root))
                }
                _ => Vault::open(&root),
            });
            {
                let mut s = app.slot.lock().unwrap();
                if app.epoch.load(Ordering::SeqCst) != epoch {
                    return;
                }
                app.links.lock().unwrap().clear();
                app.backlinks.lock().unwrap().clear();
                *s = Slot::Ready(v.clone());
            }
            app.loaded.notify_all();
            if notify_page {
                app.send(Msg::Js("app.boot()".into()));
            }
            app.watch(epoch, &v);
            app.link_index(&v, epoch);
        });
    }

    fn link_index(&self, v: &Vault, epoch: u64) {
        let map = v.backlinks(&self.links);
        if self.epoch.load(Ordering::SeqCst) == epoch {
            *self.backlinks.lock().unwrap() = map;
            self.send(Msg::Js("app.linksReady()".into()));
        }
    }

    fn watch(self: &Arc<Self>, epoch: u64, v: &Vault) {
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
                let style = |p: &PathBuf| p.starts_with(&config) && (p.starts_with(config.join("snippets")) || p.ends_with("appearance.json"));
                if e.paths.iter().any(style) {
                    let _ = tx.send(true);
                } else if !e.paths.iter().all(hidden) {
                    let _ = tx.send(false);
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
        *self.watcher.lock().unwrap() = Some(w);
        let app = self.clone();
        // Ends when the watcher (and its sender) is replaced.
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let (mut style, mut notes) = (first, !first);
                while let Ok(s) = rx.recv_timeout(Duration::from_millis(150)) {
                    style |= s;
                    notes |= !s;
                }
                if style {
                    app.send(Msg::Js("app.restyle()".into()));
                }
                if !notes {
                    continue;
                }
                let Some(now) = app.vault() else { return };
                if app.epoch.load(Ordering::SeqCst) != epoch {
                    return;
                }
                let new = Arc::new(now.reopen());
                {
                    let mut s = app.slot.lock().unwrap();
                    if app.epoch.load(Ordering::SeqCst) != epoch {
                        return;
                    }
                    let Slot::Ready(old) = &*s else { return };
                    let files = old.files != new.files;
                    let changed = new.changed_since(old);
                    if !files && changed.is_empty() {
                        continue;
                    }
                    app.send(Msg::Js(format!("app.changed({},{files})", json!(changed))));
                    *s = Slot::Ready(new.clone());
                }
                app.link_index(&new, epoch);
            }
        });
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

    fn handle(&self, req: &Request<Vec<u8>>) -> Res {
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
            let Some(v) = self.vault() else {
                return ok_json(json!({"vault": null, "vaults": obsidian_vaults(), "ui": self.config.lock().unwrap()["ui"]}));
            };
            // A request for another vault stays queued until that one is loaded.
            let open = self.pending.lock().unwrap().take_if(|p| p.0 == v.root).map(|p| p.1);
            return ok_json(json!({
                "vault": {"name": v.name, "root": v.root, "readable": v.readable_width, "loose": v.loose.is_some()},
                "notes": v.notes().collect::<Vec<_>>(),
                "vaults": obsidian_vaults(),
                "ui": self.config.lock().unwrap()["ui"],
                "open": open,
                "look": appearance(&v.settings),
            }));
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
        let Some(v) = self.vault() else { return gone() };
        if path == "/api/look" {
            return ok_json(appearance(&v.settings));
        }
        match path {
            "/api/notes" => ok_json(json!(v.notes().collect::<Vec<_>>())),
            "/api/note" => {
                let Some(rel) = v.get(arg("p")) else { return gone() };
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
            "/api/backlinks" => ok_json(json!(self.backlinks.lock().unwrap().get(arg("p")).cloned().unwrap_or_default())),
            "/api/search" => {
                let ticket = self.search.fetch_add(1, Ordering::Relaxed) + 1;
                ok_json(json!(v.search(arg("q"), &self.search, ticket)))
            }
            p => match p.strip_prefix("/file/") {
                Some(rel) => serve_file(&v, &mdview::vault::decode(rel), req),
                None => gone(),
            },
        }
    }

    fn doc(&self, id: u64) -> Option<Arc<Doc>> {
        self.docs.lock().unwrap().iter().find(|d| d.0 == id).map(|d| d.1.clone())
    }

    fn page(&self) -> Res {
        let html = include_str!("../ui/index.html")
            .replace("/*CSS*/", include_str!("../ui/style.css"))
            .replace("/*JS*/", include_str!("../ui/app.js"))
            .replace("PLATFORM", platform::NAME)
            .replace("NONCE", &self.nonce);
        let mut r = reply("text/html; charset=utf-8", html);
        let csp = format!(
            "default-src 'none'; script-src 'nonce-{}'; style-src 'unsafe-inline'; connect-src {ORIGIN}; \
             img-src {ORIGIN} https: http: data:; media-src {ORIGIN} https:; base-uri 'none'; form-action 'none'",
            self.nonce
        );
        r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, csp.parse().unwrap());
        r
    }

    fn ipc(self: &Arc<Self>, body: &str) {
        let Ok(m) = serde_json::from_str::<Value>(body) else { return };
        let arg = m["arg"].as_str().unwrap_or("");
        let file = || self.vault().and_then(|v| v.get(arg).map(|r| v.abs(r)));
        match m["cmd"].as_str().unwrap_or("") {
            "error" => eprintln!("page: {arg}"),
            "ready" => self.send(Msg::Ready),
            "drag" => self.send(Msg::Drag),
            "zoom" => self.send(Msg::Zoom),
            "title" => self.send(Msg::Title(arg.to_owned())),
            "quit" => self.send(Msg::Quit),
            "pick" => self.send(Msg::PickFolder),
            "vault" => self.open(Path::new(arg), true),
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
                    if matches!(ext.as_str(), "pdf" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "txt" | "csv" | "docx" | "xlsx" | "pptx" | "numbers" | "pages" | "key" | "mp4" | "mov" | "mp3" | "m4a" | "wav") {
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
        &item("quick", "Go to Note…", "cmd+KeyO"),
        &item("pick", "Open Folder…", "cmd+shift+KeyO"),
        &sep(),
        &item("obsidian", "Open in Obsidian", "cmd+KeyE"),
        &item("reveal", "Show in Finder", "cmd+shift+KeyR"),
        &sep(),
        &PredefinedMenuItem::close_window(None),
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
    let _ = m.append_items(&[&app, &file, &edit, &view]);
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
    let config: Value = std::fs::read(&config_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let mut seed = [0u8; 16];
    getrandom::fill(&mut seed).expect("system randomness");
    let first = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .or_else(|| config["vault"].as_str().map(PathBuf::from).filter(|p| p.is_dir()))
        .or_else(|| obsidian_vaults().first().map(PathBuf::from));
    let app = Arc::new(App {
        slot: Mutex::new(if first.is_some() { Slot::Loading } else { Slot::Empty }),
        loaded: Condvar::new(),
        epoch: AtomicU64::new(0),
        pending: Mutex::default(),
        docs: Mutex::default(),
        next_doc: AtomicU64::new(0),
        search: AtomicU64::new(0),
        links: LinkCache::default(),
        backlinks: Mutex::default(),
        watcher: Mutex::default(),
        config: Mutex::new(config.clone()),
        config_path,
        nonce: seed.iter().map(|b| format!("{b:02x}")).collect(),
        proxy: Mutex::new(proxy.clone()),
    });

    // Finder hands over a double-clicked file only once the event loop runs, so on macOS the
    // default vault waits for that; a path on the command line can start right away.
    let mut fallback = first;
    if std::env::args_os().len() > 1 || !cfg!(target_os = "macos") {
        if let Some(p) = fallback.take() {
            app.open(&p, false);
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
        .with_min_inner_size(LogicalSize::new(560.0, 360.0))
        .with_visible(false);
    #[cfg(target_os = "macos")]
    let builder = {
        use tao::platform::macos::WindowBuilderExtMacOS;
        builder
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true)
            .with_traffic_light_inset(tao::dpi::LogicalPosition::new(16.0, 20.0))
    };
    let window = builder.build(&event_loop).expect("create window");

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
        // The page never navigates; links go through the ipc handler.
        .with_navigation_handler(|u| u.trim_end_matches('/') == ORIGIN)
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_drag_drop_handler(move |e| {
            if let DragDropEvent::Drop { paths, .. } = e
                && let Some(f) = paths.into_iter().next()
            {
                let _ = p.send_event(Msg::Open(f));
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
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        // Works on both X11 and Wayland, unlike embedding by window handle.
        builder.build_gtk(window.default_vbox().expect("window container")).expect("create web view")
    };

    // Never leave the user without a window if the page fails to report in.
    let p = proxy.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        let _ = p.send_event(Msg::Ready);
    });

    let mut shown = false;
    event_loop.run(move |event, _, flow| {
        #[cfg(target_os = "macos")]
        let _ = &menu;
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => *flow = ControlFlow::Exit,
            #[cfg(target_os = "macos")]
            Event::Opened { urls } => {
                if let Some(p) = urls.iter().find_map(|u| u.to_file_path().ok()) {
                    fallback = None;
                    app.open(&p, true);
                }
            }
            Event::MainEventsCleared => {
                if let Some(p) = fallback.take() {
                    app.open(&p, false);
                }
            }
            Event::UserEvent(m) => match m {
                Msg::Ready if !shown => {
                    shown = true;
                    if timing {
                        eprintln!("first note ready after {:?}", start.elapsed());
                    }
                    window.set_visible(true);
                    window.set_focus();
                    let _ = webview.focus();
                }
                Msg::Ready => {}
                Msg::Quit => *flow = ControlFlow::Exit,
                Msg::Js(s) => {
                    let _ = webview.evaluate_script(&format!("window.app&&{s}"));
                }
                Msg::Drag => {
                    let _ = window.drag_window();
                }
                Msg::Zoom => window.set_maximized(!window.is_maximized()),
                Msg::Title(t) => window.set_title(&t),
                Msg::Open(p) => app.open(&p, true),
                Msg::PickFolder => {
                    if let Some(p) = rfd::FileDialog::new().set_title("Open a vault or folder").pick_folder() {
                        app.open(&p, true);
                    }
                }
            },
            _ => {}
        }
    });
}
