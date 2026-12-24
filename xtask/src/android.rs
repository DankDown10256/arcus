//! `cargo xtask android apk` makes Arcus for a phone, with Android's own tools and without Gradle: Cargo builds the
//! library, javac and d8 the few classes in Java, and aapt2 the rest.

use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{Result, remove_folder};

/// The oldest Android it runs on, 11, and the one it is made for, 16.
const OLDEST: &str = "30";
const MADE_FOR: &str = "36";
const LIBRARY: &str = "libarcus_android.so";
const KEY_NAME: &str = "arcus";
/// Whoever has the file has the key: it is the file that has to be kept safe.
const KEY_PASSWORD: &str = "pass:arcus-android";

struct Phone {
    target: &'static str,
    /// The folder of its libraries in an APK.
    folder: &'static str,
    file: &'static str,
}

const PHONE: Phone = Phone { target: "aarch64-linux-android", folder: "arm64-v8a", file: "arcus-android-arm64.apk" };
const EMULATOR: Phone = Phone { target: "x86_64-linux-android", folder: "x86_64", file: "arcus-android-x86_64.apk" };

struct Tools {
    java: PathBuf,
    build: PathBuf,
    /// The compilers of the NDK.
    compilers: PathBuf,
    /// What Android's classes look like.
    platform: PathBuf,
}

impl Tools {
    fn find(home: &Path) -> Result<Tools> {
        let java = env::var_os("JAVA_HOME").map_or_else(|| home.join("jdk"), PathBuf::from);
        let sdk = env::var_os("ANDROID_HOME").map_or_else(|| home.join("sdk"), PathBuf::from);
        let tools = Tools {
            java: java.join("bin"),
            build: newest(&sdk.join("build-tools"))?,
            compilers: newest(&sdk.join("ndk"))?.join("toolchains/llvm/prebuilt/linux-x86_64/bin"),
            platform: sdk.join(format!("platforms/android-{MADE_FOR}/android.jar")),
        };
        for needed in [tools.java.join("javac"), tools.build.join("aapt2"), tools.compilers.join("llvm-ar"), tools.platform.clone()] {
            if !needed.exists() {
                return Err(format!("{} is missing. The README says what to install.", needed.display()).into());
            }
        }
        Ok(tools)
    }

    /// One of the programs of the build tools. Some are scripts that need Java.
    fn build_tool(&self, name: &str) -> Command {
        let mut command = Command::new(self.build.join(name));
        if let Some(java) = self.java.parent() {
            command.env("JAVA_HOME", java);
        }
        let path = env::var_os("PATH").unwrap_or_default();
        let folders = [self.java.clone()].into_iter().chain(env::split_paths(&path));
        if let Ok(path) = env::join_paths(folders) {
            command.env("PATH", path);
        }
        command
    }
}

/// The folder with the highest version in its name.
fn newest(folder: &Path) -> Result<PathBuf> {
    let missing = || format!("{} is missing. The README says what to install.", folder.display());
    let version = |path: &PathBuf| -> Vec<u32> {
        path.file_name().and_then(OsStr::to_str).unwrap_or_default().split('.').map(|part| part.parse().unwrap_or(0)).collect()
    };
    let folders = fs::read_dir(folder).map_err(|_| missing())?.filter_map(|entry| Some(entry.ok()?.path()));
    Ok(folders.max_by_key(version).ok_or_else(missing)?)
}

fn run(command: &mut Command) -> Result {
    let name = Path::new(command.get_program()).file_name().unwrap_or_default().to_string_lossy().into_owned();
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(format!("{name} failed").into()),
        Err(error) => Err(format!("{name} can't start: {error}").into()),
    }
}

pub fn make(root: &Path, for_emulator: bool) -> Result {
    let phone = if for_emulator { EMULATOR } else { PHONE };
    let home = dirs::data_dir().ok_or("can't tell where the data folder is")?.join("arcus-android");
    let tools = Tools::find(&home)?;
    let source = root.join("crates/arcus-android");
    let work = root.join("target/android").join(phone.folder);
    remove_folder(&work)?;
    fs::create_dir_all(&work)?;

    let library = build_library(root, &tools, &phone)?;
    let classes = build_classes(&tools, &source, &work)?;
    let package = work.join("package.apk");
    build_package(&tools, &source, &work, &package)?;

    // In a folder, as they will be in the APK.
    let inside = work.join("inside");
    let libraries = inside.join("lib").join(phone.folder);
    fs::create_dir_all(&libraries)?;
    fs::copy(library, libraries.join(LIBRARY))?;
    fs::copy(classes, inside.join("classes.dex"))?;
    // Not compressed (0): Android then reads the library from the APK, without a second copy on the phone.
    run(Command::new(tools.java.join("jar")).arg("-u0Mf").arg(&package).arg("-C").arg(&inside).arg("."))?;

    let aligned = work.join("aligned.apk");
    run(tools.build_tool("zipalign").args(["-f", "-P", "16", "4"]).args([&package, &aligned]))?;
    let key = signing_key(&tools, &home)?;
    let made = root.join("target").join(phone.file);
    let mut sign = tools.build_tool("apksigner");
    sign.args(["sign", "--ks-key-alias", KEY_NAME, "--ks-pass", KEY_PASSWORD, "--v4-signing-enabled", "false", "--ks"]).arg(&key);
    run(sign.arg("--out").arg(&made).arg(&aligned))?;
    run(tools.build_tool("apksigner").arg("verify").arg(&made))?;
    println!("Made {} ({} MB)", made.display(), fs::metadata(&made)?.len() / 1_000_000);
    Ok(())
}

