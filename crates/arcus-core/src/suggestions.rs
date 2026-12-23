//! The command bar's rows. What was typed always comes first, so Return does what the text says; open tabs,
//! commands and history follow by how well they match. An address that was completed comes before the typed text.

use std::{collections::HashMap, path::Path};

use crate::{
    Id, Timestamp,
    actions::{self, Action},
    history::{History, HistoryEntry},
    language::{t, t_with},
    search::{self, SearchEngine},
    store::Store,
    typed_url,
};

pub const MAX_ROWS: usize = 8;
/// Past searches leave room for the pages.
const MAX_SEARCHES: usize = 3;
/// How much a site has to be used before Return goes there from its first letters. Entering its address counts for
/// `TYPED` visits, so once is enough.
const FAMILIAR: u64 = 3;
const TYPED: u64 = 3;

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

/// The end of an address, for the start that was typed.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    /// What goes after the typed text.
    pub rest: String,
    /// The address of the site as it was visited, with its scheme and its "www.".
    pub url: String,
}

fn uses(entry: &HistoryEntry) -> u64 {
    entry.visit_count.saturating_add(TYPED.saturating_mul(entry.typed_count.unwrap_or(0)))
}

/// The host that `text` starts, or once there is one, the next part of its path: "gith" gives "github.com", and
/// "github.com/ru" gives "github.com/rust-lang/". It is the one used the most, and lately.
pub fn complete(text: &str, history: &History, now: Timestamp) -> Option<Completion> {
    if text.contains(|c: char| c.is_whitespace() || matches!(c, '?' | '#')) {
        return None;
    }
    let (scheme, typed) = match text.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, text),
    };
    let typed = typed.strip_prefix("www.").unwrap_or(typed);
    // After a slash, what was typed is a place already.
    if typed.is_empty() || typed.ends_with('/') {
        return None;
    }

    struct Place<'a> {
        uses: u64,
        /// The uses, less those of long ago.
        weight: f64,
        /// The weight of the entry `url` is from.
        best: f64,
        url: &'a str,
    }
    let mut places: HashMap<&str, Place> = HashMap::new();
    for entry in history.entries().iter().filter(|entry| entry.visit_count > 0) {
        let Some((entry_scheme, rest)) = entry.url.split_once("://") else { continue };
        if scheme.is_some_and(|scheme| !scheme.eq_ignore_ascii_case(entry_scheme)) {
            continue;
        }
        let address = rest.strip_prefix("www.").unwrap_or(rest);
        if !address.get(..typed.len()).is_some_and(|start| start.eq_ignore_ascii_case(typed)) || search::searched(&entry.url).is_some() {
            continue;
        }
        let path_end = address.find(['?', '#']).unwrap_or(address.len());
        // What was typed has none of these, so it ends before them.
        let next = address[typed.len()..path_end].find('/').map(|at| typed.len() + at);
        let end = match next {
            // A host goes without its slash, as people write it.
            Some(slash) if typed.contains('/') => slash + 1,
            Some(slash) => slash,
            None => path_end,
        };
        let days = now.seconds_since(entry.last_visit).max(0) as f64 / 86_400.0;
        let weight = uses(entry) as f64 / (1.0 + days / 30.0);
        let url = &entry.url[..entry.url.len() - address.len() + end];
        let place = places.entry(&address[..end]).or_insert(Place { uses: 0, weight: 0.0, best: -1.0, url });
        place.uses = place.uses.saturating_add(uses(entry));
        place.weight += weight;
        if weight > place.best {
            (place.best, place.url) = (weight, url);
        }
    }
    let (address, place) = places
        .into_iter()
        // A place that needs its scheme to be an address, such as a one-word host, isn't one people type.
        .filter(|(address, place)| place.uses >= FAMILIAR && address.len() > typed.len() && typed_url::looks_like_url(address, |_| false))
        .max_by(|(a, one), (b, other)| one.weight.total_cmp(&other.weight).then_with(|| b.len().cmp(&a.len())).then_with(|| b.cmp(a)))?;
    let slash = if address.contains('/') { "" } else { "/" };
    Some(Completion { rest: address[typed.len()..].to_owned(), url: format!("{}{slash}", place.url) })
}

/// What was searched before, whatever the engine, for the one in use now.
fn past_searches(query: &str, typed: &str, history: &History, engine: SearchEngine, now: Timestamp) -> Vec<(f64, Suggestion)> {
    let mut searches: HashMap<String, (String, Timestamp, u64)> = HashMap::new();
    for entry in history.entries().iter().filter(|entry| entry.visit_count > 0) {
        let Some(text) = search::searched(&entry.url) else { continue };
        let known = searches.entry(text.to_lowercase()).or_insert_with(|| (text.clone(), entry.last_visit, 0));
        if entry.last_visit > known.1 {
            (known.0, known.1) = (text, entry.last_visit);
        }
        known.2 = known.2.saturating_add(entry.visit_count);
    }
    searches.remove(&typed.to_lowercase());
    let mut found: Vec<(f64, Suggestion)> = searches
        .into_values()
        .filter_map(|(text, last, visits)| {
            let score = score(query, &text, "")? + recency(visits, last, now);
            let target = Target::Search(engine.search_url(&text));
            Some((score, Suggestion { title: text, detail: t("Past search").to_owned(), target }))
        })
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.title.cmp(&b.1.title)));
    found.truncate(MAX_SEARCHES);
    found
}

