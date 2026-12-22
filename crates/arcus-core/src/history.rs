//! `history.json`: visited pages, one entry an address.

use std::{cmp::Reverse, collections::HashMap};

use serde::{Deserialize, Serialize};

use crate::{Timestamp, model::Extra, typed_url};

const KEPT: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub url: String,
    #[serde(default)]
    pub title: String,
    pub last_visit: Timestamp,
    pub visit_count: u64,
    /// How often the address was entered in the command bar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed_count: Option<u64>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Default)]
pub struct History {
    entries: Vec<HistoryEntry>,
    index: HashMap<String, usize>,
    pub dirty: bool,
}

impl History {
    pub fn new(entries: Vec<HistoryEntry>) -> Self {
        let mut history = History { entries, ..History::default() };
        history.reindex();
        history
    }

    fn reindex(&mut self) {
        self.index = self.entries.iter().enumerate().map(|(i, entry)| (entry.url.clone(), i)).collect();
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.index.clear();
        self.dirty = true;
    }

    fn entry(&mut self, url: &str, now: Timestamp) -> &mut HistoryEntry {
        self.dirty = true;
        if !self.index.contains_key(url) {
            if self.entries.len() >= KEPT {
                // Drops the oldest tenth at once, so a full history isn't sorted on every page.
                self.entries.sort_by_key(|entry| Reverse(entry.last_visit));
                self.entries.truncate(KEPT * 9 / 10);
                self.reindex();
            }
            self.index.insert(url.to_owned(), self.entries.len());
            self.entries.push(HistoryEntry {
                url: url.to_owned(),
                title: String::new(),
                last_visit: now,
                visit_count: 0,
                typed_count: None,
                extra: Extra::new(),
            });
        }
        let at = self.index[url];
        &mut self.entries[at]
    }

    pub fn visited(&mut self, url: &str, title: &str, now: Timestamp) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        let entry = self.entry(url, now);
        entry.last_visit = now;
        entry.visit_count += 1;
        if !title.is_empty() {
            entry.title = title.to_owned();
        }
    }

    pub fn typed(&mut self, url: &str, now: Timestamp) {
        if url.starts_with("http://") || url.starts_with("https://") {
            let entry = self.entry(url, now);
            entry.typed_count = Some(entry.typed_count.unwrap_or(0) + 1);
        }
    }

    /// Whether an address on this one-word host was entered before (`typed_url::looks_like_url`).
    pub fn has_typed_host(&self, host: &str) -> bool {
        self.entries
            .iter()
            .filter(|entry| entry.typed_count.unwrap_or(0) > 0)
            .any(|entry| typed_url::host(&entry.url).as_deref() == Some(host))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_visits() {
        let now = Timestamp::now();
        let mut history = History::default();
        history.visited("https://example.com/", "Example", now);
        history.visited("https://example.com/", "", now);
        history.visited("about:blank", "", now);
        assert_eq!(history.entries().len(), 1);
        assert_eq!((history.entries()[0].visit_count, history.entries()[0].title.as_str()), (2, "Example"));
    }

    #[test]
    fn knows_typed_hosts() {
        let mut history = History::default();
        history.visited("http://wiki/a", "", Timestamp::now());
        assert!(!history.has_typed_host("wiki"));
        history.typed("http://wiki/a", Timestamp::now());
        assert!(history.has_typed_host("wiki"));
    }
}
