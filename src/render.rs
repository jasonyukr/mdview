//! Obsidian-flavoured Markdown -> HTML.
use crate::vault::{Vault, decode, is_external, is_note, media, read_text};
use crate::{esc, fold};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use pulldown_cmark::{
    Alignment, CodeBlockKind, CowStr, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd, TextMergeWithOffset,
};
use pulldown_latex::config::DisplayMode;
use pulldown_latex::{Parser as TexParser, RenderConfig, Storage, push_mathml};
use regex::{Captures, Regex};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::LazyLock;
use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;
use yaml_rust2::{Yaml, YamlLoader};

const PATH: &AsciiSet = &NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'_').remove(b'.');
/// The page shows the first chunk at once and adds the others after it.
const FIRST_CHUNK: usize = 30_000;
const CHUNK: usize = 120_000;
const QUOTE_DIV: &str = "<div class=el-blockquote>";
const MAX_EMBED_DEPTH: usize = 5;
const SYNTAX_CLASS: ClassStyle = ClassStyle::SpacedPrefixed { prefix: "s-" };

macro_rules! re {
    ($name:ident, $s:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap());
    };
}
re!(INLINE, r#"https?://[^\s<>"`]+|www\.[^\s<>"`.]+\.[^\s<>"`]+|[A-Za-z0-9][A-Za-z0-9._%+-]*@(?:[A-Za-z0-9-]+\.)+[A-Za-z]{2,}|==|#(?:[\p{L}\p{N}_/\-]|[\p{S}&&[^\x00-\x7f]])(?:[\p{L}\p{M}\p{N}_/\-\x{200d}]|[\p{S}&&[^\x00-\x7f]])*"#);
re!(BLOCK_ID, r"(?:^|\s)\^([A-Za-z0-9-]+)\s*$");
re!(CALLOUT, r"^\[!([^\]\n]+)\]([+-]?)[ \t]*");
re!(BAD_TAG, r"(?i)</?(script|iframe|frame|object|embed|link|meta|base|form)\b");
re!(STYLE, r"(?is)<style\b[^>]*>(.*?)</style\s*>");
re!(ROOT_SEL, r"(^|[{},;\s])(?:body|html|:root)(\s*[{,])");
re!(IFRAME, r#"(?is)<iframe\b((?:[^>"']|"[^"]*"|'[^']*')*)>(?:\s*</iframe\s*>)?"#);
re!(IFRAME_SRC, r#"(?i)\ssrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#);
re!(HTML_SKIP, r"(?is)<!--.*?-->|(<(?:style|script)\b[^>]*>).*?(</(?:style|script)\s*>)");
re!(HTML_TAG, r#"<(/?)([A-Za-z][A-Za-z0-9-]*)(?:[^<>"']|"[^"]*"|'[^']*')*?(/?)>"#);
re!(HTML_SRC, r#"(?i)(<(?:img|video|audio|source)\b[^>]*?\ssrc\s*=\s*)(?:"([^"]*)"|'([^']*)')"#);
re!(TEX_COMMAND, r"\\[A-Za-z]{2,}|\\[,{}|]");
re!(BRACED_NAME, r"^\{[A-Za-z_][\w.\[\]]+\}");
re!(BRACES, r"[_^]\{[^{}]*\}");
re!(LONG_NAME, r"[A-Za-z]{3,}|_[A-Za-z]{2,}|[A-Za-z]{2,}_");
re!(TASK, r"^\[([^\]\n])\] ");
// What Obsidian counts: words of letters and numbers, and each Chinese or Japanese character.
re!(WORD, r"(?:[0-9]+(?:[,.][0-9]+)*|[-'’[\p{L}--\p{Han}--\p{Hiragana}--\p{Katakana}]])+|[\p{Han}\p{Hiragana}\p{Katakana}]");
re!(CODE_LINES, r"(?:^|\s)hl:\s*(\d+(?:-\d+)?(?:,\s*\d+(?:-\d+)?)*)");
re!(FIRST_LINE, r"(?:^|\s)ln:\s*(false\b|\d{1,7}\b)");
re!(IMG_SIZE, r"^\s*(\d+)(?:x(\d+))?\s*$");

#[derive(Serialize)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub id: String,
}

#[derive(Default)]
pub struct Doc {
    /// HTML split at top-level block boundaries so huge notes can be painted progressively.
    pub chunks: Vec<String>,
    pub toc: Vec<Heading>,
    /// Code blocks (language, source); highlighted on demand when they scroll into view.
    pub code: Vec<(String, String)>,
    pub words: usize,
    /// `cssclasses` from the frontmatter, applied to the note element.
    pub classes: Vec<String>,
    /// Notes embedded at any depth; when one changes, this note must be drawn again.
    pub embeds: Vec<String>,
}

pub fn file_url(vault: &Vault, rel: &str) -> String {
    format!("/file/{}/{}", vault.id, utf8_percent_encode(rel, PATH))
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in fold(s).chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(out.trim_end_matches('-').len());
    out
}

/// `#Heading`, `#A#B` (last wins) or `#^block` -> element id.
pub fn anchor_id(a: &str) -> String {
    let last = a.rsplit('#').next().unwrap_or(a).trim();
    if last.starts_with("h:") {
        return last.to_owned();
    }
    match last.strip_prefix('^') {
        Some(b) => format!("^{}", b.to_ascii_lowercase()),
        None => format!("h:{}", slug(last)),
    }
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_MATH
        | Options::ENABLE_WIKILINKS
}

pub fn render(vault: &Vault, rel: &str, src: &str) -> Doc {
    let (yaml, body) = split_frontmatter(src);
    let mut r = Renderer {
        vault,
        doc: Doc { words: WORD.find_iter(body).count(), ..Doc::default() },
        out: String::with_capacity(body.len().min(CHUNK) * 3 / 2),
        stack: vec![(rel.to_owned(), String::new())],
        ids: HashMap::new(),
    };
    r.out.push_str("<div class=\"mod-header mod-ui\">");
    if vault.prefs.show_inline_title {
        r.out.push_str("<h1 class=inline-title>");
        esc(stem(rel), &mut r.out);
        r.out.push_str("</h1>");
    }
    if let Some(y) = yaml {
        r.properties(y, rel);
    }
    r.out.push_str("</div>");
    r.markdown(&strip_comments(body), rel);
    r.doc.chunks.push(std::mem::take(&mut r.out));
    r.doc
}

/// The start of a note, or the part named by an element id such as `h:heading`, for hover previews.
pub fn preview(vault: &Vault, rel: &str, src: &str, id: &str) -> String {
    let body = strip_comments(split_frontmatter(src).1);
    let body = like_obsidian(&body);
    let part = (!id.is_empty()).then(|| section(&body, id)).flatten();
    let part = part.as_deref().unwrap_or(&body);
    // Cut between paragraphs, so the end is not a broken half of something.
    let end = part.match_indices("\n\n").map(|m| m.0).take_while(|&i| i < 3000).last().filter(|_| part.len() > 3000);
    let mut r = Renderer { vault, doc: Doc::default(), out: String::new(), stack: vec![(String::new(), String::new()), (rel.to_owned(), id.to_owned())], ids: HashMap::new() };
    r.markdown(&part[..end.unwrap_or(part.len())], rel);
    r.out
}

pub fn stem(rel: &str) -> &str {
    let n = rel.rsplit('/').next().unwrap();
    if is_note(n) { &n[..n.len() - 3] } else { n }
}

fn split_frontmatter(src: &str) -> (Option<&str>, &str) {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let Some(first) = src.split_inclusive('\n').next() else { return (None, src) };
    if first.trim_end() != "---" {
        return (None, src);
    }
    let mut pos = first.len();
    for l in src[pos..].split_inclusive('\n') {
        if l.trim_end() == "---" {
            return (Some(&src[first.len()..pos]), &src[pos + l.len()..]);
        }
        pos += l.len();
    }
    (None, src)
}

/// Remove `%%comments%%`, leaving fenced and inline code alone.
fn strip_comments(src: &str) -> Cow<'_, str> {
    if !src.contains("%%") {
        return Cow::Borrowed(src);
    }
    let marks = outside_code(src, "%%", true);
    let mut out = String::with_capacity(src.len());
    let mut last = 0;
    for p in marks.chunks_exact(2) {
        out.push_str(&src[last..p[0]]);
        last = p[1] + 2;
    }
    // As in Obsidian, a comment that is never closed hides the rest when it starts its line. Any other
    // single %%, as in "100%% sure", is just text.
    let open = marks.chunks_exact(2).remainder().first().filter(|&&m| src[..m].rsplit('\n').next().unwrap_or("").trim().is_empty());
    out.push_str(&src[last..open.map_or(src.len(), |&m| m)]);
    Cow::Owned(out)
}

/// Marks `\#` and `\=` as finished, so that they start neither a tag nor a highlight. Obsidian does not
/// strike through text between single `~`, as in "5~10 or 20~30".
fn keep_escapes<'a>(src: &'a str, e: Event<'a>, r: std::ops::Range<usize>) -> impl Iterator<Item = (Event<'a>, std::ops::Range<usize>)> {
    let escaped = r.start > 0 && src.as_bytes()[r.start - 1] == b'\\';
    let (first, rest) = match e {
        Event::Text(t) if escaped && t.starts_with(['#', '=']) => {
            let rest = (t.len() > 1).then(|| Event::Text(t[1..].to_owned().into()));
            (Event::InlineHtml(t[..1].to_owned().into()), rest)
        }
        Event::Start(Tag::Strikethrough) | Event::End(TagEnd::Strikethrough) if !src[r.clone()].starts_with("~~") => (Event::Text("~".into()), None),
        Event::InlineHtml(t) | Event::Html(t) if t.trim_end() == JOINT => (Event::Text("".into()), None),
        e => (e, None),
    };
    std::iter::once((first, r.clone())).chain(rest.map(|e| (e, r)))
}

/// Turns `^[inline footnotes]` into ordinary ones.
fn inline_footnotes(src: &str) -> Cow<'_, str> {
    if !src.contains("^[") {
        return Cow::Borrowed(src);
    }
    let (mut out, mut defs, mut last) = (String::with_capacity(src.len()), String::new(), 0);
    for (i, p) in outside_code(src, "^[", false).into_iter().enumerate() {
        // After a slash it is part of a regular expression, as in `s/^[ab]*//`.
        if p < last || src[..p].ends_with(['\\', '/']) {
            continue;
        }
        let body = &src[p + 2..];
        let body = &body[..body.find("\n\n").unwrap_or(body.len())];
        let mut open = 1;
        let end = body.char_indices().find(|&(_, c)| {
            open += (c == '[') as i32 - (c == ']') as i32;
            open == 0
        });
        let Some((end, _)) = end.filter(|e| e.0 > 0) else { continue };
        let _ = write!(out, "{}[^mv-{i}]", &src[last..p]);
        let _ = write!(defs, "\n\n[^mv-{i}]: {}", body[..end].replace('\n', " "));
        last = p + 2 + end + 1;
    }
    out.push_str(&src[last..]);
    out.push_str(&defs);
    Cow::Owned(out)
}

/// Splits delimiters where it matters to the parser; never shown.
const JOINT: &str = "<!---->";

/// Rewrites the places where Obsidian reads Markdown differently from the parser, which follows CommonMark:
/// a line without a `|` ends a table, only a single line can be the text of an underlined heading, a list may
/// start with an empty item right below text, and `**bold (text)**` may touch the letters around it, as it
/// does in Korean, or have spaces inside. What only looks like HTML, such as `<init>` in a stack trace, is
/// shown as in Obsidian's editor; its reading view leaves it out.
fn like_obsidian(src: &str) -> Cow<'_, str> {
    let is_mark = |l: &str| {
        let l = l.trim_start_matches([' ', '\t', '>']).trim_end();
        !l.is_empty() && l.bytes().all(|b| b"|-=:+* \t".contains(&b))
    };
    let mut src = Cow::Borrowed(src);
    // A change may turn the text after it into something else, but hardly ever more than once.
    for _ in 0..4 {
        if !src.contains('*') && !src.contains("~~") && !src.contains(['$', '<']) && !src.lines().any(is_mark) {
            break;
        }
        let mut edits = edits(&src);
        if edits.is_empty() {
            break;
        }
        edits.sort_by_key(|e| e.0.start);
        let (mut out, mut last) = (String::with_capacity(src.len() + edits.len() * JOINT.len()), 0);
        for (r, new) in edits {
            out.push_str(&src[last..r.start]);
            out.push_str(&new);
            last = r.end;
        }
        out.push_str(&src[last..]);
        src = Cow::Owned(out);
    }
    src
}

