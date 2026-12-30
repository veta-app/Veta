//! Themes: colors, font and light/dark mode, loaded from TOML files.
//!
//! The built-in themes (`assets/themes/*.toml`) are woods, each with a light
//! and a dark version of the same name; users can add their own in the
//! `themes` folder of the config directory.

use std::fmt;
use std::path::Path;

use iced::theme::{Palette, palette};
use iced::{Color, Theme};
use serde::Deserialize;

/// In the order Settings lists them, the default first.
const BUILT_IN: [&str; 10] = [
    include_str!("../../assets/themes/cherry-light.toml"),
    include_str!("../../assets/themes/cherry-dark.toml"),
    include_str!("../../assets/themes/walnut-light.toml"),
    include_str!("../../assets/themes/walnut-dark.toml"),
    include_str!("../../assets/themes/natural-oak-light.toml"),
    include_str!("../../assets/themes/natural-oak-dark.toml"),
    include_str!("../../assets/themes/ash-light.toml"),
    include_str!("../../assets/themes/ash-dark.toml"),
    include_str!("../../assets/themes/beech-light.toml"),
    include_str!("../../assets/themes/beech-dark.toml"),
];

/// The default theme, in both modes.
pub const DEFAULT: &str = "Cherry";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Light,
    Dark,
}

/// A loaded theme: its name and mode together tell it from the others.
#[derive(Debug, Clone)]
pub struct VetaTheme {
    pub name: String,
    pub mode: Mode,
    pub font_family: Option<String>,
    pub font_size: f32,
    pub iced: Theme,
    pub tokens: Tokens,
}

impl fmt::Display for VetaTheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

impl PartialEq for VetaTheme {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.mode == other.mode
    }
}

/// Colors Veta uses beyond iced's palette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    pub background: Color,
    pub text: Color,
    pub muted_text: Color,
    /// Column types and row numbers, on `grid_header`: less faded than
    /// `muted_text`, as the header has a colour of its own.
    pub header_muted_text: Color,
    pub surface: Color,
    pub border: Color,
    pub grid_header: Color,
    pub grid_stripe: Color,
    /// Background of lines of open nested cells at odd levels (1, 3, …:
    /// a cell's fields, items and entries, their grandchildren, …).
    pub nested_odd: Color,
    /// Background of lines at even levels (2, 4, …).
    pub nested_even: Color,
    pub selection: Color,
    pub primary: Color,
    /// Text on `primary`: light or dark, whichever reads better.
    pub on_primary: Color,
    /// Errors and failures.
    pub danger: Color,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    name: String,
    mode: Mode,
    #[serde(default)]
    font: FontSection,
    colors: Colors,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FontSection {
    family: Option<String>,
    #[serde(default = "default_font_size")]
    size: f32,
}

impl Default for FontSection {
    fn default() -> Self {
        Self {
            family: None,
            size: default_font_size(),
        }
    }
}

fn default_font_size() -> f32 {
    14.0
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    background: Hex,
    text: Hex,
    primary: Hex,
    success: Hex,
    warning: Hex,
    danger: Hex,
    surface: Option<Hex>,
    border: Option<Hex>,
    grid_header: Option<Hex>,
    grid_stripe: Option<Hex>,
    nested_odd: Option<Hex>,
    nested_even: Option<Hex>,
    selection: Option<Hex>,
}

/// A `#rrggbb` or `#rrggbbaa` color.
#[derive(Debug, Clone, Copy)]
struct Hex(Color);

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        parse_hex(&s).map(Hex).ok_or_else(|| {
            serde::de::Error::custom(format!("invalid color {s:?}, expected #rrggbb"))
        })
    }
}

fn parse_hex(s: &str) -> Option<Color> {
    let hex = s.strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    let alpha = if hex.len() == 8 { byte(6)? } else { 255 };
    Some(Color::from_rgba8(
        byte(0)?,
        byte(2)?,
        byte(4)?,
        f32::from(alpha) / 255.0,
    ))
}

/// `base` with `amount` (0–1) of `tint` mixed in.
fn mix(base: Color, tint: Color, amount: f32) -> Color {
    let blend = |a: f32, b: f32| a + (b - a) * amount;
    Color {
        r: blend(base.r, tint.r),
        g: blend(base.g, tint.g),
        b: blend(base.b, tint.b),
        a: base.a,
    }
}

/// Parses a theme from TOML text.
pub fn parse(source: &str) -> Result<VetaTheme, String> {
    let file: ThemeFile = toml::from_str(source).map_err(|e| e.message().to_owned())?;
    if file.name.trim().is_empty() {
        return Err("theme name cannot be empty".into());
    }
    if !(6.0..=48.0).contains(&file.font.size) {
        return Err(format!(
            "font size {} is out of range (6–48)",
            file.font.size
        ));
    }
    let c = &file.colors;
    let palette = Palette {
        background: c.background.0,
        text: c.text.0,
        primary: c.primary.0,
        success: c.success.0,
        warning: c.warning.0,
        danger: c.danger.0,
    };
    let extended = palette::Extended::generate(palette);
    let tokens = Tokens {
        background: palette.background,
        text: palette.text,
        muted_text: Color {
            a: 0.6,
            ..palette.text
        },
        header_muted_text: Color {
            a: 0.75,
            ..palette.text
        },
        surface: c.surface.map_or(extended.background.weak.color, |h| h.0),
        border: c.border.map_or(extended.background.strong.color, |h| h.0),
        grid_header: c
            .grid_header
            .map_or(extended.background.weak.color, |h| h.0),
        grid_stripe: c.grid_stripe.map_or(
            Color {
                a: 0.35,
                ..extended.background.weak.color
            },
            |h| h.0,
        ),
        nested_odd: c
            .nested_odd
            .map_or(mix(palette.background, palette.primary, 0.07), |h| h.0),
        nested_even: c
            .nested_even
            .map_or(mix(palette.background, palette.primary, 0.14), |h| h.0),
        selection: c.selection.map_or(palette.primary, |h| h.0),
        primary: palette.primary,
        on_primary: extended.primary.base.text,
        danger: palette.danger,
    };
    Ok(VetaTheme {
        iced: Theme::custom(file.name.clone(), palette),
        name: file.name,
        mode: file.mode,
        font_family: file.font.family.filter(|f| !f.trim().is_empty()),
        font_size: file.font.size,
        tokens,
    })
}

