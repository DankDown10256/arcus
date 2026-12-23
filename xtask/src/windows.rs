//! Where Arcus goes on Windows: `%LOCALAPPDATA%\Programs\Arcus`, with a shortcut in the Start menu.

use std::{
    fs::{self, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{Result, create_parent};

pub const PROGRAM: &str = "arcus.exe";
pub const LIBRARY: &str = "libcef.dll";

/// The paths go through the environment, so nothing in them can be read as PowerShell.
const MAKE_SHORTCUT: &str = "\
$ErrorActionPreference = 'Stop'
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($env:ARCUS_SHORTCUT)
$shortcut.TargetPath = $env:ARCUS_PROGRAM
$shortcut.Description = 'Browse the web from a sidebar of spaces'
$shortcut.Save()";

pub fn app_folder() -> Result<PathBuf> {
    Ok(dirs::data_local_dir().ok_or("can't tell where the local data folder is")?.join(r"Programs\Arcus"))
}

/// Windows doesn't let anyone write to a program that runs.
pub fn is_running(app: &Path) -> Result<bool> {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    match OpenOptions::new().write(true).open(app.join(PROGRAM)) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) if matches!(error.raw_os_error(), Some(ACCESS_DENIED | SHARING_VIOLATION)) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

pub fn is_library(name: &str) -> bool {
    name.ends_with(".dll")
}

/// Chromium's symbols are in files of their own here.
pub fn shrink(_: &Path) {}

/// What makes the installed program easy to start.
pub struct Shortcuts {
    program: PathBuf,
    start_menu: PathBuf,
}

impl Shortcuts {
    pub fn find(program: PathBuf) -> Result<Self> {
        let data = dirs::data_dir().ok_or("can't tell where the data folder is")?;
        Ok(Shortcuts { program, start_menu: data.join(r"Microsoft\Windows\Start Menu\Programs\Arcus.lnk") })
    }

    /// Nothing can stop `add` that is known before the build.
    pub fn check(&self, _: &Path) -> Result {
        Ok(())
    }

    pub fn add(&self, _: &Path) -> Result {
        create_parent(&self.start_menu)?;
        let made = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", MAKE_SHORTCUT])
            .env("ARCUS_SHORTCUT", &self.start_menu)
            .env("ARCUS_PROGRAM", &self.program)
            .status()
            .is_ok_and(|status| status.success());
        if made {
            println!("Arcus is installed. It is in the Start menu.");
        } else {
            println!("Arcus is installed, but the Start menu shortcut couldn't be made.");
        }
        println!("From a terminal: {}", self.program.display());
        Ok(())
    }

    pub fn remove(&self) -> Result {
        if self.start_menu.exists() {
            fs::remove_file(&self.start_menu)?;
        }
        // What "Make Default" in the settings adds. It fails on what isn't there, which is fine.
        for key in [
            &[r"HKCU\Software\RegisteredApplications", "/v", "Arcus"][..],
            &[r"HKCU\Software\Clients\StartMenuInternet\Arcus"],
            &[r"HKCU\Software\Classes\ArcusHTML"],
        ] {
            let _ = Command::new("reg").arg("delete").args(key).arg("/f").output();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::is_needed;

    #[test]
    fn only_what_arcus_runs_on_is_copied() {
        for name in ["arcus.exe", "arcus.dll", "libcef.dll", "chrome_elf.dll", "resources.pak", "icudtl.dat", "v8_context_snapshot.bin", "vk_swiftshader_icd.json"] {
            assert!(is_needed(name), "{name}");
        }
        for name in ["arcus.d", "arcus.pdb", "bootstrap.exe", "libcef.lib", ".cargo-lock", "CREDITS.html", "archive.json", "xtask.exe"] {
            assert!(!is_needed(name), "{name}");
        }
    }
}
