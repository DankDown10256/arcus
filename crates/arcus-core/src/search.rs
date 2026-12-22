use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Deserialize;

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

    pub fn search_url(self, query: &str) -> String {
        let base = match self {
            Self::Google => "https://www.google.com/search?q=",
            Self::DuckDuckGo => "https://duckduckgo.com/?q=",
            Self::Bing => "https://www.bing.com/search?q=",
            Self::Brave => "https://search.brave.com/search?q=",
            Self::Kagi => "https://kagi.com/search?q=",
            Self::Ecosia => "https://www.ecosia.org/search?q=",
            Self::Startpage => "https://www.startpage.com/sp/search?query=",
        };
        format!("{base}{}", utf8_percent_encode(query.trim(), QUERY))
    }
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
    fn queries_are_encoded() {
        assert_eq!(SearchEngine::DuckDuckGo.search_url(" c++ & rust? "), "https://duckduckgo.com/?q=c%2B%2B%20%26%20rust%3F");
        assert_eq!(SearchEngine::Google.search_url("été"), "https://www.google.com/search?q=%C3%A9t%C3%A9");
    }
}
