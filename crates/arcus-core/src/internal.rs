//! The pages Arcus draws itself. They are typed as `arcus::settings` and kept in a tab as `arcus://settings`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Appearance,
    Spaces,
    Privacy,
    Shortcuts,
    About,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 6] = [Self::General, Self::Appearance, Self::Spaces, Self::Privacy, Self::Shortcuts, Self::About];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Spaces => "Spaces",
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
            Self::Privacy => "settings/privacy",
            Self::Shortcuts => "settings/shortcuts",
            Self::About => "settings/about",
        }
    }

    /// The page an address names: `arcus::settings`, `arcus://settings/spaces`, or `arcus::about` for short.
    pub fn parse(address: &str) -> Option<Self> {
        let address = address.trim().to_ascii_lowercase();
        let rest = address.strip_prefix("arcus:")?;
        let path = rest.trim_start_matches([':', '/']).trim_end_matches('/').replace("::", "/");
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
    fn nothing_else_is_a_page() {
        for address in ["", "arcus", "arcus::", "arcus::nothing", "settings", "https://arcus.example/settings"] {
            assert_eq!(SettingsPage::parse(address), None, "{address}");
        }
    }
}
