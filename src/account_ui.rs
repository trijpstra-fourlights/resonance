//! The small parts the sign-in gate, the Qobuz account screen, Settings and
//! About draw with: what a status line looks like when it is good news and
//! when it is a failure, the one filled ("primary") button a form leads with,
//! the sub-headings inside a card, how the Settings weights line up, and the
//! two keyboard answers a desktop form is expected to give — Enter in a field
//! submits that field's form, Esc on a full-window page goes back.
//!
//! Kept apart from `app.rs` so the pieces can be tested without building the
//! whole window.

use crate::app::{ACCENT, TEXT, TEXT_DIM};
use crate::theme;
use egui::{Color32, RichText};

/// The accent blue for *small text* on these screens (a status line, the
/// signed-in name, the version). `ACCENT` (about 3.8:1 on the panels) and
/// `ACCENT_DIM` (about 3.7:1) are fills and large marks; as 11–13 point text
/// they fall short of WCAG AA's 4.5:1. This lighter step of the same blue
/// clears it on BG, PANEL and PANEL_HI (`tests`).
pub const NOTE_TEXT: Color32 = Color32::from_rgb(0x5A, 0xA4, 0xFF);

/// The size of a help line under a control or a field: the type scale's
/// caption (11.5), so no explanatory text on these screens is drawn smaller
/// than that except the monospace provenance lines.
pub const HELP_SIZE: f32 = theme::SIZE_CAPTION;

/// The widest a block of running text or a card is drawn on these screens.
/// Past roughly 110 characters a line is hard to follow back to its start, and
/// on a 1440-point window the account screen's paragraphs ran the full width.
pub const CONTENT_MAX: f32 = 820.0;

/// Whether a status line reports something that worked (or is merely
/// information) or something that failed. The colour follows it, so a refused
/// token no longer looks like a confirmation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Info,
    Failed,
}

impl Tone {
    pub fn colour(self) -> Color32 {
        match self {
            Tone::Info => NOTE_TEXT,
            Tone::Failed => theme::ERROR_TEXT,
        }
    }

    /// A short word in front of a failure, so the state does not rest on
    /// colour alone (WCAG 1.4.1).
    pub fn prefix(self) -> &'static str {
        match self {
            Tone::Info => "",
            Tone::Failed => "⚠ ",
        }
    }
}

/// A status line in its tone's colour, wrapped inside `max_w`.
pub fn status_line(ui: &mut egui::Ui, tone: Tone, text: &str, max_w: f32) {
    let w = max_w.max(240.0).min(ui.available_width());
    ui.scope(|ui| {
        ui.set_width(w);
        ui.add(
            egui::Label::new(
                RichText::new(format!("{}{text}", tone.prefix()))
                    .size(HELP_SIZE)
                    .color(tone.colour()),
            )
            .wrap(),
        );
    });
}

/// The one button a form leads with, filled in the accent blue with white
/// text (4.6:1), lighter under the pointer and darker while pressed, so the
/// first thing to do on the screen is the first thing seen.
pub fn primary_button(ui: &mut egui::Ui, text: &str, size: f32) -> egui::Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = ACCENT;
        w.inactive.bg_fill = ACCENT;
        w.hovered.weak_bg_fill = lighten(ACCENT, 0.12);
        w.hovered.bg_fill = lighten(ACCENT, 0.12);
        w.active.weak_bg_fill = ACCENT.gamma_multiply(0.8);
        w.active.bg_fill = ACCENT.gamma_multiply(0.8);
        ui.add(egui::Button::new(
            RichText::new(text).size(size).color(Color32::WHITE),
        ))
    })
    .inner
}

/// The same, at a fixed size (the gate's wide sign-in button).
pub fn primary_button_sized(
    ui: &mut egui::Ui,
    size: [f32; 2],
    text: &str,
    text_size: f32,
) -> egui::Response {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = ACCENT;
        w.inactive.bg_fill = ACCENT;
        w.hovered.weak_bg_fill = lighten(ACCENT, 0.12);
        w.hovered.bg_fill = lighten(ACCENT, 0.12);
        w.active.weak_bg_fill = ACCENT.gamma_multiply(0.8);
        w.active.bg_fill = ACCENT.gamma_multiply(0.8);
        ui.add_sized(
            size,
            egui::Button::new(RichText::new(text).size(text_size).color(Color32::WHITE)),
        )
    })
    .inner
}

