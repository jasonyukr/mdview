use mdview::render::{highlight, render};
use mdview::vault::{LinkCache, Vault};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn vault(files: &[(&str, &str)]) -> (Tmp, Vault) {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("mdview-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    for (p, s) in files {
        let p = d.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, s).unwrap();
    }
    std::fs::create_dir_all(d.join(".obsidian")).unwrap();
    if !d.join(".obsidian/app.json").exists() {
        std::fs::write(d.join(".obsidian/app.json"), r#"{"showInlineTitle":false}"#).unwrap();
    }
    let v = Vault::open(&d);
    (Tmp(d), v)
}
fn html(src: &str) -> String {
    let (_t, v) = vault(&[("a.md", src), ("dir/b.md", "# One\nfirst\n## Sub\nsub text\n# Two\nsecond ^blk\n"), ("img/p q.png", ""), ("한글 노트.md", "x")]);
    render(&v, "a.md", src).chunks.concat()
}
#[track_caller]
fn has(src: &str, want: &str) {
    let h = html(src);
    assert!(h.contains(want), "\nwant: {want}\ngot:  {h}");
}
#[track_caller]
fn lacks(src: &str, bad: &str) {
    let h = html(src);
    assert!(!h.contains(bad), "\nunwanted: {bad}\ngot: {h}");
}