fn edits(src: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let mut edits = vec![];
    let mut ended = false; // the current table
    let mut code = false;
    let mut drawing = false; // inside <svg> or <math>, which have elements of their own
    let mut open = vec![[None; 3]]; // for each element around the text, a `**`, `*` and `~~` left as text
    for (e, r) in Parser::new_ext(src, options()).into_offset_iter() {
        match &e {
            Event::Start(Tag::Table(_)) => ended = false,
            Event::Start(Tag::TableRow) if !ended && !src[r.clone()].contains('|') => {
                ended = true;
                let line = src[..r.start].rfind('\n').map_or(0, |i| i + 1);
                // The empty line stays inside the quotes around the table.
                let quotes: String = src[line..r.start].chars().filter(|&c| c == '>').collect();
                edits.push((line..line, quotes + "\n"));
            }
            Event::Start(Tag::Heading { .. }) => {
                let text = src[r.clone()].trim_end();
                let under = text.rsplit('\n').next().unwrap().trim_start_matches([' ', '\t', '>']);
                let at = r.start + text.len() - under.len();
                if under == "-" && text.contains('\n') && src[at + 1..].starts_with([' ', '\t']) {
                    edits.push((at + 1..at + 1, format!(" {JOINT}")));
                } else if text.lines().count() > 2 {
                    if under.starts_with("---") {
                        edits.push((at..at + under.len(), "*".repeat(under.len())));
                    } else {
                        edits.push((at..at, "\\".to_owned()));
                    }
                }
            }
            Event::Text(t) if !code && matches!(&**t, "+" | "-" | "*") && empty_item(src, r.start) => edits.push((r.end..r.end, format!(" {JOINT}"))),
            Event::InlineHtml(_) | Event::Start(Tag::HtmlBlock) if !drawing && !is_html(&src[r.clone()]) => {
                let at = r.end - src[r.clone()].trim_start().len();
                edits.push((at..at, "\\".to_owned()));
            }
            Event::InlineHtml(t) | Event::Html(t) => {
                let t = t.to_ascii_lowercase();
                if t.contains("</svg") || t.contains("</math") {
                    drawing = false;
                } else if t.contains("<svg") || t.contains("<math") {
                    drawing = !(t.matches('<').count() == 1 && t.trim_end().ends_with("/>"));
                }
            }
            // A formula cannot hold a footnote; between two prices it would show the footnote's source.
            Event::InlineMath(t) if (t.contains("[^") || t.contains("^[")) && !is_formula(t) => edits.push((r.start..r.start, "\\".to_owned())),
            Event::Text(_) if !code => {
                let [strong, em, del] = open.last_mut().unwrap();
                bold(src, r.clone(), strong, &mut edits);
                touching(src, r.clone(), "*", em, &mut edits);
                touching(src, r, "~~", del, &mut edits);
            }
            _ => {}
        }
        match e {
            Event::Start(t) => {
                code |= matches!(t, Tag::CodeBlock(_));
                open.push([None; 3]);
            }
            Event::End(t) => {
                code &= t != TagEnd::CodeBlock;
                open.pop();
            }
            _ => {}
        }
    }
    edits
}

/// Whether text that the parser takes for HTML starts with an element that exists, or a comment.
fn is_html(s: &str) -> bool {
    #[rustfmt::skip]
    const NAMES: &[&str] = &[
        "a", "abbr", "acronym", "address", "area", "article", "aside", "audio", "b", "base", "bdi", "bdo", "big", "blockquote", "body", "br", "button",
        "canvas", "caption", "center", "cite", "code", "col", "colgroup", "data", "datalist", "dd", "del", "details", "dfn", "dialog", "dir", "div", "dl",
        "dt", "em", "embed", "fieldset", "figcaption", "figure", "font", "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head",
        "header", "hgroup", "hr", "html", "i", "iframe", "img", "input", "ins", "kbd", "label", "legend", "li", "link", "main", "map", "mark", "marquee",
        "math", "menu", "meta", "meter", "nav", "nobr", "noscript", "object", "ol", "optgroup", "option", "output", "p", "param", "picture", "pre",
        "progress", "q", "rp", "rt", "ruby", "s", "samp", "script", "search", "section", "select", "slot", "small", "source", "span", "strike", "strong",
        "style", "sub", "summary", "sup", "svg", "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead", "time", "title", "tr", "track",
        "tt", "u", "ul", "var", "video", "wbr",
    ];
    let s = s.trim_start().trim_start_matches('<');
    let s = s.strip_prefix('/').unwrap_or(s);
    let name = s[..s.find(|c: char| !c.is_ascii_alphanumeric() && c != '-').unwrap_or(s.len())].to_ascii_lowercase();
    s.starts_with("!--") || NAMES.contains(&name.as_str())
}

/// Whether the list marker at `at` is all there is on its line.
fn empty_item(src: &str, at: usize) -> bool {
    let before = src[..at].rsplit('\n').next().unwrap();
    let indent = before.len() - before.trim_end_matches(' ').len();
    before.bytes().all(|b| b" >".contains(&b)) && indent < 4 && src[at + 1..].split('\n').next().unwrap().trim().is_empty()
}

