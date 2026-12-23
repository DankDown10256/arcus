//! The pages Arcus draws itself. They are typed as `arcus::settings` and kept in a tab as `arcus://settings`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InternalPage {
    Settings(SettingsPage),
    History,
}

const HISTORY: &str = "history";

impl InternalPage {
    pub fn parse(address: &str) -> Option<Self> {
        if path_of(address)? == HISTORY { Some(Self::History) } else { SettingsPage::parse(address).map(Self::Settings) }
    }

    /// The tab's title, the same for all of the settings.
    pub fn title(self) -> &'static str {
        match self {
            Self::Settings(_) => "Settings",
            Self::History => "History",
        }
    }

    /// What a tab keeps.
    pub fn url(self) -> String {
        match self {
            Self::Settings(page) => page.url(),
            Self::History => format!("arcus://{HISTORY}"),
        }
    }

    /// What a person reads and types.
    pub fn address(self) -> String {
        match self {
            Self::Settings(page) => page.address(),
            Self::History => format!("arcus::{HISTORY}"),
        }
    }
}

/// What follows `arcus::` or `arcus://`, in one form.
fn path_of(address: &str) -> Option<String> {
    let address = address.trim().to_ascii_lowercase();
    let rest = address.strip_prefix("arcus:")?;
    Some(rest.trim_start_matches([':', '/']).trim_end_matches('/').replace("::", "/"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Appearance,
    Spaces,
    Extensions,
    Passwords,
    Privacy,
    Shortcuts,
    About,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 8] =
        [Self::General, Self::Appearance, Self::Spaces, Self::Extensions, Self::Passwords, Self::Privacy, Self::Shortcuts, Self::About];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Spaces => "Spaces",
            Self::Extensions => "Extensions",
            Self::Passwords => "Passwords",
            Self::Privacy => "Privacy",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::General => "settings",
            Self::Appearance => "settings/appearance",
            Self::Spaces => "settings/spaces",
            Self::Extensions => "settings/extensions",
            Self::Passwords => "settings/passwords",
            Self::Privacy => "settings/privacy",
            Self::Shortcuts => "settings/shortcuts",
            Self::About => "settings/about",
        }
    }

    /// The page an address names: `arcus::settings`, `arcus://settings/spaces`, or `arcus::about` for short.
    pub fn parse(address: &str) -> Option<Self> {
        let path = path_of(address)?;
        Self::ALL.into_iter().find(|page| page.path() == path || page.path().strip_prefix("settings/") == Some(path.as_str()))
    }

    /// What a tab keeps.
    pub fn url(self) -> String {
        format!("arcus://{}", self.path())
    }

    /// What a person reads and types.
    pub fn address(self) -> String {
        format!("arcus::{}", self.path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_is_found_by_its_addresses() {
        for page in SettingsPage::ALL {
            assert_eq!(SettingsPage::parse(&page.url()), Some(page));
            assert_eq!(SettingsPage::parse(&page.address()), Some(page));
        }
        assert_eq!(SettingsPage::parse(" Arcus::Settings/ "), Some(SettingsPage::General));
        assert_eq!(SettingsPage::parse("arcus::settings::spaces"), Some(SettingsPage::Spaces));
        assert_eq!(SettingsPage::parse("arcus::about"), Some(SettingsPage::About));
    }

    #[test]
    fn the_history_is_apart_from_the_settings() {
        for page in [InternalPage::History, InternalPage::Settings(SettingsPage::Spaces)] {
            assert_eq!(InternalPage::parse(&page.url()), Some(page));
            assert_eq!(InternalPage::parse(&page.address()), Some(page));
        }
        assert_eq!(SettingsPage::parse("arcus::history"), None);
        assert_eq!(InternalPage::parse("https://arcus.example/history"), None);
    }

    #[test]
    fn nothing_else_is_a_page() {
        for address in ["", "arcus", "arcus::", "arcus::nothing", "settings", "https://arcus.example/settings"] {
            assert_eq!(SettingsPage::parse(address), None, "{address}");
        }
    }
}
