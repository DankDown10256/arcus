//! `settings.json`, in the Mac app's format. This port acts on a few of its fields. A change writes only the
//! fields it is about, so the rest of a file copied from a Mac stays as it was.

use serde::Deserialize;
use serde_json::Value;

use crate::{language::Language, model::Extra, search::SearchEngine};

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub search_engine: SearchEngine,
    pub new_tabs_at_top: bool,
    pub background_tabs_below_current: bool,
    pub auto_archive_enabled: bool,
    pub auto_archive: String,
    /// 90 or 180 days, which the file spells "thirtyDays" in `autoArchive` for older versions.
    pub auto_archive_days: Option<i64>,
    /// The Mac's name for it. There too it turns the browser as well as its pages.
    pub website_appearance: Appearance,
    /// Not in the Mac's file: a Mac app takes its language from the system.
    pub language: Language,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            search_engine: SearchEngine::Google,
            new_tabs_at_top: true,
            background_tabs_below_current: true,
            auto_archive_enabled: true,
            auto_archive: "twelveHours".to_owned(),
            auto_archive_days: None,
            website_appearance: Appearance::Automatic,
            language: Language::System,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum Appearance {
    /// The system's.
    #[default]
    Automatic,
    Light,
    Dark,
}

impl From<String> for Appearance {
    fn from(name: String) -> Self {
        match name.as_str() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::Automatic,
        }
    }
}

impl Appearance {
    fn key(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// None leaves it to the system.
    pub fn forces_dark(self) -> Option<bool> {
        match self {
            Self::Automatic => None,
            Self::Light => Some(false),
            Self::Dark => Some(true),
        }
    }
}

const DAY: i64 = 86_400;

/// How long an unused tab can stay in Today: the file's name for it, and the seconds. The last two are longer
/// than Arc's choices, and the file spells them in days.
static THRESHOLDS: [(&str, i64); 6] =
    [("twelveHours", DAY / 2), ("twentyFourHours", DAY), ("sevenDays", 7 * DAY), ("thirtyDays", 30 * DAY), ("ninetyDays", 90 * DAY), ("oneEightyDays", 180 * DAY)];

impl Settings {
    /// How long an unused Today tab stays, or None when it stays for good. A value this port doesn't know is
    /// the longest one: a tab is only ever archived later than asked, never sooner.
    pub fn auto_archive_seconds(&self) -> Option<i64> {
        if !self.auto_archive_enabled {
            return None;
        }
        let named = THRESHOLDS.iter().find(|(name, _)| *name == self.auto_archive).map_or(180 * DAY, |(_, seconds)| *seconds);
        Some(named.max(self.auto_archive_days.unwrap_or(0).clamp(0, 36_500) * DAY))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    SearchEngine(SearchEngine),
    NewTabsAtTop(bool),
    LinksBelowTheirPage(bool),
    /// Seconds, as `auto_archive_seconds` says them.
    AutoArchive(Option<i64>),
    Appearance(Appearance),
    Language(Language),
}

/// The file as it is, with what this port doesn't know.
#[derive(Clone, Debug, Default)]
pub struct SettingsFile {
    fields: Extra,
    pub dirty: bool,
}

impl SettingsFile {
    pub fn new(fields: Extra) -> Self {
        SettingsFile { fields, dirty: false }
    }

    pub fn fields(&self) -> &Extra {
        &self.fields
    }

    /// A field that can't be read has its default, and doesn't take the others with it.
    pub fn settings(&self) -> Settings {
        let read = |fields: Extra| serde_json::from_value::<Settings>(Value::Object(fields));
        read(self.fields.clone()).unwrap_or_else(|_| {
            let readable = self.fields.iter().filter(|(name, value)| read(Extra::from_iter([((*name).clone(), (*value).clone())])).is_ok());
            read(readable.map(|(name, value)| (name.clone(), value.clone())).collect()).unwrap_or_default()
        })
    }

