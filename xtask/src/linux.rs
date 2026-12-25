//! Where Arcus goes on Linux: `~/.local`, with a command and an entry in the applications menu.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{Result, build, copy_app, create_parent, remove_folder};

pub const PROGRAM: &str = "arcus";
pub const LIBRARY: &str = "libcef.so";

pub fn app_folder() -> Result<PathBuf> {
    Ok(dirs::home_dir().ok_or("can't tell where the home folder is")?.join(".local/lib/arcus"))
}

pub fn is_running(app: &Path) -> Result<bool> {
    Ok(fs::read_dir("/proc")?.flatten().any(|process| fs::read_link(process.path().join("exe")).is_ok_and(|program| program.starts_with(app))))
}

pub fn is_library(name: &str) -> bool {
    name.ends_with(".so") || name.contains(".so.")
}

/// Chromium's library comes with symbols that make it over a gigabyte. It works with them too.
pub fn shrink(app: &Path) {
    let library = app.join(LIBRARY);
    let stripped = Command::new("strip").arg("--strip-unneeded").arg(&library).status().is_ok_and(|status| status.success());
    if !stripped {
        eprintln!("couldn't strip {}, so it takes more room than it needs", library.display());
    }
}

/// Makes the archive for people who don't build Arcus. It holds one folder, `arcus`, that runs from anywhere.
pub fn make_archive(root: &Path) -> Result {
    let built = build(root)?;
    let staging = root.join("target/archive");
    let app = staging.join("arcus");
    remove_folder(&staging)?;
    copy_app(&built, &app)?;
    shrink(&app);
    fs::copy(built.join("CREDITS.html"), app.join("CREDITS.html"))?;
    fs::copy(root.join("LICENSE"), app.join("LICENSE"))?;
    fs::copy(root.join("data/arcus.desktop"), app.join("arcus.desktop"))?;
    fs::copy(root.join("data/arcus.svg"), app.join("arcus.svg"))?;

    let archive = root.join(format!("target/arcus-linux-{}.tar.xz", env::consts::ARCH));
    println!("Packing {}", archive.display());
    let packed = Command::new("tar")
        // On every core. The files belong to whoever unpacks them, not to this user's number.
        .env("XZ_OPT", "-T0")
        .args(["--create", "--xz", "--owner=0", "--group=0", "--numeric-owner", "--file"])
        .arg(&archive)
        .arg("--directory")
        .arg(&staging)
        .arg("arcus")
        .status()?;
    if !packed.success() {
        return Err("tar couldn't make the archive".into());
    }
    remove_folder(&staging)?;
    println!("The archive is ready: {}", archive.display());
    Ok(())
}

/// What makes the installed program easy to start.
pub struct Shortcuts {
    program: PathBuf,
    /// The link that makes `arcus` a command.
    command: PathBuf,
    desktop_entry: PathBuf,
    /// Where the desktop looks for the icon that the entry names.
    icon: PathBuf,
}

impl Shortcuts {
    pub fn find(program: PathBuf) -> Result<Self> {
        let home = dirs::home_dir().ok_or("can't tell where the home folder is")?;
        let data = dirs::data_dir().ok_or("can't tell where the data folder is")?;
        Ok(Shortcuts {
            program,
            command: dirs::executable_dir().unwrap_or_else(|| home.join(".local/bin")).join("arcus"),
            desktop_entry: data.join("applications/arcus.desktop"),
            icon: data.join("icons/hicolor/scalable/apps/arcus.svg"),
        })
    }

    fn command_is_ours(&self) -> bool {
        fs::read_link(&self.command).is_ok_and(|target| target == self.program)
    }

    /// Finds what would stop `add`, before the build.
    pub fn check(&self, root: &Path) -> Result {
        if fs::symlink_metadata(&self.command).is_ok() && !self.command_is_ours() {
            return Err(format!("{} is already there and isn't from this install. Move it away first.", self.command.display()).into());
        }
        self.entry(root).map(|_| ())
    }

    fn entry(&self, root: &Path) -> Result<String> {
        let template = fs::read_to_string(root.join("data/arcus.desktop"))?;
        Ok(desktop_entry(&template, &self.program).ok_or("data/arcus.desktop has no line Exec=arcus")?)
    }

    pub fn add(&self, root: &Path) -> Result {
        if !self.command_is_ours() {
            create_parent(&self.command)?;
            std::os::unix::fs::symlink(&self.program, &self.command)?;
        }
        create_parent(&self.icon)?;
        fs::copy(root.join("data/arcus.svg"), &self.icon)?;
        create_parent(&self.desktop_entry)?;
        fs::write(&self.desktop_entry, self.entry(root)?)?;
        self.refresh_applications();

        println!("Arcus is installed. It is in the applications menu.");
        let on_path = env::var_os("PATH").is_some_and(|path| env::split_paths(&path).any(|folder| Some(folder.as_path()) == self.command.parent()));
        if on_path {
            println!("From a terminal: arcus");
        } else {
            println!("From a terminal: {}", self.command.display());
        }
        Ok(())
    }

    pub fn remove(&self) -> Result {
        if self.command_is_ours() {
            fs::remove_file(&self.command)?;
        }
        if self.icon.exists() {
            fs::remove_file(&self.icon)?;
        }
        if self.desktop_entry.exists() {
            fs::remove_file(&self.desktop_entry)?;
            self.refresh_applications();
        }
        Ok(())
    }

    /// Lets the desktop know which links Arcus opens. Not every system has the tool, or needs it.
    fn refresh_applications(&self) {
        if let Some(folder) = self.desktop_entry.parent() {
            let _ = Command::new("update-desktop-database").arg(folder).status();
        }
    }
}

/// The menu may not have the same PATH as a terminal, so the entry names the program in full. The quotes are only for a
/// path that needs them: xdg-utils can't read them, and Arcus couldn't be the default browser.
fn desktop_entry(template: &str, program: &Path) -> Option<String> {
    let line = "\nExec=arcus ";
    let program = program.display().to_string();
    let is_plain = program.chars().all(|letter| letter.is_alphanumeric() || "/._-+".contains(letter));
    let program = if is_plain { program } else { format!("\"{program}\"") };
    template.contains(line).then(|| template.replace(line, &format!("\nExec={program} ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::is_needed;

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
        let entry = |program| desktop_entry(include_str!("../../data/arcus.desktop"), Path::new(program)).unwrap();
        assert!(entry("/home/me/.local/lib/arcus/arcus").contains("\nExec=/home/me/.local/lib/arcus/arcus %U\n"));
        assert!(entry("/home/my folder/arcus").contains("\nExec=\"/home/my folder/arcus\" %U\n"));
        assert!(desktop_entry("[Desktop Entry]\n", Path::new("/arcus")).is_none());
    }
}
