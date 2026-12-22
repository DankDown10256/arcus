//! The Chromium that Arcus is built with. CEF's official builds can't play H.264 and AAC, which is most of the video
//! on the web, X's included. These are Devolutions' builds of the same version, with them.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{Result, remove_folder};

/// The version the `cef` crate is made for. It looks for Chromium in a folder of that name.
const VERSION: &str = "158.0.7";
const FULL_VERSION: &str = "158.0.7+g8900448+chromium-158.0.8127.108";
const RELEASE: &str = "https://github.com/Devolutions/cef-distro/releases/download/v158.0.7-6";
/// Says which archive a folder was made from, so that another one replaces it.
const MARK: &str = "arcus-archive.txt";

struct Build {
    target: &'static str,
    archive: &'static str,
    sha256: &'static str,
    /// CEF's name for the system, and the folder the crate wants.
    platform: &'static str,
    folder: &'static str,
}

/// To move to another version, check where the new files come from before changing their sums:
/// `gh attestation verify <file> -R Devolutions/cef-distro`.
const BUILDS: [Build; 2] = [
    Build {
        target: "x86_64-unknown-linux-gnu",
        archive: "cef-158.0.7-linux-x64.tar.xz",
        sha256: "9e7bd3e16b26edf9df49c2e0c856fd3235015985c768a8e67cc43a7a0e405f09",
        platform: "linux64",
        folder: "cef_linux_x86_64",
    },
    Build {
        target: "x86_64-pc-windows-msvc",
        archive: "cef-158.0.7-windows-x64.tar.xz",
        sha256: "ca84419feecfe77e0b42c46ff8a92dd6b0ae836c4e956b95c54b41849ffa4e8c",
        platform: "windows64",
        folder: "cef_windows_x86_64",
    },
];

/// The target of a build for this computer.
pub fn native_target() -> &'static str {
    match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => "x86_64-unknown-linux-gnu",
        ("windows", "x86_64") => "x86_64-pc-windows-msvc",
        _ => "another",
    }
}

/// Has Chromium for `target`, downloading it if needed, and returns the folder for `CEF_PATH`. It is outside `target`,
/// so that cleaning it doesn't mean downloading Chromium again.
pub fn prepare(target: &str) -> Result<PathBuf> {
    let data = dirs::data_local_dir().ok_or("can't tell where the data folder is")?;
    let Some(build) = BUILDS.iter().find(|build| build.target == target) else {
        println!("No Chromium with H.264 is known for this system, so CEF's own is used: many videos won't play.");
        return Ok(data.join("cef"));
    };
    // Not in `cef`, where the crate and other programs put the official builds.
    let root = data.join("cef-codecs");
    let versioned = root.join(VERSION);
    let folder = versioned.join(build.folder);
    if fs::read_to_string(folder.join(MARK)).is_ok_and(|mark| mark == build.sha256) {
        return Ok(root);
    }

    println!("Chromium is kept in {}. It has to be downloaded first.", root.display());
    fs::create_dir_all(&versioned)?;
    let archive = versioned.join(build.archive);
    download(build, &archive)?;

    println!("Unpacking {}", build.archive);
    let staging = versioned.join(format!("{}.new", build.folder));
    remove_folder(&staging)?;
    fs::create_dir_all(&staging)?;
    if !Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(&staging).status()?.success() {
        return Err(format!("tar couldn't unpack {}", archive.display()).into());
    }
    let unpacked = staging.join(format!("cef_binary_{FULL_VERSION}_{}_minimal", build.platform));
    arrange(&unpacked)?;
    fs::write(unpacked.join("archive.json"), description(build))?;
    fs::write(unpacked.join(MARK), build.sha256)?;

    // Under its name only once complete, so that a run that stops halfway starts again.
    remove_folder(&folder)?;
    fs::rename(&unpacked, &folder)?;
    remove_folder(&staging)?;
    fs::remove_file(&archive)?;
    Ok(root)
}

fn download(build: &Build, to: &Path) -> Result {
    let url = format!("{RELEASE}/{}", build.archive);
    println!("Downloading {url}");
    let fetched = Command::new("curl").args(["--fail", "--location", "--progress-bar", "--output"]).arg(to).arg(&url).status()?;
    if !fetched.success() {
        return Err(format!("couldn't download {url}").into());
    }
    let sum = if cfg!(windows) {
        Command::new("certutil").arg("-hashfile").arg(to).arg("SHA256").output()?
    } else {
        Command::new("sha256sum").arg(to).output()?
    };
    let is_expected = String::from_utf8_lossy(&sum.stdout).split_whitespace().any(|word| word.eq_ignore_ascii_case(build.sha256));
    if !is_expected {
        fs::remove_file(to)?;
        return Err(format!("{url} isn't the file that was expected").into());
    }
    Ok(())
}

/// CEF's archives have the library and its resources in two folders. The crate wants all of it at the top.
fn arrange(unpacked: &Path) -> Result {
    for part in ["Release", "Resources"] {
        let part = unpacked.join(part);
        for file in fs::read_dir(&part)? {
            let file = file?;
            fs::rename(file.path(), unpacked.join(file.file_name()))?;
        }
        fs::remove_dir(&part)?;
    }
    Ok(())
}

/// What the crate reads to know the version of a folder. It only checks the sum of what it downloads itself.
fn description(build: &Build) -> String {
    let name = format!("cef_binary_{FULL_VERSION}_{}_minimal.tar.bz2", build.platform);
    format!("{{\n  \"type\": \"minimal\",\n  \"name\": \"{name}\",\n  \"sha1\": \"\"\n}}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With another version, the crate would find nothing here and download a build without the codecs.
    #[test]
    fn it_is_the_version_of_the_crate() {
        let lock = include_str!("../../Cargo.lock");
        let package = lock.split("[[package]]").find(|package| package.contains("name = \"cef-dll-sys\"")).unwrap();
        assert!(package.contains(&format!("+{VERSION}\"")), "{package}");
        assert!(FULL_VERSION.starts_with(&format!("{VERSION}+")));
    }

    #[test]
    fn everything_goes_to_the_top() {
        let folder = env::temp_dir().join(format!("arcus-arrange-{}", std::process::id()));
        fs::create_dir_all(folder.join("Release")).unwrap();
        fs::create_dir_all(folder.join("Resources/locales")).unwrap();
        fs::write(folder.join("Release/libcef.so"), "").unwrap();
        fs::write(folder.join("Resources/locales/fr.pak"), "").unwrap();
        arrange(&folder).unwrap();
        assert!(folder.join("libcef.so").is_file() && folder.join("locales/fr.pak").is_file());
        assert!(!folder.join("Release").exists() && !folder.join("Resources").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
