//! GPUI's keystrokes as Chromium wants them. GPUI doesn't say which physical key was pressed, so
//! `KeyboardEvent.code` stays empty for letters and digits: guessing would be wrong on every layout but one.

use cef::{
    KeyEventType, KeyboardInputEvent,
    sys::{cef_dom_code_t as Code, cef_dom_key_t as Key},
};
use gpui::{Keystroke, Modifiers};

pub const SHIFT: u32 = 1 << 1;
pub const CONTROL: u32 = 1 << 2;
pub const ALT: u32 = 1 << 3;
pub const COMMAND: u32 = 1 << 7;
const REPEAT: u32 = 1 << 13;

pub fn flags(modifiers: &Modifiers) -> u32 {
    [(modifiers.shift, SHIFT), (modifiers.control, CONTROL), (modifiers.alt, ALT), (modifiers.platform, COMMAND)]
        .into_iter()
        .filter(|(held, _)| *held)
        .map(|(_, flag)| flag)
        .sum()
}

/// A press is a key event, then a character event when it types something.
pub fn press(keystroke: &Keystroke, repeats: bool) -> Vec<KeyboardInputEvent> {
    let mut events = vec![down(keystroke, repeats)];
    if let Some(text) = text(keystroke) {
        let mut typed = event(keystroke, KeyEventType::CHAR);
        (typed.text, typed.unmodified_text) = (text, text);
        events.push(typed);
    }
    events
}

/// The key event of a press, without what it types.
pub fn down(keystroke: &Keystroke, repeats: bool) -> KeyboardInputEvent {
    let mut down = event(keystroke, KeyEventType::RAWKEYDOWN);
    if repeats {
        down.modifiers |= REPEAT;
    }
    down
}

/// The character event alone, for a system that says what was typed apart from the key.
pub fn typed(typed: char) -> KeyboardInputEvent {
    let keystroke = Keystroke { modifiers: Modifiers::default(), key: typed.to_lowercase().collect(), key_char: Some(typed.to_string()) };
    let mut event = event(&keystroke, KeyEventType::CHAR);
    let text = text(&keystroke).unwrap_or_default();
    (event.text, event.unmodified_text) = (text, text);
    event
}

/// Whether the key types a character, rather than being a shortcut or a key such as Enter.
pub fn types(keystroke: &Keystroke) -> bool {
    let modifiers = &keystroke.modifiers;
    keystroke.key_char.is_some() && !(modifiers.control || modifiers.alt || modifiers.platform)
}

pub fn release(keystroke: &Keystroke) -> KeyboardInputEvent {
    event(keystroke, KeyEventType::KEYUP)
}

fn event(keystroke: &Keystroke, kind: KeyEventType) -> KeyboardInputEvent {
    let (windows_key_code, dom_code, dom_key) = named(&keystroke.key).unwrap_or_else(|| character(keystroke));
    KeyboardInputEvent { type_: kind, modifiers: flags(&keystroke.modifiers), dom_code, dom_key, windows_key_code, ..Default::default() }
}

/// What the key types, ended by a zero as Chromium asks. Ctrl, Alt and Super make it a shortcut instead.
fn text(keystroke: &Keystroke) -> Option<[u16; 4]> {
    let modifiers = &keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform {
        return None;
    }
    let typed = if keystroke.key == "enter" { "\r" } else { keystroke.key_char.as_deref()? };
    let units: Vec<u16> = typed.encode_utf16().collect();
    let mut text = [0; 4];
    text[..3].get_mut(..units.len())?.copy_from_slice(&units);
    (!units.is_empty()).then_some(text)
}

