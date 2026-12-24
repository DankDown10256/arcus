//! Chrome extensions: the store's packages, what they ask for, and which ones Chromium loads as it starts.

use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::signature::{ECDSA_P256_SHA256_ASN1, RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY, UnparsedPublicKey, VerificationAlgorithm};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{
    Id,
    language::{speaks_french, t, t_with},
};

const FOLDER: &str = "Extensions";
/// Kept by the store for its own checks. Chromium refuses it in a folder it didn't install itself.
const STORE_FILES: &str = "_metadata";
const MOST_SITES_NAMED: usize = 3;
/// The part of a package's header that is signed together with the zip.
const SIGNED_HEADER: u64 = 10_000;
/// Permissions that reach nothing of the person's by themselves.
const QUIET: [&str; 10] =
    ["activeTab", "alarms", "contextMenus", "declarativeContent", "idle", "offscreen", "scripting", "sidePanel", "storage", "unlimitedStorage"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Extension {
    pub id: String,
    pub version: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The largest picture it has, from its folder.
    #[serde(default)]
    pub icon: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub access: Access,
}

/// What an extension can reach.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Access {
    pub every_site: bool,
    pub sites: Vec<String>,
    /// Chromium's names for the rest, such as "history".
    pub permissions: Vec<String>,
}

impl Access {
    /// One line for each thing worth knowing before adding it.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.every_site {
            lines.push(t("Read and change what is on every website").to_owned());
        } else if !self.sites.is_empty() {
            let named = self.sites.iter().take(MOST_SITES_NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
            let more = if self.sites.len() > MOST_SITES_NAMED { "…" } else { "" };
            lines.push(t_with("Read and change what is on {}", &format!("{named}{more}")));
        }
        for permission in &self.permissions {
            let line = match permission.as_str() {
                "tabs" | "webNavigation" | "history" | "topSites" | "sessions" => "See the pages you visit",
                "bookmarks" => "Read and change Chromium's bookmarks",
                "declarativeNetRequest" | "declarativeNetRequestWithHostAccess" | "webRequest" => "Block parts of any page",
                "downloads" => "Manage downloads",
                "clipboardRead" => "Read what you copy",
                "geolocation" => "Know where you are",
                "nativeMessaging" => "Talk to other programs on this computer",
                "management" => "Manage your other extensions",
                "privacy" => "Change privacy settings",
                "proxy" => "Choose where your traffic goes",
                "debugger" => "Control pages like the developer tools do",
                "desktopCapture" | "tabCapture" | "pageCapture" => "Record what is on a page",
                quiet if QUIET.contains(&quiet) => continue,
                _ => "",
            };
            // Without words of its own, Chromium's name for it is better than nothing.
            let line = if line.is_empty() { t_with("Use Chromium's permission \"{}\"", permission) } else { t(line).to_owned() };
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        if lines.is_empty() {
            lines.push(t("It asks for nothing special").to_owned());
        }
        lines
    }
}

/// Why a package can't be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Unreadable,
    /// It isn't the extension that was asked for.
    Another,
    /// Chromium no longer runs its kind.
    TooOld,
    NotAnExtension,
    CantBeWritten,
}

impl Refusal {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unreadable => "This extension couldn't be read",
            Self::Another => "The store sent another extension than this one",
            Self::TooOld => "This extension is too old for today's Chromium",
            Self::NotAnExtension => "Arcus can only add extensions, not themes or apps",
            Self::CantBeWritten => "This extension couldn't be saved. Is the disk full?",
        }
    }
}

pub fn is_id(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
}

fn is_version(text: &str) -> bool {
    !text.is_empty() && text.len() < 40 && text.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.') && !text.starts_with('.') && !text.contains("..")
}

/// Where the store has a package for this Chromium.
pub fn package_url(id: &str, chromium: &str) -> String {
    format!("https://clients2.google.com/service/update2/crx?response=redirect&prodversion={chromium}&acceptformat=crx3&x=id%3D{id}%26uc")
}

