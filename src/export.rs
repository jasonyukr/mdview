//! Writes a note as one HTML file with everything it shows inside.
use base64::{engine::general_purpose::STANDARD, write::EncoderWriter};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A media type and the bytes.
pub type Resource = (String, Vec<u8>);

/// The chosen path, always ending in `ext`; people may type a name without it.
pub fn with_extension(path: PathBuf, ext: &str) -> PathBuf {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        return path;
    }
    let mut p = path.into_os_string();
    p.push(".");
    p.push(ext);
    p.into()
}

/// Writes `html`, putting resource `i` as a data URL wherever it says `<token>:<i>;`. A resource
/// that could not be read becomes an empty one, so the file never points outside itself.
pub fn fill(out: &mut impl Write, html: &str, token: &str, resources: &[Option<Resource>]) -> io::Result<()> {
    let mark = format!("{token}:");
    let mut parts = html.split(mark.as_str());
    out.write_all(parts.next().unwrap_or("").as_bytes())?;
    for part in parts {
        let Some((i, rest)) = part.split_once(';').and_then(|(i, rest)| Some((i.parse::<usize>().ok()?, rest))) else {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "malformed placeholder"));
        };
        match resources.get(i) {
            Some(Some((mime, bytes))) => {
                write!(out, "data:{mime};base64,")?;
                let mut e = EncoderWriter::new(&mut *out, &STANDARD);
                e.write_all(bytes)?;
                e.finish()?;
            }
            _ => out.write_all(b"data:,")?,
        }
        out.write_all(rest.as_bytes())?;
    }
    Ok(())
}

/// Like `fill`, into a file that only appears, or replaces an older one, once it is complete.
pub fn save(path: &Path, html: &str, token: &str, resources: &[Option<Resource>]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}.part", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let write = || {
        let mut f = BufWriter::new(std::fs::File::create(&tmp)?);
        fill(&mut f, html, token, resources)?;
        f.flush()?;
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| drop(std::fs::remove_file(&tmp)))
}

/// Keeps a media type from a server from breaking out of the attribute it is written into.
fn clean_mime(s: &str) -> Option<String> {
    let m = s.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let ok = m.contains('/') && m.chars().all(|c| c.is_ascii_alphanumeric() || "/.+-".contains(c));
    // An error or login page is not the picture that was asked for.
    (ok && m != "text/html").then_some(m)
}

/// Downloads something a note shows from the web, with the system's `curl`.
pub fn download(url: &str) -> Option<Resource> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return None;
    }
    let o = Command::new("curl")
        .args(["-q", "-sfL", "--globoff", "--proto", "=http,https", "--proto-redir", "=http,https"])
        .args(["--max-time", "20", "--max-filesize", "100000000", "-w", "%{stderr}%{content_type}", "--url", url])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    (o.status.success() && !o.stdout.is_empty()).then_some(())?;
    Some((clean_mime(&String::from_utf8_lossy(&o.stderr))?, o.stdout))
}

pub fn read(path: &Path) -> Option<Resource> {
    Some((mime_guess::from_path(path).first_or_octet_stream().essence_str().to_owned(), std::fs::read(path).ok()?))
}
