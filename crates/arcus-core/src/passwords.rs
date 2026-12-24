//! Saved passwords: which ones go with a page, reading another browser's export, and the encrypted file they are kept in.
//! Nothing here derives `Debug` when it holds a password, so that none ends up in a log.

use base64::{Engine, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, Generate, Key, KeyInit, Payload},
};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::Id;

const FORMAT: u32 = 1;
/// Part of what is encrypted, so that another file of the same key can't stand in for this one.
const PURPOSE: &[u8] = b"arcus passwords 1";

pub type FileKey = [u8; 32];

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Login {
    pub id: Id,
    /// Scheme, host and port, such as "https://example.com".
    pub site: String,
    pub username: String,
    pub password: String,
}

impl Login {
    /// The site as a person reads it.
    pub fn host(&self) -> &str {
        let host = self.site.split_once("://").map_or(self.site.as_str(), |(_, host)| host);
        host.strip_prefix("www.").unwrap_or(host)
    }
}

/// The file. All it tells without the key is about how much there is.
#[derive(Serialize, Deserialize)]
pub struct Sealed {
    version: u32,
    nonce: String,
    data: String,
}

pub struct Passwords {
    key: FileKey,
    items: Vec<Login>,
    pub dirty: bool,
}

/// What is known of a login that was just used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Known {
    New,
    Same,
    OtherPassword,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub added: usize,
    /// Here already with another password, which stays.
    pub kept: usize,
    /// Without a website or a password.
    pub skipped: usize,
}

pub fn new_key() -> FileKey {
    Key::<XChaCha20Poly1305>::generate().into()
}

/// "https://example.com" for an address there. None if it isn't a website.
pub fn site_of(url: &str) -> Option<String> {
    let url = Url::parse(url.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then(|| url.origin().ascii_serialization())
}

/// How close a saved site is to a page. The same host is better than another of the same domain.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Closeness {
    SameHost,
    SameDomain,
}

fn closeness(saved: &str, page: &str) -> Option<Closeness> {
    let (saved, page) = (Url::parse(saved).ok()?, Url::parse(page).ok()?);
    if !matches!(page.scheme(), "http" | "https") {
        return None;
    }
    // Anyone on the network can pretend to be a page without encryption.
    if page.scheme() == "http" && saved.scheme() != "http" {
        return None;
    }
    if page.port() != saved.port() {
        return None;
    }
    if page.host()? == saved.host()? {
        return Some(Closeness::SameHost);
    }
    let (Host::Domain(page), Host::Domain(saved)) = (page.host()?, saved.host()?) else { return None };
    if page.strip_prefix("www.").unwrap_or(page) == saved.strip_prefix("www.").unwrap_or(saved) {
        return Some(Closeness::SameHost);
    }
    // From the public list of suffixes: two sites on github.io or co.uk are strangers.
    (psl::domain_str(page)? == psl::domain_str(saved)?).then_some(Closeness::SameDomain)
}

/// Whether a password for one can be used on the other.
pub fn same_site(saved: &str, page: &str) -> bool {
    closeness(saved, page).is_some()
}

/// Two subdomains beside each other, like a.example.com and b.example.com. Each can have an account of its own.
fn siblings(saved: &str, page: &str) -> bool {
    let host = |site: &str| {
        let url = Url::parse(site).ok()?;
        url.host_str().map(|host| host.strip_prefix("www.").unwrap_or(host).to_owned())
    };
    let (Some(saved), Some(page)) = (host(saved), host(page)) else { return false };
    saved != page && !saved.ends_with(&format!(".{page}")) && !page.ends_with(&format!(".{saved}"))
}

impl Passwords {
    pub fn empty(key: FileKey) -> Self {
        Passwords { key, items: Vec::new(), dirty: false }
    }