// The package: "Cr24", the format's version, the length of a header, the header, then a zip.

/// The zip, and the public key that gives the extension its id. Only when that key signed all of it.
fn open_package<'a>(package: &'a [u8], id: &str) -> Result<(&'a [u8], &'a [u8]), Refusal> {
    let number = |at: usize| Some(u32::from_le_bytes(package.get(at..at + 4)?.try_into().ok()?));
    if !package.starts_with(b"Cr24") || number(4) != Some(3) {
        return Err(Refusal::Unreadable);
    }
    let length = number(8).ok_or(Refusal::Unreadable)? as usize;
    let (header, zip) = package[12..].split_at_checked(length).ok_or(Refusal::Unreadable)?;
    // Signatures, by RSA (2) or by elliptic curve (3), each with its key first. The store adds its own to the
    // author's, and only the author's gives the id.
    let proofs = fields(header).ok_or(Refusal::Unreadable)?;
    let piece = |pieces: &[(u64, &'a [u8])], wanted: u64| pieces.iter().find(|(field, _)| *field == wanted).map(|(_, bytes)| *bytes);
    let (kind, proof, key) = proofs
        .iter()
        .filter(|(field, _)| matches!(field, 2 | 3))
        .filter_map(|(kind, proof)| {
            let proof = fields(proof)?;
            let key = piece(&proof, 1)?;
            Some((*kind, proof, key))
        })
        .find(|(_, _, key)| id_of(key) == id)
        .ok_or(Refusal::Another)?;
    let (signature, about) = piece(&proof, 2).zip(piece(&proofs, SIGNED_HEADER)).ok_or(Refusal::Unreadable)?;
    let signed = [b"CRX3 SignedData\0", &(about.len() as u32).to_le_bytes()[..], about, zip].concat();
    if is_signed(kind == 2, key, &signed, signature) { Ok((zip, key)) } else { Err(Refusal::Unreadable) }
}

fn is_signed(by_rsa: bool, key: &[u8], signed: &[u8], signature: &[u8]) -> bool {
    // Extensions from the store's first years still have keys of 1024 bits, and Chromium takes them.
    let algorithm: &dyn VerificationAlgorithm = if by_rsa { &RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY } else { &ECDSA_P256_SHA256_ASN1 };
    bare_key(key).is_some_and(|key| UnparsedPublicKey::new(algorithm, key).verify(signed, signature).is_ok())
}

/// A key comes wrapped with the name of its kind (SubjectPublicKeyInfo). This is the key alone.
fn bare_key(wrapped: &[u8]) -> Option<&[u8]> {
    let (whole, _) = der(wrapped, 0x30)?;
    let (_, rest) = der(whole, 0x30)?;
    // The first byte tells how many bits of the last one are unused.
    der(rest, 0x03)?.0.strip_prefix(&[0])
}

/// What a DER element of this kind holds, and what follows it.
fn der(bytes: &[u8], kind: u8) -> Option<(&[u8], &[u8])> {
    let (&short, rest) = bytes.strip_prefix(&[kind])?.split_first()?;
    let (length, rest) = match short {
        0..=0x7F => (usize::from(short), rest),
        0x81 | 0x82 => {
            let (length, rest) = rest.split_at_checked(usize::from(short & 3))?;
            (length.iter().fold(0, |length, &byte| length << 8 | usize::from(byte)), rest)
        }
        _ => return None,
    };
    rest.split_at_checked(length)
}

/// The pieces of a protocol buffer that have a length, with their numbers. None if it isn't one.
fn fields(mut bytes: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let mut found = Vec::new();
    while !bytes.is_empty() {
        let tag = varint(&mut bytes)?;
        let skipped = match tag & 7 {
            0 => {
                varint(&mut bytes)?;
                0
            }
            1 => 8,
            2 => {
                let length = usize::try_from(varint(&mut bytes)?).ok()?;
                found.push((tag >> 3, bytes.get(..length)?));
                length
            }
            5 => 4,
            _ => return None,
        };
        bytes = bytes.get(skipped..)?;
    }
    Some(found)
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// The start of the key's hash, with the letters a to p for its digits.
fn id_of(key: &[u8]) -> String {
    Sha256::digest(key)[..16].iter().flat_map(|byte| [byte >> 4, byte & 15]).map(|digit| char::from(b'a' + digit)).collect()
}

// The manifest

fn texts<'a>(manifest: &'a Value, name: &str) -> impl Iterator<Item = &'a str> {
    manifest[name].as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// The site a pattern such as "*://*.example.com/*" is for. "*" is all of them.
fn site_of(pattern: &str) -> Option<&str> {
    if pattern == "<all_urls>" {
        return Some("*");
    }
    let (scheme, rest) = pattern.split_once("://")?;
    if !matches!(scheme, "*" | "http" | "https") {
        return None;
    }
    let host = rest.split('/').next()?;
    Some(host.strip_prefix("*.").unwrap_or(host))
}

fn access(manifest: &Value) -> Access {
    let scripts = manifest["content_scripts"].as_array().into_iter().flatten().flat_map(|script| texts(script, "matches"));
    let mut access = Access::default();
    for site in texts(manifest, "host_permissions").chain(scripts).filter_map(site_of) {
        if site == "*" {
            access.every_site = true;
        } else if !access.sites.iter().any(|known| known == site) {
            access.sites.push(site.to_owned());
        }
    }
    access.permissions = texts(manifest, "permissions").map(str::to_owned).collect();
    access
}

/// A text of the manifest. "__MSG_name__" stands for one from the extension's own translations.
fn text(manifest: &Value, field: &str, folder: &Path) -> Option<String> {
    let text = manifest[field].as_str()?;
    let Some(key) = text.strip_prefix("__MSG_").and_then(|rest| rest.strip_suffix("__")) else { return Some(text.to_owned()) };
    let languages = speaks_french().then_some("fr").into_iter().chain(manifest["default_locale"].as_str());
    languages.filter(|language| language.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')).find_map(|language| {
        let messages: Map<String, Value> = serde_json::from_slice(&fs::read(folder.join("_locales").join(language).join("messages.json")).ok()?).ok()?;
        let (_, message) = messages.iter().find(|(name, _)| name.eq_ignore_ascii_case(key))?;
        Some(message["message"].as_str()?.to_owned())
    })
}

fn largest_icon(manifest: &Value) -> Option<String> {
    let icons: BTreeMap<u32, &str> = manifest["icons"].as_object()?.iter().filter_map(|(size, path)| Some((size.parse().ok()?, path.as_str()?))).collect();
    let path = icons.values().next_back()?.trim_start_matches('/');
    let stays_inside = Path::new(path).components().all(|part| matches!(part, std::path::Component::Normal(_)));
    stays_inside.then(|| path.to_owned())
}

/// A package ready in a folder of its own, for someone to say yes to.
#[derive(Debug)]
pub struct Unpacked {
    pub extension: Extension,
    folder: PathBuf,
}

impl Unpacked {
    pub fn icon(&self) -> Option<PathBuf> {
        Some(self.folder.join(self.extension.icon.as_ref()?))
    }
}

/// Opens a package from the store in the data folder. It takes a moment, so not on the interface's thread.
pub fn unpack(package: &[u8], id: &str, data: &Path) -> Result<Unpacked, Refusal> {
    let (zip, key) = open_package(package, id)?;
    let folder = data.join(FOLDER).join(format!("new-{}", Id::new()));
    let unpacked = write_files(zip, &folder).and_then(|()| describe(key, id, &folder));
    match unpacked {
        Ok(extension) => Ok(Unpacked { extension, folder }),
        Err(refusal) => {
            let _ = fs::remove_dir_all(&folder);
            Err(refusal)
        }
    }
}

fn write_files(zip: &[u8], folder: &Path) -> Result<(), Refusal> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(zip)).map_err(|_| Refusal::Unreadable)?;
    for at in 0..archive.len() {
        let mut file = archive.by_index(at).map_err(|_| Refusal::Unreadable)?;
        // None for a name that would leave the folder.
        let name = file.enclosed_name().ok_or(Refusal::Unreadable)?;
        if name.starts_with(STORE_FILES) {
            continue;
        }
        let path = folder.join(name);
        if file.is_dir() {
            fs::create_dir_all(&path).map_err(|_| Refusal::CantBeWritten)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|_| Refusal::CantBeWritten)?;
        }
        let mut written = fs::File::create(&path).map_err(|_| Refusal::CantBeWritten)?;
        io::copy(&mut file, &mut written).map_err(|_| Refusal::CantBeWritten)?;
    }
    Ok(())
}

