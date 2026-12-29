//! What `src/export.rs` writes.
use mdview::export::{Resource, compact, download, fill, read, save, shrink, with_extension};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp(files: &[(&str, &str)]) -> Tmp {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!("mdview-export-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&d).unwrap();
    for (f, text) in files {
        std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
        std::fs::write(d.join(f), text).unwrap();
    }
    Tmp(d)
}

fn res(mime: &str, b: &[u8]) -> Option<Resource> {
    Some((mime.to_owned(), b.to_vec()))
}

fn filled(html: &str, r: &[Option<Resource>]) -> String {
    let mut out = vec![];
    fill(&mut out, html, "TOK", r).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn placeholders_become_data_urls() {
    let r = [res("image/png", b"abc"), res("text/css", b"a"), res("audio/mpeg", b"")];
    assert_eq!(filled("no files", &[]), "no files");
    assert_eq!(filled(r#"<img src="TOK:0;">"#, &r), r#"<img src="data:image/png;base64,YWJj">"#);
    // Padding, a fragment behind it, repeats, any order, and an empty file.
    assert_eq!(filled("TOK:1;#page=2 TOK:0; TOK:1;", &r), "data:text/css;base64,YQ==#page=2 data:image/png;base64,YWJj data:text/css;base64,YQ==");
    assert_eq!(filled("TOK:2;", &r), "data:audio/mpeg;base64,");
    assert_eq!(filled("한글 TOK:0; 끝; TOK", &r), "한글 data:image/png;base64,YWJj 끝; TOK");
}

#[test]
fn every_index_finds_its_own_file() {
    let r: Vec<_> = (0..12u8).map(|i| res("a/b", &[i])).collect();
    assert_eq!(filled("TOK:1;|TOK:11;", &r), "data:a/b;base64,AQ==|data:a/b;base64,Cw==");
}

#[test]
fn unreadable_files_leave_nothing_pointing_outside() {
    assert_eq!(filled("[TOK:0;][TOK:7;]", &[None]), "[data:,][data:,]");
    for bad in ["TOK:", "TOK:x;", "TOK:1"] {
        assert!(fill(&mut vec![], bad, "TOK", &[None, None]).is_err(), "{bad}");
    }
}

#[test]
fn saving_replaces_whole_files_only() {
    let t = tmp(&[("Old.html", "old")]);
    let p = t.0.join("Old.html");
    assert!(save(&p, "TOK:broken", "TOK", &[]).is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "old");
    save(&p, "new TOK:0;", "TOK", &[res("a/b", b"a")]).unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "new data:a/b;base64,YQ==");
    assert!(save(&t.0.join("no/such/folder.html"), "x", "TOK", &[]).is_err());
    assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 1, "no partial file stays behind");
}

#[test]
fn chosen_names_get_the_extension() {
    let f = |p: &str, e: &str| with_extension(p.into(), e).to_string_lossy().into_owned();
    assert_eq!(f("/a/Note.pdf", "pdf"), "/a/Note.pdf");
    assert_eq!(f("/a/Note.PDF", "pdf"), "/a/Note.PDF");
    assert_eq!(f("/a/Note", "html"), "/a/Note.html");
    assert_eq!(f("/a/Version 1.2", "pdf"), "/a/Version 1.2.pdf");
}

#[test]
fn files_are_read_with_their_type() {
    let t = tmp(&[("p.svg", "<svg/>"), ("odd.zzz", "?")]);
    assert_eq!(read(&t.0.join("p.svg")), res("image/svg+xml", b"<svg/>"));
    assert_eq!(read(&t.0.join("odd.zzz")).unwrap().0, "application/octet-stream");
    assert_eq!(read(&t.0.join("none.png")), None);
}

/// Answers one request on this machine and returns its address.
fn serve(head: &'static str, body: &'static [u8]) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/pic?a=[1]", l.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let _ = s.read(&mut [0; 4096]);
        write!(s, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
        s.write_all(body).unwrap();
    });
    url
}

