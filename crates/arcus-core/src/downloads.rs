//! `downloads.json`: what was downloaded, oldest first. Taking one off the list leaves its file alone.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Id, Timestamp, model::Extra};

const KEPT: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DownloadState {
    Running,
    Paused,
    Finished,
    Canceled,
    Failed,
}

impl DownloadState {
    pub fn is_over(self) -> bool {
        !matches!(self, Self::Running | Self::Paused)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: Id,
    pub url: String,
    pub path: PathBuf,
    /// In bytes, like `total`.
    #[serde(default)]
    pub received: u64,
    /// None when the server didn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    pub started: Timestamp,
    pub state: DownloadState,
    /// Bytes a second, while it runs.
    #[serde(skip)]
    pub speed: u64,
    #[serde(flatten)]
    pub extra: Extra,
}

/// How far a download is, as Chromium reports it.
#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub received: u64,
    pub total: Option<u64>,
    pub speed: u64,
    pub state: DownloadState,
}

#[derive(Debug, Default)]
pub struct Downloads {
    items: Vec<Download>,
    pub dirty: bool,
}

impl Downloads {
    /// Nothing runs yet when the file is read: what did when it was written was cut short.
    pub fn new(mut items: Vec<Download>) -> Self {
        for item in items.iter_mut().filter(|item| !item.state.is_over()) {
            item.state = DownloadState::Failed;
        }
        Downloads { items, dirty: false }
    }

    pub fn items(&self) -> &[Download] {
        &self.items
    }

    pub fn get(&self, id: Id) -> Option<&Download> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn start(&mut self, url: &str, path: PathBuf, total: Option<u64>, now: Timestamp) -> Id {
        if self.items.len() >= KEPT
            && let Some(oldest) = self.items.iter().position(|item| item.state.is_over())
        {
            self.items.remove(oldest);
        }
        let id = Id::new();
        self.items.push(Download {
            id,
            url: url.to_owned(),
            path,
            received: 0,
            total,
            started: now,
            state: DownloadState::Running,
            speed: 0,
            extra: Extra::new(),
        });
        self.dirty = true;
        id
    }

    /// The new state, when it isn't the one before. Only that is worth writing to the disk.
    pub fn update(&mut self, id: Id, progress: Progress) -> Option<DownloadState> {
        let item = self.items.iter_mut().find(|item| item.id == id)?;
        (item.received, item.speed) = (progress.received, progress.speed);
        item.total = progress.total.or(item.total);
        if item.state == progress.state {
            return None;
        }
        item.state = progress.state;
        self.dirty = true;
        Some(progress.state)
    }

    /// One that still runs stays.
    pub fn remove(&mut self, id: Id) {
        self.items.retain(|item| item.id != id || !item.state.is_over());
        self.dirty = true;
    }

    pub fn clear(&mut self) {
        self.items.retain(|item| !item.state.is_over());
        self.dirty = true;
    }

    pub fn any_running(&self) -> bool {
        self.items.iter().any(|item| !item.state.is_over())
    }

    /// Of all that run together, from 0 to 1. None when no size is known.
    pub fn progress(&self) -> Option<f32> {
        let sized = self.items.iter().filter(|item| !item.state.is_over()).filter_map(|item| Some((item.received, item.total?)));
        let (received, total) = sized.fold((0, 0), |(received, total), item| (received + item.0, total + item.1));
        (total > 0).then(|| (received as f32 / total as f32).min(1.))
    }
}

/// Where a download named `suggested` by its server goes in `folder`: only the last part of the name counts,
/// so a server can't reach another folder, and a file already there is never replaced.
pub fn destination(folder: &Path, suggested: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let last = suggested.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last.chars().filter(|c| !c.is_control() && !r#"<>:"|?*"#.contains(*c)).collect();
    // A leading dot would hide the file.
    let name = match clean.trim().trim_start_matches('.').trim() {
        "" => "download",
        name => name,
    };
    let first = folder.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    (2..)
        .map(|n| folder.join(format!("{stem} ({n}){extension}")))
        .find(|path| !taken(path))
        .expect("an endless range always has a free name")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(suggested: &str, taken: &[&str]) -> String {
        let folder = Path::new("downloads");
        let path = destination(folder, suggested, |path| taken.iter().any(|name| folder.join(name) == path));
        assert_eq!(path.parent(), Some(folder));
        path.file_name().unwrap().to_str().unwrap().to_owned()
    }

    #[test]
    fn stays_in_the_folder() {
        assert_eq!(name("../../.bashrc", &[]), "bashrc");
        assert_eq!(name("..\\..\\evil.exe", &[]), "evil.exe");
        assert_eq!(name("..", &[]), "download");
        assert_eq!(name("", &[]), "download");
    }

    fn progress(received: u64, state: DownloadState) -> Progress {
        Progress { received, total: Some(100), speed: 10, state }
    }

    #[test]
    fn follows_what_runs() {
        let mut downloads = Downloads::default();
        let a = downloads.start("https://example.com/a", "a".into(), Some(100), Timestamp::now());
        let b = downloads.start("https://example.com/b", "b".into(), None, Timestamp::now());
        assert_eq!(downloads.update(a, progress(50, DownloadState::Running)), None);
        assert_eq!(downloads.progress(), Some(0.5));
        assert_eq!(downloads.update(a, progress(100, DownloadState::Finished)), Some(DownloadState::Finished));
        assert_eq!(downloads.progress(), None);
        assert!(downloads.any_running());
        downloads.remove(b);
        downloads.clear();
        assert_eq!(downloads.items().iter().map(|item| item.id).collect::<Vec<_>>(), [b]);
    }

    #[test]
    fn what_ran_at_the_end_was_cut_short() {
        let mut downloads = Downloads::default();
        downloads.start("https://example.com/a", "a".into(), Some(100), Timestamp::now());
        let written = serde_json::to_string(downloads.items()).unwrap();
        let read = Downloads::new(serde_json::from_str(&written).unwrap());
        assert_eq!(read.items()[0].state, DownloadState::Failed);
        assert!(!read.any_running());
    }

    #[test]
    fn never_replaces_a_file() {
        assert_eq!(name("a.pdf", &["a.pdf", "a (2).pdf"]), "a (3).pdf");
        assert_eq!(name("notes", &["notes"]), "notes (2)");
    }
}
