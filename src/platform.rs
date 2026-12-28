//! Everything that differs between macOS and Linux outside the window itself.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Run detached; the thread only exists to reap the child.
fn spawn(mut c: Command, fallback: Option<Command>) {
    std::thread::spawn(move || {
        let quiet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        if !quiet(&mut c)
            && let Some(mut f) = fallback
        {
            quiet(&mut f);
        }
    });
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;
    pub const NAME: &str = "mac";
    pub fn config_dir() -> PathBuf {
        home().join("Library/Application Support")
    }
    pub fn obsidian_configs() -> Vec<PathBuf> {
        vec![config_dir().join("obsidian/obsidian.json")]
    }
    pub fn open(target: &std::ffi::OsStr) {
        let mut c = Command::new("/usr/bin/open");
        c.arg(target);
        spawn(c, None);
    }
    pub fn reveal(p: &Path) {
        let mut c = Command::new("/usr/bin/open");
        c.arg("-R").arg(p);
        spawn(c, None);
    }
}

#[cfg(not(target_os = "macos"))]
mod os {
    use super::*;
    pub const NAME: &str = "linux";
    pub fn config_dir() -> PathBuf {
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config"))
    }
    /// Native package, Flatpak and Snap installs keep their settings in different places.
    pub fn obsidian_configs() -> Vec<PathBuf> {
        let mut all = vec![
            config_dir().join("obsidian/obsidian.json"),
            // As a Flatpak, mdview has a config folder of its own.
            home().join(".config/obsidian/obsidian.json"),
            home().join(".var/app/md.obsidian.Obsidian/config/obsidian/obsidian.json"),
            home().join("snap/obsidian/current/.config/obsidian/obsidian.json"),
        ];
        all.dedup();
        all
    }
    /// macOS never starts an app twice and hands it the files to open; here a socket beside the state
    /// file does that. False if a running app took over the path; else `heard` gets those of later
    /// launches, which are empty when there is nothing to open.
    pub fn first(state: &Path, path: Option<&Path>, heard: impl Fn(PathBuf) + Send + 'static) -> bool {
        use std::io::{Read, Write};
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        use std::os::unix::net::{UnixListener, UnixStream};
        let at = state.with_extension("sock");
        let _ = std::fs::create_dir_all(at.parent().unwrap_or(&at));
        // Several notes opened at once start several apps, which would all find nobody listening.
        // The lock lets them look one at a time; it ends with this function.
        let lock = std::fs::File::create(state.with_extension("lock"));
        let _ = lock.as_ref().map(|l| l.lock());
        if let Ok(mut s) = UnixStream::connect(&at) {
            let path = path.and_then(|p| p.canonicalize().ok()).unwrap_or_default();
            return s.write_all(path.as_os_str().as_bytes()).is_err();
        }
        // Nobody listens any more, so what is left there is from an app that has ended.
        let _ = std::fs::remove_file(&at);
        if let Ok(l) = UnixListener::bind(&at) {
            std::thread::spawn(move || {
                for mut s in l.incoming().flatten() {
                    let mut b = vec![];
                    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
                    if s.read_to_end(&mut b).is_ok() {
                        heard(std::ffi::OsString::from_vec(b).into());
                    }
                }
            });
        }
        true
    }
    pub fn open(target: &std::ffi::OsStr) {
        let mut c = Command::new("xdg-open");
        c.arg(target);
        spawn(c, None);
    }
    /// Inside a Flatpak the path of an exported file means nothing to the file manager, so the
    /// desktop portal gets the open file and finds out where it is.
    fn reveal_by_portal(p: &Path) -> Option<()> {
        use gtk::gio::prelude::UnixFDListExtManual;
        use gtk::{gio, glib};
        let fds = gio::UnixFDList::new();
        let fd = fds.append(std::fs::File::open(p).ok()?).ok()?;
        let args = ("", glib::variant::Handle(fd), std::collections::HashMap::<String, glib::Variant>::new());
        let (name, path) = ("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop");
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
        bus.call_with_unix_fd_list_sync(Some(name), path, "org.freedesktop.portal.OpenURI", "OpenDirectory", Some(&glib::variant::ToVariant::to_variant(&args)), None, gio::DBusCallFlags::NONE, 5000, Some(&fds), gio::Cancellable::NONE)
            .inspect_err(|e| eprintln!("show in file manager: {e}"))
            .ok()?;
        Some(())
    }
    /// Ask the file manager to select the file; otherwise just open its folder.
    pub fn reveal(p: &Path) {
        if Path::new("/.flatpak-info").exists() {
            let p = p.to_owned();
            std::thread::spawn(move || reveal_by_portal(&p));
            return;
        }
        const KEEP: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC.remove(b'/').remove(b'-').remove(b'_').remove(b'.');
        let uri = percent_encoding::utf8_percent_encode(&p.to_string_lossy(), KEEP).to_string();
        let mut c = Command::new("dbus-send");
        c.args(["--session", "--print-reply", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
            .arg(format!("array:string:file://{uri}"))
            .arg("string:");
        let mut f = Command::new("xdg-open");
        f.arg(p.parent().unwrap_or(p));
        spawn(c, Some(f));
    }
}
#[cfg(not(feature = "ui-test"))]
pub use os::*;
/// Under test nothing leaves the app; the requests are printed instead.
#[cfg(feature = "ui-test")]
#[allow(unused_imports, dead_code)]
mod test {
    #[cfg(not(target_os = "macos"))]
    pub use super::os::first;
    pub use super::os::{NAME, config_dir, obsidian_configs, open as _, reveal as _};
    pub fn open(target: &std::ffi::OsStr) {
        eprintln!("page: OPEN {}", target.to_string_lossy());
    }
    pub fn reveal(p: &super::Path) {
        eprintln!("page: REVEAL {}", p.display());
    }
}
#[cfg(feature = "ui-test")]
pub use test::*;

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    #[test]
    fn only_one_is_first() {
        let dir = std::env::temp_dir().join(format!("mdview-first-{}", std::process::id()));
        for round in 0..50 {
            let (state, gate) = (dir.join(format!("{round}/state.json")), std::sync::Barrier::new(8));
            let firsts = std::thread::scope(|s| {
                let all: Vec<_> = (0..8)
                    .map(|_| {
                        s.spawn(|| {
                            gate.wait();
                            super::first(&state, None, |_| ())
                        })
                    })
                    .collect();
                all.into_iter().map(|t| t.join().unwrap()).filter(|f| *f).count()
            });
            assert_eq!(firsts, 1, "round {round}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