/// Finds pairs of `**` that the parser left as text only because of the characters next to them.
fn bold(src: &str, r: std::ops::Range<usize>, open: &mut Option<usize>, edits: &mut Vec<(std::ops::Range<usize>, String)>) {
    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let sides = |at: usize| (src[..at].chars().next_back(), src[at + 2..].chars().next());
    // With spaces on both sides of both, as in "2 ** 3 ** 4", they are bold only around a whole line.
    let loose = |at: usize| space(sides(at).0) && space(sides(at).1);
    let whole = |from: usize, to: usize| {
        let before = src[..from].rsplit('\n').next().unwrap().trim_end();
        let after = src[to + 2..].split('\n').next().unwrap().trim_start();
        (before.is_empty() || before.ends_with(['|', '>'])) && (after.is_empty() || after.starts_with('|'))
    };
    // The parser may report the two stars one by one.
    for (i, _) in src[r.clone()].match_indices('*') {
        let at = r.start + i;
        if !src[at..].starts_with("**") {
            continue;
        }
        let (before, after) = sides(at);
        if matches!(before, Some('*' | '\\')) || after == Some('*') {
            continue;
        }
        let line = src[..at].rfind('\n').map_or(0, |i| i + 1);
        let first = src[line..at].bytes().all(|b| b" \t>".contains(&b)); // on its line
        let closes = !(first && src[line..at].contains('>')) && !before.is_some_and(|c| "([{<“‘".contains(c)) && !(space(before) && letter(after));
        if let Some(start) = *open
            && closes
            && !src[start + 2..at].trim().is_empty()
            && (!(loose(start) && loose(at)) || whole(start, at))
        {
            let (b, a) = sides(start);
            let mut add = |at: usize, wanted: bool| {
                if wanted {
                    edits.push((at..at, JOINT.to_owned()));
                }
            };
            add(start, letter(b) && !letter(a));
            add(start + 2, space(a));
            if first {
                // Nothing may be put before it here, so it moves to the end of the text above.
                let end = src[..at].trim_end().len();
                edits.push((end..at + 2, if matches!(after, None | Some('\r' | '\n')) { "**" } else { "**\n" }.to_owned()));
            } else {
                add(at, space(before));
                add(at + 2, letter(after) && !letter(before));
            }
            *open = None;
        } else if after.is_some_and(|c| !")]},.;:!?".contains(c)) && !(space(after) && (letter(before) || before == Some('/'))) {
            *open = Some(at);
        }
    }
}

/// The same for `*italic (text)*` and `~~struck (text)~~`, but only next to letters such as Korean ones: `*` is
/// also found in code and sums.
fn touching(src: &str, r: std::ops::Range<usize>, mark: &str, open: &mut Option<usize>, edits: &mut Vec<(std::ops::Range<usize>, String)>) {
    let c = mark.chars().next();
    let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let sides = |at: usize| (src[..at].chars().next_back(), src[at + mark.len()..].chars().next());
    for (i, _) in src[r.clone()].match_indices(&mark[..1]) {
        let at = r.start + i;
        if !src[at..].starts_with(mark) {
            continue;
        }
        let (before, after) = sides(at);
        if before == c || before == Some('\\') || after == c {
            continue;
        }
        if let Some(start) = *open
            && !space(before)
            && !before.is_some_and(|c| "([{<“‘".contains(c))
            && start + mark.len() < at
            && !src[start..at].contains('\n')
        {
            let (b, a) = sides(start);
            let (opens, closes) = (letter(b) && !letter(a), letter(after) && !letter(before));
            if (opens || closes) && !(opens && b.is_some_and(|c| c.is_ascii())) && !(closes && after.is_some_and(|c| c.is_ascii())) {
                if opens {
                    edits.push((start..start, JOINT.to_owned()));
                }
                if closes {
                    edits.push((at + mark.len()..at + mark.len(), JOINT.to_owned()));
                }
                *open = None;
                continue;
            }
        }
        *open = (!space(after)).then_some(at);
    }
}

/// Where `mark` occurs outside code. With `paired`, code between two marks does not count as code.
fn outside_code(src: &str, mark: &str, paired: bool) -> Vec<usize> {
    let mut marks = vec![];
    let mut fence: Option<(u8, usize)> = None;
    let mut pos = 0;
    for line in src.split_inclusive('\n') {
        let t = line.trim_start_matches([' ', '\t', '>']);
        let c = t.bytes().next().unwrap_or(0);
        let run = t.bytes().take_while(|&b| b == c).count();
        let is_fence = (c == b'`' || c == b'~') && run >= 3;
        match fence {
            Some((fc, n)) => {
                if is_fence && c == fc && run >= n && t[run..].trim().is_empty() {
                    fence = None;
                }
            }
            None if is_fence && !(paired && marks.len() % 2 == 1) => fence = Some((c, run)),
            None => {
                let b = line.as_bytes();
                let mut i = 0;
                while i < b.len() {
                    if b[i] == b'\\' && !(paired && marks.len() % 2 == 1) {
                        i += 2;
                    } else if b[i] == b'`' && !(paired && marks.len() % 2 == 1) {
                        let n = b[i..].iter().take_while(|&&x| x == b'`').count();
                        i += n;
                        if let Some(e) = line[i..].find(&"`".repeat(n)) {
                            i += e + n;
                        }
                    } else if b[i..].starts_with(mark.as_bytes()) {
                        marks.push(pos + i);
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        pos += line.len();
    }
    marks
}

/// Whether the text between single `$` signs is a formula. Notes about shells and Java are full of
/// `$HOME/bin:$PATH` and `Outer$Inner$1`, which would otherwise come out as garbled maths.
fn is_formula(t: &str) -> bool {
    const NAMES: [&str; 26] = [
        "sin", "cos", "tan", "cot", "sec", "csc", "sinh", "cosh", "tanh", "log", "exp", "max", "min", "sup", "inf", "lim", "gcd", "lcm", "mod", "det", "dim",
        "ker", "arg", "deg", "var", "cov",
    ];
    if TEX_COMMAND.is_match(t) {
        return true;
    }
    // Letters of other alphabets, except Greek, belong to sentences.
    if t.chars().any(|c| c.is_alphabetic() && !c.is_ascii() && !('\u{370}'..='\u{3ff}').contains(&c)) {
        return false;
    }
    if t.contains("//") || t.contains(['\n', '"', '`', '#', ';', '@', '?', '&', '\u{a0}']) || t.ends_with(['/', ':', ',', '-', '=', '|', '.', '(', '[', '<', '+']) {
        return false;
    }
    // Words are fine inside braces, as in `x_{max}`, unless the braces come first, as in `${VAR}/`.
    if BRACED_NAME.is_match(t) {
        return false;
    }
    let bare = BRACES.replace_all(t, "");
    if t.len() <= 3 && t.bytes().all(|b| b.is_ascii_uppercase()) {
        return true; // a triangle ABC
    }
    LONG_NAME.find_iter(&bare).all(|w| NAMES.contains(&w.as_str()))
}

/// The part of a note addressed by `#heading` or `#^block`.
fn section<'a>(src: &'a str, anchor: &str) -> Option<Cow<'a, str>> {
    let want = anchor_id(anchor);
    let mut events = Parser::new_ext(src, options()).into_offset_iter();
    if let Some(id) = want.strip_prefix('^') {
        let mut best: Option<std::ops::Range<usize>> = None;
        let mut prev: Option<std::ops::Range<usize>> = None;
        let mut item = 0; // where the text of the item found last begins
        for (e, r) in events {
            if !matches!(e, Event::Start(Tag::Paragraph | Tag::Item | Tag::Heading { .. } | Tag::Table(_) | Tag::BlockQuote(_) | Tag::List(_) | Tag::CodeBlock(_))) {
                continue;
            }
            let first = src[r.clone()].lines().find(|l| BLOCK_ID.captures(l).is_some_and(|c| c[1].eq_ignore_ascii_case(id)));
            if let Some(l) = first {
                // The first paragraph of an item stands for the item with all below it.
                if matches!(e, Event::Start(Tag::Paragraph)) && best.as_ref().is_some_and(|b| b.start < r.start && item == b.start && !src[b.start..r.start].contains('\n')) {
                    continue;
                }
                if matches!(e, Event::Start(Tag::Item)) {
                    item = r.start;
                }
                // An id alone on its line labels the block before it.
                best = if l.trim().starts_with('^') && src[r.clone()].trim() == l.trim() { prev.clone() } else { Some(r.clone()) };
            }
            if prev.as_ref().is_none_or(|p| r.start >= p.end) {
                prev = Some(r);
            }
        }
        return best.map(|r| unindent(src, r));
    }
    let mut start: Option<(usize, HeadingLevel)> = None;
    while let Some((e, r)) = events.next() {
        if let Event::Start(Tag::Heading { level, .. }) = e {
            if let Some((s, l)) = start {
                if level <= l {
                    return Some(src[s..r.start].into());
                }
                continue;
            }
            let mut text = String::new();
            for (e, _) in events.by_ref() {
                match e {
                    Event::End(TagEnd::Heading(_)) => break,
                    Event::Text(t) | Event::Code(t) => text.push_str(&t),
                    _ => {}
                }
            }
            if format!("h:{}", slug(&text)) == want {
                start = Some((r.start, level));
            }
        }
    }
    start.map(|(s, _)| src[s..].into())
}

/// Part of a note without the indentation of its first line, which would turn a nested item into code.
fn unindent(src: &str, mut r: std::ops::Range<usize>) -> Cow<'_, str> {
    // The parser may count the line break before a nested item as part of it.
    r.start = r.end - src[r.clone()].trim_start_matches(['\r', '\n']).len();
    let line = src[..r.start].rfind('\n').map_or(0, |i| i + 1);
    let from = if src[line..r.start].trim().is_empty() { line } else { r.start };
    let part = &src[from..r.end];
    let indent = &part[..part.len() - part.trim_start_matches([' ', '\t']).len()];
    if indent.is_empty() {
        return part.into();
    }
    part.split_inclusive('\n').map(|l| l.strip_prefix(indent).unwrap_or_else(|| l.trim_start_matches([' ', '\t']))).collect::<String>().into()
}

struct Renderer<'v> {
    vault: &'v Vault,
    doc: Doc,
    out: String,
    /// Notes (and which part of them) being rendered, outermost first; guards against embed cycles.
    stack: Vec<(String, String)>,
    ids: HashMap<String, usize>,
}