fn describe(key: &[u8], id: &str, folder: &Path) -> Result<Extension, Refusal> {
    let path = folder.join("manifest.json");
    let bytes = fs::read(&path).map_err(|_| Refusal::Unreadable)?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let mut manifest: Value = serde_json::from_slice(bytes).map_err(|_| Refusal::Unreadable)?;
    if manifest.get("theme").is_some() || manifest.get("app").is_some() {
        return Err(Refusal::NotAnExtension);
    }
    if manifest["manifest_version"].as_u64().is_none_or(|version| version < 3) {
        return Err(Refusal::TooOld);
    }
    let version = manifest["version"].as_str().filter(|version| is_version(version)).ok_or(Refusal::Unreadable)?.to_owned();
    let extension = Extension {
        id: id.to_owned(),
        version,
        name: text(&manifest, "name", folder).unwrap_or_else(|| id.to_owned()),
        description: text(&manifest, "description", folder).unwrap_or_default(),
        icon: largest_icon(&manifest),
        enabled: true,
        access: access(&manifest),
    };
    // Without its key, an extension loaded from a folder gets another id, and its own servers wouldn't know it.
    manifest["key"] = STANDARD.encode(key).into();
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|_| Refusal::Unreadable)?;
    fs::write(&path, bytes).map_err(|_| Refusal::CantBeWritten)?;
    Ok(extension)
}

