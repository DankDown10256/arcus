//! `settings.json`, read only for now: the few fields this port acts on. It is never written, so a settings
//! file copied from a Mac stays as it was.

use serde::Deserialize;

use crate::search::SearchEngine;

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
        }
    }
}

impl Settings {
    /// How long an unused Today tab stays, or None when it stays for good. A value this port doesn't know is
    /// the longest one: a tab is only ever archived later than asked, never sooner.
    pub fn auto_archive_seconds(&self) -> Option<i64> {
        const DAY: i64 = 86_400;
        if !self.auto_archive_enabled {
            return None;
        }
        let named = match self.auto_archive.as_str() {
            "twelveHours" => DAY / 2,
            "twentyFourHours" => DAY,
            "sevenDays" => 7 * DAY,
            "thirtyDays" => 30 * DAY,
            "ninetyDays" => 90 * DAY,
            _ => 180 * DAY,
        };
        Some(named.max(self.auto_archive_days.unwrap_or(0).clamp(0, 36_500) * DAY))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Settings {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn defaults_and_unknown_fields() {
        let settings = read(r#"{"showToolbar": true, "searchEngine": "kagi"}"#);
        assert_eq!(settings.search_engine, SearchEngine::Kagi);
        assert_eq!(settings.auto_archive_seconds(), Some(12 * 3600));
    }

    #[test]
    fn an_unknown_engine_doesnt_fail_the_file() {
        assert_eq!(read(r#"{"searchEngine": "somethingNew"}"#).search_engine, SearchEngine::Google);
    }

    #[test]
    fn auto_archive_never_comes_sooner_than_asked() {
        assert_eq!(read(r#"{"autoArchive": "thirtyDays", "autoArchiveDays": 90}"#).auto_archive_seconds(), Some(90 * 86_400));
        assert_eq!(read(r#"{"autoArchive": "aYear"}"#).auto_archive_seconds(), Some(180 * 86_400));
        assert_eq!(read(r#"{"autoArchiveEnabled": false}"#).auto_archive_seconds(), None);
    }
}
