//! Newer releases of Arcus: finding one, keeping its file while it downloads, and putting it in the place of this one.
//!
//! On Linux the new folder takes the place of the old one, which goes at the next start. On Windows the release is an
//! installer that does all of it, once Arcus is closed.

use std::{
    env, fmt,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const LATEST: &str = "https://api.github.com/repos/DankDown10256/arcus/releases/latest";
/// For people to download it themselves.
pub const PAGE: &str = "https://github.com/DankDown10256/arcus/releases/latest";
/// Where the files of a release have to come from.
const DOWNLOADS: &str = "https://github.com/DankDown10256/arcus/releases/download/";
/// Makes Arcus take itself for another version, to try an update.
pub const PRETEND: &str = "ARCUS_VERSION";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let mut numbers = text.strip_prefix('v').unwrap_or(text).split('.').map(|number| number.parse().ok());
        let version = Version([numbers.next()??, numbers.next()??, numbers.next()??]);
        numbers.next().is_none().then_some(version)
    }

    pub fn current() -> Self {
        let pretended = env::var(PRETEND).ok().and_then(|version| Self::parse(&version));
        pretended.or_else(|| Self::parse(env!("CARGO_PKG_VERSION"))).unwrap_or(Version([0; 3]))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// The file of a release for this system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// In hexadecimal.
    sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// None when this system has to build Arcus itself.
    pub package: Option<Package>,
}

/// GitHub takes the names in an address in any case.
fn is_ours(url: &str) -> bool {
    url.get(..DOWNLOADS.len()).is_some_and(|start| start.eq_ignore_ascii_case(DOWNLOADS))
}

fn package_name() -> String {
    if cfg!(windows) { "Arcus-Setup.exe".to_owned() } else { format!("arcus-linux-{}.tar.xz", env::consts::ARCH) }
}

/// What GitHub says of the last release, when it is newer than `current`.
pub fn newer(answer: &[u8], current: Version) -> Option<Release> {
    newer_for(answer, current, &package_name())
}

fn newer_for(answer: &[u8], current: Version, name: &str) -> Option<Release> {
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        #[serde(default)]
        assets: Vec<Asset>,
    }
    #[derive(Deserialize)]
    struct Asset {
        name: String,
        size: u64,
        digest: Option<String>,
        browser_download_url: String,
    }

    let answer: Answer = serde_json::from_slice(answer).ok()?;
    let version = Version::parse(&answer.tag_name).filter(|version| *version > current)?;
    let package = answer.assets.into_iter().find(|asset| asset.name == name).and_then(|asset| {
        let sha256 = asset.digest?.strip_prefix("sha256:")?.to_ascii_lowercase();
        let url = asset.browser_download_url;
        is_ours(&url).then_some(Package { name: asset.name, url, size: asset.size, sha256 })
    });
    Some(Release { version, package })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Download,
    Damaged,
    Disk,
    OldSystem,
}

impl Failure {
    pub fn message(self) -> &'static str {
        match self {
            Failure::Download => "It couldn't be downloaded. Check your connection.",
            Failure::Damaged => "The downloaded file is damaged.",
            Failure::Disk => "It couldn't be installed. Is the disk full?",
            Failure::OldSystem => "This version needs a more recent system.",
        }
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        eprintln!("can't update: {error}");
        Failure::Disk
    }
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Where the file of a version is kept, in the cache.
fn folder_of(cache: &Path, version: Version) -> PathBuf {
    cache.join("updates").join(version.to_string())
}

/// The file, if it is here already from an update that wasn't finished.
pub fn kept(cache: &Path, version: Version, package: &Package) -> Option<PathBuf> {
    let path = folder_of(cache, version).join(&package.name);
    let mut file = File::open(&path).ok()?;
    let mut hash = Sha256::new();
    let mut part = vec![0; 1 << 16];
    loop {
        match file.read(&mut part).ok()? {
            0 => break,
            length => hash.update(&part[..length]),
        }
    }
    (hexadecimal(&hash.finalize()) == package.sha256).then_some(path)
}

/// A file being downloaded. It only gets its name once it is known to be the right one.
pub struct Incoming {
    package: Package,
    file: File,
    folder: PathBuf,
    received: u64,
    hash: Sha256,
}

impl Incoming {
    pub fn create(cache: &Path, version: Version, package: Package) -> Result<Self, Failure> {
        let folder = folder_of(cache, version);
        fs::create_dir_all(&folder)?;
        let file = File::create(folder.join("incoming"))?;
        Ok(Incoming { package, file, folder, received: 0, hash: Sha256::new() })
    }

