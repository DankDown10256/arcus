//! The sidebar's way to the settings.

use arcus_core::actions::Action;
use gpui::{Context, prelude::*};

use crate::browser::Browser;

impl Browser {
    /// At the bottom: the top has no room left for it next to the window's own buttons.
    pub fn render_settings_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.icon_button("settings-button", "settings", "Settings", cx, |this, window, cx| this.run(Action::Settings, window, cx))
    }
}
