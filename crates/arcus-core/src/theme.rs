use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::model::Extra;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpaceTheme {
    #[serde(default = "default_colors")]
    pub colors: Vec<String>,
    #[serde(default = "default_intensity")]
    pub intensity: f64,
    #[serde(default = "default_noise")]
    pub noise: f64,
    /// "auto", "light" or "dark".
    #[serde(default = "default_appearance")]
    pub appearance: String,
    /// On the Mac the gradient is laid over the blurred desktop. Here it is laid over a flat ground.
    #[serde(default)]
    pub vibrant: bool,
    #[serde(default)]
    pub solid: bool,
    /// The half an Auto theme shows while the system is dark.
    #[serde(default, deserialize_with = "readable_or_none", skip_serializing_if = "Option::is_none")]
    pub dark: Option<ThemeVariant>,
    /// The theme editor's own colours. With them, a colour's lightness picks the text, not `appearance`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeVariant {
    pub colors: Vec<String>,
    pub intensity: f64,
    #[serde(default)]
    pub noise: f64,
    #[serde(default)]
    pub vibrant: bool,
    #[serde(default)]
    pub solid: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

fn default_colors() -> Vec<String> {
    vec!["#1C242B".to_owned(), "#3A3660".to_owned()]
}
fn default_intensity() -> f64 {
    0.8
}
fn default_noise() -> f64 {
    0.15
}
fn default_appearance() -> String {
    "auto".to_owned()
}

/// A dark half that can't be read is dropped, not the whole sidebar with it.
fn readable_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<ThemeVariant>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Rgb {
    pub const WHITE: Rgb = Rgb::grey(1.0);
    pub const BLACK: Rgb = Rgb::grey(0.0);

    pub const fn grey(level: f64) -> Rgb {
        Rgb { r: level, g: level, b: level }
    }

    pub fn parse(hex: &str) -> Option<Rgb> {
        let digits = hex.trim();
        let digits = digits.strip_prefix('#').unwrap_or(digits);
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        let channel = |shift: u32| f64::from((value >> shift) & 0xFF) / 255.0;
        Some(Rgb { r: channel(16), g: channel(8), b: channel(0) })
    }

    pub fn luminance(self) -> f64 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }

    /// This colour moved `amount` (0 to 1) of the way to `other`.
    pub fn mix(self, other: Rgb, amount: f64) -> Rgb {
        let t = amount.clamp(0.0, 1.0);
        let channel = |from: f64, to: f64| from + (to - from) * t;
        Rgb { r: channel(self.r, other.r), g: channel(self.g, other.g), b: channel(self.b, other.b) }
    }

    pub fn css(self) -> String {
        let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02X}{:02X}{:02X}", byte(self.r), byte(self.g), byte(self.b))
    }
}

/// A theme as the window paints it: opaque stops and which ink reads on them.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub start: Rgb,
    pub end: Rgb,
    pub dark: bool,
}

impl Paint {
    /// The same hues, dark or light enough for the other ink.
    fn turned(self, dark: bool) -> Paint {
        let ground = if dark { Rgb::BLACK } else { Rgb::WHITE };
        Paint { start: self.start.mix(ground, 0.8), end: self.end.mix(ground, 0.8), dark }
    }
}

impl SpaceTheme {
    /// `paint` for a browser that is told to be dark or light. A theme made for the other one is turned.
    pub fn paint_as(&self, forced: Option<bool>, system_dark: bool) -> Paint {
        let paint = self.paint(forced.unwrap_or(system_dark));
        match forced {
            Some(dark) if dark != paint.dark => paint.turned(dark),
            _ => paint,
        }
    }

    pub fn new(colors: &[&str], intensity: f64, noise: f64, appearance: &str) -> Self {
        SpaceTheme {
            colors: colors.iter().map(|&color| color.to_owned()).collect(),
            intensity,
            noise,
            appearance: appearance.to_owned(),
            vibrant: false,
            solid: false,
            dark: None,
            key: None,
            extra: Extra::new(),
        }
    }

    /// A fresh install's space: Sky while the system is light, Graphite while it is dark.
    pub fn first_space() -> Self {
        SpaceTheme {
            dark: Some(ThemeVariant {
                colors: vec!["#1E1F24".to_owned(), "#2C2E36".to_owned()],
                intensity: 0.9,
                noise: 0.14,
                vibrant: false,
                solid: false,
                extra: Extra::new(),
            }),
            ..SpaceTheme::new(&["#DCEBFF", "#F2F7FF"], 0.55, 0.1, "auto")
        }
    }

