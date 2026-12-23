//! `cargo xtask windows installer` makes `Arcus-Setup.exe` from Linux: one file to hand to someone on Windows.
//!
//! cargo-xwin builds Arcus. Two tools that only exist for Windows run in Wine: Microsoft's shader compiler, which
//! GPUI needs, and NSIS, which makes the installer.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::{Result, icon, remove_folder, use_chromium, windows_program};

const TARGET: &str = "x86_64-pc-windows-msvc";

/// Programs that have to be there already, and what to install for them.
const TOOLS: [(&str, &str); 10] = [
    ("cargo-xwin", "cargo install cargo-xwin"),
    ("clang-cl", "the clang package"),
    ("lld-link", "the lld package"),
    ("llvm-lib", "the llvm package"),
    ("cmake", "the cmake package"),
    ("ninja", "the ninja package"),
    ("wine", "the wine package"),
    ("curl", "the curl package"),
    ("unzip", "the unzip package"),
    ("sha256sum", "the coreutils package"),
];

struct Download {
    url: &'static str,
    sha256: &'static str,
}

/// Has the shader compiler, `fxc.exe`. The smaller SDK.BuildTools package doesn't.
const WINDOWS_SDK: Download = Download {
    url: "https://api.nuget.org/v3-flatcontainer/microsoft.windows.sdk.cpp/10.0.28000.3231/microsoft.windows.sdk.cpp.10.0.28000.3231.nupkg",
    sha256: "bd4d044d4ebde9841fcb89572f803ecf617f13740c433a87a5c1bab6e275fece",
};
const NSIS: Download = Download {
    url: "https://downloads.sourceforge.net/project/nsis/NSIS%203/3.11/nsis-3.11.zip",
    sha256: "c7d27f780ddb6cffb4730138cd1591e841f4b7edb155856901cdf5f214394fa1",
};

/// The crate with GPUI's shaders. Its build script takes them compiled, from `GPUI_SHADERS_DIR`.
const SHADER_CRATE: &str = "gpui_renderer_d3d11";
/// From that crate's build script. If a new version adds one, its build fails and names the missing file.
const SHADERS: [&str; 8] =
    ["quad", "opaque_quad", "shadow", "path_tile", "underline", "monochrome_sprite", "subpixel_sprite", "polychrome_sprite"];
/// How a stage is called in the shaders' functions, and in the compiler's profiles and the file names.
const STAGES: [(&str, &str); 2] = [("vertex", "vs"), ("fragment", "ps")];

pub fn make(root: &Path) -> Result {
    check_tools()?;
    let cache = dirs::cache_dir().ok_or("can't tell where the cache folder is")?.join("arcus-win");
    fs::create_dir_all(&cache)?;

    let shaders = compile_shaders(root, &cache)?;
    let built = build(root, &shaders)?;

    let nsis = cache.join("nsis");
    unpack(&NSIS, &[], &nsis)?;
    let icon = root.join("target/arcus.ico");
    fs::write(&icon, icon::ico())?;
    let setup = root.join("target/Arcus-Setup.exe");
    println!("Packing {}. This takes a few minutes.", setup.display());
    let packed = wine(&cache, &nsis.join("nsis-3.11/makensis.exe"))
        .args(["/V2", "/INPUTCHARSET", "UTF8"])
        .arg(format!("/DVERSION={}", env!("CARGO_PKG_VERSION")))
        .arg(format!("/DBUILD={}", windows_path(&built)))
        .arg(format!("/DICON={}", windows_path(&icon)))
        .arg(format!("/DOUTPUT={}", windows_path(&setup)))
        .arg(windows_path(&root.join("data/arcus.nsi")))
        .status()?;
    if !packed.success() {
        return Err("NSIS couldn't make the installer".into());
    }
    println!("The installer is ready: {}", setup.display());
    println!("It isn't signed, so Windows warns about it: \"More info\", then \"Run anyway\".");
    Ok(())
}

/// Finds everything that is missing at once, before the long steps.
fn check_tools() -> Result {
    let path = env::var_os("PATH").unwrap_or_default();
    let mut missing: Vec<String> = TOOLS
        .iter()
        .filter(|(tool, _)| !env::split_paths(&path).any(|folder| folder.join(tool).is_file()))
        .map(|(tool, from)| format!("  {tool}: {from}"))
        .collect();
    let libraries = Command::new("rustc").args(["--print", "target-libdir", "--target", TARGET]).output()?;
    if !Path::new(String::from_utf8_lossy(&libraries.stdout).trim()).is_dir() {
        missing.push(format!("  Rust for Windows: rustup target add {TARGET}"));
    }
    if missing.is_empty() { Ok(()) } else { Err(format!("some tools are missing:\n{}", missing.join("\n")).into()) }
}

fn cargo(root: &Path) -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(root);
    cargo
}

fn build(root: &Path, shaders: &Path) -> Result<PathBuf> {
    let target = root.join("target");
    let mut cargo = cargo(root);
    cargo.arg("xwin").args(windows_program::BUILD).args(["--target", TARGET, "--target-dir"]).arg(&target);
    windows_program::delay_libraries(&mut cargo);
    // With Microsoft's C runtime inside, since a new Windows doesn't come with it.
    cargo.env("RUSTFLAGS", "-C target-feature=+crt-static").env("GPUI_SHADERS_DIR", shaders);
    use_chromium(&mut cargo, TARGET)?;
    if !cargo.status()?.success() {
        return Err("the Windows build failed".into());
    }
    let built = target.join(TARGET).join("release");
    windows_program::make(&built)?;
    Ok(built)
}

