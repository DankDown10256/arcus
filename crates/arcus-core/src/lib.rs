//! Everything Arcus decides without a window or a page, ported from Cra's CraCore under the same rule: nothing
//! in here may depend on GPUI, Chromium or any platform crate.

pub mod actions;
pub mod archive;
pub mod bookmarks;
pub mod close_successor;
pub mod desktop_entry;
pub mod downloads;
pub mod emoji;
pub mod extensions;
pub mod favorites;
pub mod history;
pub mod id;
pub mod internal;
pub mod language;
pub mod model;
pub mod passwords;
pub mod paths;
pub mod permissions;
pub mod persistence;
pub mod search;
pub mod session;
pub mod settings;
pub mod store;
pub mod suggestions;
pub mod theme;
pub mod time;
pub mod typed_url;
pub mod updates;
pub mod zoom;

pub use id::Id;
pub use time::Timestamp;