// The list

/// What the file of the list says. None of them if it can't be read.
pub fn read(file: &[u8]) -> Vec<Extension> {
    serde_json::from_slice(file).unwrap_or_default()
}

pub struct Extensions {
    data: PathBuf,
    items: Vec<Extension>,
    /// What Chromium has loaded: it only looks as it starts.
    running: HashSet<(String, String)>,
    pub dirty: bool,
}

impl Extensions {
    pub fn new(items: Vec<Extension>, data: &Path) -> Self {
        let mut extensions = Extensions { data: data.to_owned(), items, running: HashSet::new(), dirty: false };
        extensions.items.retain(|extension| is_id(&extension.id) && is_version(&extension.version));
        extensions.running = extensions.wanted();
        extensions
    }

    pub fn items(&self) -> &[Extension] {
        &self.items
    }

    pub fn get(&self, id: &str) -> Option<&Extension> {
        self.items.iter().find(|extension| extension.id == id)
    }

    fn folder(&self, extension: &Extension) -> PathBuf {
        self.data.join(FOLDER).join(&extension.id).join(&extension.version)
    }

    pub fn icon(&self, extension: &Extension) -> Option<PathBuf> {
        Some(self.folder(extension).join(extension.icon.as_ref()?))
    }

    fn wanted(&self) -> HashSet<(String, String)> {
        self.items.iter().filter(|extension| extension.enabled).map(|extension| (extension.id.clone(), extension.version.clone())).collect()
    }

    /// The folders Chromium is to load.
    pub fn folders(&self) -> Vec<PathBuf> {
        self.items.iter().filter(|extension| extension.enabled).map(|extension| self.folder(extension)).filter(|folder| folder.is_dir()).collect()
    }

