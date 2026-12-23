//! Bookmarks of other browsers: from the file each Chromium browser keeps, or from the HTML file they can all export.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bookmark {
    Page { name: String, url: String },
    Folder { name: String, children: Vec<Bookmark> },
}

/// A browser on this computer that has bookmarks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub name: &'static str,
    /// One or two for each of its profiles.
    pub files: Vec<PathBuf>,
}

#[cfg(windows)]
const BROWSERS: [(&str, &str); 5] = [
    ("Chrome", r"Google\Chrome\User Data"),
    ("Chromium", r"Chromium\User Data"),
    ("Brave", r"BraveSoftware\Brave-Browser\User Data"),
    ("Edge", r"Microsoft\Edge\User Data"),
    ("Vivaldi", r"Vivaldi\User Data"),
];
#[cfg(not(windows))]
const BROWSERS: [(&str, &str); 5] =
    [("Chrome", "google-chrome"), ("Chromium", "chromium"), ("Brave", "BraveSoftware/Brave-Browser"), ("Edge", "microsoft-edge"), ("Vivaldi", "vivaldi")];

pub fn sources() -> Vec<Source> {
    let Some(home) = (if cfg!(windows) { dirs::data_local_dir() } else { dirs::config_dir() }) else { return Vec::new() };
    BROWSERS.into_iter().map(|(name, folder)| Source { name, files: files_in(&home.join(folder)) }).filter(|source| !source.files.is_empty()).collect()
}

fn files_in(browser: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(browser) else { return Vec::new() };
    let is_profile = |name: &str| name == "Default" || name.starts_with("Profile ");
    let mut profiles: Vec<_> = entries.flatten().filter(|entry| entry.file_name().to_str().is_some_and(is_profile)).map(|entry| entry.path()).collect();
    profiles.sort();
    // The second is for the bookmarks of a Google account.
    profiles.iter().flat_map(|profile| ["Bookmarks", "AccountBookmarks"].map(|name| profile.join(name))).filter(|file| file.is_file()).collect()
}

/// None when it isn't a file of bookmarks.
pub fn read(text: &str) -> Option<Vec<Bookmark>> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('{') { from_chromium(text) } else { from_html(text) }
}

/// Leaves out what only works in the browser it comes from, and scripts.
fn is_page(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| ["http", "https", "file"].iter().any(|known| scheme.eq_ignore_ascii_case(known)))
}

/// What the bookmarks bar has comes first, on its own. The other lists keep a folder.
fn from_chromium(text: &str) -> Option<Vec<Bookmark>> {
    let file: Value = serde_json::from_str(text).ok()?;
    let roots = &file["roots"];
    if !roots.is_object() {
        return None;
    }
    let mut found = chromium_children(&roots["bookmark_bar"]);
    for root in ["other", "synced"].map(|name| &roots[name]) {
        let children = chromium_children(root);
        if !children.is_empty() {
            found.push(Bookmark::Folder { name: chromium_name(root), children });
        }
    }
    Some(found)
}

fn chromium_name(node: &Value) -> String {
    node["name"].as_str().unwrap_or_default().trim().to_owned()
}

fn chromium_children(node: &Value) -> Vec<Bookmark> {
    let children = node["children"].as_array().map(Vec::as_slice).unwrap_or_default();
    children
        .iter()
        .filter_map(|child| match child["type"].as_str()? {
            "folder" => Some(Bookmark::Folder { name: chromium_name(child), children: chromium_children(child) }),
            "url" => {
                let url = child["url"].as_str().filter(|url| is_page(url))?;
                Some(Bookmark::Page { name: chromium_name(child), url: url.to_owned() })
            }
            _ => None,
        })
        .collect()
}

/// The parts of the export that matter: a folder's name, a page, and where a list starts and ends.
static HTML: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<h3(?P<about>[^>]*)>(?P<folder>.*?)</h3>|<a\s[^>]*?href\s*=\s*"(?P<url>[^"]*)"[^>]*>(?P<page>.*?)</a>|<(?P<end>/?)dl\b"#).expect("a valid pattern")
});