#[test]
fn pictures_from_the_web_are_downloaded() {
    assert_eq!(download(&serve("200 OK\r\nContent-Type: image/PNG; charset=x", b"\x00\xffpic")), res("image/png", b"\x00\xffpic"));
}

#[test]
fn failed_downloads_are_not_embedded() {
    assert_eq!(download(&serve("404 Not Found\r\nContent-Type: image/png", b"gone")), None);
    assert_eq!(download(&serve("200 OK\r\nContent-Type: text/html", b"please log in")), None);
    assert_eq!(download(&serve("200 OK\r\nContent-Type: image/png\"><script>", b"x")), None);
    assert_eq!(download(&serve("302 Found\r\nLocation: file:///etc/hosts", b"")), None);
    for u in ["file:///etc/hosts", "-o/tmp/x", "ftp://127.0.0.1/x", ""] {
        assert_eq!(download(u), None, "{u}");
    }
}

/// A PNG of 64 by 48 pixels with a pattern, and its pixels.
fn picture(kind: png::ColorType, set: impl Fn(&mut png::Info)) -> (Vec<u8>, Vec<u8>) {
    let px: Vec<u8> = (0..64 * 48 * kind.samples()).map(|i| (i / 7 * 40 % 256) as u8).collect();
    let (mut out, mut info) = (vec![], png::Info::with_size(64, 48));
    (info.color_type, info.bit_depth) = (kind, png::BitDepth::Eight);
    set(&mut info);
    // Stored without compression, so that WebP is always smaller.
    let mut e = png::Encoder::with_info(&mut out, info).unwrap();
    e.set_compression(png::Compression::NoCompression);
    e.write_header().unwrap().write_image_data(&px).unwrap();
    (out, px)
}

#[test]
fn png_pictures_shrink_without_a_change() {
    use png::ColorType::{Grayscale, GrayscaleAlpha, Rgb, Rgba};
    for kind in [Rgb, Rgba, Grayscale, GrayscaleAlpha] {
        let (png, px) = picture(kind, |_| ());
        let (mime, w) = compact(("image/png".into(), png.clone()));
        assert_eq!(mime, "image/webp");
        assert!(w.len() < png.len() / 2, "{kind:?} {}", w.len());
        let d = webp::Decoder::new(&w).decode().unwrap();
        assert_eq!((d.width(), d.height()), (64, 48));
        let n = if d.is_alpha() { 4 } else { 3 };
        for (i, (got, was)) in d.chunks(n).zip(px.chunks(kind.samples())).enumerate() {
            let want = match *was {
                [g] => vec![g, g, g, 255],
                [g, a] => vec![g, g, g, a],
                [r, g, b] => vec![r, g, b, 255],
                _ => was.to_vec(),
            };
            // What is fully transparent has no colour to keep.
            assert!(want[3] == 0 || got[..3] == want[..3], "{kind:?} pixel {i}");
            assert_eq!(got.get(3).copied().unwrap_or(255), want[3], "{kind:?} pixel {i}");
        }
    }
}

#[test]
fn a_colour_profile_and_exif_stay() {
    let (png, _) = picture(png::ColorType::Rgba, |i| {
        i.icc_profile = Some(b"the profile"[..].into());
        i.exif_metadata = Some(b"the turn"[..].into());
    });
    let (mime, w) = compact(("image/png".into(), png));
    assert_eq!(mime, "image/webp");
    assert_eq!(w.len() as u32 - 8, u32::from_le_bytes(w[4..8].try_into().unwrap()));
    let has = |s: &[u8]| w.windows(s.len()).any(|x| x == s);
    assert!(has(b"ICCP\x0b\0\0\0the profile\0") && has(b"EXIF\x08\0\0\0the turn"));
    assert_eq!(webp::BitstreamFeatures::new(&w).map(|f| (f.width(), f.height(), f.has_alpha())), Some((64, 48, true)));
}