    /// The Mac app's presets, in its order.
    pub fn presets() -> Vec<SpaceTheme> {
        vec![
            SpaceTheme::new(&["#1C242B", "#3A3660"], 0.85, 0.18, "dark"),
            SpaceTheme::new(&["#1C1712", "#2E2620"], 0.9, 0.22, "dark"),
            SpaceTheme::new(&["#181818", "#262626"], 0.9, 0.12, "dark"),
            SpaceTheme::new(&["#0F2420", "#2F6F5E"], 0.75, 0.18, "dark"),
            SpaceTheme::new(&["#2A1A14", "#A2481D"], 0.7, 0.2, "dark"),
            SpaceTheme::new(&["#2A2310", "#7A5C0F"], 0.75, 0.2, "dark"),
            SpaceTheme::new(&["#241C3A", "#6944AE"], 0.75, 0.18, "dark"),
            SpaceTheme::new(&["#F8D558", "#A4F554"], 0.45, 0.25, "light"),
            SpaceTheme::new(&["#C7CAFF", "#FFE5E5"], 0.5, 0.1, "light"),
            SpaceTheme::new(&["#F4F1EA", "#E6DCC8"], 0.6, 0.15, "light"),
        ]
    }

    /// The preset after this theme, or the first when it isn't one.
    pub fn next_preset(&self) -> SpaceTheme {
        let presets = Self::presets();
        let next = presets.iter().position(|preset| preset.colors == self.colors).map_or(0, |i| (i + 1) % presets.len());
        presets[next].clone()
    }

    pub fn paint(&self, system_dark: bool) -> Paint {
        let dark_half = self.dark.as_ref().filter(|_| self.appearance == "auto" && system_dark);
        let (colors, intensity, vibrant, solid) = match dark_half {
            Some(half) => (&half.colors, half.intensity, half.vibrant, half.solid),
            None => (&self.colors, self.intensity, self.vibrant, self.solid),
        };
        let stops: Vec<Rgb> = colors.iter().filter_map(|hex| Rgb::parse(hex)).collect();
        let first = stops.first().copied().unwrap_or(Rgb::grey(0.5));
        let last = stops.last().copied().unwrap_or(first);
        let dark = if dark_half.is_some() {
            true
        } else {
            let by_color = first.luminance() < 0.45;
            let has_key = self.key.as_ref().is_some_and(|key| !key.is_empty());
            match self.appearance.as_str() {
                "dark" if !has_key => true,
                "light" if !has_key => false,
                "auto" if self.dark.is_some() => false,
                _ => by_color,
            }
        };

        let draw = |color: Rgb| {
            if solid {
                // Arc's one-colour material, over a mid-dark desktop since there is no blur to sample.
                let ground = Rgb::grey(if dark { 85.0 / 255.0 } else { 212.0 / 255.0 });
                ground.mix(color, 0.19 + 0.55 * intensity.clamp(0.0, 1.0))
            } else if vibrant {
                let ground = Rgb::grey(if dark { 0.14 } else { 0.93 });
                let alpha = if dark { (intensity * 2.2).clamp(0.35, 0.9) } else { (intensity * 1.7).min(0.95) };
                ground.mix(color, alpha)
            } else {
                let (toward, reach) = if dark { (Rgb::BLACK, 0.35) } else { (Rgb::WHITE, 0.6) };
                color.mix(toward, (1.0 - intensity) * reach)
            }
        };
        Paint { start: draw(first), end: draw(last), dark }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_space_follows_the_system() {
        let theme = SpaceTheme::first_space();
        assert!(!theme.paint(false).dark);
        let dark = theme.paint(true);
        assert!(dark.dark);
        assert!(dark.start.luminance() < 0.2);
    }

    #[test]
    fn a_forced_appearance_turns_every_theme() {
        for theme in SpaceTheme::presets().into_iter().chain([SpaceTheme::first_space()]) {
            for system_dark in [false, true] {
                let dark = theme.paint_as(Some(true), system_dark);
                assert!(dark.dark && dark.start.luminance() < 0.4 && dark.end.luminance() < 0.4, "{:?}", theme.colors);
                let light = theme.paint_as(Some(false), system_dark);
                assert!(!light.dark && light.start.luminance() > 0.6 && light.end.luminance() > 0.6, "{:?}", theme.colors);
                assert_eq!(theme.paint_as(None, system_dark), theme.paint(system_dark));
            }
        }
    }

    #[test]
    fn full_intensity_paints_the_raw_color() {
        let theme = SpaceTheme::new(&["#2A1A14", "#A2481D"], 1.0, 0.0, "dark");
        assert_eq!(theme.paint(false).start.css(), "#2A1A14");
        assert_eq!(theme.paint(false).end.css(), "#A2481D");
    }

    #[test]
    fn an_unreadable_dark_half_is_dropped() {
        let theme: SpaceTheme = serde_json::from_str(r##"{"colors": ["#112233"], "dark": {"colors": 3}}"##).unwrap();
        assert_eq!(theme.dark, None);
        assert_eq!(theme.appearance, "auto");
    }

    #[test]
    fn bad_hex_is_refused() {
        assert_eq!(Rgb::parse("#12345"), None);
        assert_eq!(Rgb::parse("#+12345"), None);
        assert_eq!(Rgb::parse("ffffff"), Some(Rgb::WHITE));
    }

    #[test]
    fn presets_cycle() {
        let presets = SpaceTheme::presets();
        assert_eq!(SpaceTheme::first_space().next_preset(), presets[0]);
        assert_eq!(presets[presets.len() - 1].next_preset(), presets[0]);
    }
}
