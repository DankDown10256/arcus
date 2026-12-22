//! What typed text means as an address: the command bar's rule for telling a URL from a search, and the
//! scheme an address gets when it has none. Ported from CraCore's TypedURL.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use url::Url;

use crate::internal::InternalPage;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

static SCHEME_SLASHES: LazyLock<Regex> = LazyLock::new(|| regex(r"^[a-zA-Z][a-zA-Z0-9+.\-]*://"));
static SCHEME: LazyLock<Regex> = LazyLock::new(|| regex(r"^[a-zA-Z][a-zA-Z0-9+.\-]*:"));
static LOCALHOST: LazyLock<Regex> = LazyLock::new(|| regex(r"^localhost\.?(:\d*)?([/?#].*)?$"));
static ONE_WORD: LazyLock<Regex> = LazyLock::new(|| regex(r"^[\w\-]+/\S*$"));
static IPV4: LazyLock<Regex> = LazyLock::new(|| regex(r"^(\d{1,3}\.){3}\d{1,3}(:\d+)?(/.*)?$"));
static DOTTED: LazyLock<Regex> = LazyLock::new(|| regex(r"^[\w\-]+(\.[\w\-]+)+\.?(:\d+)?([/?#]\S*)?$"));
static DOTTED_WITH_PORT: LazyLock<Regex> = LazyLock::new(|| regex(r"^[\w\-]+(\.[\w\-]+)+\.?:\d+([/?#].*)?$"));

/// A path from a drive (`C:\a.html`, `C:/a.html`), a shared folder or the home folder, with Windows's slashes.
static WINDOWS_PATH: LazyLock<Regex> = LazyLock::new(|| regex(r"^([a-zA-Z]:[\\/]|\\\\|~\\)"));

fn is_file_path(text: &str) -> bool {
    text.starts_with('/') || text == "~" || text.starts_with("~/") || (cfg!(windows) && WINDOWS_PATH.is_match(text))
}

/// The host of "go/docs" or "go/": one word with no dot, then a slash. "24/7" has no letter, so it names none.
fn one_word_host(text: &str) -> Option<String> {
    if !ONE_WORD.is_match(text) {
        return None;
    }
    let host = text.split('/').next()?;
    host.chars().any(char::is_alphabetic).then(|| host.to_lowercase())
}

/// The host of a complete address.
pub fn host(url: &str) -> Option<String> {
    Url::parse(url).ok()?.host_str().filter(|host| !host.is_empty()).map(str::to_owned)
}

/// The host as a person reads it, without "www.".
pub fn display_host(url: &str) -> Option<String> {
    host(url).map(|host| host.strip_prefix("www.").map(str::to_owned).unwrap_or(host))
}

/// `typed_host` says whether a one-word host was entered as an address before. "go/docs" is a search, as
/// "and/or" is, until it was; a slash at the end always makes it an address.
pub fn looks_like_url(text: &str, typed_host: impl Fn(&str) -> bool) -> bool {
    let t = text.trim();
    if is_file_path(t) || InternalPage::parse(t).is_some() {
        return true;
    }
    if t.is_empty() || t.contains(' ') {
        return false;
    }
    if SCHEME_SLASHES.is_match(t) {
        return true;
    }
    if LOCALHOST.is_match(t) {
        return true;
    }
    if let Some(host) = one_word_host(t) {
        return t.ends_with('/') || typed_host(&host);
    }
    if ["about:", "data:", "file:"].iter().any(|scheme| t.starts_with(scheme)) || IPV4.is_match(t) {
        return true;
    }
    if !DOTTED.is_match(t) {
        return false;
    }
    // A top-level domain is never all digits ("3.14") nor one letter ("e.g.").
    let host = t.split(['/', ':', '?', '#']).next().unwrap_or(t);
    let tld = host.split('.').rfind(|label| !label.is_empty()).unwrap_or("");
    tld.chars().count() > 1 && tld.chars().any(char::is_alphabetic)
}