    /// None if this isn't the file's key, or if the file was changed.
    pub fn open(file: &Sealed, key: FileKey) -> Option<Self> {
        if file.version != FORMAT {
            return None;
        }
        let nonce: [u8; 24] = STANDARD.decode(&file.nonce).ok()?.try_into().ok()?;
        let data = STANDARD.decode(&file.data).ok()?;
        let cipher = XChaCha20Poly1305::new(&key.into());
        let plain = cipher.decrypt(&XNonce::from(nonce), Payload { msg: &data, aad: PURPOSE }).ok()?;
        Some(Passwords { key, items: serde_json::from_slice(&plain).ok()?, dirty: false })
    }

    pub fn seal(&self) -> Option<Sealed> {
        let plain = serde_json::to_vec(&self.items).ok()?;
        let nonce = XNonce::generate();
        let data = XChaCha20Poly1305::new(&self.key.into()).encrypt(&nonce, Payload { msg: &plain, aad: PURPOSE }).ok()?;
        Some(Sealed { version: FORMAT, nonce: STANDARD.encode(nonce), data: STANDARD.encode(data) })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: Id) -> Option<&Login> {
        self.items.iter().find(|login| login.id == id)
    }

    /// Those for a page, the closest first.
    pub fn matching(&self, page: &str) -> Vec<&Login> {
        let mut found: Vec<_> = self.items.iter().filter_map(|login| Some((closeness(&login.site, page)?, login))).collect();
        found.sort_by_key(|(closeness, _)| *closeness);
        found.into_iter().map(|(_, login)| login).collect()
    }

    /// By site or by name, for the settings.
    pub fn search(&self, text: &str) -> Vec<&Login> {
        let text = text.trim().to_lowercase();
        self.items.iter().filter(|login| login.site.to_lowercase().contains(&text) || login.username.to_lowercase().contains(&text)).collect()
    }

    /// The one that a login on this page would be about: on its own host first.
    fn about(&self, page: &str, username: &str) -> Option<&Login> {
        self.matching(page).into_iter().find(|login| login.username == username && !siblings(&login.site, page))
    }

    pub fn know(&self, page: &str, username: &str, password: &str) -> Known {
        // The same password without a name is one whose name the page didn't show.
        if self.matching(page).iter().any(|login| login.password == password && (login.username == username || username.is_empty())) {
            return Known::Same;
        }
        if self.about(page, username).is_some() { Known::OtherPassword } else { Known::New }
    }

    /// Adds it, or changes the password of the one it is about.
    pub fn keep(&mut self, page: &str, username: &str, password: &str) {
        let Some(site) = site_of(page) else { return };
        match self.about(page, username).map(|login| login.id) {
            Some(id) => {
                for login in self.items.iter_mut().filter(|login| login.id == id) {
                    password.clone_into(&mut login.password);
                }
            }
            None => {
                self.items.push(Login { id: Id::new(), site, username: username.to_owned(), password: password.to_owned() });
                self.sort();
            }
        }
        self.dirty = true;
    }

    pub fn remove(&mut self, id: Id) {
        self.items.retain(|login| login.id != id);
        self.dirty = true;
    }

    fn sort(&mut self) {
        self.items.sort_by_cached_key(|login| (login.host().to_owned(), login.username.to_lowercase()));
    }

    /// Takes in what another browser or a password manager exported. None if the text isn't such a file.
    pub fn import(&mut self, text: &str) -> Option<Imported> {
        let mut lines = table(text.strip_prefix('\u{FEFF}').unwrap_or(text)).into_iter();
        let names: Vec<_> = lines.next()?.into_iter().map(|name| name.trim().to_lowercase()).collect();
        let column = |wanted: &[&str]| wanted.iter().find_map(|wanted| names.iter().position(|name| name == wanted));
        let site = column(&["url", "login_uri", "website", "web site", "login url", "uri"])?;
        let password = column(&["password", "login_password"])?;
        let username = column(&["username", "login_username", "login name", "user name", "login", "user"]);
        let email = column(&["email"]);
        let mut imported = Imported::default();
        for line in lines {
            let cell = |at: usize| line.get(at).map_or("", String::as_str);
            let name = [username, email].into_iter().flatten().map(cell).find(|name| !name.trim().is_empty()).unwrap_or_default().trim();
            let (password, sites) = (cell(password), sites(cell(site)));
            if password.is_empty() || sites.is_empty() {
                imported.skipped += 1;
                continue;
            }
            for site in sites {
                match self.items.iter().find(|login| login.site == site && login.username == name) {
                    Some(login) if login.password == password => {}
                    Some(_) => imported.kept += 1,
                    None => {
                        self.items.push(Login { id: Id::new(), site, username: name.to_owned(), password: password.to_owned() });
                        imported.added += 1;
                    }
                }
            }
        }
        if imported.added > 0 {
            self.sort();
            self.dirty = true;
        }
        Some(imported)
    }
}

