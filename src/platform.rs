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
        vec![
            config_dir().join("obsidian/obsidian.json"),
            home().join(".var/app/md.obsidian.Obsidian/config/obsidian/obsidian.json"),
            home().join("snap/obsidian/current/.config/obsidian/obsidian.json"),
        ]
    }
    pub fn open(target: &std::ffi::OsStr) {
        let mut c = Command::new("xdg-open");
        c.arg(target);
        spawn(c, None);
    }
    /// Ask the file manager to select the file; otherwise just open its folder.
    pub fn reveal(p: &Path) {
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