/// A photo-like picture: smooth, with a little noise.
fn photo(w: u32, h: u32) -> image::RgbImage {
    image::RgbImage::from_fn(w, h, |x, y| {
        let n = (x.wrapping_mul(7919) ^ y.wrapping_mul(104729)) % 13;
        image::Rgb([(x * 200 / w + n) as u8, (y * 200 / h + n) as u8, (90 + n) as u8])
    })
}

fn encoded(i: impl Into<image::DynamicImage>, f: image::ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    i.into().write_to(&mut out, f).unwrap();
    out.into_inner()
}

fn decoded(w: &[u8]) -> image::RgbaImage {
    image::load_from_memory_with_format(w, image::ImageFormat::WebP).unwrap().into_rgba8()
}

#[test]
fn pictures_shrink_a_lot_when_asked() {
    use image::ImageFormat::{Jpeg, Png, WebP};
    for f in [Png, Jpeg, WebP] {
        let old = encoded(photo(1200, 600), f);
        // The type is not trusted.
        let (mime, w) = shrink(("image/x".into(), old.clone()));
        assert_eq!(mime, "image/webp");
        assert!(w.len() < old.len() / 4, "{f:?} {} of {}", w.len(), old.len());
        let d = decoded(&w);
        assert_eq!(d.dimensions(), (1200, 600), "as large on the page as before");
        let (p, was) = (d.get_pixel(600, 300), [106, 106, 96]);
        assert!((0..3).all(|c| p[c].abs_diff(was[c]) < 12), "{f:?} {p:?}");
    }
}

#[test]
fn shrinking_keeps_transparency_colour_profile_and_turn() {
    let i = image::RgbaImage::from_fn(600, 200, |x, y| image::Rgba([255, (x * y % 251) as u8, 255, if x < 300 { 255 } else { 0 }]));
    let (mime, w) = shrink(("image/png".into(), encoded(i, image::ImageFormat::Png)));
    let d = decoded(&w);
    assert_eq!((mime.as_str(), d.dimensions(), d.get_pixel(100, 100)[3], d.get_pixel(500, 100)[3]), ("image/webp", (600, 200), 255, 0));

    let mut profile = vec![0; 128];
    profile[16..20].copy_from_slice(b"RGB ");
    let mut old = vec![];
    let mut e = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut old, 95);
    image::ImageEncoder::set_icc_profile(&mut e, profile.clone()).unwrap();
    // Orientation 6: turned to the right.
    image::ImageEncoder::set_exif_metadata(&mut e, b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec()).unwrap();
    e.encode_image(&photo(800, 400)).unwrap();
    let w = shrink(("image/jpeg".into(), old.clone())).1;
    assert!(w.len() < old.len() && w.windows(128).any(|x| x == profile));
    assert_eq!(w.len() as u32 - 8, u32::from_le_bytes(w[4..8].try_into().unwrap()));
    assert_eq!(decoded(&w).dimensions(), (400, 800));
}

#[test]
fn shrinking_never_makes_a_file_larger() {
    // Already as small as it gets, or flat enough for the exact way to win.
    let (_, w) = shrink(("image/png".into(), encoded(photo(300, 200), image::ImageFormat::Png)));
    assert!(shrink(("image/webp".into(), w.clone())).1.len() <= w.len());
    let flat: Resource = ("image/png".into(), encoded(image::RgbImage::new(500, 500), image::ImageFormat::Png));
    assert!(shrink(flat.clone()).1.len() <= compact(flat).1.len());
}

#[test]
fn other_files_are_embedded_as_they_are() {
    let own_gamma = picture(png::ColorType::Rgb, |i| i.source_gamma = Some(png::ScaledFloat::new(1.0))).0;
    let mut cut = picture(png::ColorType::Rgb, |_| ()).0;
    cut.truncate(cut.len() / 2);
    for b in [&b"abc"[..], b"", b"\xff\xd8\xff\xe0", &own_gamma, &cut] {
        let r: Resource = ("image/x".into(), b.to_vec());
        assert_eq!(compact(r.clone()), r);
        assert_eq!(shrink(r.clone()), r);
    }
}