enum Quote {
    Plain,
    Title { details: bool },
    Body { details: bool },
}

impl Renderer<'_> {
    fn top(&self) -> bool {
        self.stack.len() == 1
    }

    fn unique_id(&mut self, base: String) -> String {
        let n = self.ids.entry(base.clone()).or_insert(0);
        *n += 1;
        if *n == 1 { base } else { format!("{base}-{}", *n - 1) }
    }

    fn markdown(&mut self, src: &str, note: &str) {
        let src = &*like_obsidian(src);
        let src = &*inline_footnotes(src);
        let mut events = TextMergeWithOffset::new(Parser::new_ext(src, options()).into_offset_iter().flat_map(|(e, r)| keep_escapes(src, e, r))).map(|(e, _)| e).peekable();
        let mut depth = 0usize; // block nesting
        let mut inline = 0usize; // inline nesting, so == never crosses tags
        let mut mark: Option<(usize, usize)> = None; // (output offset, inline depth) of an open ==
        let mut in_link = 0usize;
        let mut boundary = true; // previous character allows a #tag
        let mut quotes: Vec<Quote> = vec![];
        let mut align: Vec<Alignment> = vec![];
        let (mut col, mut head) = (0, false);
        let mut notes: HashMap<String, String> = HashMap::new(); // footnote bodies
        let mut saved: Vec<(String, String)> = vec![];
        let mut refs: Vec<String> = vec![];
        let mut wrapped = false;
        let mut item: Option<usize> = None; // output offset of an `<li>` nothing has followed yet

        while let Some(e) = events.next() {
            // Obsidian puts every top-level block in its own `div.el-*`; many snippets rely on it.
            if depth == 0
                && let Some(c) = wrapper(&e)
            {
                let _ = write!(self.out, "<div class={c}>");
                wrapped = true;
            }
            // `- [x]`, and any other character between the brackets, as many themes style them.
            let fresh = item.take();
            let e = match (fresh, e) {
                (Some(at), Event::Text(t)) if TASK.is_match(&t) => {
                    let state = t[1..].chars().next().unwrap();
                    self.task(at, state);
                    Event::Text(CowStr::from(t[3 + state.len_utf8()..].to_owned()))
                }
                (Some(at), Event::TaskListMarker(done)) => {
                    self.task(at, if done { 'x' } else { ' ' });
                    continue;
                }
                (Some(at), e @ Event::Start(Tag::Paragraph)) => {
                    item = Some(at);
                    e
                }
                (_, e) => e,
            };
            match e {
                Event::Start(tag) => {
                    let is_block = !matches!(tag, Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. } | Tag::Image { .. });
                    if is_block {
                        depth += 1;
                        boundary = true;
                        mark = None;
                    } else {
                        inline += 1;
                    }
                    match tag {
                        Tag::Paragraph => self.out.push_str("<p>"),
                        Tag::Heading { level, .. } => {
                            let mut text = String::new();
                            // Render the inside first: the id depends on the text.
                            let mut inner = vec![];
                            for e in events.by_ref() {
                                if matches!(e, Event::End(TagEnd::Heading(_))) {
                                    break;
                                }
                                match &e {
                                    Event::Text(t) | Event::Code(t) | Event::InlineMath(t) => text.push_str(t),
                                    Event::InlineHtml(t) if matches!(&**t, "#" | "=") => text.push_str(t),
                                    _ => {}
                                }
                                inner.push(e);
                            }
                            depth -= 1;
                            let mut block = None;
                            if let Some(c) = BLOCK_ID.captures(&text) {
                                block = Some(c[1].to_ascii_lowercase());
                                let cut = c.get(0).unwrap().start();
                                text.truncate(cut);
                                if let Some(Event::Text(t)) = inner.last_mut() {
                                    *t = CowStr::from(BLOCK_ID.replace(t, "").into_owned());
                                }
                            }
                            let text = text.replace("==", "");
                            let n = level as u8;
                            if self.top() {
                                let id = self.unique_id(format!("h:{}", slug(&text)));
                                let _ = write!(self.out, "<h{n} id=\"{id}\" data-heading=\"");
                                esc(text.trim(), &mut self.out);
                                self.out.push_str("\">");
                                if let Some(b) = block {
                                    let _ = write!(self.out, "<a id=\"^{b}\"></a>");
                                }
                                // As in Obsidian, headings inside quotes and lists are not part of the outline.
                                if depth == 0 {
                                    self.doc.toc.push(Heading { level: n, text: text.trim().to_owned(), id });
                                }
                            } else {
                                let _ = write!(self.out, "<h{n}>");
                            }
                            self.inlines(inner, note);
                            let _ = write!(self.out, "</h{n}>");
                        }
                        Tag::BlockQuote(_) => {
                            let callout = matches!(events.peek(), Some(Event::Start(Tag::Paragraph)));
                            // Two-event lookahead: decide once the paragraph's first text is known.
                            if callout {
                                events.next();
                                let is = matches!(events.peek(), Some(Event::Text(t)) if CALLOUT.is_match(t));
                                depth += 1;
                                if is {
                                    let Some(Event::Text(t)) = events.next() else { unreachable!() };
                                    if wrapped && self.out.ends_with(QUOTE_DIV) && depth == 2 {
                                        self.out.truncate(self.out.len() - QUOTE_DIV.len());
                                        self.out.push_str("<div class=el-div>");
                                    }
                                    let (details, rest) = self.callout_open(&t);
                                    quotes.push(Quote::Title { details });
                                    self.text(&rest, &mut mark, inline, false, &mut boundary);
                                } else {
                                    quotes.push(Quote::Plain);
                                    self.out.push_str("<blockquote><p>");
                                }
                            } else {
                                quotes.push(Quote::Plain);
                                self.out.push_str("<blockquote>");
                            }
                        }
                        Tag::CodeBlock(kind) => {
                            let mut code = String::new();
                            for e in events.by_ref() {
                                match e {
                                    Event::Text(t) => code.push_str(&t),
                                    Event::End(TagEnd::CodeBlock) => break,
                                    _ => {}
                                }
                            }
                            depth -= 1;
                            let info = if let CodeBlockKind::Fenced(l) = &kind { &**l } else { "" };
                            let lang = info.split([' ', ',', '{', ':']).next().unwrap_or("");
                            // The Codeblock Customizer plugin marks lines with "hl:3,5-7".
                            let marked = CODE_LINES.captures(info).map(|c| c[1].replace(char::is_whitespace, ""));
                            // It also numbers them, from "ln:5" on or not at all with "ln:false".
                            let first = FIRST_LINE.captures(info).map_or(Some(1), |c| c[1].parse().ok());
                            self.code_block(if matches!(lang, "hl" | "ln") { "" } else { lang }, marked, first, code);
                        }
                        Tag::HtmlBlock => {
                            let mut html = String::new();
                            for e in events.by_ref() {
                                match e {
                                    Event::Html(t) | Event::Text(t) => html.push_str(&t),
                                    Event::End(TagEnd::HtmlBlock) => break,
                                    _ => {}
                                }
                            }
                            depth -= 1;
                            let class = if depth == 0 { complete_html(&html) } else { None };
                            if let Some(c) = &class {
                                let _ = write!(self.out, "<div class=el-{c}>");
                            }
                            self.raw_html(&html, note);
                            if class.is_some() {
                                self.out.push_str("</div>");
                            }
                        }
                        Tag::List(Some(n)) => {
                            let _ = write!(self.out, "<ol start={n}>");
                        }
                        Tag::List(None) => self.out.push_str("<ul>"),
                        Tag::Item => {
                            item = Some(self.out.len());
                            self.out.push_str("<li>");
                        }
                        Tag::FootnoteDefinition(name) => {
                            saved.push((name.to_string(), std::mem::take(&mut self.out)));
                        }
                        Tag::Table(a) => {
                            align = a;
                            self.out.push_str(if depth == 1 { "<table>" } else { "<div class=mv-tw><table>" });
                        }
                        Tag::TableHead => {
                            (col, head) = (0, true);
                            self.out.push_str("<thead><tr>");
                        }
                        Tag::TableRow => {
                            col = 0;
                            self.out.push_str("<tr>");
                        }
                        Tag::TableCell => {
                            self.out.push_str(if head { "<th" } else { "<td" });
                            self.out.push_str(match align.get(col) {
                                Some(Alignment::Center) => " class=c>",
                                Some(Alignment::Right) => " class=r>",
                                _ => ">",
                            });
                            col += 1;
                        }
                        Tag::Emphasis => self.out.push_str("<em>"),
                        Tag::Strong => self.out.push_str("<strong>"),
                        Tag::Strikethrough => self.out.push_str("<del>"),
                        Tag::Link { link_type, dest_url, .. } => {
                            in_link += 1;
                            let wiki = matches!(link_type, LinkType::WikiLink { .. });
                            let dest = dest_url.trim_end_matches('\\');
                            self.link_open(dest, wiki, matches!(link_type, LinkType::Email), note);
                            if matches!(link_type, LinkType::WikiLink { has_pothole: false }) {
                                let label = dest.trim_start_matches('#').replace("#^", " > ^").replace('#', " > ");
                                esc(&label, &mut self.out);
                                skip_to_end(&mut events);
                                self.out.push_str("</a>");
                                in_link -= 1;
                                inline -= 1;
                            }
                        }
                        Tag::Image { link_type, dest_url, .. } => {
                            let alt = skip_to_end(&mut events);
                            inline -= 1;
                            let (wiki, alt) = match link_type {
                                LinkType::WikiLink { has_pothole } => (true, if has_pothole { alt } else { String::new() }),
                                _ => (false, alt),
                            };
                            self.embed(dest_url.trim_end_matches('\\'), wiki, &alt, note);
                        }
                        _ => {}
                    }
                    if !is_block {
                        boundary = false;
                    }
                }
                Event::End(tag) => {
                    let is_block = !matches!(tag, TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image);
                    if is_block {
                        depth = depth.saturating_sub(1);
                        mark = None;
                        boundary = true;
                    } else {
                        inline = inline.saturating_sub(1);
                        boundary = false;
                    }
                    match tag {
                        TagEnd::Paragraph => match quotes.last_mut() {
                            Some(q @ Quote::Title { .. }) => {
                                let Quote::Title { details } = *q else { unreachable!() };
                                *q = Quote::Body { details };
                                self.callout_body(details);
                            }
                            _ => self.out.push_str("</p>"),
                        },
                        TagEnd::BlockQuote(_) => match quotes.pop() {
                            Some(Quote::Body { details } | Quote::Title { details }) => {
                                self.out.push_str(if details { "</div></details>" } else { "</div></div>" })
                            }
                            _ => self.out.push_str("</blockquote>"),
                        },
                        TagEnd::List(ordered) => self.out.push_str(if ordered { "</ol>" } else { "</ul>" }),
                        TagEnd::Item => self.out.push_str("</li>"),
                        TagEnd::FootnoteDefinition => {
                            if let Some((name, outer)) = saved.pop() {
                                notes.insert(name, std::mem::replace(&mut self.out, outer));
                            }
                        }
                        TagEnd::Table => self.out.push_str(if depth == 0 { "</tbody></table>" } else { "</tbody></table></div>" }),
                        TagEnd::TableHead => {
                            head = false;
                            self.out.push_str("</tr></thead><tbody>");
                        }
                        TagEnd::TableRow => self.out.push_str("</tr>"),
                        TagEnd::TableCell => self.out.push_str(if head { "</th>" } else { "</td>" }),
                        TagEnd::Emphasis => self.out.push_str("</em>"),
                        TagEnd::Strong => self.out.push_str("</strong>"),
                        TagEnd::Strikethrough => self.out.push_str("</del>"),
                        TagEnd::Link => {
                            in_link = in_link.saturating_sub(1);
                            self.out.push_str("</a>");
                        }
                        _ => {}
                    }
                }
                Event::Text(t) => {
                    let last = matches!(events.peek(), None | Some(Event::End(TagEnd::Paragraph | TagEnd::Item)) | Some(Event::Start(Tag::List(_))));
                    let id = if last { BLOCK_ID.captures(&t) } else { None };
                    if let Some(c) = id {
                        self.text(&t[..c.get(0).unwrap().start()], &mut mark, inline, in_link > 0, &mut boundary);
                        if self.top() {
                            let _ = write!(self.out, "<a id=\"^{}\"></a>", c[1].to_ascii_lowercase());
                        }
                    } else {
                        self.text(&t, &mut mark, inline, in_link > 0, &mut boundary);
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    boundary = true;
                    if let Some(q @ Quote::Title { .. }) = quotes.last_mut() {
                        let Quote::Title { details } = *q else { unreachable!() };
                        *q = Quote::Body { details };
                        self.callout_body(details);
                        self.out.push_str("<p>");
                        mark = None;
                    } else if matches!(e, Event::HardBreak) || !self.vault.prefs.strict_line_breaks {
                        self.out.push_str("<br>");
                    } else {
                        self.out.push('\n');
                    }
                }
                Event::Rule => self.out.push_str("<hr>"),
                Event::FootnoteReference(name) => {
                    let n = refs.iter().position(|r| **r == *name).unwrap_or_else(|| {
                        refs.push(name.to_string());
                        refs.len() - 1
                    }) + 1;
                    let _ = write!(self.out, "<sup class=\"fn footnote-ref\"><a class=footnote-link data-a=\"fn:{n}\" id=\"fnref:{n}\">{n}</a></sup>");
                    boundary = false;
                }
                e => {
                    self.simple(e, note);
                    boundary = false;
                }
            }
            if depth == 0 {
                if std::mem::take(&mut wrapped) {
                    self.out.push_str("</div>");
                }
                if self.top() && saved.is_empty() && self.out.len() > if self.doc.chunks.is_empty() { FIRST_CHUNK } else { CHUNK } {
                    self.doc.chunks.push(std::mem::take(&mut self.out));
                }
            }
        }
        if !refs.is_empty() {
            self.out.push_str("<div class=el-section><section class=footnotes><ol>");
            for (i, r) in refs.iter().enumerate() {
                let n = i + 1;
                let body = notes.remove(r).unwrap_or_default();
                let _ = write!(self.out, "<li id=\"fn:{n}\">{body}<a class=\"mv-back footnote-backref footnote-link\" data-a=\"fnref:{n}\">↩</a></li>");
            }
            self.out.push_str("</ol></section></div>");
        }
    }

    /// Inline-only content (headings, property values).
    fn inlines(&mut self, events: Vec<Event>, note: &str) {
        let (mut mark, mut boundary, mut inline, mut link) = (None, true, 0usize, 0usize);
        let mut it = events.into_iter();
        while let Some(e) = it.next() {
            match e {
                Event::Text(t) => {
                    self.text(&t, &mut mark, inline, link > 0, &mut boundary);
                    continue;
                }
                Event::Start(Tag::Link { link_type, dest_url, .. }) => {
                    self.link_open(&dest_url, matches!(link_type, LinkType::WikiLink { .. }), false, note);
                    link += 1;
                    inline += 1;
                }
                Event::End(TagEnd::Link) => {
                    self.out.push_str("</a>");
                    link -= 1;
                    inline -= 1;
                }
                Event::Start(Tag::Image { dest_url, link_type, .. }) => {
                    let alt = skip_to_end(&mut it);
                    self.embed(&dest_url, matches!(link_type, LinkType::WikiLink { .. }), &alt, note);
                }
                Event::Start(t) => {
                    inline += 1;
                    self.out.push_str(match t {
                        Tag::Strong => "<strong>",
                        Tag::Emphasis => "<em>",
                        _ => "<del>",
                    });
                }
                Event::End(t) => {
                    inline -= 1;
                    self.out.push_str(match t {
                        TagEnd::Strong => "</strong>",
                        TagEnd::Emphasis => "</em>",
                        _ => "</del>",
                    });
                }
                e => self.simple(e, note),
            }
            boundary = false;
        }
    }

    /// Makes the list item at `at` a task.
    fn task(&mut self, at: usize, state: char) {
        let done = state != ' ';
        let mut li = format!("<li class=\"task-list-item{}\" data-task=\"", if done { " is-checked" } else { "" });
        esc(state.encode_utf8(&mut [0; 4]), &mut li);
        li.push_str("\">");
        self.out.replace_range(at..at + "<li>".len(), &li);
        self.out.push_str("<input class=task-list-item-checkbox type=checkbox disabled data-task=\"");
        esc(state.encode_utf8(&mut [0; 4]), &mut self.out);
        self.out.push_str(if done { "\" checked>" } else { "\">" });
    }

    /// Text that only looked like a formula: shown as written, with its formatting and links.
    fn dollars(&mut self, t: &str, note: &str) {
        self.out.push('$');
        for (i, line) in t.split('\n').enumerate() {
            if i > 0 {
                self.out.push_str(if self.vault.prefs.strict_line_breaks { "\n" } else { "<br>" });
            }
            let ev: Vec<Event> = Parser::new_ext(line, options() - Options::ENABLE_MATH).into_offset_iter().flat_map(|(e, r)| keep_escapes(line, e, r)).map(|(e, _)| e).collect();
            let inline = match &ev[..] {
                [Event::Start(Tag::Paragraph), mid @ .., Event::End(TagEnd::Paragraph)] => !mid.iter().any(|e| matches!(e, Event::Start(Tag::Paragraph))),
                _ => false,
            };
            if inline {
                let n = ev.len();
                self.inlines(ev.into_iter().skip(1).take(n - 2).collect(), note);
            } else {
                self.text(line, &mut None, 0, false, &mut false);
            }
        }
        self.out.push('$');
    }

    fn simple(&mut self, e: Event, note: &str) {
        match e {
            Event::Code(t) => {
                self.out.push_str("<code>");
                esc(&t, &mut self.out);
                self.out.push_str("</code>");
            }
            Event::InlineMath(t) if is_formula(&t) => self.math(&t, false),
            Event::InlineMath(t) => self.dollars(&t, note),
            Event::DisplayMath(t) => self.math(&t, true),
            Event::InlineHtml(t) | Event::Html(t) => self.raw_html(&t, note),
            Event::SoftBreak | Event::HardBreak => self.out.push(' '),
            Event::TaskListMarker(done) => {
                let _ = write!(self.out, "<input type=checkbox disabled{}>", if done { " checked" } else { "" });
            }
            _ => {}
        }
    }

    /// Plain text plus `==marks==`, `#tags` and bare URLs.
    fn text(&mut self, t: &str, mark: &mut Option<(usize, usize)>, inline: usize, in_link: bool, boundary: &mut bool) {
        let mut last = 0;
        for m in INLINE.find_iter(t) {
            let s = m.as_str();
            let prev = t[..m.start()].chars().next_back();
            esc(&t[last..m.start()], &mut self.out);
            last = m.end();
            if s == "==" {
                match *mark {
                    Some((at, d)) if d == inline && !prev.is_some_and(char::is_whitespace) => {
                        self.close_mark(at);
                        *mark = None;
                    }
                    _ => {
                        if t[last..].chars().next().is_none_or(|c| !c.is_whitespace() && c != '=') && prev != Some('=') {
                            *mark = Some((self.out.len(), inline));
                        }
                        self.out.push_str("==");
                    }
                }
            } else if s.starts_with('#') {
                let ok = !in_link && prev.map_or(*boundary, char::is_whitespace) && s[1..].chars().any(|c| !c.is_numeric());
                if ok {
                    self.tag(&s[1..]);
                } else {
                    esc(s, &mut self.out);
                }
            } else if in_link || !s.contains("://") && prev.is_some_and(|c| c.is_alphanumeric() || "/:@._-".contains(c)) {
                esc(s, &mut self.out);
            } else {
                let mut u = s;
                loop {
                    let n = u.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '=']);
                    let n = if n.ends_with(')') && n.matches(')').count() > n.matches('(').count() { &n[..n.len() - 1] } else { n };
                    if n.len() == u.len() {
                        break;
                    }
                    u = n;
                }
                // Hand trailing "==" back so a highlighted URL still closes its mark.
                match u {
                    _ if u.starts_with("http://") || u.starts_with("https://") => self.external(u),
                    _ if u.starts_with("www.") => self.external(&format!("http://{u}")),
                    _ => self.external(&format!("mailto:{u}")),
                }
                esc(u, &mut self.out);
                self.out.push_str("</a>");
                let rest = &s[u.len()..];
                if rest.starts_with("==") && let Some((at, d)) = *mark && d == inline {
                    self.close_mark(at);
                    *mark = None;
                    esc(&rest[2..], &mut self.out);
                } else {
                    esc(rest, &mut self.out);
                }
            }
        }
        esc(&t[last..], &mut self.out);
        if let Some(c) = t.chars().next_back() {
            *boundary = c.is_whitespace();
        }
    }

    /// Ends the highlight whose `==` is at `at`. A colour emoji right after that is its colour.
    fn close_mark(&mut self, at: usize) {
        const COLOURS: [(&str, &str); 6] = [("🔴", "red"), ("🟠", "orange"), ("🟡", "yellow"), ("🟢", "green"), ("🔵", "blue"), ("🟣", "purple")];
        let inside = &self.out[at + 2..];
        let colour = COLOURS.iter().find(|(e, _)| inside.strip_prefix(e).is_some_and(|rest| !rest.trim().is_empty()));
        match colour {
            Some((e, name)) => {
                let rest = &inside[e.len()..];
                let end = self.out.len() - rest.trim_start().len();
                self.out.replace_range(at..end, &format!("<mark data-color={name}>"));
            }
            None => self.out.replace_range(at..at + 2, "<mark>"),
        }
        self.out.push_str("</mark>");
    }

    fn tag(&mut self, name: &str) {
        self.out.push_str("<a class=tag href=\"#");
        esc(name, &mut self.out);
        self.out.push_str("\">#");
        esc(name, &mut self.out);
        self.out.push_str("</a>");
    }

    fn external(&mut self, url: &str) {
        self.out.push_str("<a class=external-link href=\"");
        esc(url, &mut self.out);
        self.out.push_str("\" data-ext=\"");
        esc(url, &mut self.out);
        self.out.push_str("\" title=\"");
        esc(url, &mut self.out);
        self.out.push_str("\">");
    }

    fn link_open(&mut self, dest: &str, wiki: bool, email: bool, note: &str) {
        if email {
            return self.external(&format!("mailto:{dest}"));
        }
        if !wiki && is_external(dest) {
            return self.external(dest);
        }
        let (path, anchor) = dest.split_once('#').map_or((dest, None), |(p, a)| (p, Some(a)));
        let path = if wiki { path.to_owned() } else { decode(path) };
        let target = if path.is_empty() { Some(note) } else { self.vault.resolve(&path, note) };
        match target {
            Some(t) => {
                // `data-n` opens inside the app, `data-f` in another one.
                self.out.push_str(match (is_note(t), media(t)) {
                    (true, _) => "<a class=internal-link data-n=\"",
                    (_, Some(_)) => "<a class=\"internal-link att\" data-n=\"",
                    _ => "<a class=\"internal-link att\" data-f=\"",
                });
                esc(t, &mut self.out);
                self.out.push('"');
                self.hrefs(dest, wiki);
                if let Some(a) = anchor {
                    self.out.push_str(" data-a=\"");
                    esc(&anchor_id(&if wiki { a.to_owned() } else { decode(a) }), &mut self.out);
                    self.out.push('"');
                }
                self.out.push('>');
            }
            None => {
                self.out.push_str("<a class=\"internal-link is-unresolved\" title=\"Not in this vault: ");
                esc(&path, &mut self.out);
                self.out.push('"');
                self.hrefs(dest, wiki);
                self.out.push('>');
            }
        }
    }

    fn hrefs(&mut self, dest: &str, wiki: bool) {
        let d = if wiki { dest.to_owned() } else { decode(dest) };
        for a in [" href=\"", " data-href=\""] {
            self.out.push_str(a);
            esc(&d, &mut self.out);
            self.out.push('"');
        }
    }

    fn embed(&mut self, dest: &str, wiki: bool, alt: &str, note: &str) {
        // "caption|300", "300x200" or plain alt text.
        let (label, size) = match alt.rsplit_once('|') {
            Some((l, s)) if IMG_SIZE.is_match(s) => (l, IMG_SIZE.captures(s)),
            _ if IMG_SIZE.is_match(alt) => ("", IMG_SIZE.captures(alt)),
            _ => (alt, None),
        };
        let mut attrs = String::new();
        if let Some(c) = &size {
            let _ = write!(attrs, " data-sized style=\"width:{}px", &c[1]);
            if let Some(h) = c.get(2) {
                let _ = write!(attrs, ";height:{}px", h.as_str());
            }
            attrs.push('"');
        }
        if !wiki && is_external(dest) {
            if let Some(kind) = web_embed(dest) {
                self.out.push_str(&web_link(dest, kind));
                return;
            }
            self.out.push_str("<img loading=lazy src=\"");
            esc(dest, &mut self.out);
            self.out.push_str("\" alt=\"");
            esc(label, &mut self.out);
            let _ = write!(self.out, "\"{attrs}>");
            return;
        }
        let (path, anchor) = dest.split_once('#').map_or((dest, None), |(p, a)| (p, Some(a)));
        let path = if wiki { path.to_owned() } else { decode(path) };
        let Some(target) = (if path.is_empty() { Some(note) } else { self.vault.resolve(&path, note) }) else {
            self.out.push_str("<span class=mv-lost>Missing file: ");
            esc(&path, &mut self.out);
            self.out.push_str("</span>");
            return;
        };
        if is_note(target) {
            return self.embed_note(&target.to_owned(), anchor);
        }
        let url = file_url(self.vault, target);
        let ext = target.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        match media(target) {
            Some("image") => {
                // Known dimensions reserve the space, so text does not jump as images load.
                // JPEG/HEIC are skipped: EXIF rotation can swap their sides.
                if size.is_none()
                    && matches!(ext.as_str(), "png" | "gif" | "webp" | "bmp")
                    && let Ok(d) = imagesize::size(self.vault.abs(target))
                {
                    let _ = write!(attrs, " width={} height={}", d.width, d.height);
                }
                // Snippets look for what follows the name, such as `#invert` or `#outline`, in `src`.
                self.out.push_str("<span class=\"internal-embed image-embed is-loaded\" src=\"");
                esc(&if wiki { dest.to_owned() } else { decode(dest) }, &mut self.out);
                self.out.push_str("\" alt=\"");
                esc(label, &mut self.out);
                let _ = write!(self.out, "\"><img loading=lazy decoding=async src=\"{url}\" alt=\"");
                esc(label, &mut self.out);
                let _ = write!(self.out, "\"{attrs}></span>");
            }
            Some("pdf") => {
                // Obsidian's options: `#page=3`, `#height=400`.
                let get = |k: &str| anchor?.split(['&', '#']).find_map(|o| o.strip_prefix(k)?.trim().parse::<u32>().ok());
                let _ = write!(self.out, "<span class=\"internal-embed pdf-embed is-loaded\"><iframe loading=lazy title=\"");
                esc(stem(target), &mut self.out);
                let _ = write!(self.out, "\" src=\"{url}#page={}\"", get("page=").unwrap_or(1));
                if let Some(h) = get("height=") {
                    let _ = write!(self.out, " style=\"height:{h}px\"");
                }
                self.out.push_str("></iframe></span>");
            }
            Some("video") => {
                let _ = write!(self.out, "<video controls preload=metadata src=\"{url}\"{attrs}></video>");
            }
            Some(_) => {
                let _ = write!(self.out, "<audio controls preload=metadata src=\"{url}\"></audio>");
            }
            None => {
                self.link_open(target, true, false, "");
                esc(stem(target), &mut self.out);
                self.out.push_str("</a>");
            }
        }
    }

    fn embed_note(&mut self, target: &str, anchor: Option<&str>) {
        // A note may show one of its own sections; only the same part inside itself is a loop.
        let part = (target.to_owned(), anchor.map(anchor_id).unwrap_or_default());
        let too_deep = self.stack.len() > MAX_EMBED_DEPTH;
        if too_deep || self.stack.contains(&part) {
            self.out.push_str(if too_deep { "<span class=mv-lost>Embedded too deeply: " } else { "<span class=mv-lost>Embed loop: " });
            esc(stem(target), &mut self.out);
            self.out.push_str("</span>");
            return;
        }
        if !self.doc.embeds.iter().any(|e| e == target) {
            self.doc.embeds.push(target.to_owned());
        }
        let text = read_text(&self.vault.abs(target)).unwrap_or_default();
        let body = strip_comments(split_frontmatter(&text).1);
        let body = like_obsidian(&body);
        let text = anchor.map_or(Some(Cow::Borrowed(&*body)), |a| section(&body, a));
        self.out.push_str("<div class=\"internal-embed markdown-embed\"><div class=markdown-embed-title>");
        self.link_open(&anchor.map_or(target.to_owned(), |a| format!("{target}#{a}")), true, false, "");
        esc(stem(target), &mut self.out);
        self.out.push_str("</a></div>");
        match text {
            Some(p) => {
                self.out.push_str("<div class=markdown-embed-content><div class=\"markdown-preview-view markdown-rendered\"><div class=\"markdown-preview-sizer markdown-preview-section\">");
                self.stack.push(part);
                self.markdown(&p, target);
                self.stack.pop();
                self.out.push_str("</div></div></div>");
            }
            None => self.out.push_str("<span class=mv-lost>That section no longer exists</span>"),
        }
        self.out.push_str("</div>");
    }

    /// Opens the callout and returns (foldable, remaining title text).
    fn callout_open(&mut self, first: &str) -> (bool, String) {
        let Some(c) = CALLOUT.captures(first) else { return (false, first.to_owned()) };
        let (kind, meta) = c[1].split_once('|').unwrap_or((&c[1], ""));
        let kind = kind.trim().to_lowercase();
        let details = !c[2].is_empty();
        self.out.push_str(if details { "<details class=\"callout is-collapsible\" data-callout=\"" } else { "<div class=callout data-callout=\"" });
        esc(&kind, &mut self.out);
        self.out.push_str("\" data-callout-metadata=\"");
        esc(meta.trim(), &mut self.out);
        self.out.push_str(match (details, &c[2]) {
            (true, "+") => "\" open><summary class=callout-title><div class=callout-icon></div><div class=callout-title-inner>",
            (true, _) => "\"><summary class=callout-title><div class=callout-icon></div><div class=callout-title-inner>",
            _ => "\"><div class=callout-title><div class=callout-icon></div><div class=callout-title-inner>",
        });
        let rest = first[c.get(0).unwrap().end()..].to_owned();
        if rest.is_empty() {
            let mut k = kind.chars();
            let name: String = k.next().into_iter().flat_map(char::to_uppercase).chain(k).collect();
            return (details, name);
        }
        (details, rest)
    }

    fn callout_body(&mut self, details: bool) {
        self.out.push_str(if details { "</div><div class=callout-fold></div></summary><div class=callout-content>" } else { "</div></div><div class=callout-content>" });
    }

    fn code_block(&mut self, lang: &str, marked: Option<String>, first: Option<usize>, code: String) {
        let lang = if lang == "undefined" { "" } else { lang };
        let id = self.doc.code.len();
        self.out.push_str("<pre");
        if let Some(m) = marked {
            let _ = write!(self.out, " data-hl=\"{m}\"");
        }
        let lines = code.bytes().filter(|&b| b == b'\n').count();
        let low = lang.to_lowercase();
        let plain = low == "mermaid" || self.vault.prefs.plain_code.iter().any(|p| p.strip_suffix('*').map_or(low == *p, |start| low.starts_with(start)));
        if let (Some(n), false, 1..) = (first, plain, lines) {
            let digits = (n + lines - 1).to_string().len().max(2);
            let _ = write!(self.out, " data-ln={n} style=\"--mv-ln:{digits}ch\"");
        }
        if !lang.is_empty() {
            let _ = write!(self.out, " data-c={id} data-l=\"");
            esc(lang, &mut self.out);
            self.out.push('"');
        }
        if lang.is_empty() {
            self.out.push_str("><code>");
        } else {
            self.out.push_str(" class=\"language-");
            esc(lang, &mut self.out);
            self.out.push_str("\"><code class=\"language-");
            esc(lang, &mut self.out);
            self.out.push_str("\">");
        }
        if lines > 400 {
            // Off-screen groups are skipped by the layout engine.
            let mut rest = code.as_str();
            while !rest.is_empty() {
                let (mut end, mut n) = (rest.len(), 0);
                for (i, _) in rest.match_indices('\n') {
                    n += 1;
                    if n == 200 {
                        end = i + 1;
                        break;
                    }
                }
                let _ = write!(self.out, "<span class=ck style=\"contain-intrinsic-height:auto {}em\">", n.max(1) as f32 * 1.55);
                esc(&rest[..end], &mut self.out);
                self.out.push_str("</span>");
                rest = &rest[end..];
            }
        } else {
            esc(&code, &mut self.out);
        }
        self.out.push_str("</code></pre>");
        self.doc.code.push((lang.to_owned(), code));
    }

    fn math(&mut self, tex: &str, display: bool) {
        let storage = Storage::new();
        let events: Result<Vec<_>, _> = TexParser::new(tex, &storage).collect();
        let mut ml = String::new();
        let ok = events.is_ok_and(|ev| {
            let config = RenderConfig { display_mode: if display { DisplayMode::Block } else { DisplayMode::Inline }, ..Default::default() };
            push_mathml(&mut ml, ev.into_iter().map(Ok::<_, std::convert::Infallible>), config).is_ok()
        });
        if ok {
            if display {
                let _ = write!(self.out, "<span class=mv-math>{ml}</span>");
            } else {
                self.out.push_str(&ml);
            }
        } else {
            let d = if display { "$$" } else { "$" };
            self.out.push_str("<code class=badmath title=\"Unsupported formula\">");
            esc(&format!("{d}{tex}{d}"), &mut self.out);
            self.out.push_str("</code>");
        }
    }

    /// Notes may contain HTML. Active elements are neutralised here; the page's
    /// Content-Security-Policy is the real barrier against scripts.
    fn raw_html(&mut self, html: &str, note: &str) {
        if html.trim().eq_ignore_ascii_case("</iframe>") {
            return; // its start is already dealt with
        }
        // Web pages are not loaded into notes; a link leads to them.
        let html = IFRAME.replace_all(html, |c: &Captures| {
            let src = IFRAME_SRC.captures(&c[1]).and_then(|s| s.get(1).or(s.get(2)).or(s.get(3))).map_or("", |m| m.as_str().trim());
            let url = if src.starts_with("//") { format!("https:{src}") } else { src.to_owned() }.replace("&amp;", "&");
            let web = url.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://") || s.to_ascii_lowercase().starts_with("http://"));
            if web { web_link(&url, web_embed(&url).unwrap_or("Web page")) } else { c[0].to_owned() }
        });
        let html = BAD_TAG.replace_all(&html, |c: &Captures| c[0].replace('<', "&lt;"));
        let html = HTML_SRC.replace_all(&html, |c: &Captures| {
            let src = c.get(2).or(c.get(3)).map_or("", |m| m.as_str());
            let url = match self.vault.resolve(&decode(src), note) {
                Some(f) if !is_external(src) => file_url(self.vault, f),
                _ => src.to_owned(),
            };
            format!("{}\"{url}\"", &c[1])
        });
        // A note's own CSS applies to the note, not to the app around it.
        let html = STYLE.replace_all(&html, |c: &Captures| {
            format!("<style>@scope (#doc) {{{}}}</style>", ROOT_SEL.replace_all(&c[1], "${1}:scope${2}"))
        });
        self.out.push_str(&html);
    }

    fn properties(&mut self, yaml: &str, note: &str) {
        let Ok(docs) = YamlLoader::load_from_str(yaml) else {
            self.out.push_str("<details class=\"mv-props metadata-container\"><summary>Properties (invalid YAML)</summary><pre><code>");
            esc(yaml, &mut self.out);
            self.out.push_str("</code></pre></details>");
            return;
        };
        let Some(Yaml::Hash(map)) = docs.first() else { return };
        if map.is_empty() {
            return;
        }
        let _ = write!(self.out, "<details class=\"mv-props metadata-container\"><summary>Properties <span>{}</span></summary><dl>", map.len());
        for (k, v) in map {
            let key = scalar(k);
            self.out.push_str("<dt>");
            esc(&key, &mut self.out);
            self.out.push_str("</dt><dd>");
            if matches!(key.as_str(), "cssclasses" | "cssclass") {
                self.doc.classes = scalar(v).split([',', ' ']).filter(|c| !c.is_empty()).map(str::to_owned).collect();
            }
            let is_tag = matches!(key.to_lowercase().as_str(), "tags" | "tag");
            match v {
                Yaml::Array(a) => a.iter().map(scalar).for_each(|s| self.property(&s, is_tag && !s.trim().contains(' '), true, note)),
                Yaml::String(s) if is_tag => s.split([',', ' ']).filter(|s| !s.is_empty()).for_each(|s| self.property(s, true, true, note)),
                v => self.property(&scalar(v), is_tag, false, note),
            }
            self.out.push_str("</dd>");
        }
        self.out.push_str("</dl></details>");
    }

    fn property(&mut self, s: &str, tag: bool, list: bool, note: &str) {
        if tag {
            return self.tag(s.trim_start_matches('#'));
        }
        self.out.push_str(if list { "<span class=li>" } else { "<span>" });
        if s.contains("[[") {
            let ev: Vec<Event> = Parser::new_ext(s, options()).filter(|e| !matches!(e, Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph))).collect();
            self.inlines(ev, note);
        } else {
            self.text(s, &mut None, 0, false, &mut false);
        }
        self.out.push_str("</span>");
    }
}