    /// How much of it is here, out of 100.
    pub fn add(&mut self, bytes: &[u8]) -> Result<u8, Failure> {
        self.received += bytes.len() as u64;
        if self.received > self.package.size {
            return Err(Failure::Damaged);
        }
        self.hash.update(bytes);
        self.file.write_all(bytes)?;
        Ok((self.received * 100 / self.package.size.max(1)) as u8)
    }

    pub fn finish(self) -> Result<PathBuf, Failure> {
        self.file.sync_all()?;
        // Windows doesn't rename an open file.
        drop(self.file);
        let from = self.folder.join("incoming");
        if self.received != self.package.size || hexadecimal(&self.hash.finalize()) != self.package.sha256 {
            fs::remove_file(from)?;
            return Err(Failure::Damaged);
        }
        let to = self.folder.join(&self.package.name);
        fs::rename(from, &to)?;
        Ok(to)
    }
}

/// Removes what the updates up to `current` left in the cache.
pub fn forget_packages(cache: &Path, current: Version) {
    let updates = cache.join("updates");
    for folder in fs::read_dir(&updates).into_iter().flatten().flatten() {
        if folder.file_name().to_str().and_then(Version::parse).is_some_and(|version| version <= current)
            && let Err(error) = fs::remove_dir_all(folder.path())
        {
            // On Windows the installer may still be closing. The next start tries again.
            eprintln!("can't remove {}: {error}", folder.path().display());
        }
    }
    // Only goes when it is empty.
    let _ = fs::remove_dir(updates);
}

/// The folder Arcus runs from, when it is one that an update can replace.
#[derive(Clone, Debug)]
#[cfg_attr(windows, expect(dead_code, reason = "the installer knows the folder by itself"))]
pub struct Installed(PathBuf);

impl Installed {
    pub fn find() -> Option<Self> {
        let app = env::current_exe().ok()?.parent()?.to_owned();
        // Cargo's own, during development.
        (!app.join(".cargo-lock").exists() && is_installed(&app)).then_some(Installed(app)).filter(Self::can_change)
    }
}

/// The only place the installer writes to.
#[cfg(windows)]
fn is_installed(app: &Path) -> bool {
    let place = dirs::data_local_dir().and_then(|data| data.join(r"Programs\Arcus").canonicalize().ok());
    place.is_some() && place == app.canonicalize().ok()
}

#[cfg(windows)]
impl Installed {
    /// It is in the person's own folder.
    fn can_change(&self) -> bool {
        true
    }

    /// The installer does everything.
    pub fn prepare(&self, _: &Path) -> Result<(), Failure> {
        Ok(())
    }

    pub fn forget_old(&self) {}
}

#[cfg(not(windows))]
const PROGRAM: &str = "arcus";
#[cfg(not(windows))]
const LIBRARY: &str = "libcef.so";

#[cfg(not(windows))]
fn is_installed(app: &Path) -> bool {
    app.join(PROGRAM).is_file() && app.join(LIBRARY).is_file()
}

/// The new folder is made next to the old one: only there is a rename sure to be possible, and at once.
#[cfg(not(windows))]
impl Installed {
    fn beside(&self, name: &str) -> PathBuf {
        self.0.with_file_name(name)
    }

    /// Not when the system's packages put it in `/opt`, say. Only trying tells for sure.
    fn can_change(&self) -> bool {
        match fs::create_dir(self.staging()) {
            Ok(()) => fs::remove_dir(self.staging()).is_ok(),
            Err(error) => error.kind() == io::ErrorKind::AlreadyExists,
        }
    }

    fn staging(&self) -> PathBuf {
        self.beside(".arcus-update")
    }

    fn old(&self) -> PathBuf {
        self.beside(".arcus-old")
    }

    /// Unpacks the new version and makes sure that it can start here. The installed one isn't touched.
    pub fn prepare(&self, package: &Path) -> Result<(), Failure> {
        let staging = self.staging();
        remove(&staging)?;
        fs::create_dir(&staging)?;
        let prepared = unpack(package, &staging);
        if prepared.is_err() {
            let _ = remove(&staging);
        }
        prepared
    }

    /// Puts the prepared version in place, and gives its program. The old one keeps running from its new name.
    pub fn replace(&self) -> io::Result<PathBuf> {
        let (app, old, new) = (&self.0, self.old(), self.staging().join("arcus"));
        remove(&old)?;
        fs::rename(app, &old)?;
        if let Err(error) = fs::rename(&new, app) {
            fs::rename(&old, app)?;
            return Err(error);
        }
        if let Some(data) = dirs::data_dir()
            && let Err(error) = refresh_menu(app, &data)
        {
            eprintln!("can't update the applications menu: {error}");
        }
        Ok(app.join(PROGRAM))
    }