/// Returns the folder of the compiled shaders, made once for each version of GPUI.
fn compile_shaders(root: &Path, cache: &Path) -> Result<PathBuf> {
    let lock = fs::read_to_string(root.join("Cargo.lock"))?;
    let version = locked_version(&lock, SHADER_CRATE).ok_or("Cargo.lock has no gpui_renderer_d3d11")?;
    let shaders = cache.join(format!("shaders-{version}"));
    if shaders.exists() {
        return Ok(shaders);
    }

    if !cargo(root).args(["fetch", "--locked", "--target", TARGET]).status()?.success() {
        return Err("couldn't download the crates".into());
    }
    let source = crate_folder(&format!("{SHADER_CRATE}-{version}"))?.join("src/shaders.hlsl");
    let fxc = cache.join("fxc");
    unpack(&WINDOWS_SDK, &["c/bin/*/x64/fxc.exe", "c/bin/*/x64/d3dcompiler_47.dll"], &fxc)?;

    println!("Compiling GPUI's shaders");
    // Under its name only once complete, so that a run that stops halfway starts again.
    let staging = cache.join("shaders.new");
    remove_folder(&staging)?;
    fs::create_dir_all(&staging)?;
    fs::copy(source, staging.join("shaders.hlsl"))?;
    for shader in SHADERS {
        for (stage, short) in STAGES {
            let output = format!("{shader}_{short}.cso");
            let compiled = wine(cache, &fxc.join("fxc.exe"))
                .current_dir(&staging)
                .args(["/nologo", "/T", &format!("{short}_4_1"), "/E", &format!("{shader}_{stage}"), "/O3", "/Fo", &output, "shaders.hlsl"])
                .stdout(Stdio::null())
                .status()?;
            if !compiled.success() || !staging.join(&output).exists() {
                return Err(format!("couldn't compile the shader {shader}_{stage}").into());
            }
        }
    }
    fs::rename(&staging, &shaders)?;
    Ok(shaders)
}

fn locked_version<'a>(lock: &'a str, name: &str) -> Option<&'a str> {
    let package = lock.split("[[package]]").find(|package| package.lines().any(|line| line == format!("name = \"{name}\"")))?;
    package.lines().find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
}

/// Where Cargo unpacked a crate from the registry.
fn crate_folder(name: &str) -> Result<PathBuf> {
    let home = match env::var_os("CARGO_HOME") {
        Some(home) => PathBuf::from(home),
        None => dirs::home_dir().ok_or("can't tell where the home folder is")?.join(".cargo"),
    };
    fs::read_dir(home.join("registry/src"))?
        .flatten()
        .map(|registry| registry.path().join(name))
        .find(|folder| folder.is_dir())
        .ok_or_else(|| format!("can't find the source of {name}").into())
}

/// Downloads an archive and unpacks it to `folder`, unless that was done before. With `files`, only takes those, and
/// without their folders.
fn unpack(download: &Download, files: &[&str], folder: &Path) -> Result {
    if folder.exists() {
        return Ok(());
    }
    println!("Downloading {}", download.url);
    let archive = folder.with_extension("zip");
    let fetched = Command::new("curl").args(["--fail", "--location", "--progress-bar", "--output"]).arg(&archive).arg(download.url).status()?;
    if !fetched.success() {
        return Err(format!("couldn't download {}", download.url).into());
    }
    let sum = Command::new("sha256sum").arg(&archive).output()?;
    if !String::from_utf8_lossy(&sum.stdout).starts_with(download.sha256) {
        fs::remove_file(&archive)?;
        return Err(format!("{} isn't the file that was expected", download.url).into());
    }

    let staging = folder.with_extension("new");
    remove_folder(&staging)?;
    let mut unzip = Command::new("unzip");
    unzip.arg("-q");
    if !files.is_empty() {
        unzip.arg("-j");
    }
    if !unzip.arg(&archive).args(files).arg("-d").arg(&staging).status()?.success() {
        return Err(format!("couldn't unpack {}", archive.display()).into());
    }
    fs::rename(&staging, folder)?;
    fs::remove_file(&archive)?;
    Ok(())
}

/// Runs a Windows program in a Wine folder of its own, away from the user's.
fn wine(cache: &Path, program: &Path) -> Command {
    let mut wine = Command::new("wine");
    wine.arg(program)
        .env("WINEPREFIX", cache.join("wine"))
        .env("WINEDEBUG", "-all")
        // Microsoft's shader compiler and not Wine's. The empty ones keep Wine from offering to install Mono and Gecko.
        .env("WINEDLLOVERRIDES", "d3dcompiler_47=n;mscoree=;mshtml=");
    wine
}

/// Wine shows the whole disk as `Z:`.
fn windows_path(path: &Path) -> String {
    format!("Z:{}", path.display()).replace('/', "\\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_comes_from_the_right_package() {
        let lock = "version = 4\n\n[[package]]\nname = \"gpui\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"gpui_renderer_d3d11\"\nversion = \"0.3.0\"\n";
        assert_eq!(locked_version(lock, "gpui_renderer_d3d11"), Some("0.3.0"));
        assert_eq!(locked_version(lock, "gpui_renderer"), None);
    }

    #[test]
    fn wine_finds_linux_paths() {
        assert_eq!(windows_path(Path::new("/home/me/arcus/data/arcus.nsi")), r"Z:\home\me\arcus\data\arcus.nsi");
    }
}