/// What Obsidian would show in place of `![](address)`, for the pages it embeds.
fn web_embed(url: &str) -> Option<&'static str> {
    let (host, path) = url.split_once("://")?.1.split_once('/')?;
    let host = host.to_ascii_lowercase();
    match host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("mobile.") {
        "youtube.com" | "youtu.be" | "youtube-nocookie.com" => Some("YouTube video"),
        "twitter.com" | "x.com" if path.contains("/status/") => Some("Post on X"),
        _ => None,
    }
}

fn web_link(url: &str, kind: &str) -> String {
    // The address of a player only works inside another page.
    let id = url.split_once("/embed/").filter(|_| kind.starts_with("YouTube")).map(|(_, id)| id.split(['?', '&', '#']).next().unwrap_or(id));
    let url = id.map_or(url.to_owned(), |id| format!("https://www.youtube.com/watch?v={id}"));
    let mut u = String::new();
    esc(&url, &mut u);
    format!("<a class=\"external-link mv-web\" href=\"{u}\" data-ext=\"{u}\" title=\"{u}\"><b>{kind}</b> <span>{u}</span></a>")
}

fn scalar(y: &Yaml) -> String {
    match y {
        Yaml::String(s) | Yaml::Real(s) => s.clone(),
        Yaml::Integer(i) => i.to_string(),
        Yaml::Boolean(b) => b.to_string(),
        Yaml::Array(a) => a.iter().map(scalar).collect::<Vec<_>>().join(", "),
        Yaml::Hash(h) => h.iter().map(|(k, v)| format!("{}: {}", scalar(k), scalar(v))).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    }
}