    /// Something was added, removed or switched since Chromium started.
    pub fn needs_restart(&self) -> bool {
        self.wanted() != self.running
    }

    pub fn add(&mut self, unpacked: Unpacked) -> Result<(), Refusal> {
        let Unpacked { extension, folder } = unpacked;
        let place = self.folder(&extension);
        // The same version is there already when it was removed a moment ago: Chromium may still be using it.
        let moved = if place.is_dir() {
            fs::remove_dir_all(&folder)
        } else {
            fs::create_dir_all(self.data.join(FOLDER).join(&extension.id)).and_then(|()| fs::rename(&folder, &place))
        };
        if let Err(error) = moved {
            eprintln!("can't keep the extension {}: {error}", extension.id);
            if !place.is_dir() {
                return Err(Refusal::CantBeWritten);
            }
        }
        self.items.retain(|other| other.id != extension.id);
        self.items.push(extension);
        self.items.sort_by_key(|extension| extension.name.to_lowercase());
        self.dirty = true;
        Ok(())
    }

    /// Its files stay until the next start, as Chromium is using them.
    pub fn remove(&mut self, id: &str) {
        self.items.retain(|extension| extension.id != id);
        self.dirty = true;
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        if let Some(extension) = self.items.iter_mut().find(|extension| extension.id == id) {
            extension.enabled = enabled;
            self.dirty = true;
        }
    }

    /// Deletes the files of those that are gone. Only as Arcus starts, before anything is added.
    pub fn tidy(&self) {
        let inside = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect::<Vec<_>>();
        let kept: HashSet<PathBuf> = self.items.iter().map(|extension| self.folder(extension)).collect();
        for folder in inside(&self.data.join(FOLDER)) {
            if !kept.iter().any(|place| place.starts_with(&folder)) {
                let _ = fs::remove_dir_all(&folder);
                continue;
            }
            for version in inside(&folder).iter().filter(|version| !kept.contains(*version)) {
                let _ = fs::remove_dir_all(version);
            }
        }
    }

    /// The list as the store's page expects it from Chromium.
    pub fn for_store(&self) -> String {
        let items = self.items.iter().map(|extension| {
            json!({
                "id": extension.id,
                "name": extension.name,
                "description": extension.description,
                "version": extension.version,
                "enabled": extension.enabled,
                "mayDisable": true,
                "type": "extension",
                "installType": "normal",
            })
        });
        Value::from_iter(items).to_string()
    }
}

/// What the store's page asks of the browser.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "what", rename_all = "lowercase")]
pub enum StoreRequest {
    List,
    Install { id: String, #[serde(default)] name: String },
    Remove { id: String },
    Enable { id: String, on: bool },
}

impl StoreRequest {
    pub fn parse(text: &str) -> Option<Self> {
        let request = serde_json::from_str(text).ok()?;
        match &request {
            Self::List => {}
            Self::Install { id, .. } | Self::Remove { id } | Self::Enable { id, .. } if is_id(id) => {}
            _ => return None,
        }
        Some(request)
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Write, sync::LazyLock};

    use ring::{
        rand::SystemRandom,
        signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair},
    };

    use super::*;