#[test]
fn wikilinks() {
    has("[[b]]", r#"<a class=internal-link data-n="dir/b.md" href="b" data-href="b">b</a>"#);
    has("[[b|alias]]", r#"data-href="b">alias</a>"#);
    has("[[b#Sub]]", r#"data-a="h:sub">b &gt; Sub</a>"#);
    has("[[b#^blk|x]]", r#"data-a="^blk">x</a>"#);
    has("[[nope]]", "is-unresolved");
    has("[[한글 노트]]", r#"data-n="한글 노트.md""#);
    has("|a|\n|-|\n|[[b\\|al]]|\n", r#"data-href="b">al</a>"#);
}
#[test]
fn markdown_links_and_images() {
    has("[x](dir/b.md#Sub)", r#"data-href="dir/b.md#Sub" data-a="h:sub">x</a>"#);
    has("[x](%ED%95%9C%EA%B8%80%20%EB%85%B8%ED%8A%B8.md)", r#"data-n="한글 노트.md""#);
    has("![](img/p%20q.png)", r#"src="/file/0/img/p%20q.png""#);
    has("![[p q.png|300]]", "width:300px");
    has("![cap|300x200](img/p%20q.png)", "width:300px;height:200px");
    has("[x](https://e.com)", r#"data-ext="https://e.com""#);
    has("see https://e.com/a_b_c.", r#"data-ext="https://e.com/a_b_c""#);
}
#[test]
fn decomposed_file_names_match() {
    // NFD on disk, NFC in the link
    let (_t, v) = vault(&[("\u{1112}\u{1161}\u{11ab}.md", "x"), ("a.md", "")]);
    assert!(v.resolve("한", "a.md").is_some());
}
#[test]
fn embeds() {
    has("![[b#One]]", "sub text");
    lacks("![[b#One]]", "second");
    has("![[b#^blk]]", "second");
    lacks("![[b#^blk]]", "first");
    has("![[a]]", "Embed loop");
}
#[test]
fn callouts() {
    has("> [!warning] Watch **out**\n> body", "data-callout=\"warning\"");
    has("> [!warning] Watch **out**\n> body", "<div class=callout-title-inner>Watch <strong>out</strong></div></div><div class=callout-content><p>body</p></div></div>");
    has("> [!tip]- Folded\n> body", "<summary class=callout-title><div class=callout-icon></div><div class=callout-title-inner>Folded</div><div class=callout-fold></div></summary>");
    has("> [!note]\n> - a\n> - b", "Note</div></div><div class=callout-content><ul>");
    has("> [!note]\n>\n> para", "Note</div></div><div class=callout-content><p>para</p></div></div>");
    has("> [!note] a\n> > [!bug] b\n> > c", "data-callout=\"bug\"");
    has("> [!code|wide] a", "data-callout=\"code\" data-callout-metadata=\"wide\"");
    has("> plain", "<blockquote><p>plain</p>");
}
#[test]
fn css() {
    has("<style>\nh1 { color: red }\n\n.x { top: 0 }\n</style>\n\n# T", "<style>@scope (#doc) {\nh1 { color: red }\n\n.x { top: 0 }\n}</style>");
    has("<style>body { color: red }</style>", ":scope { color: red }");
    has("<span style=\"color:red\">x</span>", "<span style=\"color:red\">x</span>");
    let (t, v) = vault(&[("a.md", ""), (".obsidian/snippets/on.css", "h1{top:1px}"), (".obsidian/snippets/off.css", "h2{}"),
        (".obsidian/appearance.json", r#"{"theme":"obsidian","enabledCssSnippets":["gone","on","../x"]}"#)]);
    let a = mdview::vault::appearance(&t.0);
    assert_eq!(a["css"], serde_json::json!(["h1{top:1px}"]));
    assert_eq!(a["theme"], "obsidian");
    assert_eq!(render(&v, "a.md", "---\ncssclasses: [wide, x]\n---\n").classes, ["wide", "x"]);
}
#[test]
fn inline_syntax() {
    has("a ==hi **b**== c", "<mark>hi <strong>b</strong></mark>");
    lacks("if a == b", "<mark>");
    lacks("`==x==`", "<mark>");
    has("a %%hidden%% b", "a  b");
    has("`%%kept%%`", "%%kept%%");
    has("100%% sure", "100%% sure");
    has("```\n%%x%%\n```", "%%x%%");
    has("text #tag/한글 x", r##"href="#tag/한글">#tag/한글</a>"##);
    lacks("issue #123", "class=tag");
    lacks("a#b", "class=tag");
    has("one\ntwo", "one<br>two");
    has("para ^id1", "<a id=\"^id1\"></a>");
    has("- [x] done\n- [ ] todo", "<li class=\"task-list-item is-checked\" data-task=\"x\">");
    has("x[^1]\n\n[^1]: note", "<li id=\"fn:1\"><p>note</p>");
}
#[test]
fn math() {
    has("$x^2$", "<math");
    has("$$\n\\frac{a}{b}\n$$", "<mfrac");
    lacks("costs $5 and $6", "<math");
}
#[test]
fn frontmatter() {
    has("---\ntags: [x, y]\nurl: https://e.com\n---\nhi", r##"href="#x""##);
    has("---\nup: \"[[b]]\"\n---\nhi", r#"data-n="dir/b.md""#);
    has("---\na: [\n---\nhi", "invalid YAML");
}
#[test]
fn hostile_html_is_inert() {
    lacks("<script>alert(1)</script>", "<script");
    lacks("a <iframe src=x></iframe>", "<iframe");
    has("```\n<script>\n```", "&lt;script&gt;");
    let (_t, v) = vault(&[("a.md", "")]);
    assert!(v.get("../../etc/passwd").is_none() && v.get("/etc/passwd").is_none());
}
#[test]
fn toc_ids_are_unique() {
    let (_t, v) = vault(&[("a.md", "")]);
    let d = render(&v, "a.md", "# A\n# A\n");
    assert_eq!(d.toc.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["h:a", "h:a-1"]);
}
#[test]
fn code() {
    assert!(highlight("rust", "fn main() {}\n").unwrap().contains("s-storage"));
    assert!(highlight("diff", "+a\n-b\n").unwrap().contains("s-inserted"));
    assert!(highlight("wat", "x").is_none());
    let long = format!("```c\n{}```", "x\n".repeat(1000));
    assert_eq!(html(&long).matches("class=ck").count(), 5);
}
#[test]
fn backlinks_and_search() {
    let (_t, v) = vault(&[("a.md", "to [[b]] and [c](d/c.md) 한국어 검색"), ("b.md", "Hello World"), ("d/c.md", "[up](../a.md)")]);
    let b = v.backlinks(&LinkCache::default());
    assert_eq!(b["b.md"], ["a.md"]);
    assert_eq!(b["d/c.md"], ["a.md"]);
    assert_eq!(b["a.md"], ["d/c.md"]);
    let cur = AtomicU64::new(1);
    assert_eq!(v.search("hello WORLD", &cur, 1)[0].path, "b.md");
    assert_eq!(v.search("한국어", &cur, 1)[0].path, "a.md");
    assert!(v.search("hello missing", &cur, 1).is_empty());
    assert!(v.search("hello", &cur, 2).is_empty());
}
#[test]
#[cfg(target_os = "linux")]
fn names_differing_only_in_case() {
    let (_t, v) = vault(&[("Note.md", "upper"), ("note.md", "lower"), ("a.md", "")]);
    assert_eq!(v.get("Note.md"), Some("Note.md"));
    assert_eq!(v.get("note.md"), Some("note.md"));
    assert_eq!(v.resolve("Note", "a.md"), Some("Note.md"));
    assert_eq!(v.resolve("note", "a.md"), Some("note.md"));
}
#[test]
fn obsidian_page_structure() {
    has("text", "<div class=el-p><p>text</p></div>");
    has("# A \"b\"", "<div class=el-h1><h1 id=\"h:a-b\" data-heading=\"A &quot;b&quot;\">");
    has("- a", "<div class=el-ul><ul>");
    has("1. a", "<div class=el-ol><ol start=1>");
    has("```\nx\n```", "<div class=el-pre><pre data-ln=1 style=\"--mv-ln:2ch\"><code>x\n</code></pre></div>");
    has("---", "<div class=el-hr><hr></div>");
    has("|a|\n|-|\n|b|", "<div class=el-table><table>");
    has("> q", "<div class=el-blockquote><blockquote><p>q</p></blockquote></div>");
    has("> [!note] t\n> b", "<div class=el-div><div class=callout");
    has("- a\n\n  > [!note] t", "<li><p>a</p><div class=callout");
    has("![[b#Two]]", "<div class=markdown-embed-content><div class=\"markdown-preview-view markdown-rendered\">");
    has("[x](https://github.com/a)", r#"class=external-link href="https://github.com/a""#);
    // Raw HTML may span blocks, so it must not be wrapped.
    has("<div class=\"z\">\n\ntext\n\n</div>", "<div class=\"z\">\n<div class=el-p><p>text</p></div></div>");
}
#[test]
fn a_line_without_a_pipe_ends_a_table() {
    has("|a|\n|-|\n|b|\ntext `c`\nmore", "<td>b</td></tr></tbody></table></div><div class=el-p><p>text <code>c</code>");
    has("|a|\n|-|\ntext", "</table></div><div class=el-p><p>text</p>");
    has("> |a|\n> |-|\n> |b|\n> text", "</table></div><p>text</p></blockquote>");
    has("- |a|\n  |-|\n  |b|\n  text", "</table></div><p>text</p></li>");
    has("a|b\n-|-\nc|d\n\nx", "<td>c</td><td>d</td></tr></tbody></table></div><div class=el-p><p>x</p>");
    has("|a|\n|-|\n|b|\nx\n\n|c|\n|-|\n|d|\ny", "<td>d</td></tr></tbody></table></div><div class=el-p><p>y</p>");
    has("```\n|a|\n|-|\ntext\n```", "|a|\n|-|\ntext\n");
}
#[test]
fn only_one_line_makes_an_underlined_heading() {
    has("one\n---\nx", "<h2 id=\"h:one\"");
    has("one\ntwo\n---\nx", "<p>one<br>two</p></div><div class=el-hr><hr></div><div class=el-p><p>x</p>");
    has("one\ntwo\n===\nx", "<p>one<br>two<br>===<br>x</p>");
    has("> one\n> two\n> ---\n> x", "<blockquote><p>one<br>two</p><hr><p>x</p></blockquote>");
}
#[test]
fn bold_may_touch_letters() {
    has("**굵게(강조)**는", "<strong>굵게(강조)</strong>는");
    has("값은**\"q\"**이다", "값은<strong>&quot;q&quot;</strong>이다");
    has("**a:**b and **c:**d", "<strong>a:</strong>b and <strong>c:</strong>d");
    has("**[[b]](x)**는", "</a>(x)</strong>는");
    has("**Allow\u{a0}** x", "<strong>Allow\u{a0}</strong> x");
    has("# **가(나)**는", "data-heading=\"가(나)는\"");
    has("|a|\n|-|\n|**가(나)**는|", "<td><strong>가(나)</strong>는</td>");
    has("`**가(나)**는`", "<code>**가(나)**는</code>");
    has("```\n**가(나)**는\n```", "**가(나)**는\n");
    has("f(*a, **kw) and g(**kw)", "f(*a, **kw) and g(**kw)");
    has("2 ** 3 ** 4", "2 ** 3 ** 4");
    has("** BUILD **", "<strong> BUILD </strong>");
    has("|a|\n|-|\n| ** b ** |", "<strong> b </strong>");
    has("$ **mx build\n**\n\nx", "<strong>mx build</strong></p>");
    has("**a\nb\n** 2", "<strong>a<br>b</strong><br>2");
    has("> **a\n> ** b", "<blockquote><p>**a<br>** b</p></blockquote>");
    has("a **b ** c", "a <strong>b </strong> c");
    has("f(**a, **b)", "f(**a, **b)");
    has("/** x **/", "/** x **/");
}
#[test]
fn an_empty_item_starts_a_list() {
    has("a\n+\n+ b", "<p>a</p></div><div class=el-ul><ul><li></li><li>b</li></ul></div>");
    has("a\n- \n- b", "<p>a</p></div><div class=el-ul><ul><li></li><li>b</li></ul></div>");
    has("> a\n> *\n> * b", "<p>a</p><ul><li></li><li>b</li></ul></blockquote>");
    has("a\n-\nb", "<h2 id=\"h:a\"");
    has("a\n    +\nb", "<p>a<br>+<br>b</p>");
    has("a + b\n+ c", "<p>a + b</p>");
}
#[test]
fn italic_and_struck_text_may_touch_korean() {
    has("*강조(예)*는", "<em>강조(예)</em>는");
    has("값은*\"q\"*이다", "값은<em>&quot;q&quot;</em>이다");
    has("~~지움(예)~~은", "<del>지움(예)</del>은");
    has("int *(a)*b, (*p)->f(*q)", "int *(a)*b, (*p)-&gt;f(*q)");
    has("`*강조(예)*는`", "<code>*강조(예)*는</code>");
}
#[test]
fn tags_in_properties() {
    let t = |s: &str| mdview::vault::tags(&format!("---\n{s}\n---\nx"));
    assert_eq!(t("tags:\n  - AF-1 a CRASH\n  - b-c\n  - '#d'"), ["b-c", "d"]);
    assert_eq!(t("tags : a, b+, c"), ["a", "b+", "c"]);
    assert_eq!(t("tags: [a, b c, \"d\"]"), ["a", "d"]);
    assert_eq!(t("tag: a b"), ["a", "b"]);
    assert_eq!(t("tags:\nauthor: x"), Vec::<String>::new());
}
#[test]
fn backlinks_through_names_with_brackets() {
    let (_t, v) = vault(&[("a.md", "[x](b%20(1)%20c.md) ([y](d.md))"), ("b (1) c.md", ""), ("d.md", "")]);
    let b = v.backlinks(&LinkCache::default());
    assert_eq!(b["b (1) c.md"], ["a.md"]);
    assert_eq!(b["d.md"], ["a.md"]);
}
#[test]
fn outline_leaves_out_quoted_headings() {
    let (_t, v) = vault(&[("a.md", "")]);
    let toc = |s| render(&v, "a.md", s).toc.into_iter().map(|h| h.text).collect::<Vec<_>>();
    assert_eq!(toc("# a\n> ## b\n\n- # c\n\n## d"), ["a", "d"]);
}
#[test]
fn marked_lines_of_code() {
    has("```java hl:3,5-7\nx\n```", "<pre data-hl=\"3,5-7\" data-ln=1 style=\"--mv-ln:2ch\" data-c=0 data-l=\"java\"");
    has("```hl:2, 4\nx\n```", "<pre data-hl=\"2,4\" data-ln=1 style=\"--mv-ln:2ch\"><code>x");
    lacks("```java\nhl:3\n```", "data-hl");
}
#[test]
fn footnotes_between_dollar_signs() {
    lacks("a $//' 's/^[ab]*//' -e '/^$/ b", "mv-0");
    lacks("a $//' 's/^[ab]*//' -e '/^$/ b", "badmath");
    has("sed 's/^[ab]*//'", "sed 's/^[ab]*//'");
    lacks("$HOME x[^1] $\n\n[^1]: n", "[^1]");
}
#[test]
fn what_only_looks_like_html_is_shown() {
    has("at Foo.<init>(Foo.java) **x**", "<p>at Foo.&lt;init&gt;(Foo.java) <strong>x</strong></p>");
    has("<path>\n**x**", "<p>&lt;path&gt;<br><strong>x</strong></p>");
    has("List<String> </T>", "List&lt;String&gt; &lt;/T&gt;");
    has("<?xml version=\"1.0\"?>", "&lt;?xml");
    has("a <kbd>b</kbd> <U>c</U>", "<p>a <kbd>b</kbd> <U>c</U></p>");
    has("a <svg><path d=\"M0\"/><g></g></svg> <path>", "<svg><path d=\"M0\"/><g></g></svg> &lt;path&gt;");
    has("<svg>\n<path d=\"M0\"/>\n\n<g>\n</g>\n</svg>", "<g>\n</g>\n</svg>");
    has("a <!-- b --> c", "a <!-- b --> c");
}
#[test]
fn korean_in_single_letters_is_found() {
    let (_t, v) = vault(&[("a.md", "\u{1112}\u{1161}\u{11ab}글")]);
    assert_eq!(v.search("한글", &AtomicU64::new(0), 0).len(), 1);
}
#[test]
fn code_lines_are_numbered_as_the_plugin_does() {
    let (t, v) = vault(&[("a.md", "")]);
    assert!(!v.prefs.line_numbers);
    let n = |v: &Vault, s: &str| render(v, "a.md", s).chunks.concat();
    assert!(n(&v, "```java ln:99\nx\ny\n```").contains("data-ln=99 style=\"--mv-ln:3ch\""));
    assert!(n(&v, "```ln:0\nx\n```").contains("data-ln=0 ") && n(&v, "```sh ln:true\nx\n```").contains("data-ln=1 "));
    for plain in ["```sh ln:false\nx\n```", "```mermaid\nx\n```", "```ad-note\nx\n```", "```sh\n```"] {
        assert!(!n(&v, plain).contains("data-ln"), "{plain}");
    }
    let dir = t.0.join(".obsidian");
    let read = |on: &str, set: &str| {
        std::fs::create_dir_all(dir.join("plugins/codeblock-customizer")).unwrap();
        std::fs::write(dir.join("community-plugins.json"), on).unwrap();
        std::fs::write(dir.join("plugins/codeblock-customizer/data.json"), set).unwrap();
        Vault::open(&t.0)
    };
    assert!(read(r#"["codeblock-customizer"]"#, "{}").prefs.line_numbers);
    let v = read(r#"["codeblock-customizer"]"#, r#"{"ExcludeLangs":"Log","pluginSettings":{"codeblock":{"enableLineNumbers":false}}}"#);
    assert!(!v.prefs.line_numbers && !n(&v, "```log\nx\n```").contains("data-ln") && n(&v, "```ad-x\nx\n```").contains("data-ln"));
    assert!(!read("[]", "{}").prefs.line_numbers);
}
#[test]
fn sidebar_icons_of_the_iconize_plugin() {
    let data = r##"{"settings":{"iconPacksPath":".obsidian/icons","iconColor":null},"A":"SiRust","B":"FabJava","C":{"iconName":"LiPcCase","iconColor":"#f00"},
        "D/n.md":"😀","E":"SiNone","F":"Li../../x","G":"LiNoSuchIcon","H":"X","I":{"other":1},"J":"<b>x</b>","K":"SiÅ","한글":"SiRust"}"##;
    let files = [
        ("a.md", ""),
        (".obsidian/plugins/obsidian-icon-folder/data.json", data),
        (".obsidian/icons/simple-icons/Rust.svg", "<?xml version='1.0'?><svg id='rust'/>"),
        (".obsidian/icons/font-awesome-brands/Java.svg", "<svg id='java'/>"),
        (".obsidian/icons/simple-icons.zip", "x"),
    ];
    let (t, v) = vault(&files);
    assert!(v.prefs.icons.is_empty());
    std::fs::write(t.0.join(".obsidian/community-plugins.json"), r#"["obsidian-icon-folder"]"#).unwrap();
    let i = Vault::open(&t.0).prefs.icons;
    let get = |k: &str| i.get(k).map(|(s, c)| (s.as_str(), c.as_deref()));
    assert_eq!((get("A"), get("한글")), (Some(("<svg id='rust'/>", None)), Some(("<svg id='rust'/>", None))));
    assert_eq!((get("B"), get("D/n.md")), (Some(("<svg id='java'/>", None)), Some(("\u{1F600}", None))));
    assert!(get("C").is_some_and(|(s, c)| s.contains("<path") && c == Some("#f00")));
    for none in ["E", "F", "G", "H", "I", "J", "K", "settings"] {
        assert_eq!(get(none), None, "{none}");
    }
}
#[test]
fn bookmarks_and_own_callouts() {
    let marks = r##"{"items":[{"type":"file","path":"a.md","title":"First"},{"type":"group","title":"G","items":[{"type":"file","path":"a.md","subpath":"#One Two"},{"type":"search","query":"tag:x"}]},{"type":"graph"},{"type":"folder","path":"d"}]}"##;
    let data = r#"{"injectColor":true,"userAdmonitions":{"code":{"type":"Code","color":"rgb(1, 2, 3)","icon":{"name":"data:image/png;base64,iVB+/=","type":"image"}},"b":{"type":"b","color":"4,5,6","injectColor":false,"icon":{"name":"star","type":"obsidian"}},"c":{"type":"x\"]{}","color":"1,2,3"},"d":{"type":"d","color":"7,8,9","icon":{"name":"data:image/png,'><script>","type":"image"}}}}"#;
    let files = [("a.md", ""), (".obsidian/bookmarks.json", marks), (".obsidian/plugins/obsidian-admonition/data.json", data), (".obsidian/community-plugins.json", r#"["obsidian-admonition"]"#)];
    let (t, v) = vault(&files);
    let got: Vec<_> = v.prefs.bookmarks.iter().map(|b| format!("{} {} {}|{}|{}", b.depth, b.kind, b.title, b.to, b.anchor)).collect();
    assert_eq!(got, ["0 file First|a.md|", "0 group G||", "1 file |a.md|h:one-two", "1 search |tag:x|", "0 folder |d|"]);
    let image = "--callout-icon:\"<svg viewBox='0 0 24 24'><image href='data:image/png;base64,iVB+/=' width='24' height='24'/></svg>\";";
    let want = format!(".callout[data-callout=\"b\"]{{--callout-icon:star;}}\n.callout[data-callout=\"code\"]{{--callout-color:1,2,3;{image}}}\n.callout[data-callout=\"d\"]{{--callout-color:7,8,9;}}\n");
    assert_eq!(v.prefs.callouts, want);
    std::fs::write(t.0.join(".obsidian/core-plugins.json"), r#"{"bookmarks":false}"#).unwrap();
    assert!(Vault::open(&t.0).prefs.bookmarks.is_empty());
}
#[test]
fn words_are_counted_as_in_obsidian() {
    let (_t, v) = vault(&[("a.md", "")]);
    let n = |s| render(&v, "a.md", s).words;
    assert_eq!(n("---\nx: y z\n---\none two, 1,234.5 it's | | ##"), 4);
    assert_eq!(n("한글 단어 漢字 かな a_b x-1.5 한글2024년"), 2 + 2 + 2 + 2 + 1 + 1);
}
#[test]
fn single_tildes_are_text() {
    has("5~10 and 20~30", "5~10 and 20~30");
    has("a ~b~ c", "a ~b~ c");
    has("a ~~b~~ c", "a <del>b</del> c");
}
#[test]
fn bare_addresses_are_links() {
    has("me@e.com, x", r#"href="mailto:me@e.com" data-ext="mailto:me@e.com" title="mailto:me@e.com">me@e.com</a>, x"#);
    has("(www.e.com/a)", r#"title="http://www.e.com/a">www.e.com/a</a>)"#);
    has("[me@e.com](https://e.com)", r#"title="https://e.com">me@e.com</a>"#);
    has("ssh://me@e.com me@host @me `me@e.com`", "<p>ssh://me@e.com me@host @me <code>me@e.com</code></p>");
}
#[test]
fn wrappers_stay_balanced() {
    let src = "# h\n\np\n\n> q\n> > [!tip]- n\n> > x\n\n> [!a]\n\n- a\n  1. b\n\n     |t|\n     |-|\n     |u|\n\n|a|\n|-|\n|b|\n\n![[b]]\n\n---\n\nx[^1]\n\n[^1]: n\n\n    more\n";
    let h = html(src);
    assert_eq!(h.matches("<div").count(), h.matches("</div>").count(), "{h}");
}
#[test]
fn loose_note_does_not_index_the_tree() {
    use mdview::vault::root_for;
    let d = std::env::temp_dir().canonicalize().unwrap().join(format!("mdview-loose-{}", std::process::id()));
    let _t = Tmp(d.clone());
    for (p, s) in [
        ("docs/a.md", "[x](sub/b.md) ![](../img/p.png) <img src='q.png'> [s](../.ssh/key) [up](../../outside.md)"),
        ("docs/side.md", ""), ("docs/sub/b.md", "[c](c.md)"), ("docs/sub/c.md", ""), ("docs/q.png", ""),
        ("img/p.png", ""), ("img/unrelated.png", ""), ("other/deep/z.md", ""), (".ssh/key", ""), (".git/HEAD", ""),
    ] {
        std::fs::create_dir_all(d.join(p).parent().unwrap()).unwrap();
        std::fs::write(d.join(p), s).unwrap();
    }
    assert_eq!(root_for(&d.join("docs/a.md")), (d.clone(), true));
    let v = Vault::open_loose(&d, "docs/a.md", &d);
    assert_eq!(v.files, ["docs/a.md", "docs/q.png", "docs/side.md", "docs/sub/b.md", "docs/sub/c.md", "img/p.png"]);
    assert!(render(&v, "docs/a.md", "![](../img/p.png)").chunks[0].contains("/file/0/img/p.png"));
    assert_eq!(v.reopen().files, v.files);
    assert_eq!(root_for(&d), (d.clone(), false));
}
#[test]
fn a_note_can_embed_its_own_sections() {
    let h = html("# Top\n![[#Notes]]\n\n# Notes\nshared text\n");
    assert_eq!(h.matches("shared text").count(), 2, "{h}");
    assert!(!h.contains("Embed loop"));
    assert_eq!(html("![[#^id]]\n\npara ^id\n").matches("para").count(), 2);
    // A section holding itself still ends.
    has("# A\n![[#A]]\n", "Embed loop");
    let (_t, v) = vault(&[("x.md", "![[y]]"), ("y.md", "![[x]]")]);
    assert!(render(&v, "x.md", "![[y]]").chunks.concat().contains("Embed loop"));
}
#[test]
fn embedded_notes_are_tracked() {
    let (_t, v) = vault(&[("a.md", ""), ("b.md", "![[c#H]] ![[c]]"), ("c.md", "# H\nx"), ("d.md", "")]);
    assert_eq!(render(&v, "a.md", "![[b]] [[d]]").embeds, ["b.md", "c.md"]);
}

#[test]
fn attachments() {
    let (_t, v) = vault(&[("a.md", ""), ("d/x y.pdf", ""), ("s.xlsx", ""), ("p.png", "")]);
    let h = |s: &str| render(&v, "a.md", s).chunks.concat();
    assert!(h("![[x y.pdf#page=3&height=400]]").contains(r#"src="/file/0/d/x%20y.pdf#page=3" style="height:400px""#), "{}", h("![[x y.pdf#page=3&height=400]]"));
    assert!(h("[[x y.pdf]]").contains(r#"data-n="d/x y.pdf""#));
    assert!(h("[[s.xlsx]]").contains(r#"data-f="s.xlsx""#));
    assert_eq!(v.attachments().map(|a| a.1).collect::<Vec<_>>(), ["pdf", "image"]);
    let hits = v.search("x pdf", &AtomicU64::new(0), 0);
    assert_eq!(hits.iter().map(|h| h.path.as_str()).collect::<Vec<_>>(), ["d/x y.pdf"]);
}

#[test]
fn icons() {
    assert!(mdview::icon("lucide-flame").unwrap().starts_with("<path d="));
    assert_eq!(mdview::icon("alert-triangle"), mdview::icon("triangle-alert"));
    assert_eq!(mdview::icon("no-such-icon"), None);
}

#[test]
fn dollars_that_are_not_formulas() {
    for t in ["PATH=$HOME/bin:$PATH", "Outer$Inner$1", "a ${NAME}/x ${B}", "$FOO and $BAR", "$A && b $C", "$1\nnext line$", "Map$Entry.get(Map.java:3)$x", "$IF_A$"] {
        lacks(t, "<math");
        lacks(t, "badmath");
    }
    has("PATH=$HOME/bin:$PATH", "PATH=$HOME/bin:$PATH");
    has("$FOO **bold** [[dir/b]] $BAR", "$FOO <strong>bold</strong> <a class=internal-link data-n=\"dir/b.md\"");
    has("$A|\nnext$", "$A|<br>next$");
    for t in ["$x$", "$E=mc^2$", "$x_{max}$", "$\\alpha$", "$f(x) = \\sin x$", "$sin x + 1$", "$ABC$", "$O(n log n)$", "$5$", "$a_1, a_2$", "$\\{1, 2\\}$", "$n=10$"] {
        has(t, "<math");
    }
}

#[test]
fn custom_tasks() {
    has("- [/] half\n- [-] dropped", "<li class=\"task-list-item is-checked\" data-task=\"/\"><input class=task-list-item-checkbox type=checkbox disabled data-task=\"/\" checked>half");
    has("- [ ] a\n\n- [>] b", "data-task=\"&gt;\"><p><input");
    has("- [ ] open", "<li class=\"task-list-item\" data-task=\" \"><input class=task-list-item-checkbox type=checkbox disabled data-task=\" \">open");
    lacks("- [a](https://x.y) z", "task-list-item");
    lacks("- [ab] z", "task-list-item");
}

#[test]
fn inline_footnotes() {
    has("one^[see **this** and [[dir/b]]] two^[second]", "one<sup class=\"fn footnote-ref\"><a class=footnote-link data-a=\"fn:1\" id=\"fnref:1\">1</a></sup> two<sup class=\"fn footnote-ref\"><a class=footnote-link data-a=\"fn:2\"");
    has("one^[see **this** [[dir/b]]]", "<li id=\"fn:1\"><p>see <strong>this</strong> <a class=internal-link");
    has("`^[code]` and ^[", "<code>^[code]</code> and ^[");
}

#[test]
fn search_operators() {
    let (_t, v) = vault(&[
        ("work/Plan.md", "---\ntags: [project/big, \"draft\"]\n---\nred apple pie"),
        ("work/Log.md", "apple red #Project #123 `#code`\n```sh\n#fenced\n```\n"),
        ("home/Plan.md", "---\ntags:\n  - project\n---\ngreen pear #한글/태그"),
        ("home/pic.png", ""),
    ]);
    let find = |q: &str| v.search(q, &AtomicU64::new(0), 0).into_iter().map(|h| h.path).collect::<Vec<_>>();
    assert_eq!(find("red apple").len(), 2);
    assert_eq!(find("\"red apple\""), ["work/Plan.md"]);
    assert_eq!(find("\"red app"), ["work/Plan.md"]);
    assert_eq!(find("path:home"), ["home/Plan.md", "home/pic.png"]);
    assert_eq!(find("file:plan apple"), ["work/Plan.md"]);
    assert_eq!(find("tag:#project").len(), 3);
    assert_eq!(find("tag:project/big"), ["work/Plan.md"]);
    assert_eq!(find("tag:proj"), [""; 0]);
    assert_eq!(find("tag:한글"), ["home/Plan.md"]);
    assert_eq!(find("apple -path:log -pear"), ["work/Plan.md"]);
    assert_eq!(find("apple path:"), find("apple"));
    assert_eq!(find("pear OR pie").len(), 2);
    assert_eq!(find("red path:log OR file:pic"), ["work/Log.md", "home/pic.png"]);
    assert_eq!(find("pear OR -apple path:home").len(), 2);
    assert_eq!((find("OR pear OR"), find("pear or")), (find("pear"), vec![]));
    assert_eq!(find("\"OR\" pear"), [""; 0]);
    assert_eq!(find(r"/^red a\w+ PIE$/"), ["work/Plan.md"]);
    assert_eq!(find(r"/P[aeiou]{2}r?\b/ -/green/ path:work"), ["work/Plan.md"]);
    assert_eq!(find(r"/red \w+ pie/ OR pear").len(), 2);
    assert_eq!((find("/(/"), find("/a/b/"), find("/x*/").len()), (vec![], vec![], 4));
    let hit = &v.search("/ap+le/ OR pear", &AtomicU64::new(0), 0)[0];
    assert_eq!((hit.count, hit.lines.len()), (1, 1));
    let cache = LinkCache::default();
    v.backlinks(&cache);
    let t: Vec<_> = v.tag_counts(&cache);
    let t: Vec<_> = t.iter().map(|t| (t.0.as_str(), t.1)).collect();
    assert_eq!(t, [("draft", 1), ("Project", 2), ("project/big", 1), ("한글/태그", 1)]);
}

#[test]
fn hover_preview() {
    let long = "para\n\n".repeat(2000);
    let (_t, v) = vault(&[("a.md", ""), ("b.md", "")]);
    let p = |s: &str, id: &str| mdview::render::preview(&v, "b.md", s, id);
    assert!(p("---\nx: 1\n---\n# Top\ntext\n## Two\nsecond", "").contains("text"));
    let h = p("# Top\ntext\n## Two Parts\nsecond\n## Three\nthird", "h:two-parts");
    assert!(h.contains("second") && !h.contains("text") && !h.contains("third"), "{h}");
    assert!(p("one ^x\n\ntwo", "^x").contains("one") && !p("one ^x\n\ntwo", "^x").contains("two"));
    assert!(p(&long, "").len() < 20_000);
}

#[test]
fn html_blocks_are_wrapped_when_complete() {
    has("<table><tr><td>a<br></td></tr></table>", "<div class=el-table><table>");
    has("<!-- <b> --><div title='>'>x</div>", "<div class=el-div>");
    has("<style>a>b{}</style>", "<div class=el-style>");
    has("<details>\n\n**md**\n\n</details>", "<details>\n<div class=el-p>");
    lacks("<details>\n\n**md**\n\n</details>", "el-details");
}

#[test]
fn community_theme() {
    let (t, _v) = vault(&[(".obsidian/themes/My Theme/theme.css", "a{}"), (".obsidian/snippets/s.css", "b{}")]);
    let set = |s: &str| std::fs::write(t.0.join(".obsidian/appearance.json"), s).unwrap();
    set(r#"{"cssTheme":"My Theme","enabledCssSnippets":["s"]}"#);
    let a = mdview::vault::appearance(&t.0);
    assert_eq!((&a["themed"], &a["css"]), (&true.into(), &vec!["a{}", "b{}"].into()));
    assert_eq!(a["stock"], true);
    set(r#"{"cssTheme":"","enabledCssSnippets":["s"]}"#);
    let a = mdview::vault::appearance(&t.0);
    assert_eq!((&a["themed"], &a["stock"]), (&false.into(), &true.into()));
    set(r#"{"cssTheme":"../../x"}"#);
    assert_eq!(mdview::vault::appearance(&t.0)["themed"], false);
}

#[test]
fn settings_default_like_obsidian() {
    let (t, _) = vault(&[("a.md", "x")]);
    std::fs::remove_dir_all(t.0.join(".obsidian")).unwrap();
    assert_eq!(mdview::vault::appearance(&t.0)["stock"], false);
    let p = mdview::vault::Prefs::read(&t.0);
    assert_eq!(p, Vault::open(&t.0).prefs);
    assert!(p.readable_line_length && p.show_inline_title && p.show_properties && p.show_indent_guide && p.fold_heading && p.fold_indent);
    assert!(!p.strict_line_breaks && !p.right_to_left && !p.show_unsupported_files && p.user_ignore_filters.is_empty());
    assert_eq!((p.tab_size, p.sort_order.as_str()), (4, "alphabetical"));
    // Broken or odd files must not get in the way either.
    for bad in ["not json", "[]", r#"{"tabSize":"x","readableLineLength":3,"userIgnoreFilters":null}"#] {
        for f in ["app.json", "workspace.json", "appearance.json"] {
            std::fs::create_dir_all(t.0.join(".obsidian")).unwrap();
            std::fs::write(t.0.join(".obsidian").join(f), bad).unwrap();
        }
        assert_eq!(mdview::vault::Prefs::read(&t.0), p);
        assert_eq!(mdview::vault::appearance(&t.0)["themed"], false);
    }
}

#[test]
fn settings_are_read() {
    let (_t, v) = vault(&[
        (".obsidian/app.json", r#"{"propertiesInDocument":"hidden","showIndentGuide":false,"rightToLeft":true,"tabSize":2,"foldHeading":false,"foldIndent":false,"showUnsupportedFiles":true}"#),
        (".obsidian/workspace.json", r#"{"main":{"type":"split"},"left":{"children":[{"type":"leaf","state":{"type":"file-explorer","state":{"sortOrder":"byCreatedTime"}}}]}}"#),
        ("a.md", "x"), ("b.pdf", ""), ("c.docx", ""),
    ]);
    let p = &v.prefs;
    assert!(!p.show_properties && !p.show_indent_guide && p.right_to_left && !p.fold_heading && !p.fold_indent);
    assert_eq!((p.tab_size, p.sort_order.as_str()), (2, "byCreatedTime"));
    assert_eq!(v.others().collect::<Vec<_>>(), ["c.docx"]);
}

#[test]
fn excluded_files() {
    let (_t, v) = vault(&[
        (".obsidian/app.json", r#"{"userIgnoreFilters":["Old/","/dra.t\\.md$/","/(broken/"]}"#),
        ("old/a.md", "word #gone [[keep]]"), ("x/DRAFT.md", "word #gone"), ("keep.md", "word #kept"), ("x/old/b.md", "word"),
    ]);
    let hits = v.search("word", &0.into(), 0);
    let mut names: Vec<_> = hits.iter().map(|h| h.path.as_str()).collect();
    names.sort();
    assert_eq!(names, ["keep.md", "x/old/b.md"]);
    let cache = Default::default();
    // As in Obsidian, backlinks still count.
    assert_eq!(v.backlinks(&cache)["keep.md"], ["old/a.md"]);
    assert_eq!(v.tag_counts(&cache), [("kept".to_owned(), 1)]);
}

#[test]
fn what_can_be_dropped() {
    let (t, _) = vault(&[("v/.obsidian/app.json", "{}"), ("v/A.md", ""), ("v/.trash/B.md", ""), ("v/x.zip", ""), ("v/sub/p.PNG", ""), ("l/한글.MD", ""), ("l/c.pdf", ""), ("l/noext", "")]);
    let can = |p: &str| mdview::vault::can_open(&t.0.join(p));
    for p in ["v", "v/sub", "v/A.md", "v/sub/p.PNG", "l", "l/한글.MD", "l/c.pdf"] {
        assert!(can(p), "{p}");
    }
    for p in ["v/x.zip", "v/.trash/B.md", "l/noext", "l/missing.md"] {
        assert!(!can(p), "{p}");
    }
    assert!(!mdview::vault::can_open(std::path::Path::new("")));
}

#[test]
fn coloured_highlights() {
    has("==🔴Important== x", "<mark data-color=red>Important</mark>");
    has("==🔵 with **bold**==", "<mark data-color=blue>with <strong>bold</strong></mark>");
    has("==plain🔴==", "<mark>plain🔴</mark>");
    has("==🔴==", "<mark>🔴</mark>");
}

#[test]
fn escaped_signs_are_text() {
    lacks("\\#nottag and x \\#no", "class=tag");
    has("a \\#nottag b", "a #nottag b");
    has("\\\\ #tag", "class=tag");
    has("## C\\# notes", "data-heading=\"C# notes\">C# notes</h2>");
    lacks("\\==x==", "<mark>");
    has("\\%%shown\\%% end", "%%shown%% end");
}

#[test]
fn unclosed_comments_hide_the_rest() {
    let src = "before\n\n%%\nsecret\n\n# also secret\n";
    has(src, "before");
    lacks(src, "secret");
    has("50%% off\n\nstill here", "still here");
    has("%%a%% shown\n\n%%\nb\n%%\nafter", "after");
}

#[test]
fn emoji_tags() {
    has("#🎉party", r##"href="#🎉party">#🎉party</a>"##);
    has("a #tag-🔥 b", ">#tag-🔥</a> b");
    lacks("#️⃣ x", "class=tag");
    lacks("#1984", "class=tag");
    assert_eq!(mdview::vault::tags("x #🎉party y #tag"), ["tag", "🎉party"]);
}

#[test]
fn nested_items_are_embedded_as_lists() {
    let note = "- a\n\t- b ^deep\n\t\t- c\n\t- d\n\n1. one\n\n   more ^x\n\n- loose ^loose\n\n  - child\n\n- other\n";
    let (_t, v) = vault(&[("n.md", note)]);
    let h = |s: &str| render(&v, "a.md", s).chunks.concat();
    let deep = h("![[n#^deep]]");
    assert!(deep.contains("<ul><li>b<ul><li>c</li></ul></li></ul>") && !deep.contains("<pre") && !deep.contains(">d<"), "{deep}");
    let loose = h("![[n#^loose]]");
    assert!(loose.contains("loose") && loose.contains("child") && !loose.contains("other"), "{loose}");
}

#[test]
fn web_pages_become_links() {
    has("![](https://www.youtube.com/watch?v=abc&t=1)", r#"data-ext="https://www.youtube.com/watch?v=abc&amp;t=1""#);
    has("![](https://twitter.com/a/status/1)", "<b>Post on X</b>");
    has("![](https://x.com/logo.png)", "<img");
    has("<iframe width=9 src=\"https://www.youtube.com/embed/abc?x=1\" allowfullscreen></iframe>", r#"href="https://www.youtube.com/watch?v=abc""#);
    has("text <iframe src='//e.com/?a=1&amp;b=2'></iframe> end", r#"data-ext="https://e.com/?a=1&amp;b=2" title="https://e.com/?a=1&amp;b=2"><b>Web page</b> <span>https://e.com/?a=1&amp;b=2</span></a> end"#);
    has("<iframe src=\"javascript:x\"></iframe>", "&lt;iframe");
    lacks("<iframe src=\"https://e.com/\"x=\"><script>\"></iframe>", "<script");
}

#[test]
fn picture_options_reach_the_page() {
    has("![[p q.png#invert|300]]", r##"src="p q.png#invert" alt="""##);
}