fn recency(visits: u64, last: Timestamp, now: Timestamp) -> f64 {
    let days = now.seconds_since(last).max(0) as f64 / 86_400.0;
    8.0 * (1.0 + visits as f64).ln() - 2.0 * (1.0 + days).ln()
}

/// `text` is what was typed, without the end that `completion` adds.
pub fn suggest(
    text: &str,
    completion: Option<&Completion>,
    store: &Store,
    history: &History,
    engine: SearchEngine,
    home: Option<&Path>,
    now: Timestamp,
) -> Vec<Suggestion> {
    let typed = text.trim();
    if typed.is_empty() {
        return recent_tabs(store);
    }
    let query = typed.to_lowercase();
    let completed = completion.map(|completion| Suggestion {
        title: format!("{typed}{}", completion.rest),
        detail: t("Open address").to_owned(),
        target: Target::Open(completion.url.clone()),
    });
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

    let mut ranked = past_searches(&query, typed, history, engine, now);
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
        let is_first = |row: &Suggestion| matches!(&row.target, Target::Open(url) if *url == entry.url);
        if open_urls.contains(&entry.url.as_str()) || is_first(&first) || completed.as_ref().is_some_and(is_first) {
            continue;
        }
        if let Some(score) = score(&query, &entry.title, &entry.url).filter(|_| search::searched(&entry.url).is_none()) {
            let weight = recency(uses(entry), entry.last_visit, now);
            let title = if entry.title.is_empty() { entry.url.clone() } else { entry.title.clone() };
            let detail = typed_url::display_host(&entry.url).unwrap_or_default();
            ranked.push((score + weight, Suggestion { title, detail, target: Target::Open(entry.url.clone()) }));
        }
    }
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    completed.into_iter().chain([first]).chain(ranked.into_iter().map(|(_, row)| row)).take(MAX_ROWS).collect()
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
        suggest(text, None, store, history, SearchEngine::DuckDuckGo, None, Timestamp::now())
    }

    fn visit(history: &mut History, url: &str, times: usize) {
        for _ in 0..times {
            history.visited(url, "", Timestamp::now());
        }
    }

    #[test]
    fn completes_hosts_then_paths() {
        let mut history = History::default();
        visit(&mut history, "https://github.com/rust-lang/rust?tab=readme", 4);
        visit(&mut history, "https://github.com/", 2);
        visit(&mut history, "https://gitlab.com/", 5);
        visit(&mut history, "https://www.youtube.com/watch?v=1", 3);
        let complete = |text: &str| complete(text, &history, Timestamp::now()).map(|found| (format!("{text}{}", found.rest), found.url));
        let found = |shown: &str, url: &str| Some((shown.to_owned(), url.to_owned()));

        assert_eq!(complete("g"), found("github.com", "https://github.com/"));
        assert_eq!(complete("GitL"), found("GitLab.com", "https://gitlab.com/"));
        assert_eq!(complete("you"), found("youtube.com", "https://www.youtube.com/"));
        assert_eq!(complete("https://www.you"), found("https://www.youtube.com", "https://www.youtube.com/"));
        assert_eq!(complete("github.com/ru"), found("github.com/rust-lang/", "https://github.com/rust-lang/"));
        assert_eq!(complete("github.com/rust-lang/r"), found("github.com/rust-lang/rust", "https://github.com/rust-lang/rust"));
        for text in ["", "hub", "git hub", "github.com", "github.com/", "http://git", "www.", "é"] {
            assert_eq!(complete(text), None, "{text}");
        }
    }

    #[test]
    fn only_familiar_sites_are_completed() {
        let mut history = History::default();
        visit(&mut history, "https://rust-lang.org/", 1);
        visit(&mut history, "http://wiki/", 9);
        visit(&mut history, "https://www.google.com/search?q=rust", 9);
        for text in ["rust", "wi", "goo"] {
            assert_eq!(complete(text, &history, Timestamp::now()), None, "{text}");
        }
        history.typed("https://rust-lang.org/", Timestamp::now());
        assert!(complete("rust", &history, Timestamp::now()).is_some());
    }

    #[test]
    fn a_completed_address_leaves_the_search_second() {
        let (store, mut history) = (store(), History::default());
        visit(&mut history, "https://github.com/", 3);
        let now = Timestamp::now();
        let completion = complete("git", &history, now);
        let rows = suggest("git", completion.as_ref(), &store, &history, SearchEngine::DuckDuckGo, None, now);
        assert_eq!((rows[0].title.as_str(), &rows[0].target), ("github.com", &Target::Open("https://github.com/".to_owned())));
        assert_eq!(rows[1].target, Target::Search("https://duckduckgo.com/?q=git".to_owned()));
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn past_searches_come_back_as_they_were_typed() {
        let (store, mut history) = (store(), History::default());
        visit(&mut history, "https://www.google.com/search?q=rust+lifetimes&hl=fr", 1);
        visit(&mut history, "https://www.google.com/search?q=Rust+Lifetimes&start=10", 1);
        let found = rows("rust", &store, &history);
        assert_eq!(found.len(), 2);
        assert_eq!(found[1].title.to_lowercase(), "rust lifetimes");
        assert!(matches!(&found[1].target, Target::Search(url) if url.starts_with("https://duckduckgo.com/?q=")));
        assert_eq!(rows("rust lifetimes", &store, &history).len(), 1);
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
