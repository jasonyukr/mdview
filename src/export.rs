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

/// A PNG as WebP when that is smaller, usually by half or more; every pixel that shows stays the same.
/// Anything else, and a PNG that WebP cannot hold exactly, is left as it is.
pub fn compact(r: Resource) -> Resource {
    match to_webp(&r.1) {
        Some(w) if w.len() < r.1.len() => ("image/webp".into(), w),
        _ => r,
    }
}

/// Whether a PNG moves, or measures its colours in a way of its own that would need converting.
fn special(i: &png::Info) -> bool {
    i.animation_control.is_some() || i.srgb.is_none() && i.icc_profile.is_none() && i.gama_chunk.is_some_and(|g| (g.into_value() - 0.45455).abs() > 0.001)
}

/// A PNG, JPEG or WebP picture in a much smaller file: as wide and high as before, but with fine
/// detail lost. Whatever does not get smaller that way, moves, or is of another kind is only made `compact`.
pub fn shrink(r: Resource) -> Resource {
    let small = to_lossy(&r.1);
    let r = compact(r);
    match small {
        Some(w) if w.len() < r.1.len() => ("image/webp".into(), w),
        _ => r,
    }
}

fn to_lossy(data: &[u8]) -> Option<Vec<u8>> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
    // By content, as names and servers can be wrong about it.
    match image::guess_format(data).ok()? {
        ImageFormat::Png if special(png::Decoder::new(std::io::Cursor::new(data)).read_info().ok()?.info()) => return None,
        ImageFormat::WebP if webp::BitstreamFeatures::new(data)?.has_animation() => return None,
        _ => (),
    }
    let mut d = ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?.into_decoder().ok()?;
    let (w, h) = d.dimensions();
    if u64::from(w) * u64::from(h) > 50_000_000 {
        return None;
    }
    let icc = d.icc_profile().ok()?;
    // The profile stays, so it has to be one for the kind of pixels that are written.
    if icc.as_ref().is_some_and(|p| p.get(16..20) != Some(b"RGB ")) {
        return None;
    }
    let turn = d.orientation().ok()?;
    let mut i = DynamicImage::from_decoder(d).ok()?;
    i.apply_orientation(turn);
    let px = i.into_rgba8();
    let mut c = webp::WebPConfig::new().ok()?;
    // Sharp conversion keeps coloured text readable; method 6 takes the most time for the smallest file.
    (c.quality, c.alpha_quality, c.method, c.use_sharp_yuv) = (30.0, 50, 6, 1);
    let out = webp::Encoder::from_rgba(&px, px.width(), px.height()).encode_advanced(&c).ok()?;
    let alpha = webp::BitstreamFeatures::new(&out)?.has_alpha();
    Some(with_metadata(&out, px.dimensions(), alpha, icc.as_deref(), None))
}

fn to_webp(data: &[u8]) -> Option<Vec<u8>> {
    use png::{BitDepth, ColorType, Decoder, Transformations};
    let mut d = Decoder::new(std::io::Cursor::new(data));
    d.set_transformations(Transformations::EXPAND);
    let mut r = d.read_info().ok()?;
    let i = r.info();
    let (w, h) = (i.width, i.height);
    if special(i) || i.bit_depth == BitDepth::Sixteen || w.max(h) > 16383 || u64::from(w) * u64::from(h) > 50_000_000 {
        return None;
    }
    let mut px = vec![0; r.output_buffer_size()?];
    let kind = r.next_frame(&mut px).ok()?.color_type;
    r.finish().ok()?;
    let (alpha, px) = match kind {
        ColorType::Rgb => (false, px),
        ColorType::Rgba => (true, px),
        ColorType::Grayscale => (false, px.iter().flat_map(|&g| [g; 3]).collect()),
        ColorType::GrayscaleAlpha => (true, px.as_chunks().0.iter().flat_map(|&[g, a]| [g, g, g, a]).collect()),
        ColorType::Indexed => return None,
    };
    let e = if alpha { webp::Encoder::from_rgba(&px, w, h) } else { webp::Encoder::from_rgb(&px, w, h) };
    let out = e.encode_simple(true, 75.0).ok()?;
    let i = r.info();
    Some(with_metadata(&out, (w, h), alpha, i.icc_profile.as_deref(), i.exif_metadata.as_deref()))
}

/// Adds the colour profile and the EXIF data, which can say how the picture is turned.
fn with_metadata(webp: &[u8], (w, h): (u32, u32), alpha: bool, icc: Option<&[u8]>, exif: Option<&[u8]>) -> Vec<u8> {
    if icc.is_none() && exif.is_none() {
        return webp.to_vec();
    }
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let mut chunk = |id: &[u8; 4], b: &[u8]| {
        out.extend(id);
        out.extend((b.len() as u32).to_le_bytes());
        out.extend(b);
        out.resize(out.len().next_multiple_of(2), 0);
    };
    let mut head = vec![(icc.is_some() as u8) << 5 | (alpha as u8) << 4 | (exif.is_some() as u8) << 3, 0, 0, 0];
    head.extend(&(w - 1).to_le_bytes()[..3]);
    head.extend(&(h - 1).to_le_bytes()[..3]);
    chunk(b"VP8X", &head);
    icc.iter().for_each(|b| chunk(b"ICCP", b));
    // After its header of 12 bytes the encoder writes "VP8L" or "VP8 ", the latter behind "VP8X" and "ALPH" if there is transparency.
    let mut rest = &webp[12..];
    while let Some((head, body)) = rest.split_first_chunk::<8>() {
        let ([id @ .., _, _, _, _], [_, _, _, _, len @ ..]) = (head, head);
        let len = u32::from_le_bytes(*len) as usize;
        if id != b"VP8X" {
            chunk(id, &body[..len]);
        }
        rest = body.get(len.next_multiple_of(2)..).unwrap_or(&[]);
    }
    exif.iter().for_each(|b| chunk(b"EXIF", b));
    let len = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&len.to_le_bytes());
    out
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