    /// Undoes `replace`, when the new version doesn't start.
    pub fn put_back(&self) -> io::Result<()> {
        fs::rename(&self.0, self.staging().join("arcus"))?;
        fs::rename(self.old(), &self.0)
    }

    /// Removes the version before this one, and an update that wasn't finished.
    pub fn forget_old(&self) {
        for folder in [self.old(), self.staging()] {
            if let Err(error) = remove(&folder) {
                eprintln!("can't remove {}: {error}", folder.display());
            }
        }
    }
}

#[cfg(not(windows))]
fn remove(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
fn unpack(package: &Path, staging: &Path) -> Result<(), Failure> {
    use std::process::Command;

    if !Command::new("tar").arg("-xf").arg(package).arg("-C").arg(staging).status()?.success() {
        return Err(Failure::Disk);
    }
    let app = staging.join("arcus");
    if !is_installed(&app) {
        return Err(Failure::Damaged);
    }
    // This has the system look for every library without starting the program, as `ldd` does. A system that is too
    // old lacks one, or has it without what is needed from it.
    let looked = Command::new(app.join(PROGRAM)).env("LD_TRACE_LOADED_OBJECTS", "1").env("LD_WARN", "yes").env("LC_ALL", "C").output()?;
    let said = [looked.stdout, looked.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    if !looked.status.success() || said.contains("not found") {
        eprintln!("the new version can't start on this system:\n{said}");
        return Err(Failure::OldSystem);
    }
    Ok(())
}

/// Brings the menu entry and the icon up to date, if there is an entry for this very program.
#[cfg(not(windows))]
fn refresh_menu(app: &Path, data: &Path) -> io::Result<()> {
    use crate::desktop_entry;

    let entry = data.join("applications/arcus.desktop");
    let program = app.join(PROGRAM).display().to_string();
    let Some(before) = fs::read_to_string(&entry).ok() else { return Ok(()) };
    let starts = |line: &&str| line.starts_with("Exec=");
    let Some(exec) = before.lines().find(starts).filter(|line| line.contains(&program)) else { return Ok(()) };

    let template = fs::read_to_string(app.join("arcus.desktop"))?;
    let lines: Vec<_> = template.lines().map(|line| if starts(&line) { exec } else { line }).collect();
    let after = lines.join("\n") + "\n";
    fs::write(&entry, desktop_entry::repaired(&after).unwrap_or(after))?;
    let icons = data.join("icons/hicolor/scalable/apps");
    fs::create_dir_all(&icons)?;
    fs::copy(app.join("arcus.svg"), icons.join("arcus.svg"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "Arcus-Setup.exe";
    const SHA256: &str = "28e1c8904992ab74bd32907f19811a018e7ca2b2734bbc2180cfe999b12a269e";

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let folder = env::temp_dir().join(format!("arcus-updates-{}", crate::Id::new()));
            fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn answer(tag: &str, url: &str) -> Vec<u8> {
        format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"{NAME}","size":5,"digest":"sha256:{SHA256}","browser_download_url":"{url}"}}]}}"#).into_bytes()
    }

    fn package(content: &[u8]) -> Package {
        Package { name: NAME.to_owned(), url: String::new(), size: content.len() as u64, sha256: hexadecimal(&Sha256::digest(content)) }
    }

    #[test]
    fn versions_are_compared_by_number() {
        assert!(version("v1.10.0") > version("1.9.9"));
        assert!(version("2.0.0") > version("1.10.10"));
        assert_eq!(version("v1.4.1").to_string(), "1.4.1");
        for text in ["", "1.4", "1.4.1.2", "1.4.x", "v1.5.0-beta", "../1.0.0"] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }

    #[test]
    fn only_a_newer_release_counts() {
        let url = "https://github.com/DankDown10256/arcus/releases/download/v1.5.0/Arcus-Setup.exe";
        let release = newer_for(&answer("v1.5.0", url), version("1.4.1"), NAME).unwrap();
        assert_eq!(release.version, version("1.5.0"));
        assert_eq!(release.package.unwrap().sha256, SHA256);
        assert_eq!(newer_for(&answer("v1.5.0", url), version("1.5.0"), NAME), None);
        assert_eq!(newer_for(&answer("v1.5.0", url), version("1.6.0"), NAME), None);
        assert_eq!(newer_for(b"not json", version("1.4.1"), NAME), None);
    }

    #[test]
    fn a_file_from_elsewhere_or_for_another_system_isnt_taken() {
        for url in [
            "https://example.com/Arcus-Setup.exe",
            "https://github.com/someone/arcus/releases/download/v1.5.0/Arcus-Setup.exe",
            "https://github.com/DankDown10256/arcus-other/releases/download/v1.5.0/Arcus-Setup.exe",
            "http://github.com/DankDown10256/arcus/releases/download/v1.5.0/Arcus-Setup.exe",
        ] {
            assert_eq!(newer_for(&answer("v1.5.0", url), version("1.4.1"), NAME).unwrap().package, None, "{url}");
        }
        let lowercase = "https://github.com/dankdown10256/arcus/releases/download/v1.5.0/Arcus-Setup.exe";
        assert!(newer_for(&answer("v1.5.0", lowercase), version("1.4.1"), NAME).unwrap().package.is_some());
        let other = newer_for(&answer("v1.5.0", lowercase), version("1.4.1"), "arcus-linux-riscv64.tar.xz").unwrap();
        assert_eq!(other.package, None);
    }

    #[test]
    fn a_download_is_kept_only_when_it_is_the_right_file() {
        let folder = Folder::new();
        let (new, wanted) = (version("1.5.0"), package(b"arcus"));
        let mut incoming = Incoming::create(&folder.0, new, wanted.clone()).unwrap();
        assert_eq!(incoming.add(b"ar"), Ok(40));
        assert_eq!(incoming.add(b"cus"), Ok(100));
        let path = incoming.finish().unwrap();
        assert_eq!(kept(&folder.0, new, &wanted), Some(path.clone()));
        fs::write(path, "other").unwrap();
        assert_eq!(kept(&folder.0, new, &wanted), None);

        let mut wrong = Incoming::create(&folder.0, new, wanted.clone()).unwrap();
        wrong.add(b"curas").unwrap();
        assert_eq!(wrong.finish(), Err(Failure::Damaged));
        let mut short = Incoming::create(&folder.0, new, wanted.clone()).unwrap();
        short.add(b"arc").unwrap();
        assert_eq!(short.finish(), Err(Failure::Damaged));
        let mut long = Incoming::create(&folder.0, new, wanted).unwrap();
        assert_eq!(long.add(b"arcus!"), Err(Failure::Damaged));
    }

    #[test]
    fn only_the_packages_that_were_installed_are_forgotten() {
        let folder = Folder::new();
        for name in ["1.4.0", "1.5.0", "1.6.0", "mine"] {
            fs::create_dir_all(folder.0.join("updates").join(name)).unwrap();
        }
        forget_packages(&folder.0, version("1.5.0"));
        let left = |name: &str| folder.0.join("updates").join(name).exists();
        assert_eq!(["1.4.0", "1.5.0", "1.6.0", "mine"].map(left), [false, false, true, true]);
    }

    #[cfg(not(windows))]
    #[test]
    fn the_new_folder_takes_the_place_of_the_old_one() {
        let folder = Folder::new();
        let installed = Installed(folder.0.join("arcus"));
        let new = installed.staging().join("arcus");
        fs::create_dir_all(&installed.0).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(installed.0.join("gone-since"), "").unwrap();
        fs::write(new.join(PROGRAM), "new").unwrap();

        assert_eq!(installed.replace().unwrap(), folder.0.join("arcus/arcus"));
        assert!(!installed.0.join("gone-since").exists());
        installed.put_back().unwrap();
        assert!(installed.0.join("gone-since").exists());
        installed.replace().unwrap();
        installed.forget_old();
        assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 1);
        assert_eq!(fs::read_to_string(installed.0.join(PROGRAM)).unwrap(), "new");
    }

    #[cfg(not(windows))]
    #[test]
    fn the_menu_entry_keeps_how_it_starts_arcus() {
        let folder = Folder::new();
        let (app, data) = (folder.0.join("arcus"), folder.0.join("share"));
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(data.join("applications")).unwrap();
        fs::write(app.join("arcus.desktop"), "[Desktop Entry]\nExec=arcus %U\nIcon=arcus\n").unwrap();
        fs::write(app.join("arcus.svg"), "<svg/>").unwrap();
        let entry = data.join("applications/arcus.desktop");

        fs::write(&entry, "[Desktop Entry]\nExec=/usr/bin/arcus %U\nIcon=old\n").unwrap();
        refresh_menu(&app, &data).unwrap();
        assert!(fs::read_to_string(&entry).unwrap().contains("Icon=old"));

        let program = app.join(PROGRAM).display().to_string();
        for exec in [format!("Exec={program} --a-switch %U"), format!("Exec=\"{program}\" --a-switch %U")] {
            fs::write(&entry, format!("[Desktop Entry]\n{exec}\nIcon=old\n")).unwrap();
            refresh_menu(&app, &data).unwrap();
            assert_eq!(fs::read_to_string(&entry).unwrap(), format!("[Desktop Entry]\nExec={program} --a-switch %U\nIcon=arcus\n"));
        }
        assert!(data.join("icons/hicolor/scalable/apps/arcus.svg").exists());
    }
}