fn from_html(text: &str) -> Option<Vec<Bookmark>> {
    let mut found = Vec::new();
    // The lists still open. One without a name goes straight into the one around it.
    let mut open: Vec<(Option<String>, Vec<Bookmark>)> = Vec::new();
    let mut next_name = None;
    let mut has_list = false;

    fn close(open: &mut Vec<(Option<String>, Vec<Bookmark>)>, found: &mut Vec<Bookmark>) {
        let Some((name, children)) = open.pop() else { return };
        let around = open.last_mut().map_or(found, |(_, list)| list);
        match name {
            Some(name) => around.push(Bookmark::Folder { name, children }),
            None => around.extend(children),
        }
    }

    for part in HTML.captures_iter(text) {
        if let Some(name) = part.name("folder") {
            let is_bar = part["about"].to_ascii_lowercase().contains(r#"personal_toolbar_folder="true""#);
            next_name = (!is_bar).then(|| plain(name.as_str()));
        } else if let Some(url) = part.name("url") {
            let url = plain(url.as_str());
            if is_page(&url) {
                let page = Bookmark::Page { name: plain(&part["page"]), url };
                open.last_mut().map_or(&mut found, |(_, list)| list).push(page);
            }
        } else if part["end"].is_empty() {
            has_list = true;
            open.push((next_name.take(), Vec::new()));
        } else {
            close(&mut open, &mut found);
        }
    }
    while !open.is_empty() {
        close(&mut open, &mut found);
    }
    has_list.then_some(found)
}

fn plain(html: &str) -> String {
    let text = html.trim().replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'");
    // Last, or "&amp;lt;" would lose its meaning.
    text.replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(name: &str, url: &str) -> Bookmark {
        Bookmark::Page { name: name.to_owned(), url: url.to_owned() }
    }

    fn folder(name: &str, children: Vec<Bookmark>) -> Bookmark {
        Bookmark::Folder { name: name.to_owned(), children }
    }

    #[test]
    fn a_chromium_file() {
        let text = r#"{"version": 1, "roots": {
            "bookmark_bar": {"type": "folder", "name": "Bar", "children": [
                {"type": "url", "name": "A", "url": "https://a.example/"},
                {"type": "url", "name": "Script", "url": "javascript:alert(1)"},
                {"type": "folder", "name": "Work", "children": [{"type": "url", "name": "B", "url": "https://b.example/"}]}
            ]},
            "other": {"type": "folder", "name": "Other", "children": [{"type": "url", "name": "C", "url": "https://c.example/"}]},
            "synced": {"type": "folder", "name": "Mobile", "children": []}
        }}"#;
        let expected = vec![
            page("A", "https://a.example/"),
            folder("Work", vec![page("B", "https://b.example/")]),
            folder("Other", vec![page("C", "https://c.example/")]),
        ];
        assert_eq!(read(text), Some(expected));
    }

    #[test]
    fn an_exported_file() {
        let text = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
            <TITLE>Bookmarks</TITLE><H1>Bookmarks</H1>
            <DL><p>
                <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">Bar</H3>
                <DL><p>
                    <DT><A HREF="https://a.example/?x=1&amp;y=2" ADD_DATE="1" ICON="data:image/png;base64,AA==">Tom &amp; Co</A>
                    <DT><H3>Work</H3>
                    <DL><p>
                        <DT><A HREF="https://b.example/">B</A>
                    </DL><p>
                </DL><p>
                <DT><A HREF="place:sort=8">Recent</A>
                <DT><A HREF="https://c.example/">C</A>
            </DL><p>"#;
        let expected = vec![
            page("Tom & Co", "https://a.example/?x=1&y=2"),
            folder("Work", vec![page("B", "https://b.example/")]),
            page("C", "https://c.example/"),
        ];
        assert_eq!(read(text), Some(expected));
    }

    #[test]
    fn other_files() {
        assert_eq!(read("just text"), None);
        assert_eq!(read(r#"{"name": "package"}"#), None);
        assert_eq!(read("{ not json"), None);
    }
}
