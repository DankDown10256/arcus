//! `archive.json`: closed tabs, newest first.

use serde::{Deserialize, Serialize};

use crate::{
    Id, Timestamp,
    model::{Extra, SidebarItem},
};

/// How many closed tabs the archive keeps, as on the Mac.
pub const KEPT: usize = 10_000;

/// Reasons as the file spells them. Kept as text so one a newer Cra adds doesn't fail the whole file.
pub mod reason {
    pub const MANUAL: &str = "manual";
    pub const AUTO: &str = "auto";
    pub const CLEAR: &str = "clear";
    pub const SPACE_DELETED: &str = "spaceDeleted";
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedItem {
    pub archived_at: Timestamp,
    pub reason: String,
    #[serde(rename = "sourceSpaceID", default, skip_serializing_if = "Option::is_none")]
    pub source_space_id: Option<Id>,
    pub was_pinned: bool,
    pub item: SidebarItem,
    #[serde(rename = "sourceFolderID", default, skip_serializing_if = "Option::is_none")]
    pub source_folder_id: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_index: Option<usize>,
    #[serde(flatten)]
    pub extra: Extra,
}
