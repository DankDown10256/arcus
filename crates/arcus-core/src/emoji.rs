//! The icons offered for a space. Any other emoji can be typed.

use unicode_segmentation::UnicodeSegmentation;

pub const OFFERED: &[&str] = &[
    "🏠", "💼", "🌱", "🎓", "📚", "✏️", "📝", "📌", "📅", "📁", "🗂️", "📊", //
    "💻", "⌨️", "🖥️", "📱", "🔧", "⚙️", "🧪", "🔬", "🧠", "🤖", "👾", "🚀", //
    "🎨", "🎬", "📷", "🎧", "🎵", "🎸", "🎹", "🎤", "🎮", "🕹️", "🎲", "♟️", //
    "⚽", "🏀", "🎾", "🏋️", "🚴", "🏃", "🧘", "🏆", "✈️", "🚗", "🚲", "🗺️", //
    "🏝️", "🏔️", "⛺", "🌍", "🌙", "☀️", "⭐", "🌈", "🔥", "💧", "❄️", "⚡", //
    "🌸", "🌻", "🌵", "🌲", "🍀", "🍄", "🍎", "🍋", "🍓", "🍕", "🍜", "🍣", //
    "☕", "🍵", "🍺", "🍪", "🐱", "🐶", "🦊", "🐻", "🐼", "🐸", "🐙", "🦋", //
    "🐝", "🐢", "🦉", "🐳", "❤️", "💙", "💚", "💛", "💜", "🖤", "💡", "💰", //
    "🛒", "🎁", "🎉", "📦", "🔒", "🔑", "📣", "💬", "✉️", "👋", "👀", "💀", //
];

/// The icon a field asks for: it holds one, so what was typed beside `current` takes its place. Empty is none.
pub fn picked(text: &str, current: &str) -> String {
    let letters: Vec<&str> = text.graphemes(true).filter(|letter| !letter.trim().is_empty()).collect();
    letters.iter().rfind(|letter| **letter != current).or(letters.last()).map(|letter| (*letter).to_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn the_new_one_is_picked_wherever_it_was_typed() {
        assert_eq!(picked("🏠🚀", "🏠"), "🚀");
        assert_eq!(picked("🚀🏠", "🏠"), "🚀");
        assert_eq!(picked("🏠", "🏠"), "🏠");
        assert_eq!(picked(" ", "🏠"), "");
        assert_eq!(picked("👩‍💻", ""), "👩‍💻", "one emoji can be several characters");
    }

    #[test]
    fn none_is_offered_twice() {
        assert_eq!(OFFERED.iter().collect::<HashSet<_>>().len(), OFFERED.len());
    }
}