/// The websites of one cell. Bitwarden and Proton Pass put several in it, with commas, and some leave out "https://".
fn sites(cell: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in cell.replace(",http", "\nhttp").replace(", http", "\nhttp").lines() {
        let part = part.trim();
        let site = if part.contains("://") { site_of(part) } else { site_of(&format!("https://{part}")).filter(|_| part.contains('.')) };
        found.extend(site.filter(|site| !found.contains(site)));
    }
    found
}

/// The cells of a CSV file. A quoted one can have commas, new lines, and quotes written twice.
fn table(text: &str) -> Vec<Vec<String>> {
    let mut lines = Vec::new();
    let (mut line, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            // Only at the start of a cell: elsewhere it belongs to the text.
            '"' if cell.is_empty() => quoted = true,
            ',' if !quoted => line.push(std::mem::take(&mut cell)),
            '\r' if !quoted && letters.peek() == Some(&'\n') => {}
            '\n' if !quoted => {
                line.push(std::mem::take(&mut cell));
                lines.push(std::mem::take(&mut line));
            }
            _ => cell.push(letter),
        }
    }
    if !cell.is_empty() || !line.is_empty() {
        line.push(cell);
        lines.push(line);
    }
    lines.retain(|line| line.iter().any(|cell| !cell.is_empty()));
    lines
}

/// What the script in every page tells of its login fields.
#[derive(Deserialize)]
#[serde(tag = "what", rename_all = "lowercase")]
pub enum LoginReport {
    /// The keyboard is in one. Where its lower left corner is in the page, unless it is in another site's frame.
    Field { at: Option<(f32, f32)> },
    /// It no longer needs a suggestion.
    Left,
    /// Something was sent. Without a password, it was the first of two steps.
    Attempt { username: String, password: String },
    /// The page came to rest, with a password to type or without.
    Settled { form: bool },
}

impl LoginReport {
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(sites: &[(&str, &str, &str)]) -> Passwords {
        let mut passwords = Passwords::empty(new_key());
        for (site, username, password) in sites {
            passwords.keep(site, username, password);
        }
        passwords
    }

    #[test]
    fn only_its_key_opens_the_file() {
        let passwords = with(&[("https://example.com/login", "ada", "s3cret")]);
        let mut file = passwords.seal().unwrap();
        assert!(!serde_json::to_string(&file).unwrap().contains("ada"));
        assert!(Passwords::open(&file, passwords.key).unwrap().items == passwords.items);
        assert!(Passwords::open(&file, new_key()).is_none());
        assert_ne!(file.nonce, passwords.seal().unwrap().nonce);
        file.data.replace_range(..2, if file.data.starts_with("AA") { "BB" } else { "AA" });
        assert!(Passwords::open(&file, passwords.key).is_none());
    }

    #[test]
    fn a_password_stays_on_its_site() {
        for (saved, page) in [
            ("https://example.com", "https://example.com/login"),
            ("https://www.example.com", "https://example.com"),
            ("https://example.com", "https://id.example.com"),
            ("http://example.com", "https://example.com"),
            ("http://localhost:3000", "http://localhost:3000/a"),
        ] {
            assert!(same_site(saved, page), "{saved} {page}");
        }
        for (saved, page) in [
            ("https://example.com", "http://example.com"),
            ("https://example.com", "https://example.com.evil.net"),
            ("https://example.com", "https://notexample.com"),
            ("https://ada.github.io", "https://eve.github.io"),
            ("https://a.co.uk", "https://b.co.uk"),
            ("http://10.0.0.1", "http://11.0.0.1"),
            ("http://localhost:3000", "http://localhost:4000"),
            ("https://example.com", "about:blank"),
        ] {
            assert!(!same_site(saved, page), "{saved} {page}");
        }
    }

