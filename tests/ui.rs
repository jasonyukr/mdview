//! Drives the real app: each test opens a window on a throw-away vault and runs a script from
//! tests/ui inside the page. `cargo test --features ui-test --test ui`
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
impl Tmp {
    fn write(&self, rel: &str, text: &str) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const PIC: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40"><rect width="120" height="40" fill="green"/></svg>"#;

fn empty() -> Tmp {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("mdview-ui-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).unwrap();
    Tmp(d.canonicalize().unwrap())
}

fn sample() -> Tmp {
    let t = empty();
    let lines: String = (1..=80).map(|i| format!("Line {i} of One\n\n")).collect();
    t.write("v/.obsidian/app.json", "{}");
    t.write("v/.obsidian/appearance.json", "{}");
    t.write("v/One.md", &format!("# One\n[[Two]] and [[Three]]\n\n![[pic.svg]]\n\n{lines}"));
    t.write("v/Two.md", "# Two\n[[One]] [[sub/Deep#Far]] [[Late]] <https://example.com/x> [[doc.docx]]\n\n![[Three]]\n");
    t.write("v/Three.md", "# Three\nthird #fruit/red\n");
    t.write("v/Callouts.md", "---\ntags: fruit\n---\n> [!tip] Tip\n> body\n\n> [!warning]- Folded\n> hidden\n\n> [!mine] Own\n> body\n");
    t.write("v/Diagram.md", "```mermaid\ngraph TD\n  A[Start] --> B{Choice}\n```\n\n```mermaid\ngrph TD\n```\n\n<svg id=\"drawn\" width=\"200\" height=\"50\"></svg>\n");
    t.write("v/pic.svg", PIC);
    t.write("v/doc.docx", "x");
    // Half a second of silence.
    let mut wav = b"RIFF\xc4\x0f\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\xa0\x0f\0\0".to_vec();
    wav.resize(wav.len() + 4000, 0x80);
    std::fs::write(t.path("v/tone.wav"), wav).unwrap();
    t.write("v/sub/Deep.md", &format!("# Deep\n{}\n## Far\na needle here\n{}", "text\n\n".repeat(40), "text\n\n".repeat(40)));
    t.write("w/.obsidian/app.json", "{}");
    t.write("w/Beta.md", "# Beta\nother vault\n");
    t.write("loose/Loose.md", "# Loose\nno vault\n");
    t
}

/// Runs a script to its end and returns what the app printed. `outside` handles its STEP lines.
#[track_caller]
fn run(t: &Tmp, script: &str, args: &[PathBuf], outside: impl Fn(&str)) -> Vec<String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ui");
    let js = ["prelude", script].map(|n| std::fs::read_to_string(dir.join(format!("{n}.js"))).unwrap()).join("\n");
    t.write("script.js", &format!("const ROOT = {};\n{js}", serde_json::json!(t.0)));
    if !t.path("state.json").exists() {
        t.write("state.json", "{}");
    }
    let mut app = Running(
        Command::new(env!("CARGO_BIN_EXE_mdview"))
            .args(args)
            .env("MDVIEW_CONFIG", t.path("state.json"))
            .env("MDVIEW_SCRIPT", t.path("script.js"))
            .env("MDVIEW_EXPORT", t.path("out"))
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let (tx, rx) = mpsc::channel();
    let err = BufReader::new(app.0.stderr.take().unwrap());
    std::thread::spawn(move || err.lines().map_while(Result::ok).for_each(|l| drop(tx.send(l))));
    let (end, mut log) = (Instant::now() + Duration::from_secs(60), vec![]);
    while let Ok(line) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        let Some(line) = line.strip_prefix("page: ") else { continue };
        if let Some(step) = line.strip_prefix("STEP ") {
            outside(step);
        }
        log.push(line.to_owned());
        // A script that does not even parse never gets to DONE.
        // "STEP ends" announces that the script makes the app end; if it fails to, a FAIL follows.
        if line == "DONE" || line.starts_with("SyntaxError") {
            break;
        }
    }
    let odd = |l: &&String| !["PASS ", "STEP ", "SHOWS ", "OPEN ", "REVEAL ", "DONE"].iter().any(|p| l.starts_with(p));
    let bad: Vec<_> = log.iter().filter(odd).collect();
    assert!(bad.is_empty() && log.last().is_some_and(|l| l == "DONE" || l == "STEP ends"), "{bad:#?}\nfull log: {log:#?}");
    log
}

/// Launches again with the state the last run saved, and reports what is on screen.
fn rerun(t: &Tmp, args: &[&str]) -> String {
    let args: Vec<_> = args.iter().map(|a| t.path(a)).collect();
    let log = run(t, "launch", &args, |_| {});
    log.iter().find_map(|l| l.strip_prefix("SHOWS ")).expect("a report").to_owned()
}

#[test]
fn reading() {
    let t = sample();
    let log = run(&t, "basics", &[t.path("v")], |s| match s {
        "edit Two" => t.write("v/Two.md", "# Two\nEDITED [[Late]]\n\n![[Three]]\n"),
        "edit Three" => t.write("v/Three.md", "# Three\nCHANGED\n"),
        "add Late" => t.write("v/Late.md", "late\n"),
        "remove Two" => std::fs::remove_file(t.path("v/Two.md")).unwrap(),
        "icons" => {
            let css = r#".callout[data-callout="tip"]{--callout-icon:lucide-rocket} .callout[data-callout="mine"]{--callout-icon:'<svg viewBox="0 0 9 9"><circle id="own" r="4"/></svg>'}"#;
            t.write("v/.obsidian/snippets/icons.css", css);
            t.write("v/.obsidian/appearance.json", r#"{"enabledCssSnippets":["icons"]}"#);
        }
        "snippet" => {
            t.write("v/.obsidian/snippets/caps.css", ".markdown-rendered p { text-transform: uppercase }");
            t.write("v/.obsidian/appearance.json", r#"{"enabledCssSnippets":["caps"]}"#);
        }
        s => panic!("unknown step {s}"),
    });
    assert!(log.contains(&"OPEN https://example.com/x".to_owned()), "{log:#?}");
    assert!(log.contains(&format!("OPEN {}", t.path("v/doc.docx").display())), "{log:#?}");
}

/// Every reading setting of Obsidian, first without any `.obsidian` folder and then changed live.
#[test]
fn settings() {
    let t = empty();
    let note = "---\nkey: value\n---\n# A\none\n\n## B\ntwo\nmore\n\n- x\n  - y\n\n### C\nthree\n\n# D\nfour[^1]\n\n```\ncode\n```\n\n[^1]: foot\n";
    t.write("v/Note.md", note);
    for (name, age) in [("b", 10), ("a", 30), ("c", 20)] {
        t.write(&format!("v/{name}.md"), "word");
        let f = std::fs::File::options().write(true).open(t.path(&format!("v/{name}.md"))).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(age * 3600)).unwrap();
    }
    t.write("v/x.docx", "");
    run(&t, "settings", &[t.path("v")], |s| {
        let (file, text) = s.split_once(' ').unwrap();
        t.write(&format!("v/.obsidian/{file}"), text);
    });
}

#[test]
fn tabs() {
    let t = sample();
    run(&t, "tabs", &[t.path("v/One.md")], |_| {});
}

/// Opening a file from the file manager while the app runs. macOS does this by itself.
#[test]
#[cfg(not(target_os = "macos"))]
fn launched_again() {
    let t = sample();
    run(&t, "again", &[t.path("v/One.md")], |s| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mdview"));
        c.env("MDVIEW_CONFIG", t.path("state.json")).args((s != "nothing").then(|| t.path(s)));
        let mut second = Running(c.spawn().unwrap());
        let end = Instant::now() + Duration::from_secs(5);
        while second.0.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "the second launch keeps running");
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

#[test]
fn drops() {
    let t = sample();
    run(&t, "drop", &[t.path("v/One.md")], |_| {});
}

/// The switches for Obsidian's look and for CSS snippets, which also last until the next launch.
#[test]
fn display_options() {
    let t = sample();
    t.write("v/.obsidian/appearance.json", r##"{"theme":"obsidian","baseFontSize":21,"textFontFamily":"Courier","accentColor":"#ff0000","cssTheme":"T","enabledCssSnippets":["s"]}"##);
    t.write("v/.obsidian/themes/T/theme.css", "body{--from-theme:yes}");
    t.write("v/.obsidian/snippets/s.css", "#doc p{letter-spacing:3px} h2{counter-increment:n}");
    t.write("v/.obsidian/app.json", r#"{"readableLineLength":false}"#);
    run(&t, "looks", &[t.path("v/One.md")], |_| {});
    let state: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(t.path("state.json")).unwrap()).unwrap();
    assert_eq!((&state["ui"]["look"], &state["ui"]["css"]), (&serde_json::json!(false), &serde_json::json!(true)));
    run(&t, "looks_kept", &[t.path("v/One.md")], |_| {});
}

/// An export has its own switches for the same two things.
#[test]
fn export_look() {
    let t = sample();
    std::fs::create_dir_all(t.path("out")).unwrap();
    t.write("v/.obsidian/appearance.json", r##"{"theme":"obsidian","baseFontSize":21,"cssTheme":"T","enabledCssSnippets":["s"]}"##);
    t.write("v/.obsidian/themes/T/theme.css", "body{--from-theme:yes}");
    t.write("v/.obsidian/snippets/s.css", "#doc p{letter-spacing:3px}");
    t.write("v/Diagram.md", "text\n\n```mermaid\ngraph TD\n  A --> B\n```\n");
    run(&t, "export_look", &[t.path("v/Diagram.md")], |_| {});
}

/// A note long enough that only the blocks near the screen are drawn.
#[test]
fn long_notes() {
    let t = empty();
    t.write("v/.obsidian/app.json", "{}");
    let part = |i: usize| {
        let more = match i % 3 {
            0 => format!("| a | b |\n|--|--|\n| {i} | cell |\n"),
            1 => format!("```rust\nfn f{i}() {{}}\n```\n"),
            _ => format!("> [!note]- Callout {i}\n> inside {i}\n"),
        };
        format!("## Part {i}\n\nText of part {i} with a [[#Part 3|link]].\n\n- one\n  - two\n\n{more}\n")
    };
    let text: String = (0..900).map(part).collect();
    t.write("v/Long.md", &text);
    t.write("v/Pictures.md", &format!("{}{text}", "![[pic.svg]]\n\n".repeat(5)));
    t.write("v/pic.svg", PIC);
    t.write("v/Short.md", "short [[Long#Part 700]]\n");
    run(&t, "long", &[t.path("v/Long.md")], |s| match s {
        "edit" => t.write("v/Long.md", &format!("{text}\nEDITED\n")),
        "counters" => {
            t.write("v/.obsidian/snippets/n.css", "h2{counter-increment:part}");
            t.write("v/.obsidian/appearance.json", r#"{"enabledCssSnippets":["n"]}"#);
        }
        s => panic!("unknown step {s}"),
    });
}

/// Exports a note that has one of everything, then looks at the files. `MDVIEW_KEEP=<folder>` keeps them.
#[test]
fn exports() {
    let t = sample();
    let code = "```rust\nfn main() {}\n```\n";
    let note = format!(
        "---\nkey: value\n---\n# Top\n[[#Folded|within]] [[Two|elsewhere]] [web](https://example.com/x) #tag\n\n![[pic.svg]] ![[pic.svg]] ![[한 글.svg]]\n\n![[clip.mp4]] ![[a.pdf#page=2]] ![[Three]]\n\n\
         > [!tip]- Closed\n> inside a callout\n\n$$x^2$$\n\n## Folded\nin a folded part\n\n```mermaid\ngraph TD\n  A --> B\n```\n\n<style>p{{color:red}}</style>\n\n<b onclick=\"evil()\">raw</b>\n\n{}{code}\nthe end </style><script>evil()</script>\n",
        "filler text\n\n".repeat(120)
    );
    t.write("v/All.md", &note);
    t.write("v/한 글.svg", &PIC.replace("green", "blue"));
    t.write("v/clip.mp4", "not really a video");
    t.write("v/a.pdf", "%PDF-1.4 nothing");
    // Nothing listens there.
    t.write("v/Bad.md", "<div style=\"background:url(http://127.0.0.1:9/x.png)\">x</div>\n");
    t.write("v/Blocked.md", "x\n");
    std::fs::create_dir_all(t.path("out/Blocked.html/in the way")).unwrap();
    std::fs::create_dir_all(t.path("out/Blocked.pdf/in the way")).unwrap();
    t.write("v/.obsidian/snippets/s.css", ".snippet-mark{color:red} body{color:#c3c8c6} h1,h2{color:#bf465b;background:linear-gradient(to right,red,blue);-webkit-background-clip:text;-webkit-text-fill-color:transparent} @import \"https://example.com/i.css\";");
    t.write("v/.obsidian/appearance.json", r#"{"enabledCssSnippets":["s"]}"#);
    let log = run(&t, "export", &[t.path("v/All.md")], |_| t.write("v/.obsidian/appearance.json", "{}"));
    for f in ["All.html", "All.pdf"] {
        assert!(log.contains(&format!("REVEAL {}", t.path("out").join(f).display())), "{log:#?}");
    }

    let html = std::fs::read_to_string(t.path("out/All.html")).unwrap();
    let has = |s: &str| assert!(html.contains(s), "missing {s}");
    let lacks = |s: &str| assert!(!html.contains(s), "still has {s}");
    assert!(html.starts_with("<!doctype html>\n<html"));
    ["<meta charset=\"utf-8\">", "<title>All</title>", "default-src 'none'", "theme-dark", ".snippet-mark"].iter().for_each(|s| has(s));
    ["inside a callout", "in a folded part", "third", "the end", "<math", "s-storage"].iter().for_each(|s| has(s));
    // Every file is inside, and nothing refers to the app, the vault or the web any more.
    assert_eq!(html.matches("src=\"data:image/svg+xml;base64,").count(), 3);
    ["src=\"data:video/mp4;base64,", "src=\"data:application/pdf;base64,JVBERi0xLjQgbm90aGluZw==#page=2\""].iter().for_each(|s| has(s));
    ["mdview://", "/file/", "@import", "<script", "onclick", "data-n=", "mv-copy\"", "mv-copy copy", "class=\"mv-folded", "loading=\"lazy"].iter().for_each(|s| lacks(s));
    lacks(t.0.to_str().unwrap());
    // Links: within the note and to the web they work, to other notes they are plain text.
    [" href=\"#h%3afolded\"", "class=\"mv-row\"", "id=\"toc\"", "href=\"https://example.com/x\""].iter().for_each(|s| assert!(html.to_lowercase().contains(s), "missing {s}"));
    lacks("href=\"Two\" ");

    let pdf = std::fs::read(t.path("out/All.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    let text = String::from_utf8_lossy(&pdf);
    let pages = text.split("/Type /Page").skip(1).filter(|s| !s.starts_with('s')).count();
    assert!((3..12).contains(&pages), "{pages} pages");
    // Links to the web work; none lead back into the app.
    // WebKitGTK writes no links at all.
    assert!(!text.contains("mdview://") && (cfg!(not(target_os = "macos")) || text.contains("(https://example.com/x)")));
    let left: Vec<_> = std::fs::read_dir(t.path("out")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.contains(".part")).collect();
    assert!(left.is_empty(), "{left:?}");
    if let Some(keep) = std::env::var_os("MDVIEW_KEEP").map(PathBuf::from) {
        for f in ["All.html", "All.pdf"] {
            std::fs::copy(t.path("out").join(f), keep.join(f)).unwrap();
        }
    }
}

#[test]
fn tabs_come_back() {
    let t = sample();
    let list = |names: &[&str]| names.iter().map(|n| serde_json::json!({"path": t.path(n), "y": 0})).collect::<Vec<_>>();
    let state = |active: usize, names: &[&str]| t.write("state.json", &serde_json::json!({"tabs": {"active": active, "list": list(names)}}).to_string());
    state(3, &["v/Two.md", "v/Gone.md", "w/Beta.md", "v/One.md", "loose/Loose.md"]);
    assert_eq!(rerun(&t, &[]), "Two.md Beta.md *One.md Loose.md side=true y=0");
    assert_eq!(rerun(&t, &[]), "Two.md Beta.md *One.md Loose.md side=true y=640");
    assert_eq!(rerun(&t, &[]), "Two.md Beta.md *One.md Loose.md side=true y=640");
    assert_eq!(rerun(&t, &["v/Three.md"]), "Two.md Beta.md One.md Loose.md *Three.md side=true y=0");
    assert_eq!(rerun(&t, &["loose/Loose.md"]), "Two.md Beta.md One.md Three.md *Loose.md side=false y=0");
    t.write("state.json", "not json");
    assert_eq!(rerun(&t, &["loose/Loose.md"]), "*Loose.md side=false y=0");
}

/// The close button closes all tabs, as in a browser; quitting keeps them.
#[test]
fn closing_the_window() {
    let t = sample();
    let list: Vec<_> = ["v/One.md", "v/Two.md"].iter().map(|n| serde_json::json!({"path": t.path(n), "y": 0})).collect();
    let state = || serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(t.path("state.json")).unwrap()).unwrap();
    for (how, left) in [("quit", 2), ("pressclose", 0), ("shut", 0)] {
        t.write("state.json", &serde_json::json!({"vault": t.path("v"), "tabs": {"active": 1, "list": list}}).to_string());
        run(&t, &format!("close_{how}"), &[], |_| {});
        assert_eq!(state()["tabs"]["list"].as_array().unwrap().len(), left, "{how}");
    }
    // The vault is there, but no note is open.
    run(&t, "empty", &[], |_| {});
    assert_eq!(state()["tabs"]["list"].as_array().unwrap().len(), 1);
    // Files given at launch open alone.
    t.write("state.json", &serde_json::json!({"vault": t.path("v"), "tabs": {"active": 0, "list": []}}).to_string());
    assert_eq!(rerun(&t, &["v/Two.md"]), "*Two.md side=true y=0");
}

/// `MDVIEW_BENCH=<vault> cargo test --release --features ui-test --test ui -- --ignored --nocapture`
/// Prints timings only, never the names or text of notes.
#[test]
#[ignore = "a benchmark; needs MDVIEW_BENCH"]
fn bench() {
    let vault = PathBuf::from(std::env::var_os("MDVIEW_BENCH").expect("MDVIEW_BENCH=<vault>"));
    let log = run(&sample(), "bench", &[vault], |_| {});
    log.iter().filter_map(|l| l.strip_prefix("SHOWS ")).for_each(|l| println!("{l}"));
}
