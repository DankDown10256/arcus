use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;
use url::Url;

const QUERY: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum SearchEngine {
    #[default]
    Google,
    DuckDuckGo,
    Bing,
    Brave,
    Kagi,
    Ecosia,
    Startpage,
}

impl From<String> for SearchEngine {
    /// An engine this port doesn't know (a custom one, say) falls back to the default.
    fn from(name: String) -> Self {
        match name.as_str() {
            "duckduckgo" => Self::DuckDuckGo,
            "bing" => Self::Bing,
            "brave" => Self::Brave,
            "kagi" => Self::Kagi,
            "ecosia" => Self::Ecosia,
            "startpage" => Self::Startpage,
            _ => Self::Google,
        }
    }
}

impl SearchEngine {
    pub const ALL: [SearchEngine; 7] = [Self::Google, Self::DuckDuckGo, Self::Bing, Self::Brave, Self::Kagi, Self::Ecosia, Self::Startpage];

    /// Its name in settings.json.
    pub fn key(self) -> String {
        self.label().to_lowercase()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::Brave => "Brave",
            Self::Kagi => "Kagi",
            Self::Ecosia => "Ecosia",
            Self::Startpage => "Startpage",
        }
    }

    /// The address of its results, up to what is searched.
    fn base(self) -> &'static str {
        match self {
            Self::Google => "https://www.google.com/search?q=",
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Bing => "https://www.bing.com/search?q=",
            Self::Brave => "https://search.brave.com/search?q=",
            Self::Kagi => "https://kagi.com/search?q=",
            Self::Ecosia => "https://www.ecosia.org/search?q=",
            Self::Startpage => "https://www.startpage.com/sp/search?query=",
        }
    }

    pub fn search_url(self, query: &str) -> String {
        format!("{}{}", self.base(), utf8_percent_encode(query.trim(), QUERY))
    }
}

/// What was searched, if this is the address of an engine's results. Engines add their own parameters around it.
pub fn searched(url: &str) -> Option<String> {
    let name = SearchEngine::ALL.into_iter().find_map(|engine| {
        let (page, name) = engine.base().split_once('?')?;
        url.strip_prefix(page)?.starts_with('?').then(|| name.trim_end_matches('='))
    })?;
    let url = Url::parse(url).ok()?;
    let (_, query) = url.query_pairs().find(|(key, _)| key == name)?;
    let query = query.trim();
    (!query.is_empty()).then(|| query.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_engine_is_read_back_from_its_key() {
        for engine in SearchEngine::ALL {
            assert_eq!(SearchEngine::from(engine.key()), engine);
        }
    }

    #[test]
    fn searches_are_read_back() {
        for engine in SearchEngine::ALL {
            assert_eq!(searched(&engine.search_url("été & c++")).as_deref(), Some("été & c++"));
        }
        assert_eq!(searched("https://www.google.com/search?sca_esv=1&q=two+words&hl=fr").as_deref(), Some("two words"));
        for other in ["https://www.google.com/", "https://www.google.com/search?hl=fr", "https://duckduckgo.com/about?q=a", "https://example.com/search?q=a"] {
            assert_eq!(searched(other), None, "{other}");
        }
    }

    #[test]
    fn queries_are_encoded() {
        assert_eq!(SearchEngine::DuckDuckGo.search_url(" c++ & rust? "), "https://duckduckgo.com/?q=c%2B%2B%20%26%20rust%3F");
        assert_eq!(SearchEngine::Google.search_url("été"), "https://www.google.com/search?q=%C3%A9t%C3%A9");
    }
}
