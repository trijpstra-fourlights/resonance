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

// ---------------------------------------------------------------------------
// Named values for the literals the screens repeat
// ---------------------------------------------------------------------------
//
// The palette itself (ACCENT, BG, PANEL, PANEL_HI, LINE, TEXT, TEXT_DIM) is in
// `app.rs`. Everything below is a value `app.rs` still writes out by hand in
// many places — a size, a radius, a gap — given one name, so a screen can say
// what it means ("a caption", "a card") and a later change to the scale is one
// line. Each one equals today's literal (`tests` below), so adopting a token
// changes no pixel; they are taken up screen by screen by the UI pass, which is
// why the ones no screen uses yet are allowed to be unused.

/// Hovered widget fill (`visuals.widgets.hovered`).
pub const HOVER_FILL: egui::Color32 = egui::Color32::from_rgb(0x27, 0x2E, 0x39);
/// Text-field and code background (`visuals.extreme_bg_color`).
pub const FIELD_FILL: egui::Color32 = egui::Color32::from_rgb(0x0A, 0x0C, 0x10);
/// A failure line on a page (the remote album and artist pages' "… failed").
#[allow(dead_code)]
pub const ERROR_TEXT: egui::Color32 = egui::Color32::from_rgb(220, 120, 100);

/// The type scale in use, in points, smallest first (with how often each
/// literal appears in `app.rs` when the tokens were introduced).
#[allow(dead_code)]
pub const SIZE_TINY: f32 = 10.0; // 11×: badges, the "Hi-Res" mark
#[allow(dead_code)]
pub const SIZE_XSMALL: f32 = 10.5; // 25×: side-bar status lines, fine print
#[allow(dead_code)]
pub const SIZE_SMALL: f32 = 11.0; // 49×: secondary row text, monospace paths
#[allow(dead_code)]
pub const SIZE_CAPTION: f32 = 11.5; // 72×: captions and status lines
#[allow(dead_code)]
pub const SIZE_BODY: f32 = 12.0; // 37×: body text and intros
#[allow(dead_code)]
pub const SIZE_BODY_LARGE: f32 = 12.5; // 14×: About's paragraphs
#[allow(dead_code)]
pub const SIZE_LEAD: f32 = 13.0; // 14×: lead lines, row titles in cards
#[allow(dead_code)]
pub const SIZE_ROW_TITLE: f32 = 14.0; // 5×: the player bar's title
/// `section(…)`: the bold group titles ("VERSION", "WHERE THE FINISHED
/// PROGRAM IS").
#[allow(dead_code)]
pub const SIZE_SECTION: f32 = 17.0;
/// `heading(…)`: a screen's Playfair Display title.
#[allow(dead_code)]
pub const SIZE_PAGE_TITLE: f32 = 28.0;

/// The smaller radius the cards, covers and skeleton rows use (18×), beside
/// `RADIUS` for the window and the larger panels.
#[allow(dead_code)]
pub const RADIUS_SMALL: f32 = 6.0;
/// A card's inner margin (`Margin::same(12.0)`, 8×).
#[allow(dead_code)]
pub const CARD_PADDING: f32 = 12.0;

/// Vertical gaps (`ui.add_space`), by how often they appear: 4 (32×), 6
/// (45×), 8 (24×), 10 (27×) and 18 before a new section (14×).
#[allow(dead_code)]
pub const GAP_XS: f32 = 4.0;
#[allow(dead_code)]
pub const GAP_S: f32 = 6.0;
#[allow(dead_code)]
pub const GAP_M: f32 = 8.0;
#[allow(dead_code)]
pub const GAP_L: f32 = 10.0;
#[allow(dead_code)]
pub const GAP_SECTION: f32 = 18.0;

/// The card the taste and scoring panels, the settings groups and the search
/// top result each build by hand: PANEL fill, `RADIUS_SMALL` corners,
/// `CARD_PADDING` inside. One shared shape for the UI pass to adopt; nothing
/// draws with it yet.
#[allow(dead_code)]
pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(crate::app::PANEL)
        .rounding(egui::Rounding::same(RADIUS_SMALL))
        .inner_margin(egui::Margin::same(CARD_PADDING))
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Margin, Rounding};

    /// The tokens are today's literals under a name: adopting one changes no
    /// pixel. Each value below is copied from the place in `app.rs` that used
    /// it before the token existed.
    #[test]
    fn the_tokens_are_the_literals_the_screens_already_draw_with() {
        // `ResonanceApp::new_at` visuals: widgets.hovered.(weak_)bg_fill and
        // extreme_bg_color.
        assert_eq!(HOVER_FILL, Color32::from_rgb(0x27, 0x2E, 0x39));
        assert_eq!(FIELD_FILL, Color32::from_rgb(0x0A, 0x0C, 0x10));
        // The remote album/artist pages' failure line.
        assert_eq!(ERROR_TEXT, Color32::from_rgb(220, 120, 100));
        // The type scale, smallest first, and the two title faces' sizes
        // (`heading` 28.0, `section` 17.0).
        assert_eq!(
            [SIZE_TINY, SIZE_XSMALL, SIZE_SMALL, SIZE_CAPTION, SIZE_BODY, SIZE_BODY_LARGE, SIZE_LEAD, SIZE_ROW_TITLE],
            [10.0, 10.5, 11.0, 11.5, 12.0, 12.5, 13.0, 14.0]
        );
        assert_eq!((SIZE_SECTION, SIZE_PAGE_TITLE), (17.0, 28.0));
        // Shapes and spacing.
        assert_eq!((RADIUS_SMALL, RADIUS), (6.0, 8.0));
        assert_eq!(CARD_PADDING, 12.0);
        assert_eq!([GAP_XS, GAP_S, GAP_M, GAP_L, GAP_SECTION], [4.0, 6.0, 8.0, 10.0, 18.0]);
    }

    /// The card is the panel eight screens draw by hand today (taste,
    /// scoring, the settings groups, the search top result).
    #[test]
    fn the_card_frame_is_the_one_the_screens_build_by_hand() {
        assert_eq!(
            card_frame(),
            egui::Frame::none()
                .fill(crate::app::PANEL)
                .rounding(Rounding::same(6.0))
                .inner_margin(Margin::same(12.0))
        );
    }
}
