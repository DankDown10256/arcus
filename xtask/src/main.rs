//! `cargo xtask install` builds Arcus and installs it for this user. `cargo xtask uninstall` takes it away.
//! `cargo xtask linux archive` and `cargo xtask windows installer` make the files of a release, from Linux.

use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

#[cfg(target_os = "linux")]
mod android;
mod chromium;
mod icon;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
compile_error!("this only knows how to install on Linux and Windows");
#[cfg(target_os = "linux")]
mod windows_installer;
mod windows_program;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "\
cargo xtask install             Build Arcus, downloading Chromium if needed, and install it for this user
cargo xtask uninstall           Remove it. Tabs and settings stay
cargo xtask chromium            Only download Chromium, for cargo run
cargo xtask linux archive       On Linux, make target/arcus-linux-<arch>.tar.xz, which runs without installing
cargo xtask windows installer   From Linux, make target/Arcus-Setup.exe, which installs Arcus on Windows
cargo xtask android apk         From Linux, make target/arcus-android-arm64.apk, for a phone
cargo xtask android emulator    The same for Android's emulator, target/arcus-android-x86_64.apk";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["install"] => install(),
        ["uninstall"] => uninstall(),
        ["chromium"] => chromium::prepare(chromium::native_target()).map(|folder| println!("Chromium is ready. Use CEF_PATH={}", folder.display())),
        ["linux", "archive"] => linux_archive(),
        ["windows", "installer"] => windows_installer(),
        ["android", "apk"] => android_apk(false),
        ["android", "emulator"] => android_apk(true),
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

/// Chromium starts its helpers from these files, so they can't change under it.
fn check_not_running(app: &Path) -> Result {
    if system::is_running(app)? { Err("Arcus is running. Quit it first.".into()) } else { Ok(()) }
}

#[cfg(target_os = "linux")]
fn linux_archive() -> Result {
    system::make_archive(workspace()?)
}

#[cfg(not(target_os = "linux"))]
fn linux_archive() -> Result {
    Err("the Linux archive is made from Linux".into())
}

#[cfg(target_os = "linux")]
fn windows_installer() -> Result {
    windows_installer::make(workspace()?)
}

#[cfg(not(target_os = "linux"))]
fn windows_installer() -> Result {
    Err("the installer is made from Linux. Here, use cargo xtask install.".into())
}

#[cfg(target_os = "linux")]
fn android_apk(for_emulator: bool) -> Result {
    android::make(workspace()?, for_emulator)
}

#[cfg(not(target_os = "linux"))]
fn android_apk(_: bool) -> Result {
    Err("the Android app is made from Linux".into())
}

fn workspace() -> Result<&'static Path> {
    Ok(Path::new(env!("CARGO_MANIFEST_DIR")).parent().ok_or("can't find the workspace")?)
}

fn install() -> Result {
    // The program with Chromium's files, which it looks for next to itself.
    let app = system::app_folder()?;
    let shortcuts = system::Shortcuts::find(app.join(system::PROGRAM))?;
    let root = workspace()?;
    // Before the build, which is long.
    check_not_running(&app)?;
    shortcuts.check(root)?;
    let built = build(root)?;

    // Next to its place, so a copy that fails halfway leaves the installed one alone.
    println!("Copying to {}", app.display());
    let staging = app.with_file_name("arcus.new");
    remove_folder(&staging)?;
    copy_app(&built, &staging)?;
    system::shrink(&staging);
    check_not_running(&app)?;
    remove_folder(&app)?;
    fs::rename(&staging, &app)?;
    shortcuts.add(root)
}

fn uninstall() -> Result {
    let app = system::app_folder()?;
    check_not_running(&app)?;
    system::Shortcuts::find(app.join(system::PROGRAM))?.remove()?;
    remove_folder(&app)?;
    println!("Arcus is removed. Your tabs and settings are still in the data folder (see the README).");
    Ok(())
}

/// Builds the release and returns its folder, where the CEF crate puts Chromium's files as well.
fn build(root: &Path) -> Result<PathBuf> {
    let target = root.join("target");
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(root);
    if cfg!(windows) {
        cargo.args(windows_program::BUILD).arg("--target-dir").arg(&target);
        windows_program::delay_libraries(&mut cargo);
    } else {
        cargo.args(["build", "--release", "--package", "arcus", "--target-dir"]).arg(&target);
    }
    use_chromium(&mut cargo, chromium::native_target())?;
    if !cargo.status()?.success() {
        return Err("the build failed".into());
    }
    let built = target.join("release");
    if cfg!(windows) {
        windows_program::make(&built)?;
    }
    Ok(built)
}

/// Has the build take the Chromium that plays H.264, unless another one is asked for.
fn use_chromium(cargo: &mut Command, target: &str) -> Result {
    match env::var_os("CEF_PATH") {
        Some(path) => println!("Using the Chromium of CEF_PATH: {}", path.display()),
        None => {
            cargo.env("CEF_PATH", chromium::prepare(target)?);
        }
    }
    Ok(())
}

/// Whether Arcus needs this file of the release folder to run. The rest is Cargo's, or for building.
fn is_needed(name: &str) -> bool {
    name == system::PROGRAM
        || matches!(name, "icudtl.dat" | "v8_context_snapshot.bin" | "vk_swiftshader_icd.json")
        || name.ends_with(".pak")
        || system::is_library(name)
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
    for needed in [system::PROGRAM, system::LIBRARY] {
        if !to.join(needed).exists() {
            return Err(format!("the build has no {needed}").into());
        }
    }
    Ok(())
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