fn named(key: &str) -> Option<(i32, u32, u32)> {
    let (windows, code, key) = match key {
        "enter" => (13, Code::CEF_DOM_CODE_ENTER, Key::CEF_DOM_KEY_ENTER),
        "tab" => (9, Code::CEF_DOM_CODE_TAB, Key::CEF_DOM_KEY_TAB),
        "backspace" => (8, Code::CEF_DOM_CODE_BACKSPACE, Key::CEF_DOM_KEY_BACKSPACE),
        "escape" => (27, Code::CEF_DOM_CODE_ESCAPE, Key::CEF_DOM_KEY_ESCAPE),
        "delete" => (46, Code::CEF_DOM_CODE_DEL, Key::CEF_DOM_KEY_DEL),
        "insert" => (45, Code::CEF_DOM_CODE_INSERT, Key::CEF_DOM_KEY_INSERT),
        "home" => (36, Code::CEF_DOM_CODE_HOME, Key::CEF_DOM_KEY_HOME),
        "end" => (35, Code::CEF_DOM_CODE_END, Key::CEF_DOM_KEY_END),
        "pageup" => (33, Code::CEF_DOM_CODE_PAGE_UP, Key::CEF_DOM_KEY_PAGE_UP),
        "pagedown" => (34, Code::CEF_DOM_CODE_PAGE_DOWN, Key::CEF_DOM_KEY_PAGE_DOWN),
        "left" => (37, Code::CEF_DOM_CODE_ARROW_LEFT, Key::CEF_DOM_KEY_ARROW_LEFT),
        "up" => (38, Code::CEF_DOM_CODE_ARROW_UP, Key::CEF_DOM_KEY_ARROW_UP),
        "right" => (39, Code::CEF_DOM_CODE_ARROW_RIGHT, Key::CEF_DOM_KEY_ARROW_RIGHT),
        "down" => (40, Code::CEF_DOM_CODE_ARROW_DOWN, Key::CEF_DOM_KEY_ARROW_DOWN),
        "space" => return Some((32, Code::CEF_DOM_CODE_SPACE as u32, unicode(' '))),
        _ => {
            // F1 to F12 follow each other in all three numberings.
            let n = key.strip_prefix('f')?.parse::<u32>().ok().filter(|n| (1..=12).contains(n))? - 1;
            return Some((112 + n as i32, Code::CEF_DOM_CODE_F1 as u32 + n, Key::CEF_DOM_KEY_F1 as u32 + n));
        }
    };
    Some((windows, code as u32, key as u32))
}

fn character(keystroke: &Keystroke) -> (i32, u32, u32) {
    let mut letters = keystroke.key.chars();
    let (Some(key), None) = (letters.next(), letters.next()) else { return (0, 0, 0) };
    let windows = match key {
        'a'..='z' | '0'..='9' => key.to_ascii_uppercase() as i32,
        ';' | ':' => 186,
        '=' | '+' => 187,
        ',' | '<' => 188,
        '-' | '_' => 189,
        '.' | '>' => 190,
        '/' | '?' => 191,
        '`' | '~' => 192,
        '[' | '{' => 219,
        '\\' | '|' => 220,
        ']' | '}' => 221,
        '\'' | '"' => 222,
        _ => 0,
    };
    let typed = keystroke.key_char.as_deref().and_then(|text| text.chars().next());
    (windows, 0, unicode(typed.unwrap_or(key)))
}

fn unicode(c: char) -> u32 {
    Key::CEF_DOM_KEY_UNICODE_FLAG as u32 | c as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(key: &str, typed: Option<&str>, modifiers: Modifiers) -> Keystroke {
        Keystroke { modifiers, key: key.to_owned(), key_char: typed.map(str::to_owned) }
    }

    #[test]
    fn a_letter_types_and_a_shortcut_does_not() {
        let events = press(&stroke("e", Some("ê"), Modifiers::default()), false);
        assert_eq!(events.len(), 2);
        assert_eq!(events[1].text, ['ê' as u16, 0, 0, 0]);
        assert_eq!(events[0].windows_key_code, 'E' as i32);

        let control = Modifiers { control: true, ..Default::default() };
        let events = press(&stroke("a", Some("a"), control), false);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].modifiers, CONTROL);
    }

    #[test]
    fn named_keys_have_their_codes() {
        assert_eq!(named("f1").unwrap().0, 112);
        assert_eq!(named("f12").unwrap().1, Code::CEF_DOM_CODE_F12 as u32);
        assert_eq!(named("f13"), None);
        assert_eq!(press(&stroke("enter", None, Modifiers::default()), false)[1].text[0], 13);
    }
}