    static AUTHOR: LazyLock<EcdsaKeyPair> = LazyLock::new(|| {
        let random = SystemRandom::new();
        let pair = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pair.as_ref(), &random).unwrap()
    });

    fn author() -> Vec<u8> {
        // The name of the P-256 curve.
        let kind = STANDARD.decode("MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgA=").unwrap();
        [&kind, AUTHOR.public_key().as_ref()].concat()
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("arcus-extensions-{}", Id::new()));
            fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn piece(field: u8, bytes: &[u8]) -> Vec<u8> {
        [&[field << 3 | 2, bytes.len() as u8][..], bytes].concat()
    }

    fn package(files: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let zip = zip.finish().unwrap().into_inner();
        // The store's own signature comes first.
        let about = piece(1, b"the id");
        let signed = [b"CRX3 SignedData\0", &(about.len() as u32).to_le_bytes()[..], &about, &zip].concat();
        let signature = AUTHOR.sign(&SystemRandom::new(), &signed).unwrap();
        let proof = [piece(1, &author()), piece(2, signature.as_ref())].concat();
        // `piece` writes lengths and tags of one byte. The proof's length and field 10000 take more.
        let header = [piece(2, &piece(1, b"the store")), vec![3 << 3 | 2, proof.len() as u8, 1], proof, vec![0x82, 0xF1, 0x04, about.len() as u8], about].concat();
        [b"Cr24", &3u32.to_le_bytes()[..], &(header.len() as u32).to_le_bytes(), &header, &zip].concat()
    }

    /// Made with OpenSSL, for the text "arcus".
    const RSA_KEY: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAqga8CPmdXW0TalSXRb73Xv7ln9OQLlg+ln/3aU/e8Z3HGgAopf5ONa1AFu1eU7gz7bp1Zkovhyhahv3RFz3jby3JxFNevcxDbpTkp8yCC2IdxZmiJ0DXsUs0B7X/brCNMe3luVU0Ohyjnnykj3qf2l89wYAuRn1dHedi8DzP2MvkZIn0T9nJ2Zn+5Iyzh7F7457OYs2eTJG1WC3bAy8DTlEic0B+M6hwJVEN4vUWKJldtNIvLa8W9fzfJ55Kg6V+ps3pHnRLTcstMhHAxMfSmtYJM52XsPggHc//vhR+bw7+he9XDRebHAzR5EXq0FGfaDau7IJ8mejFF/L1YpHZlwIDAQAB";
    const RSA_SIGNATURE: &str = "YwSbw2lvtrclaa4Nz1spyVSIRSr7Oia5UkwLwuhsCiqrfmYQjvBqHEwXuEW8Pw7GEIcVprJjg8ATN5owZxLF3ed41oqCZw7vR7Hx1unvo7JkGcwqHfXrAWmdXvF4Teznp8obgFrKwXEq7tkDcT/VJ4e/61K6SIJ6xY6ZnaR0ovI/fFJemrFuQf2jtiuCWMxk9c6WUtuLjoQAmQoAbXPkKecuY/I5qI9lxVUcgHKUQV7aw+ZQLiN59XQUzFNKmAXkq6KrjWkIIuVDh+kJf+9odpyZmZ4MBEhAdgItH3ACSw8hT7j4epF4bYdSXOWDQYHk7LSj6UFoY1Z4iiyAJZCrrQ==";

    const MANIFEST: &str = r#"{
        "manifest_version": 3, "name": "__MSG_title__", "version": "1.2", "default_locale": "en",
        "icons": {"16": "small.png", "128": "/big.png"}, "permissions": ["tabs", "storage"],
        "host_permissions": ["*://*.example.com/*"], "content_scripts": [{"matches": ["https://example.com/a", "file:///*"]}]
    }"#;

    fn id() -> String {
        id_of(&author())
    }

    #[test]
    fn a_package_is_added_and_removed() {
        let folder = Folder::new();
        let package = package(&[("manifest.json", MANIFEST), ("_metadata/verified.json", "{}"), ("_locales/en/messages.json", r#"{"Title": {"message": "Blocker"}}"#)]);
        let unpacked = unpack(&package, &id(), &folder.0).unwrap();
        assert_eq!((unpacked.extension.name.as_str(), unpacked.extension.version.as_str()), ("Blocker", "1.2"));
        assert_eq!(unpacked.extension.icon.as_deref(), Some("big.png"));
        assert_eq!(unpacked.extension.access.sites, ["example.com"]);
        assert!(!unpacked.folder.join("_metadata").exists());

        let mut extensions = Extensions::new(Vec::new(), &folder.0);
        extensions.add(unpacked).unwrap();
        assert!(extensions.needs_restart());
        let place = extensions.folders().remove(0);
        let manifest: Value = serde_json::from_slice(&fs::read(place.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(manifest["key"], STANDARD.encode(author()));

        extensions.set_enabled(&id(), false);
        assert!(extensions.folders().is_empty() && !extensions.needs_restart());
        extensions.tidy();
        assert!(place.exists());
        extensions.remove(&id());
        extensions.tidy();
        assert!(!place.exists());
    }

    #[test]
    fn a_changed_package_is_refused() {
        let good = package(&[("manifest.json", MANIFEST)]);
        assert!(open_package(&good, &id()).is_ok());
        // One in the signature or the signed header, and one in the zip.
        let header = 12 + u32::from_le_bytes(good[8..12].try_into().unwrap()) as usize;
        for at in [header - 1, header + 40, good.len() - 1] {
            let mut changed = good.clone();
            changed[at] ^= 1;
            assert_eq!(open_package(&changed, &id()), Err(Refusal::Unreadable), "{at}");
        }
        assert_eq!(open_package(&[&good[..], b"more"].concat(), &id()), Err(Refusal::Unreadable));
    }

    #[test]
    fn signatures_by_rsa() {
        let [key, signature] = [RSA_KEY, RSA_SIGNATURE].map(|text| STANDARD.decode(text).unwrap());
        assert!(is_signed(true, &key, b"arcus", &signature));
        assert!(!is_signed(true, &key, b"arcuS", &signature));
        assert!(!is_signed(false, &key, b"arcus", &signature));
        assert!(!is_signed(true, &key[..40], b"arcus", &signature));
    }

    #[test]
    fn what_cannot_be_added_leaves_nothing() {
        let folder = Folder::new();
        let refused = |package: &[u8], id: &str| unpack(package, id, &folder.0).unwrap_err();
        assert_eq!(refused(b"<html>", &id()), Refusal::Unreadable);
        assert_eq!(refused(&package(&[("manifest.json", MANIFEST)]), &id_of(b"someone else")), Refusal::Another);
        assert_eq!(refused(&package(&[("manifest.json", r#"{"manifest_version": 2, "version": "1"}"#)]), &id()), Refusal::TooOld);
        assert_eq!(refused(&package(&[("manifest.json", r#"{"manifest_version": 3, "version": "../1"}"#)]), &id()), Refusal::Unreadable);
        assert_eq!(refused(&package(&[("manifest.json", r#"{"manifest_version": 3, "version": "1", "theme": {}}"#)]), &id()), Refusal::NotAnExtension);
        assert_eq!(fs::read_dir(folder.0.join(FOLDER)).unwrap().count(), 0);
    }

    #[test]
    fn access_is_told_once() {
        let access = |manifest| super::access(&serde_json::from_str(manifest).unwrap()).lines();
        assert_eq!(access(r#"{"host_permissions": ["<all_urls>"], "permissions": ["tabs", "history"]}"#).len(), 2);
        assert_eq!(access(r#"{"permissions": ["storage"]}"#), ["It asks for nothing special"]);
        assert_eq!(access(r#"{"permissions": ["cookies", "alarms", "contentSettings"]}"#), ["Use Chromium's permission \"cookies\"", "Use Chromium's permission \"contentSettings\""]);
        assert_eq!(access(r#"{"host_permissions": ["https://a.com/*", "https://b.com/*"]}"#), ["Read and change what is on a.com, b.com"]);
    }

    #[test]
    fn requests_of_the_store() {
        let id = id();
        assert_eq!(StoreRequest::parse(r#"{"what":"list"}"#), Some(StoreRequest::List));
        assert_eq!(StoreRequest::parse(&format!(r#"{{"what":"enable","id":"{id}","on":true}}"#)), Some(StoreRequest::Enable { id, on: true }));
        assert_eq!(StoreRequest::parse(r#"{"what":"remove","id":"../x"}"#), None);
    }
}
