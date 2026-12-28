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
        if line == "DONE" || line.starts_with("SyntaxError") {
            break;
        }
    }
    let odd = |l: &&String| !["PASS ", "STEP ", "SHOWS ", "OPEN ", "REVEAL ", "DONE"].iter().any(|p| l.starts_with(p));
    let bad: Vec<_> = log.iter().filter(odd).collect();
    assert!(bad.is_empty() && log.last().is_some_and(|l| l == "DONE"), "{bad:#?}\nfull log: {log:#?}");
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

#[test]
fn drops() {
    let t = sample();
    run(&t, "drop", &[t.path("v/One.md")], |_| {});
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

/// `MDVIEW_BENCH=<vault> cargo test --release --features ui-test --test ui -- --ignored --nocapture`
/// Prints timings only, never the names or text of notes.
#[test]
#[ignore = "a benchmark; needs MDVIEW_BENCH"]
fn bench() {
    let vault = PathBuf::from(std::env::var_os("MDVIEW_BENCH").expect("MDVIEW_BENCH=<vault>"));
    let log = run(&sample(), "bench", &[vault], |_| {});
    log.iter().filter_map(|l| l.strip_prefix("SHOWS ")).for_each(|l| println!("{l}"));
}