/// The address `text` opens, once it is known to be one.
pub fn from_input(text: &str, home: Option<&Path>) -> String {
    let t = text.trim();
    if let Some(page) = InternalPage::parse(t) {
        return page.url();
    }
    if is_file_path(t) {
        let path = match (t.strip_prefix('~'), home) {
            (Some(rest), Some(home)) => home.join(rest.trim_start_matches(std::path::is_separator)),
            _ => Path::new(t).to_path_buf(),
        };
        let url = if t.ends_with(std::path::is_separator) || t == "~" { Url::from_directory_path(&path) } else { Url::from_file_path(&path) };
        return url.map(String::from).unwrap_or_else(|()| format!("file://{t}"));
    }
    if SCHEME_SLASHES.is_match(t) {
        return t.to_owned();
    }
    // Before the bare-scheme check: "localhost:3000" is a host and port, not a "localhost:" address.
    if LOCALHOST.is_match(t) || one_word_host(t).is_some() || IPV4.is_match(t) {
        return format!("http://{t}");
    }
    if DOTTED_WITH_PORT.is_match(t) {
        return format!("https://{t}");
    }
    if SCHEME.is_match(t) {
        return t.to_owned();
    }
    format!("https://{t}")
}

/// Whether the engine shows this address itself. Anything else (mailto:, a meeting app's scheme) belongs to
/// another program.
pub fn opens_in_browser(url: &str) -> bool {
    let scheme = url.split(':').next().unwrap_or("").to_ascii_lowercase();
    ["http", "https", "about", "data", "blob", "file", "javascript", "ws", "wss", "chrome", "devtools", "view-source"].contains(&scheme.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_url(text: &str) -> bool {
        looks_like_url(text, |_| false)
    }

    #[test]
    fn addresses() {
        for text in [
            "example.com", "example.com?q=1", "example.com#top", "example.com.", "example.com:8080/a", "localhost", "localhost:3000/x",
            "127.0.0.1", "192.168.1.1:80/admin", "https://a", "about:blank", "go/", "/etc/hosts", "~/notes.html",
        ] {
            assert!(is_url(text), "{text} is an address");
        }
    }

    #[test]
    fn searches() {
        for text in ["", "rust", "rust lang", "3.14", "chapter-2.16", "e.g.", "U.S.", "and/or", "24/7", "what is example.com"] {
            assert!(!is_url(text), "{text} is a search");
        }
    }

    #[test]
    fn a_one_word_host_counts_once_it_was_typed() {
        assert!(looks_like_url("go/docs", |host| host == "go"));
        assert!(!looks_like_url("go/docs", |_| false));
    }

    #[test]
    fn schemes() {
        assert_eq!(from_input(" example.com ", None), "https://example.com");
        assert_eq!(from_input("localhost:3000", None), "http://localhost:3000");
        assert_eq!(from_input("10.0.0.1/x", None), "http://10.0.0.1/x");
        assert_eq!(from_input("example.com:8443/a", None), "https://example.com:8443/a");
        assert_eq!(from_input("go/", None), "http://go/");
        assert_eq!(from_input("about:blank", None), "about:blank");
        assert_eq!(from_input("http://a.b", None), "http://a.b");
    }

    #[cfg(unix)]
    #[test]
    fn file_paths() {
        assert_eq!(from_input("/tmp/a b.html", None), "file:///tmp/a%20b.html");
        assert_eq!(from_input("~/x.html", Some(Path::new("/home/ada"))), "file:///home/ada/x.html");
        assert_eq!(from_input("~", Some(Path::new("/home/ada"))), "file:///home/ada/");
    }

    #[cfg(windows)]
    #[test]
    fn file_paths() {
        assert!(is_url(r"C:\a b.html"));
        assert_eq!(from_input(r"C:\a b.html", None), "file:///C:/a%20b.html");
        assert_eq!(from_input("C:/a.html", None), "file:///C:/a.html");
        assert_eq!(from_input(r"~\x.html", Some(Path::new(r"C:\Users\ada"))), "file:///C:/Users/ada/x.html");
        assert_eq!(from_input("~", Some(Path::new(r"C:\Users\ada"))), "file:///C:/Users/ada/");
    }

    #[test]
    fn hosts() {
        assert_eq!(display_host("https://www.example.com/a").as_deref(), Some("example.com"));
        assert_eq!(host("about:blank"), None);
    }

    #[test]
    fn other_programs_schemes() {
        assert!(!opens_in_browser("mailto:a@b.c"));
        assert!(opens_in_browser("HTTPS://example.com"));
    }
}