/// The first tag of an HTML block that closes everything it opens. Others must not get a wrapper:
/// `<details>` in one block may be closed in a later one, with Markdown between them.
fn complete_html(html: &str) -> Option<String> {
    const VOID: [&str; 13] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
    let html = HTML_SKIP.replace_all(html, "$1$2");
    let (mut open, mut first): (Vec<String>, _) = (vec![], None);
    for c in HTML_TAG.captures_iter(&html) {
        let name = c[2].to_ascii_lowercase();
        if !c[1].is_empty() {
            if open.pop()? != name {
                return None;
            }
            continue;
        }
        first.get_or_insert_with(|| name.clone());
        if !VOID.contains(&name.as_str()) && c[3].is_empty() {
            open.push(name);
        }
    }
    if open.is_empty() { first } else { None }
}

/// Obsidian's class for a top-level block; raw HTML is handled by `complete_html`.
fn wrapper(e: &Event) -> Option<&'static str> {
    Some(match e {
        Event::Rule => "el-hr",
        Event::Start(t) => match t {
            Tag::Paragraph => "el-p",
            Tag::Heading { level, .. } => ["el-h1", "el-h2", "el-h3", "el-h4", "el-h5", "el-h6"][*level as usize - 1],
            Tag::BlockQuote(_) => "el-blockquote", // callouts become "el-div" once recognised
            Tag::CodeBlock(_) => "el-pre",
            Tag::List(Some(_)) => "el-ol",
            Tag::List(None) => "el-ul",
            Tag::Table(_) => "el-table",
            _ => return None,
        },
        _ => return None,
    })
}