    #[test]
    fn the_closest_comes_first() {
        let passwords = with(&[("https://a.example.com", "a", "1"), ("https://b.example.com", "b", "2")]);
        assert_eq!(passwords.matching("https://b.example.com").iter().map(|login| login.username.as_str()).collect::<Vec<_>>(), ["b", "a"]);
    }

    #[test]
    fn what_is_known_of_a_login() {
        let mut passwords = with(&[("https://example.com", "ada", "1")]);
        assert_eq!(passwords.know("https://example.com", "ada", "1"), Known::Same);
        assert_eq!(passwords.know("https://example.com", "", "1"), Known::Same);
        assert_eq!(passwords.know("https://example.com", "ada", "2"), Known::OtherPassword);
        assert_eq!(passwords.know("https://example.com", "eve", "1"), Known::New);
        passwords.keep("https://login.example.com", "ada", "2");
        assert_eq!((passwords.len(), passwords.items[0].password.as_str()), (1, "2"));
    }

    #[test]
    fn a_login_of_another_subdomain_isnt_changed() {
        let mut passwords = with(&[("https://a.example.com", "ada", "1")]);
        assert_eq!(passwords.know("https://b.example.com", "ada", "2"), Known::New);
        passwords.keep("https://b.example.com", "ada", "2");
        assert_eq!(passwords.len(), 2);
        assert_eq!(passwords.know("https://a.example.com", "ada", "1"), Known::Same);
        assert_eq!(passwords.know("https://b.example.com", "ada", "3"), Known::OtherPassword);
        assert_eq!(passwords.know("https://www.a.example.com", "ada", "3"), Known::OtherPassword);
    }

    #[test]
    fn exports_of_other_browsers() {
        for text in [
            "name,url,username,password,note\nExample,https://example.com/login,ada,\"a,\"\"b\",\n",
            "\"url\",\"username\",\"password\",\"httpRealm\"\r\n\"https://example.com\",\"ada\",\"a,\"\"b\",\"\"\r\n",
            "\u{FEFF}folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,login,Example,\"two\nlines\",,0,example.com,ada,\"a,\"\"b\",",
            "type,name,url,email,username,password\nlogin,Example,https://example.com,ada,,\"a,\"\"b\"",
        ] {
            let mut passwords = with(&[]);
            assert_eq!(passwords.import(text), Some(Imported { added: 1, ..Default::default() }), "{text}");
            let login = &passwords.items[0];
            assert_eq!((login.site.as_str(), login.username.as_str(), login.password.as_str()), ("https://example.com", "ada", "a,\"b"));
        }
    }

    #[test]
    fn an_import_replaces_nothing() {
        let mut passwords = with(&[("https://example.com", "ada", "mine")]);
        let text = "url,username,password\nhttps://example.com,ada,theirs\n\"https://a.com,https://b.com\",ada,1\nandroid://x@app,ada,2\nhttps://c.com,ada,\n";
        assert_eq!(passwords.import(text), Some(Imported { added: 2, kept: 1, skipped: 2 }));
        assert_eq!(passwords.know("https://example.com", "ada", "mine"), Known::Same);
        assert_eq!(passwords.import(text).unwrap().added, 0);
        assert_eq!(passwords.import("<html>"), None);
    }

    #[test]
    fn reports_of_a_page() {
        assert!(matches!(LoginReport::parse(r#"{"what":"field","at":[1.5,2]}"#), Some(LoginReport::Field { at: Some((1.5, 2.0)) })));
        assert!(matches!(LoginReport::parse(r#"{"what":"field","at":null}"#), Some(LoginReport::Field { at: None })));
        assert!(matches!(LoginReport::parse(r#"{"what":"settled","form":true}"#), Some(LoginReport::Settled { form: true })));
        assert!(LoginReport::parse("{}").is_none());
    }
}