    pub fn change(&mut self, change: Change) {
        let mut set = |name: &str, value: Value| self.fields.insert(name.to_owned(), value);
        match change {
            Change::SearchEngine(engine) => {
                set("searchEngine", engine.key().into());
            }
            Change::NewTabsAtTop(on) => {
                set("newTabsAtTop", on.into());
            }
            Change::LinksBelowTheirPage(on) => {
                set("backgroundTabsBelowCurrent", on.into());
            }
            Change::AutoArchive(None) => {
                set("autoArchiveEnabled", false.into());
            }
            Change::AutoArchive(Some(seconds)) => {
                set("autoArchiveEnabled", true.into());
                // Arc's 30 days are the longest an older version reads.
                let named = THRESHOLDS[..4].iter().find(|(_, threshold)| *threshold == seconds);
                set("autoArchive", named.map_or("thirtyDays", |(name, _)| *name).into());
                if named.is_some() {
                    self.fields.remove("autoArchiveDays");
                } else {
                    set("autoArchiveDays", (seconds / DAY).into());
                }
            }
            Change::Appearance(appearance) => {
                set("websiteAppearance", appearance.key().into());
            }
            Change::Language(language) => {
                set("language", language.key().into());
            }
        }
        self.dirty = true;
    }
}

/// The language the file asks for, needed before Chromium starts. No file, or a broken one, is the system's.
pub fn wanted_language(file: &[u8]) -> Language {
    serde_json::from_slice(file).map(|fields| SettingsFile::new(fields).settings().language).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(json: &str) -> SettingsFile {
        SettingsFile::new(serde_json::from_str(json).unwrap())
    }

    fn read(json: &str) -> Settings {
        file(json).settings()
    }

    #[test]
    fn defaults_and_unknown_fields() {
        let settings = read(r#"{"showToolbar": true, "searchEngine": "kagi"}"#);
        assert_eq!(settings.search_engine, SearchEngine::Kagi);
        assert_eq!(settings.auto_archive_seconds(), Some(12 * 3600));
        assert_eq!(settings.website_appearance.forces_dark(), None);
    }

    #[test]
    fn an_unknown_engine_doesnt_fail_the_file() {
        assert_eq!(read(r#"{"searchEngine": "somethingNew"}"#).search_engine, SearchEngine::Google);
    }

    #[test]
    fn an_unreadable_field_doesnt_take_the_others_with_it() {
        let settings = read(r#"{"newTabsAtTop": "yes", "searchEngine": "kagi", "websiteAppearance": "dark"}"#);
        assert!(settings.new_tabs_at_top);
        assert_eq!(settings.search_engine, SearchEngine::Kagi);
        assert_eq!(settings.website_appearance, Appearance::Dark);
    }

    #[test]
    fn auto_archive_never_comes_sooner_than_asked() {
        assert_eq!(read(r#"{"autoArchive": "thirtyDays", "autoArchiveDays": 90}"#).auto_archive_seconds(), Some(90 * DAY));
        assert_eq!(read(r#"{"autoArchive": "aYear"}"#).auto_archive_seconds(), Some(180 * DAY));
        assert_eq!(read(r#"{"autoArchiveEnabled": false}"#).auto_archive_seconds(), None);
    }

    #[test]
    fn a_change_is_read_back_and_leaves_the_rest() {
        let mut file = file(r#"{"showToolbar": true, "searchEngine": "somethingNew"}"#);
        file.change(Change::Appearance(Appearance::Light));
        assert_eq!(file.fields()["searchEngine"], "somethingNew");
        assert_eq!(file.fields()["showToolbar"], true);
        for change in [Change::SearchEngine(SearchEngine::Brave), Change::NewTabsAtTop(false), Change::LinksBelowTheirPage(false), Change::Language(Language::French)] {
            file.change(change);
        }
        let settings = file.settings();
        assert!(file.dirty);
        assert_eq!(settings.website_appearance, Appearance::Light);
        assert_eq!(settings.search_engine, SearchEngine::Brave);
        assert_eq!((settings.new_tabs_at_top, settings.background_tabs_below_current), (false, false));
        assert_eq!(settings.language, Language::French);
    }

    #[test]
    fn every_archive_time_is_read_back() {
        let mut file = SettingsFile::default();
        for seconds in [Some(180 * DAY), Some(90 * DAY), Some(30 * DAY), Some(7 * DAY), Some(DAY), Some(DAY / 2), None] {
            file.change(Change::AutoArchive(seconds));
            assert_eq!(file.settings().auto_archive_seconds(), seconds);
        }
    }

    #[test]
    fn the_language_before_the_start() {
        assert_eq!(wanted_language(br#"{"language": "fr"}"#), Language::French);
        assert_eq!(wanted_language(b""), Language::System);
        assert_eq!(wanted_language(b"[1]"), Language::System);
    }
}