/// Consume up to the end tag matching an already-consumed start; returns the text inside.
fn skip_to_end<'a>(events: &mut impl Iterator<Item = Event<'a>>) -> String {
    let (mut n, mut text) = (1, String::new());
    for e in events.by_ref() {
        match e {
            Event::Start(_) => n += 1,
            Event::End(_) => {
                n -= 1;
                if n == 0 {
                    break;
                }
            }
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            _ => {}
        }
    }
    text
}

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

pub fn warm_up() {
    LazyLock::force(&SYNTAXES);
}

/// Highlighted HTML, or `None` when the language is unknown or the block too large to be worth it.
pub fn highlight(lang: &str, code: &str) -> Option<String> {
    if code.len() > 400_000 {
        return None;
    }
    let l = lang.to_lowercase();
    let token = match l.as_str() {
        "shell" | "zsh" | "console" => "sh",
        "patch" => "diff",
        "jsonc" | "json5" => "json",
        "golang" => "go",
        "asm" | "nasm" | "x86asm" => "asm",
        "" | "text" | "txt" | "plain" | "plaintext" => return None,
        l => l,
    };
    let syntax = SYNTAXES.find_syntax_by_token(token)?;
    let mut g = ClassedHTMLGenerator::new_with_class_style(syntax, &SYNTAXES, SYNTAX_CLASS);
    for line in LinesWithEndings::from(code) {
        g.parse_html_for_line_which_includes_newline(line).ok()?;
    }
    Some(g.finalize())
}
