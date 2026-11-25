//! Typography and the shared look: the Qobuz brand faces, plus the tokens the
//! screens use for radii and emphasis.
//!
//! The original APK ships its own faces under `res/` (the obfuscated *.ttf
//! entries): the **Qobuz Sans** family in Regular, Medium, SemiBold and Bold,
//! and **Playfair Display** for editorial headings. They are embedded in the
//! binary here so the rebuild draws in the same typefaces.
//!
//! egui has no bold *attribute* — a weight is a separate font family — so this
//! module registers three named families on top of egui's defaults:
//!
//!   * `Proportional` (the default) is Qobuz Sans Regular;
//!   * `Qobuz Sans Bold` is Qobuz Sans Bold, for headings and emphasis;
//!   * `Playfair Display` is the serif face, for the large screen titles.
//!
//! egui's built-in fonts stay behind each one, so the glyphs Qobuz Sans does
//! not carry — ♥ ♡ ▸ arrows, emoji — still render.

use egui::{FontData, FontDefinitions, FontFamily};

/// The display/emphasis face.
pub const SANS_BOLD: &str = "Qobuz Sans Bold";
/// The editorial serif, `FontFamily::Name("Playfair Display")`.
pub const DISPLAY: &str = "Playfair Display";

/// Corner radius of the panels, covers and rows.
pub const RADIUS: f32 = 8.0;

const QOBUZ_REGULAR: &[u8] = include_bytes!("../assets/fonts/QobuzSans-Regular.ttf");
const QOBUZ_MEDIUM: &[u8] = include_bytes!("../assets/fonts/QobuzSans-Medium.ttf");
const QOBUZ_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/QobuzSans-SemiBold.ttf");
const QOBUZ_BOLD: &[u8] = include_bytes!("../assets/fonts/QobuzSans-Bold.ttf");
const PLAYFAIR_REGULAR: &[u8] = include_bytes!("../assets/fonts/PlayfairDisplay-Regular.ttf");
const PLAYFAIR_BOLD: &[u8] = include_bytes!("../assets/fonts/PlayfairDisplay-Bold.ttf");

/// The named family for bold Qobuz Sans.
pub fn bold() -> FontFamily {
    FontFamily::Name(SANS_BOLD.into())
}

/// The named family for the Playfair Display serif.
pub fn display() -> FontFamily {
    FontFamily::Name(DISPLAY.into())
}

/// Register the Qobuz faces. Call once, before the first frame is drawn.
pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert("qobuz-regular".into(), FontData::from_static(QOBUZ_REGULAR));
    fonts.font_data.insert("qobuz-medium".into(), FontData::from_static(QOBUZ_MEDIUM));
    fonts.font_data.insert("qobuz-semibold".into(), FontData::from_static(QOBUZ_SEMIBOLD));
    fonts.font_data.insert("qobuz-bold".into(), FontData::from_static(QOBUZ_BOLD));
    fonts.font_data.insert("playfair-regular".into(), FontData::from_static(PLAYFAIR_REGULAR));
    fonts.font_data.insert("playfair-bold".into(), FontData::from_static(PLAYFAIR_BOLD));

    // Body text: Qobuz Sans, with egui's own faces kept as glyph fallbacks.
    let mut proportional = vec!["qobuz-regular".to_owned(), "qobuz-medium".to_owned()];
    proportional.extend(egui_fallbacks());
    fonts
        .families
        .insert(FontFamily::Proportional, proportional.clone());

    // Bold/emphasis: Qobuz Sans Bold first, then the lighter weights and the
    // built-ins for anything it lacks.
    let mut bold_family = vec![
        "qobuz-bold".to_owned(),
        "qobuz-semibold".to_owned(),
        "qobuz-regular".to_owned(),
    ];
    bold_family.extend(egui_fallbacks());
    fonts.families.insert(bold(), bold_family);

    // Editorial headings: Playfair Display.
    let mut display_family = vec![
        "playfair-bold".to_owned(),
        "playfair-regular".to_owned(),
        "qobuz-regular".to_owned(),
    ];
    display_family.extend(egui_fallbacks());
    fonts.families.insert(self::display(), display_family);

    ctx.set_fonts(fonts);
}

/// egui's proportional fallbacks, in the order the defaults used them.
fn egui_fallbacks() -> Vec<String> {
    vec![
        "Ubuntu-Light".to_owned(),
        "NotoEmoji-Regular".to_owned(),
        "emoji-icon-font".to_owned(),
    ]
}
