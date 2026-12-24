//! The icons, drawn on a 16 px grid. GPUI colours them like text.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString, Svg, prelude::*, px, svg};

const ICONS: &[(&str, &str)] = &[
    ("sidebar", r#"<rect x="2" y="3" width="12" height="10" rx="2"/><path d="M6.5 3v10"/>"#),
    ("back", r#"<path d="M10 3.5 5.5 8l4.5 4.5"/>"#),
    ("forward", r#"<path d="M6 3.5 10.5 8 6 12.5"/>"#),
    ("reload", r#"<path d="M13 8a5 5 0 1 1-1.5-3.6M13 2.5V5h-2.5"/>"#),
    ("plus", r#"<path d="M8 3.5v9M3.5 8h9"/>"#),
    ("close", r#"<path d="m4.5 4.5 7 7M11.5 4.5l-7 7"/>"#),
    ("minimize", r#"<path d="M4 8h8"/>"#),
    ("maximize", r#"<rect x="4" y="4" width="8" height="8" rx="1.5"/>"#),
    ("globe", r#"<circle cx="8" cy="8" r="5.5"/><path d="M2.5 8h11M8 2.5c4 3.5 4 7.5 0 11M8 2.5c-4 3.5-4 7.5 0 11"/>"#),
    ("settings", r#"<path d="M2.5 5h6M12.5 5h1M2.5 11h1M7.5 11h6"/><circle cx="10.5" cy="5" r="1.9"/><circle cx="5.5" cy="11" r="1.9"/>"#),
    ("search", r#"<circle cx="7" cy="7" r="4"/><path d="m10 10 3.5 3.5"/>"#),
    ("switch", r#"<path d="M3 8h10M9.5 4.5 13 8l-3.5 3.5"/>"#),
    ("command", r#"<path d="m4 5 3 3-3 3M8.5 11.5H12"/>"#),
    ("folder", r#"<path d="M2.5 4.5v7a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1V6a1 1 0 0 0-1-1H8L6.5 3.5h-3a1 1 0 0 0-1 1Z"/>"#),
    ("folder-open", r#"<path d="M2.5 12V4.5a1 1 0 0 1 1-1h3L8 5h4a1 1 0 0 1 1 1v1M2.5 12l1.7-5H14l-1.7 5.5H3Z"/>"#),
    ("muted", r#"<path d="M3 6.5v3h2L8 12V4L5 6.5ZM10.5 6.5l3 3M13.5 6.5l-3 3"/>"#),
    ("sound", r#"<path d="M3 6.5v3h2L8 12V4L5 6.5ZM10.3 6.3a2.4 2.4 0 0 1 0 3.4M12.2 4.4a5.1 5.1 0 0 1 0 7.2"/>"#),
    ("loading",r#"<path d="M8 2.5A5.5 5.5 0 1 1 2.5 8"/>"#),
    ("history", r#"<circle cx="8" cy="8" r="5.5"/><path d="M8 5v3.2l2.2 1.3"/>"#),
    ("download",r#"<path d="M8 2.5v7M5 6.8l3 3 3-3M3 12.8h10"/>"#),
    ("pause", r#"<path d="M6 4.5v7M10 4.5v7"/>"#),
    ("play", r#"<path d="M5.5 4v8l6-4Z"/>"#),
    ("puzzle", r#"<path d="M6.5 4.4v-.5a1.5 1.5 0 0 1 3 0v.5h2.3a.7.7 0 0 1 .7.7v2h-.4a1.5 1.5 0 0 0 0 3h.4v2.2a.7.7 0 0 1-.7.7H4.2a.7.7 0 0 1-.7-.7v-2.2h.4a1.5 1.5 0 0 0 0-3h-.4v-2a.7.7 0 0 1 .7-.7Z"/>"#),
    ("key", r#"<circle cx="5.5" cy="10.5" r="2.8"/><path d="m7.5 8.5 5.5-5.5M10.5 5.5l2 2"/>"#),
    ("eye", r#"<path d="M1.8 8C3.2 5.3 5.4 4 8 4s4.8 1.3 6.2 4c-1.4 2.7-3.6 4-6.2 4S3.2 10.7 1.8 8Z"/><circle cx="8" cy="8" r="1.8"/>"#),
    ("copy", r#"<rect x="5.5" y="5.5" width="7.5" height="7.5" rx="1.5"/><path d="M10.5 3.5v-.2a.8.8 0 0 0-.8-.8H3.8a1.3 1.3 0 0 0-1.3 1.3v5.9a.8.8 0 0 0 .8.8h.2"/>"#),
    ("up",r#"<path d="M3.5 10 8 5.5l4.5 4.5"/>"#),
    ("down", r#"<path d="M3.5 6 8 10.5 12.5 6"/>"#),
    ("private", r#"<path d="M1.8 8C3.2 5.3 5.4 4 8 4s4.8 1.3 6.2 4c-1.4 2.7-3.6 4-6.2 4S3.2 10.7 1.8 8ZM3 13 13 3"/>"#),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(name, _)| *name == path).map(|(_, shapes)| {
            let icon = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">{shapes}</svg>"#
            );
            Cow::Owned(icon.into_bytes())
        }))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(name, _)| SharedString::from(*name)).collect())
    }
}

pub fn icon(name: &'static str) -> Svg {
    debug_assert!(ICONS.iter().any(|(known, _)| *known == name), "no icon is called {name}");
    svg().path(name).size(px(16.)).flex_none()
}
