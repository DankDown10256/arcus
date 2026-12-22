//! `cargo xtask install` builds Arcus and puts it in the home folder. `cargo xtask uninstall` takes it away.

use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
cargo xtask install     Build Arcus, downloading Chromium if needed, and install it for this user
cargo xtask uninstall   Remove it. Tabs and settings stay";

fn main() -> ExitCode {
    if !cfg!(target_os = "linux") {
        eprintln!("this only knows how to install on Linux");
        return ExitCode::FAILURE;
    }
    let done = match env::args().nth(1).as_deref() {
        Some("install") => install(),
        Some("uninstall") => uninstall(),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Where the parts of an installed Arcus are.
struct Places {
    /// The program with Chromium's files, which it looks for next to itself.
    app: PathBuf,
    /// The link that makes `arcus` a command.
    command: PathBuf,
    desktop_entry: PathBuf,
}

impl Places {
    fn find() -> Result<Self> {
        let home = dirs::home_dir().ok_or("can't tell where the home folder is")?;
        let data = dirs::data_dir().ok_or("can't tell where the data folder is")?;
        Ok(Places {
            app: home.join(".local/lib/arcus"),
            command: dirs::executable_dir().unwrap_or_else(|| home.join(".local/bin")).join("arcus"),
            desktop_entry: data.join("applications/arcus.desktop"),
        })
    }

    fn program(&self) -> PathBuf {
        self.app.join("arcus")
    }

    fn command_is_ours(&self) -> bool {
        fs::read_link(&self.command).is_ok_and(|target| target == self.program())
    }

    /// Chromium starts its helpers from these files, so they can't change under it.
    fn check_not_running(&self) -> Result {
        let running = fs::read_dir("/proc")?.flatten().any(|process| fs::read_link(process.path().join("exe")).is_ok_and(|program| program.starts_with(&self.app)));
        if running { Err("Arcus is running. Quit it first.".into()) } else { Ok(()) }
    }
}

fn install() -> Result {
    let places = Places::find()?;
    // Before the build, which is long.
    places.check_not_running()?;
    if fs::symlink_metadata(&places.command).is_ok() && !places.command_is_ours() {
        return Err(format!("{} is already there and isn't from this install. Move it away first.", places.command.display()).into());
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().ok_or("can't find the workspace")?;
    let entry = fs::read_to_string(root.join("data/arcus.desktop"))?;
    let entry = desktop_entry(&entry, &places.program()).ok_or("data/arcus.desktop has no line Exec=arcus")?;
    let built = build(root)?;

    // Next to its place, so a copy that fails halfway leaves the installed one alone.
    println!("Copying to {}", places.app.display());
    let staging = places.app.with_file_name("arcus.new");
    remove_folder(&staging)?;
    copy_app(&built, &staging)?;
    strip(&staging.join("libcef.so"));
    places.check_not_running()?;
    remove_folder(&places.app)?;
    fs::rename(&staging, &places.app)?;

    if !places.command_is_ours() {
        create_parent(&places.command)?;
        link(&places.program(), &places.command)?;
    }
    create_parent(&places.desktop_entry)?;
    fs::write(&places.desktop_entry, entry)?;
    refresh_applications(&places);

    println!("Arcus is installed. It is in the applications menu.");
    let on_path = env::var_os("PATH").is_some_and(|path| env::split_paths(&path).any(|folder| Some(folder.as_path()) == places.command.parent()));
    if on_path {
        println!("From a terminal: arcus");
    } else {
        println!("From a terminal: {}", places.command.display());
    }
    Ok(())
}

fn uninstall() -> Result {
    let places = Places::find()?;
    places.check_not_running()?;
    if places.command_is_ours() {
        fs::remove_file(&places.command)?;
    }
    if places.desktop_entry.exists() {
        fs::remove_file(&places.desktop_entry)?;
        refresh_applications(&places);
    }
    remove_folder(&places.app)?;
    println!("Arcus is removed. Your tabs and settings are still in the data folder (see the README).");
    Ok(())
}

/// Builds the release and returns its folder, where the CEF crate puts Chromium's files as well.
fn build(root: &Path) -> Result<PathBuf> {
    let target = root.join("target");
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(root).args(["build", "--release", "--package", "arcus", "--target-dir"]).arg(&target);
    if env::var_os("CEF_PATH").is_none() {
        // Outside `target`, so that cleaning it doesn't mean downloading Chromium again.
        let chromium = dirs::data_dir().ok_or("can't tell where the data folder is")?.join("cef");
        println!("Chromium is kept in {}. The first time, it has to be downloaded.", chromium.display());
        cargo.env("CEF_PATH", chromium);
    }
    if !cargo.status()?.success() {
        return Err("the build failed".into());
    }
    Ok(target.join("release"))
}

/// Whether Arcus needs this file of the release folder to run. The rest is Cargo's, or for building.
fn is_needed(name: &str) -> bool {
    matches!(name, "arcus" | "icudtl.dat" | "v8_context_snapshot.bin" | "vk_swiftshader_icd.json") || name.ends_with(".pak") || name.ends_with(".so") || name.contains(".so.")
}

fn copy_app(built: &Path, to: &Path) -> Result {
    fs::create_dir_all(to)?;
    for file in fs::read_dir(built)? {
        let file = file?;
        if file.file_type()?.is_file() && file.file_name().to_str().is_some_and(is_needed) {
            fs::copy(file.path(), to.join(file.file_name()))?;
        }
    }
    let locales = to.join("locales");
    fs::create_dir_all(&locales)?;
    for file in fs::read_dir(built.join("locales"))? {
        let file = file?;
        fs::copy(file.path(), locales.join(file.file_name()))?;
    }
    for needed in ["arcus", "libcef.so"] {
        if !to.join(needed).exists() {
            return Err(format!("the build has no {needed}").into());
        }
    }
    Ok(())
}

/// Chromium's library comes with symbols that make it over a gigabyte. It works with them too.
fn strip(library: &Path) {
    let stripped = Command::new("strip").arg("--strip-unneeded").arg(library).status().is_ok_and(|status| status.success());
    if !stripped {
        eprintln!("couldn't strip {}, so it takes more room than it needs", library.display());
    }
}

/// The menu may not have the same PATH as a terminal, so the entry names the program in full.
fn desktop_entry(template: &str, program: &Path) -> Option<String> {
    let line = "\nExec=arcus ";
    template.contains(line).then(|| template.replace(line, &format!("\nExec=\"{}\" ", program.display())))
}

/// Lets the desktop know which links Arcus opens. Not every system has the tool, or needs it.
fn refresh_applications(places: &Places) {
    if let Some(folder) = places.desktop_entry.parent() {
        let _ = Command::new("update-desktop-database").arg(folder).status();
    }
}

fn create_parent(path: &Path) -> Result {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn remove_folder(folder: &Path) -> Result {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    Ok(())
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> Result {
    Ok(std::os::unix::fs::symlink(target, at)?)
}

#[cfg(not(unix))]
fn link(_: &Path, _: &Path) -> Result {
    Err("links are only made on Linux".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_arcus_runs_on_is_copied() {
        for name in ["arcus", "libcef.so", "libvulkan.so.1", "resources.pak", "icudtl.dat", "v8_context_snapshot.bin", "vk_swiftshader_icd.json"] {
            assert!(is_needed(name), "{name}");
        }
        for name in ["arcus.d", ".cargo-lock", "CREDITS.html", "CMakeLists.txt", "archive.json", "xtask"] {
            assert!(!is_needed(name), "{name}");
        }
    }

    #[test]
    fn the_menu_entry_names_the_installed_program() {
        let entry = desktop_entry(include_str!("../../data/arcus.desktop"), Path::new("/home/me/.local/lib/arcus/arcus")).unwrap();
        assert!(entry.contains("\nExec=\"/home/me/.local/lib/arcus/arcus\" %U\n"));
        assert!(desktop_entry("[Desktop Entry]\n", Path::new("/arcus")).is_none());
    }
}