/// Built-in themes followed by the valid themes in `dir` (if any). Returns
/// the themes and one message per file that failed to load. User themes
/// replace built-in themes with the same name and mode.
pub fn load_all(dir: Option<&Path>) -> (Vec<VetaTheme>, Vec<crate::app::Banner>) {
    let mut themes: Vec<VetaTheme> = BUILT_IN
        .iter()
        .map(|source| parse(source).expect("built-in themes are valid"))
        .collect();
    let mut errors = Vec::new();

    let Some(dir) = dir else {
        return (themes, errors);
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (themes, errors);
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    paths.sort();
    for path in paths {
        let result = std::fs::read_to_string(&path)
            .map_err(crate::i18n::errors::io_text)
            .and_then(|s| parse(&s));
        match result {
            Ok(theme) => {
                themes.retain(|t| *t != theme);
                themes.push(theme);
            }
            Err(e) => errors.push(crate::app::Banner::with(
                "ST_MSG_THEME_ERROR",
                &[("path", &path.display()), ("error", &e)],
            )),
        }
    }
    (themes, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_themes_parse() {
        let (themes, errors) = load_all(None);
        assert!(errors.is_empty());
        let names: Vec<_> = themes.iter().map(|t| t.name.as_str()).collect();
        let woods = ["Cherry", "Walnut", "Natural Oak", "Ash", "Beech"];
        assert_eq!(names, woods.map(|w| [w, w]).concat());
        assert_eq!(names[0], DEFAULT);
        // Each a light and a dark one, with text that reads on the main
        // colour.
        for pair in themes.chunks(2) {
            assert_eq!(pair[0].mode, Mode::Light);
            assert_eq!(pair[1].mode, Mode::Dark);
            assert!(pair[0].tokens.on_primary.r > 0.5, "{}", pair[0]);
            assert!(pair[1].tokens.on_primary.r < 0.5, "{}", pair[1]);
        }
    }

    #[test]
    fn hex_colors() {
        assert_eq!(parse_hex("#ff0000"), Some(Color::from_rgb8(255, 0, 0)));
        assert_eq!(
            parse_hex("#00000080").map(|c| (c.a * 255.0).round()),
            Some(128.0)
        );
        assert_eq!(parse_hex("ff0000"), None);
        assert_eq!(parse_hex("#ff00"), None);
        assert_eq!(parse_hex("#gg0000"), None);
    }

    #[test]
    fn optional_colors_are_derived() {
        let theme = parse(
            r##"
            name = "Minimal"
            mode = "dark"
            [colors]
            background = "#000000"
            text = "#ffffff"
            primary = "#3366ff"
            success = "#00ff00"
            warning = "#ffff00"
            danger = "#ff0000"
            "##,
        )
        .unwrap();
        assert_eq!(theme.font_size, 14.0);
        assert_eq!(theme.font_family, None);
        assert_eq!(theme.tokens.selection, Color::from_rgb8(0x33, 0x66, 0xff));
    }

    #[test]
    fn invalid_themes_report_errors() {
        assert!(parse("name = 'x'").is_err());
        let bad_color = BUILT_IN[0].replace("#ffffff", "white");
        assert!(parse(&bad_color).unwrap_err().contains("invalid color"));
        let unknown = format!("{}\nextra = 1", BUILT_IN[0]);
        assert!(parse(&unknown).is_err());
    }

    #[test]
    fn user_themes_load_and_override() {
        let dir = veta_testkit::TempDir::new();
        std::fs::write(
            dir.join("mine.toml"),
            BUILT_IN[0].replace("name = \"Cherry\"", "name = \"Mine\""),
        )
        .unwrap();
        std::fs::write(
            dir.join("override.toml"),
            BUILT_IN[1].replace("#212121", "#ff00ff"),
        )
        .unwrap();
        std::fs::write(dir.join("broken.toml"), "nope").unwrap();
        std::fs::write(dir.join("notes.txt"), "ignored").unwrap();

        let (themes, errors) = load_all(Some(dir.path()));
        assert_eq!(themes.len(), BUILT_IN.len() + 1);
        assert!(themes.iter().any(|t| t.name == "Mine"));
        assert_eq!(errors.len(), 1);
        assert!(errors[0].text.contains("broken.toml"));
        // The dark Cherry is the user's, the light one still the built-in.
        let cherry = |mode| {
            let mut found = themes
                .iter()
                .filter(|t| t.name == DEFAULT && t.mode == mode);
            let theme = found.next().unwrap();
            assert!(found.next().is_none());
            theme.tokens.background
        };
        assert_eq!(cherry(Mode::Dark), Color::from_rgb8(0xff, 0x00, 0xff));
        assert_eq!(cherry(Mode::Light), Color::WHITE);
    }
}
