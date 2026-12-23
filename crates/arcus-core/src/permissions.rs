//! `permissions.json`: what sites were told when they asked for the microphone and the like. Chromium has its own copy
//! and goes by that one, but can't list it. This is what the settings show, so that an answer can be taken back.

use serde::{Deserialize, Serialize};

use crate::{Id, model::Extra};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    Microphone,
    Camera,
    Location,
    Notifications,
    Clipboard,
    Midi,
    SeveralDownloads,
    Screens,
    LocalNetwork,
    OtherApps,
    /// From a later version of Arcus.
    #[serde(other)]
    Unknown,
}

impl Permission {
    pub fn name(self) -> &'static str {
        match self {
            Self::Microphone => "Microphone",
            Self::Camera => "Camera",
            Self::Location => "Location",
            Self::Notifications => "Notifications",
            Self::Clipboard => "Clipboard",
            Self::Midi => "MIDI devices",
            Self::SeveralDownloads => "Several downloads",
            Self::Screens => "Screens",
            Self::LocalNetwork => "Local network",
            Self::OtherApps => "Other apps",
            Self::Unknown => "Other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    /// Such as `https://example.com/`.
    pub origin: String,
    /// None is the Default profile.
    #[serde(rename = "profileID", default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Id>,
    pub permission: Permission,
    pub allowed: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Default)]
pub struct Permissions {
    answers: Vec<Answer>,
    pub dirty: bool,
}

impl Permissions {
    pub fn new(answers: Vec<Answer>) -> Self {
        Permissions { answers, dirty: false }
    }

    pub fn answers(&self) -> &[Answer] {
        &self.answers
    }

    /// The last answer is the one that counts.
    pub fn note(&mut self, origin: &str, profile: Option<Id>, permission: Permission, allowed: bool) {
        self.answers.retain(|answer| !(answer.origin == origin && answer.profile == profile && answer.permission == permission));
        self.answers.push(Answer { origin: origin.to_owned(), profile, permission, allowed, extra: Extra::default() });
        self.dirty = true;
    }

    /// Every site there is an answer for, in the order of the alphabet, with what it may use and what it may not.
    pub fn sites(&self) -> Vec<(&str, Vec<Permission>, Vec<Permission>)> {
        let mut sites: Vec<(&str, Vec<Permission>, Vec<Permission>)> = Vec::new();
        for answer in &self.answers {
            let at = sites.iter().position(|site| site.0 == answer.origin).unwrap_or_else(|| {
                sites.push((&answer.origin, Vec::new(), Vec::new()));
                sites.len() - 1
            });
            let list = if answer.allowed { &mut sites[at].1 } else { &mut sites[at].2 };
            // Two profiles may have the same.
            if !list.contains(&answer.permission) {
                list.push(answer.permission);
            }
        }
        sites.sort_by_key(|site| site.0.split_once("://").map_or(site.0, |(_, host)| host));
        sites
    }

    /// Gives what Chromium has to forget too.
    pub fn forget(&mut self, origin: &str) -> Vec<Answer> {
        let (gone, kept) = std::mem::take(&mut self.answers).into_iter().partition(|answer| answer.origin == origin);
        self.answers = kept;
        self.dirty = true;
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALL: &str = "https://call.example/";

    #[test]
    fn the_last_answer_counts() {
        let mut permissions = Permissions::default();
        permissions.note(CALL, None, Permission::Microphone, false);
        permissions.note(CALL, None, Permission::Microphone, true);
        permissions.note(CALL, None, Permission::Camera, false);
        assert_eq!(permissions.sites(), [(CALL, vec![Permission::Microphone], vec![Permission::Camera])]);
        assert!(permissions.dirty);
    }

    #[test]
    fn a_site_is_forgotten_in_every_profile() {
        let mut permissions = Permissions::default();
        permissions.note(CALL, None, Permission::Microphone, true);
        permissions.note(CALL, Some(Id::new()), Permission::Microphone, true);
        permissions.note("http://a.example/", None, Permission::Location, true);
        assert_eq!(permissions.sites().iter().map(|site| site.0).collect::<Vec<_>>(), ["http://a.example/", CALL]);
        assert_eq!(permissions.forget(CALL).len(), 2);
        assert_eq!(permissions.answers().len(), 1);
    }

    #[test]
    fn a_later_kind_can_be_read() {
        let answers: Vec<Answer> = serde_json::from_str(r#"[{"origin": "https://a.example/", "permission": "smell", "allowed": true}]"#).unwrap();
        assert_eq!(answers[0].permission, Permission::Unknown);
    }
}
