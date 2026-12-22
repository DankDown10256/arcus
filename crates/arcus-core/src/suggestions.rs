//! The command bar's rows. What was typed always comes first, so Return does what the text says; open tabs,
//! commands and history follow by how well they match.

use std::path::Path;

use crate::{
    Id, Timestamp,
    actions::{self, Action},
    history::History,
    language::{t, t_with},
    search::SearchEngine,
    store::Store,
    typed_url,
};

pub const MAX_ROWS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Open(String),
    Search(String),
    SwitchTo(Id),
    Run(Action),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    pub target: Target,
    pub title: String,
    pub detail: String,
}

/// How well `query` (lower case) matches, or None. Every word has to be somewhere in the title or address.
fn score(query: &str, title: &str, url: &str) -> Option<f64> {
    let title = title.to_lowercase();
    let address = url.to_lowercase();
    let address = address.split_once("://").map_or(address.as_str(), |(_, rest)| rest);
    let address = address.strip_prefix("www.").unwrap_or(address);
    if !query.split_whitespace().all(|word| title.contains(word) || address.contains(word)) {
        return None;
    }
    Some(if address.starts_with(query) {
        100.0
    } else if title.starts_with(query) {
        80.0
    } else if title.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(query)) {
        60.0
    } else {
        30.0
    })
}

pub fn suggest(text: &str, store: &Store, history: &History, engine: SearchEngine, home: Option<&Path>, now: Timestamp) -> Vec<Suggestion> {
    let typed = text.trim();
    if typed.is_empty() {
        return recent_tabs(store);
    }
    let query = typed.to_lowercase();
    let first = if typed_url::looks_like_url(typed, |host| history.has_typed_host(host)) {
        let url = typed_url::from_input(typed, home);
        Suggestion { title: typed.to_owned(), detail: t("Open address").to_owned(), target: Target::Open(url) }
    } else {
        Suggestion {
            title: typed.to_owned(),
            detail: t_with("Search {}", engine.label()),
            target: Target::Search(engine.search_url(typed)),
        }
    };

    let mut ranked: Vec<(f64, Suggestion)> = Vec::new();
    let mut open_urls = Vec::new();
    for tab in store.tabs_in_focused_space() {
        let Some(item) = store.item(tab) else { continue };
        let Some(data) = item.tab() else { continue };
        open_urls.push(data.url.as_str());
        if Some(tab) != store.selected()
            && let Some(score) = score(&query, &item.display_title(), &data.url)
        {
            ranked.push((score + 25.0, tab_row(store, tab)));
        }
    }
    for info in actions::ALL.iter().filter(|info| info.in_command_bar) {
        // The English name works too, for a habit or a guide.
        if let Some(score) = score(&query, t(info.name), "").or_else(|| score(&query, info.name, "")) {
            ranked.push((score, Suggestion { title: t(info.name).to_owned(), detail: t("Command").to_owned(), target: Target::Run(info.action) }));
        }
    }
    for entry in history.entries() {
        if open_urls.contains(&entry.url.as_str()) || matches!(&first.target, Target::Open(url) if *url == entry.url) {
            continue;
        }
        if let Some(score) = score(&query, &entry.title, &entry.url) {
            let days = now.seconds_since(entry.last_visit).max(0) as f64 / 86_400.0;
            let visits = entry.visit_count as f64 + 3.0 * entry.typed_count.unwrap_or(0) as f64;
            let weight = 8.0 * (1.0 + visits).ln() - 2.0 * (1.0 + days).ln();
            let title = if entry.title.is_empty() { entry.url.clone() } else { entry.title.clone() };
            let detail = typed_url::display_host(&entry.url).unwrap_or_default();
            ranked.push((score + weight, Suggestion { title, detail, target: Target::Open(entry.url.clone()) }));
        }
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    std::iter::once(first).chain(ranked.into_iter().map(|(_, row)| row)).take(MAX_ROWS).collect()
}

fn tab_row(store: &Store, id: Id) -> Suggestion {
    let title = store.item(id).map(|item| item.display_title()).unwrap_or_default();
    Suggestion { title, detail: t("Switch to tab").to_owned(), target: Target::SwitchTo(id) }
}

/// An empty command bar offers the tabs shown last.
fn recent_tabs(store: &Store) -> Vec<Suggestion> {
    let here = store.tabs_in_focused_space();
    store
        .shown_before()
        .iter()
        .filter(|&&id| here.contains(&id) && Some(id) != store.selected())
        .take(5)
        .map(|&id| tab_row(store, id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::SidebarDocument, session::Session, settings::Settings, store::Placement};

    fn store() -> Store {
        Store::new(SidebarDocument::fresh(Timestamp::now()), Vec::new(), Session::default(), Settings::default(), Timestamp::now())
    }

    fn rows(text: &str, store: &Store, history: &History) -> Vec<Suggestion> {
        suggest(text, store, history, SearchEngine::DuckDuckGo, None, Timestamp::now())
    }

    #[test]
    fn typed_text_comes_first() {
        let (store, history) = (store(), History::default());
        assert_eq!(rows("example.com", &store, &history)[0].target, Target::Open("https://example.com".to_owned()));
        assert_eq!(rows("two words", &store, &history)[0].target, Target::Search("https://duckduckgo.com/?q=two%20words".to_owned()));
        assert_eq!(rows("arcus::settings", &store, &history)[0].target, Target::Open("arcus://settings".to_owned()));
        assert!(rows("", &store, &history).is_empty());
    }

    #[test]
    fn finds_open_tabs_and_commands() {
        let mut store = store();
        let now = Timestamp::now();
        let blog = store.open_tab("https://blog.example.org/", Placement::Foreground, now);
        store.open_tab("https://other.example.org/", Placement::Foreground, now);
        let history = History::default();
        assert_eq!(rows("blog", &store, &history)[1].target, Target::SwitchTo(blog));
        assert!(rows("clear", &store, &history).iter().any(|row| row.target == Target::Run(Action::ClearToday)));
    }

    #[test]
    fn a_page_visited_often_ranks_higher() {
        let (store, now) = (store(), Timestamp::now());
        let mut history = History::default();
        history.visited("https://rare.example.com/docs", "Docs", now);
        for _ in 0..20 {
            history.visited("https://often.example.com/docs", "Docs", now);
        }
        assert_eq!(rows("docs", &store, &history)[1].target, Target::Open("https://often.example.com/docs".to_owned()));
    }
}