fn build_library(root: &Path, tools: &Tools, phone: &Phone) -> Result<PathBuf> {
    let compiler = tools.compilers.join(format!("{}{OLDEST}-clang", phone.target));
    let name = phone.target.replace('-', "_");
    let target = root.join("target");
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(root);
    cargo.args(["build", "--release", "--package", "arcus-android", "--target", phone.target, "--target-dir"]).arg(&target);
    cargo.env(format!("CARGO_TARGET_{}_LINKER", name.to_uppercase()), &compiler);
    cargo.env(format!("CC_{name}"), &compiler);
    cargo.env(format!("AR_{name}"), tools.compilers.join("llvm-ar"));
    cargo.env("CARGO_PROFILE_RELEASE_STRIP", "symbols");
    run(&mut cargo)?;
    Ok(target.join(phone.target).join("release").join(LIBRARY))
}

fn build_classes(tools: &Tools, source: &Path, work: &Path) -> Result<PathBuf> {
    let compiled = work.join("classes");
    fs::create_dir_all(&compiled)?;
    let files = |folder: &Path, extension: &str| -> Result<Vec<PathBuf>> {
        let mut found = Vec::new();
        for file in fs::read_dir(folder)? {
            let path = file?.path();
            if path.extension().is_some_and(|other| other == extension) {
                found.push(path);
            }
        }
        Ok(found)
    };
    let mut javac = Command::new(tools.java.join("javac"));
    javac.args(["--release", "17", "-Xlint:-options", "-classpath"]).arg(&tools.platform).arg("-d").arg(&compiled);
    run(javac.args(files(&source.join("java"), "java")?))?;

    let package = compiled.join("io/github/dankdown10256/arcus");
    let mut d8 = tools.build_tool("d8");
    d8.args(["--release", "--min-api", OLDEST, "--lib"]).arg(&tools.platform).arg("--output").arg(work);
    run(d8.args(files(&package, "class")?))?;
    Ok(work.join("classes.dex"))
}

fn build_package(tools: &Tools, source: &Path, work: &Path, package: &Path) -> Result {
    let resources = work.join("resources.zip");
    run(tools.build_tool("aapt2").args(["compile", "--dir"]).arg(source.join("res")).arg("-o").arg(&resources))?;
    let version = env!("CARGO_PKG_VERSION");
    let mut link = tools.build_tool("aapt2");
    link.args(["link", "--min-sdk-version", OLDEST, "--target-sdk-version", MADE_FOR]);
    link.args(["--version-name", version, "--version-code", &version_code(version)?.to_string()]);
    link.arg("-I").arg(&tools.platform).arg("--manifest").arg(source.join("AndroidManifest.xml")).arg("-o").arg(package);
    run(link.arg(&resources))
}

/// Android only installs an update with a higher number: 1.7.3 is 10703.
fn version_code(version: &str) -> Result<u32> {
    version.split('.').try_fold(0, |code, part| Ok(code * 100 + part.parse::<u32>()?))
}

/// Made the first time. An update has to be signed with the same key as the app it replaces.
fn signing_key(tools: &Tools, home: &Path) -> Result<PathBuf> {
    let key = home.join("signing-key.p12");
    if !key.exists() {
        println!("Making the key that signs Arcus for Android: {}. Keep a copy of it somewhere safe.", key.display());
        let password = KEY_PASSWORD.trim_start_matches("pass:");
        let mut keytool = Command::new(tools.java.join("keytool"));
        keytool.args(["-genkeypair", "-storetype", "PKCS12", "-keyalg", "RSA", "-keysize", "4096", "-validity", "20000"]);
        keytool.args(["-alias", KEY_NAME, "-dname", "CN=Arcus", "-storepass", password, "-keystore"]).arg(&key);
        run(&mut keytool)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&key, fs::Permissions::from_mode(0o600))?;
        }
    }
    Ok(key)
}