/// A button whose action removes something (a template): an ordinary button
/// with its word in the failure colour, so it does not read as one more
/// "Use".
pub fn danger_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(
        RichText::new(text)
            .size(theme::SIZE_BODY)
            .color(theme::ERROR_TEXT),
    ))
}

fn lighten(c: Color32, by: f32) -> Color32 {
    let up = |v: u8| (v as f32 + (255.0 - v as f32) * by).round() as u8;
    Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

/// A heading inside a card ("Paste a user_auth_token"): bold, a step above the
/// body, below the screen's `section(…)` titles.
pub fn subheading(text: &str) -> RichText {
    RichText::new(text)
        .family(theme::bold())
        .size(theme::SIZE_LEAD)
        .color(TEXT)
}

/// A small upper-case group label inside a card ("OTHER WAYS TO SIGN IN").
pub fn group_label(text: &str) -> RichText {
    RichText::new(text)
        .family(theme::bold())
        .size(theme::SIZE_CAPTION)
        .color(TEXT_DIM)
}

/// True on the frame the person pressed Enter in the field `resp` belongs to:
/// a single-line field gives up the keyboard on Enter, and that together with
/// the key is the field being submitted (rather than left by a click
/// elsewhere, or by Tab).
pub fn submitted(ui: &egui::Ui, resp: &egui::Response) -> bool {
    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// True when Esc should leave a full-window page (Settings, About): the key
/// was pressed and no widget had the keyboard when the last frame ended. egui
/// drops the focus as soon as Esc arrives, so "is a field focused now" is
/// always no by the time a page asks; the page therefore records the focus at
/// the end of each frame (`remember_focus`) and this reads that record. Esc in
/// one of the page's own fields only leaves the field; a second Esc leaves the
/// page.
pub fn escape_leaves(ctx: &egui::Context) -> bool {
    let had_focus = ctx
        .data(|d| d.get_temp::<bool>(focus_record_id()))
        .unwrap_or(false);
    ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !had_focus
}

/// Record, at the end of a page's frame, whether a widget has the keyboard,
/// for the next frame's `escape_leaves`.
pub fn remember_focus(ctx: &egui::Context) {
    let focused = ctx.memory(|m| m.focused().is_some());
    ctx.data_mut(|d| d.insert_temp(focus_record_id(), focused));
}

fn focus_record_id() -> egui::Id {
    egui::Id::new("account_ui::focus_at_end_of_frame")
}

/// Room kept right of a weight's slider for its value box and the gaps.
pub const WEIGHT_VALUE_ROOM: f32 = 84.0;

/// How wide a weight's name column and its slider are, inside a card whose
/// content is `inner` points wide: every slider starts at the same x (the name
/// column has one width), and the row never runs past the card.
pub fn weight_columns(inner: f32) -> (f32, f32) {
    let label = (inner * 0.3).clamp(190.0, 240.0);
    let slider = (inner - label - WEIGHT_VALUE_ROOM).clamp(120.0, 320.0);
    (label, slider)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{BG, PANEL, PANEL_HI};

    fn contrast(a: Color32, b: Color32) -> f32 {
        fn channel(c: u8) -> f32 {
            let c = c as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        fn lum(c: Color32) -> f32 {
            0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
        }
        let (x, y) = (lum(a), lum(b));
        let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn a_failure_is_drawn_in_the_error_colour_and_says_so_in_words() {
        assert_eq!(Tone::Failed.colour(), theme::ERROR_TEXT);
        assert_eq!(Tone::Info.colour(), NOTE_TEXT);
        assert_ne!(Tone::Failed.colour(), Tone::Info.colour());
        assert!(
            !Tone::Failed.prefix().is_empty(),
            "colour alone is not enough"
        );
        assert!(Tone::Info.prefix().is_empty());
        assert_eq!(Tone::default(), Tone::Info);
    }

    /// Every status colour, and the help text, reach WCAG AA (4.5:1) on every
    /// surface these screens draw on; the primary button's white on the
    /// accent does too.
    #[test]
    fn status_and_help_text_reach_wcag_aa_on_every_surface() {
        for surface in [BG, PANEL, PANEL_HI] {
            for (name, c) in [
                ("info", Tone::Info.colour()),
                ("failure", Tone::Failed.colour()),
                ("help", TEXT_DIM),
            ] {
                let r = contrast(c, surface);
                assert!(r >= 4.5, "{name} on {surface:?} is only {r:.2}:1");
            }
        }
        assert!(contrast(Color32::WHITE, ACCENT) >= 4.5);
        // The pressed state darkens, so it can only gain contrast with white;
        // the hover state lightens and must still pass large-text AA (3:1).
        assert!(contrast(Color32::WHITE, lighten(ACCENT, 0.12)) >= 3.0);
        assert!(HELP_SIZE >= 11.5);
    }

    #[test]
    fn the_weight_rows_line_up_and_fit_inside_their_card() {
        let mut last_label = None;
        for inner in [400.0_f32, 600.0, 756.0, 900.0, 1200.0] {
            let (label, slider) = weight_columns(inner);
            assert!(
                label + slider + WEIGHT_VALUE_ROOM <= inner,
                "{inner}: {label} + {slider} + value box runs past the card"
            );
            assert!(label >= 190.0, "the longest name needs ~170 points");
            assert!(
                slider >= 120.0,
                "a slider under 120 points is too fine to drag"
            );
            if let Some(l) = last_label {
                assert!(label >= l, "a wider card never narrows the name column");
            }
            last_label = Some(label);
        }
        // The Settings card at its usual width.
        let (label, slider) = weight_columns(756.0);
        assert!(
            (label - 226.8).abs() < 0.01 && slider == 320.0,
            "{label} {slider}"
        );
    }

    fn key(k: egui::Key) -> egui::RawInput {
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        });
        input
    }

    /// Draw one frame with a single-line field; returns whether it was
    /// submitted that frame.
    fn field_frame(ctx: &egui::Context, input: egui::RawInput, focus: bool) -> bool {
        let id = egui::Id::new("field");
        let mut text = String::from("abc");
        let mut got = false;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut text).id(id));
                if focus {
                    r.request_focus();
                }
                got = submitted(ui, &r);
            });
            remember_focus(ctx);
        });
        got
    }

    #[test]
    fn enter_in_a_focused_field_submits_it() {
        let ctx = egui::Context::default();
        assert!(!field_frame(&ctx, egui::RawInput::default(), true));
        assert!(field_frame(&ctx, key(egui::Key::Enter), false));
    }

    #[test]
    fn enter_with_no_field_focused_or_another_key_submits_nothing() {
        let ctx = egui::Context::default();
        assert!(!field_frame(&ctx, egui::RawInput::default(), false));
        assert!(!field_frame(&ctx, key(egui::Key::Enter), false));
        let ctx = egui::Context::default();
        assert!(!field_frame(&ctx, egui::RawInput::default(), true));
        assert!(!field_frame(&ctx, key(egui::Key::Tab), false));
    }

    #[test]
    fn escape_leaves_a_page_only_when_no_field_has_the_keyboard() {
        let ctx = egui::Context::default();
        let mut leaves = false;
        let _ = ctx.run(key(egui::Key::Escape), |ctx| leaves = escape_leaves(ctx));
        assert!(leaves, "Esc with nothing focused goes back");

        // A focused field keeps Esc for itself.
        let ctx = egui::Context::default();
        assert!(!field_frame(&ctx, egui::RawInput::default(), true));
        let mut leaves = true;
        let _ = ctx.run(key(egui::Key::Escape), |ctx| leaves = escape_leaves(ctx));
        assert!(!leaves, "Esc in a field only leaves the field");
        let _ = ctx.run(egui::RawInput::default(), remember_focus);
        let mut leaves = false;
        let _ = ctx.run(key(egui::Key::Escape), |ctx| leaves = escape_leaves(ctx));
        assert!(leaves, "a second Esc, with the field left, goes back");

        let ctx = egui::Context::default();
        let mut leaves = true;
        let _ = ctx.run(egui::RawInput::default(), |ctx| leaves = escape_leaves(ctx));
        assert!(!leaves, "no key, no leaving");
    }
}
