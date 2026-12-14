//! The window's frame: the side bar's menu, the player bar's layout and
//! controls, and the small shared pieces every screen is drawn with (a menu
//! row, a link, the seek bar, the section headers, the empty state, the
//! primary button, the status tone).
//!
//! # One system for the screens
//!
//! Each screen used to carry its own copy of these parts. They are one set
//! now, and a screen picks the part by the role it plays:
//!
//! * **Section headers**: one style for every list, and a second, deliberate
//!   level for the parts of a long page.
//!   - [`section_header`]: the header over a list or a group of rows or
//!     settings — the queue's UPCOMING, the Library's SAVED TRACKS, the
//!     search groups, an artist's RELEASES, About's and Settings' groups.
//!     Bold, the section size, upper case, with the row count after it as a
//!     plain dim number (no parentheses) when there is one.
//!   - [`page_section`]: a part of a long page that carries its own buttons
//!     and caption — a Discover shelf ("Your taste (from your Qobuz library
//!     and plays)"), a For you section. The same bold face, in the words' own
//!     case, under a hairline (`section_break` in `app.rs`): it names a shelf
//!     to browse, not a list to read down.
//!   - [`group_caption`] is the small caption inside a card or the side bar
//!     ("YOUR TASTE", "OTHER WAYS TO SIGN IN"); it heads a few lines, not a
//!     list.
//! * **Empty and error states**: [`empty_state`], a card with an optional
//!   title, its text, and the buttons its words point to.
//! * **Widths**: lists end at `theme::LIST_MAX_W`, forms and running text at
//!   `theme::CONTENT_MAX`.
//! * **Small accent text** is `theme::ACCENT_TEXT`; `ACCENT` is for fills,
//!   bars and large marks only.
//! * **The focus ring** is `theme::focus_ring`; the contrast check is
//!   `theme::contrast_ratio`.


use crate::app::{View, ACCENT, LINE, TEXT, TEXT_DIM};
use crate::theme;

// ---------------------------------------------------------------------------
// The side bar's menu
// ---------------------------------------------------------------------------

/// What a menu row carries at its end: how many things the screen holds, or a
/// mark that there is something new to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Count(usize),
    New,
}

/// The numbers the menu shows beside its entries.
#[derive(Clone, Copy, Debug)]
pub struct NavCounts {
    pub for_you: usize,
    pub quick_pick: usize,
    pub queue: usize,
    pub library: usize,
    pub playlists: usize,
    /// A release this person has not read about yet (About's "new").
    pub about_unseen: bool,
}

/// One entry of the side bar's menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavItem {
    pub view: View,
    pub label: &'static str,
    pub badge: Option<Badge>,
}

impl NavItem {
    /// The entry as one line of text — the words the menu used to print, and
    /// what a screen reader is given for the row.
    pub fn text(&self) -> String {
        match self.badge {
            None => self.label.to_string(),
            Some(Badge::Count(n)) => format!("{}  ({n})", self.label),
            Some(Badge::New) => format!("{}  ·  new", self.label),
        }
    }
}

/// The menu, top to bottom.
pub fn nav_items(c: &NavCounts) -> Vec<NavItem> {
    let item = |view, label, badge| NavItem { view, label, badge };
    vec![
        item(View::Discover, "Discover", None),
        item(View::Search, "Search", None),
        item(View::ForYou, "For you", Some(Badge::Count(c.for_you))),
        item(View::QuickPick, "Quick pick", Some(Badge::Count(c.quick_pick))),
        item(View::Queue, "Queue", Some(Badge::Count(c.queue))),
        item(View::Library, "Library", Some(Badge::Count(c.library))),
        item(View::Playlists, "Playlists", Some(Badge::Count(c.playlists))),
        item(View::Account, "Qobuz account", None),
        item(View::Settings, "Settings", None),
        item(
            View::About,
            "About this build",
            if c.about_unseen { Some(Badge::New) } else { None },
        ),
    ]
}

/// Height of a menu row: comfortably over the 24-point minimum target size of
/// WCAG 2.2, and the same for every row.
pub const NAV_ROW_HEIGHT: f32 = 34.0;

/// One menu row, as wide as the side bar: the name on the left, its count (or
/// "new") at the right end, a fill on hover, the selected screen marked with a
/// fill and an accent edge, and a ring while it has the keyboard focus.
pub fn nav_item(ui: &mut egui::Ui, item: &NavItem, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, NAV_ROW_HEIGHT), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, item.text())
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let rounding = egui::Rounding::same(theme::RADIUS_SMALL);
        if selected {
            p.rect_filled(rect, rounding, ui.visuals().selection.bg_fill);
            let edge = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
            p.rect_filled(edge.shrink2(egui::vec2(0.0, 7.0)), egui::Rounding::same(1.5), ACCENT);
        } else if resp.hovered() || resp.has_focus() {
            p.rect_filled(rect, rounding, theme::HOVER_FILL);
        }
        let font = egui::FontId::proportional(theme::SIZE_ROW_TITLE);
        p.text(
            egui::pos2(rect.left() + 12.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            item.label,
            font,
            TEXT,
        );
        match item.badge {
            Some(Badge::Count(n)) => {
                p.text(
                    egui::pos2(rect.right() - 12.0, rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    n.to_string(),
                    egui::FontId::proportional(theme::SIZE_BODY_LARGE),
                    if selected { TEXT } else { TEXT_DIM },
                );
            }
            Some(Badge::New) => {
                let galley = ui.painter().layout_no_wrap(
                    "new".to_string(),
                    egui::FontId::proportional(theme::SIZE_SMALL),
                    egui::Color32::WHITE,
                );
                let pill = egui::Rect::from_min_size(
                    egui::pos2(
                        rect.right() - 12.0 - galley.size().x - 12.0,
                        rect.center().y - galley.size().y * 0.5 - 2.0,
                    ),
                    galley.size() + egui::vec2(12.0, 4.0),
                );
                p.rect_filled(pill, egui::Rounding::same(pill.height() * 0.5), ACCENT);
                p.galley(pill.min + egui::vec2(6.0, 2.0), galley, egui::Color32::WHITE);
            }
            None => {}
        }
        theme::focus_ring(ui, &resp, theme::RADIUS_SMALL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A clickable row of text — a menu entry, a recent search: as wide as
/// `width` (at least as wide as its words when it does not wrap), a fill on
/// hover and while focused, a ring while focused. egui's frameless button
/// draws neither, so a row menu used to give no sign of which entry the
/// pointer or the keyboard was on. (Not a track row's ▶ or ⋮: those are
/// `app::row_play_mark` and `app::row_menu_button`.)
pub fn menu_row(
    ui: &mut egui::Ui,
    text: impl Into<egui::WidgetText>,
    width: f32,
    wrap: bool,
    min_height: f32,
) -> egui::Response {
    let pad = egui::vec2(8.0, 4.0);
    let mode = if wrap {
        egui::TextWrapMode::Wrap
    } else {
        egui::TextWrapMode::Extend
    };
    let galley = text.into().into_galley(
        ui,
        Some(mode),
        (width - 2.0 * pad.x).max(1.0),
        egui::TextStyle::Button,
    );
    let size = egui::vec2(
        width.max(galley.size().x + 2.0 * pad.x),
        min_height.max(galley.size().y + 2.0 * pad.y),
    );
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let words = galley.text().to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &words));
    if ui.is_rect_visible(rect) {
        if resp.hovered() || resp.has_focus() || resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, egui::Rounding::same(4.0), theme::HOVER_FILL);
        }
        let at = egui::pos2(rect.left() + pad.x, rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(at, galley, TEXT);
        theme::focus_ring(ui, &resp, 4.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// How wide `text` is in the button face, unwrapped.
pub fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    egui::WidgetText::from(text)
        .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button)
        .size()
        .x
}

/// A piece of text that is a link: underlined under the pointer, a hand
/// cursor, a ring while focused.
pub fn link(ui: &mut egui::Ui, text: egui::RichText) -> egui::Response {
    let resp = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
    if resp.hovered() {
        let y = resp.rect.bottom() - 1.0;
        ui.painter().hline(
            resp.rect.x_range(),
            y,
            egui::Stroke::new(1.0_f32, theme::ACCENT_TEXT),
        );
    }
    theme::focus_ring(ui, &resp, 3.0);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The small caption over a few lines inside a card or the side bar ("YOUR
/// TASTE", "RECENT SEARCHES", "OTHER WAYS TO SIGN IN"): one face, size and
/// colour for all of them, below a [`section_header`].
pub fn group_caption(ui: &mut egui::Ui, text: impl Into<String>) -> egui::Response {
    ui.label(group_caption_text(text))
}

/// The words of a [`group_caption`], for a caller that places them itself.
pub fn group_caption_text(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text)
        .family(theme::bold())
        .size(theme::SIZE_CAPTION)
        .color(TEXT_DIM)
}

// ---------------------------------------------------------------------------
// Section headers
// ---------------------------------------------------------------------------

/// The bold section face both header levels are set in.
fn section_face(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text)
        .family(theme::bold())
        .size(theme::SIZE_SECTION)
        .color(TEXT)
}

/// A page section's title (a Discover shelf, a For you section), in the
/// words' own case. Its buttons and caption are the caller's.
pub fn page_section(text: &str) -> egui::RichText {
    section_face(text)
}

/// What a [`section_header`] prints: the title in upper case and the count,
/// when there is one, as a plain number.
pub fn section_header_words(title: &str, count: Option<usize>) -> (String, Option<String>) {
    (title.to_uppercase(), count.map(|n| n.to_string()))
}

/// The header over a list or a group: "UPCOMING 5", "SAVED TRACKS 18",
/// "RELEASES 1", "VERSION". Returns the title's response, so a caller
/// can add a tooltip.
pub fn section_header(ui: &mut egui::Ui, title: &str, count: Option<usize>) -> egui::Response {
    section_header_with(ui, title, count, |_| ()).0
}

/// [`section_header`] with more on the same line after the count (a "Show
/// all" button, a quieter note), drawn by `extra`.
pub fn section_header_with<R>(
    ui: &mut egui::Ui,
    title: &str,
    count: Option<usize>,
    extra: impl FnOnce(&mut egui::Ui) -> R,
) -> (egui::Response, R) {
    let (words, count) = section_header_words(title, count);
    ui.horizontal_wrapped(|ui| {
        let resp = ui.label(section_face(words));
        if let Some(n) = count {
            ui.label(
                egui::RichText::new(n)
                    .size(theme::SIZE_CAPTION)
                    .color(TEXT_DIM),
            );
        }
        (resp, extra(ui))
    })
    .inner
}

// ---------------------------------------------------------------------------
// Empty and error states
// ---------------------------------------------------------------------------

/// What an [`empty_state`] answered: one response per action button, in the
/// order they were given.
pub struct EmptyState {
    pub actions: Vec<egui::Response>,
}

impl EmptyState {
    /// The index of the action pressed this frame.
    pub fn pressed(&self) -> Option<usize> {
        self.actions.iter().position(|r| r.clicked())
    }
}

/// How an empty state's text reads: plain, or a failure (the error colour and
/// a "⚠ " in front, so it does not rest on colour alone).
pub struct EmptyLook<'a> {
    /// A short line above the text ("Nothing here yet."); `None` for a note
    /// that is one sentence.
    pub title: Option<&'a str>,
    pub tone: StatusTone,
    /// A mark drawn left of the words (the queue's list-and-play mark).
    pub mark: Option<&'a dyn Fn(&mut egui::Ui)>,
}

impl Default for EmptyLook<'_> {
    fn default() -> Self {
        EmptyLook { title: None, tone: StatusTone::Info, mark: None }
    }
}

/// A space with nothing to show yet, or a fetch that failed: one card (the
/// panel fill, the small radius, the card padding), the same on every screen,
/// up to `width` wide (at most `theme::LIST_MAX_W`), with the buttons its
/// words point to under them. `actions` are (words, tooltip).
pub fn empty_state(
    ui: &mut egui::Ui,
    look: EmptyLook<'_>,
    text: &str,
    actions: &[(&str, &str)],
    width: f32,
) -> EmptyState {
    let width = width.min(ui.available_width()).min(theme::LIST_MAX_W);
    let mut out = Vec::new();
    theme::card_frame().show(ui, |ui| {
        ui.set_width((width - 2.0 * theme::CARD_PADDING).max(120.0));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::CARD_PADDING;
            if let Some(mark) = look.mark {
                mark(ui);
            }
            ui.vertical(|ui| {
                if let Some(title) = look.title {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(title)
                                .size(theme::SIZE_ROW_TITLE)
                                .color(TEXT),
                        )
                        .wrap(),
                    );
                }
                let colour = match look.tone {
                    StatusTone::Info => TEXT_DIM,
                    StatusTone::Failed => theme::ERROR_TEXT,
                };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("{}{text}", look.tone.prefix()))
                            .size(theme::SIZE_BODY)
                            .color(colour),
                    )
                    .wrap(),
                );
                if !actions.is_empty() {
                    ui.add_space(theme::GAP_M);
                    ui.horizontal_wrapped(|ui| {
                        for (label, hover) in actions {
                            let r = ui.button(*label);
                            out.push(if hover.is_empty() { r } else { r.on_hover_text(*hover) });
                        }
                    });
                }
            });
        });
    });
    EmptyState { actions: out }
}

// ---------------------------------------------------------------------------
// The primary button
// ---------------------------------------------------------------------------

/// The one button a page or a form leads with ("Play album", "Sign in with
/// Qobuz"), filled in the accent blue with white text (4.6:1), lighter under
/// the pointer and darker while pressed, so the first thing to do on the
/// screen is the first thing seen.
pub fn primary_button(ui: &mut egui::Ui, text: &str, size: f32) -> egui::Response {
    primary_button_min(ui, text, size, egui::Vec2::ZERO)
}

/// [`primary_button`] at least `min` large (a page's button bar is 30 points
/// high).
pub fn primary_button_min(
    ui: &mut egui::Ui,
    text: &str,
    size: f32,
    min: egui::Vec2,
) -> egui::Response {
    ui.scope(|ui| {
        primary_visuals(ui);
        ui.add(
            egui::Button::new(egui::RichText::new(text).size(size).color(egui::Color32::WHITE))
                .min_size(min),
        )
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
        primary_visuals(ui);
        ui.add_sized(
            size,
            egui::Button::new(
                egui::RichText::new(text).size(text_size).color(egui::Color32::WHITE),
            ),
        )
    })
    .inner
}

fn primary_visuals(ui: &mut egui::Ui) {
    let w = &mut ui.visuals_mut().widgets;
    w.inactive.weak_bg_fill = ACCENT;
    w.inactive.bg_fill = ACCENT;
    w.hovered.weak_bg_fill = lighten(ACCENT, 0.12);
    w.hovered.bg_fill = lighten(ACCENT, 0.12);
    w.active.weak_bg_fill = ACCENT.gamma_multiply(0.8);
    w.active.bg_fill = ACCENT.gamma_multiply(0.8);
}

/// `c` moved `by` of the way to white.
pub fn lighten(c: egui::Color32, by: f32) -> egui::Color32 {
    let up = |v: u8| (v as f32 + (255.0 - v as f32) * by).round() as u8;
    egui::Color32::from_rgb(up(c.r()), up(c.g()), up(c.b()))
}

// ---------------------------------------------------------------------------
// The player bar
// ---------------------------------------------------------------------------

/// Space between the player bar's three zones.
pub const PLAYER_GAP: f32 = 16.0;
/// Width of the elapsed and total time either side of the seek bar.
pub const TIME_WIDTH: f32 = 40.0;
/// How far one arrow key moves the playhead.
pub const SEEK_STEP_S: f32 = 5.0;
/// How far one arrow key moves the volume.
pub const VOLUME_STEP: f32 = 0.05;

/// The widths of the player bar's three zones for the room inside its margins:
/// what is playing (left), the transport buttons over the seek bar (middle),
/// and the volume with the status line (right). Once the window is wide enough
/// the two outer zones are equal, so the transport sits in the middle of the
/// window; on a narrow one the volume zone gives way first, down to its
/// minimum, and what is playing shortens its lines with "…" (the whole line on
/// hover) rather than pushing the volume off the window — which is what
/// happened at 900 points wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerLayout {
    pub info: f32,
    pub controls: f32,
    pub volume: f32,
}

impl PlayerLayout {
    pub const MIN_INFO: f32 = 280.0;
    pub const MIN_CONTROLS: f32 = 300.0;
    pub const MAX_CONTROLS: f32 = 560.0;
    pub const MIN_VOLUME: f32 = 170.0;
    /// What is playing keeps at least this much before the zones go even.
    const EVEN_FROM: f32 = 340.0;

    pub fn for_width(width: f32) -> Self {
        let controls = (width * 0.40).clamp(Self::MIN_CONTROLS, Self::MAX_CONTROLS);
        let rest = width - controls - 2.0 * PLAYER_GAP;
        let volume = (rest - (rest * 0.5).max(Self::EVEN_FROM)).max(Self::MIN_VOLUME);
        let info = (rest - volume).max(Self::MIN_INFO);
        Self { info, controls, volume }
    }

    /// The seek bar's length: the middle zone less the two times beside it.
    pub fn seek_width(&self) -> f32 {
        self.controls - 2.0 * TIME_WIDTH - 2.0 * theme::GAP_M
    }
}

/// The playhead `delta` seconds on, kept inside the track.
pub fn seek_by(position_s: f32, duration_s: u32, delta_s: f32) -> f32 {
    (position_s + delta_s).clamp(0.0, duration_s as f32)
}

/// How far into the track the playhead is, 0 to 1.
pub fn seek_fraction(position_s: f32, duration_s: u32) -> f32 {
    if duration_s == 0 {
        0.0
    } else {
        (position_s / duration_s as f32).clamp(0.0, 1.0)
    }
}

/// What a press on a level bar asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarInput {
    /// A click or a drag: go to this fraction of the bar.
    Point(f32),
    /// An arrow key while the bar has the focus: one step back (-1) or on (+1).
    Step(f32),
}

/// A horizontal level bar — the seek bar and the volume. A rail in `LINE`, the
/// part up to the value in the accent, and while it is hovered, dragged or
/// focused a thicker rail and a knob. A click or drag sets it, and so do the
/// left and right arrow keys once Tab has brought the focus to it. `hover`
/// names the value under the pointer in a tooltip ("2:10", "volume 40 %").
pub fn level_bar(
    ui: &mut egui::Ui,
    value: f32,
    width: f32,
    name: &str,
    hover: impl Fn(f32) -> String,
) -> (egui::Response, Option<BarInput>) {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(width, 18.0), egui::Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::slider(true, value as f64, name));
    let mut input = None;
    if resp.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                resp.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
        let (left, right) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
            )
        });
        if left {
            input = Some(BarInput::Step(-1.0));
        } else if right {
            input = Some(BarInput::Step(1.0));
        }
    }
    // A screen reader's "turn up" / "turn down" (AccessKit Increment and
    // Decrement), one step each, as `egui::Slider` answers them; they need no
    // keyboard focus. The node announces the two actions and its 0–1 range, as
    // a slider's node does.
    {
        use egui::accesskit::Action;
        let (dec, inc) = ui.input(|i| {
            (
                i.num_accesskit_action_requests(resp.id, Action::Decrement),
                i.num_accesskit_action_requests(resp.id, Action::Increment),
            )
        });
        if inc > dec {
            input = Some(BarInput::Step(1.0));
        } else if dec > inc {
            input = Some(BarInput::Step(-1.0));
        }
        ui.ctx().accesskit_node_builder(resp.id, |node| {
            node.set_min_numeric_value(0.0);
            node.set_max_numeric_value(1.0);
            if value < 1.0 {
                node.add_action(Action::Increment);
            }
            if value > 0.0 {
                node.add_action(Action::Decrement);
            }
        });
    }
    let at = |x: f32| ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            input = Some(BarInput::Point(at(pos.x)));
        }
    }
    let shown = match input {
        Some(BarInput::Point(f)) => f,
        _ => value.clamp(0.0, 1.0),
    };
    if ui.is_rect_visible(rect) {
        let lively = resp.hovered() || resp.dragged() || resp.has_focus();
        let thick = if lively { 6.0 } else { 4.0 };
        let p = ui.painter();
        let rail = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), thick));
        p.rect_filled(rail, egui::Rounding::same(thick * 0.5), LINE);
        let mut filled = rail;
        filled.set_width(rail.width() * shown);
        p.rect_filled(filled, egui::Rounding::same(thick * 0.5), ACCENT);
        if lively {
            p.circle_filled(egui::pos2(filled.right(), rail.center().y), 6.0, TEXT);
        }
        theme::focus_ring(ui, &resp, 4.0);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = match ui.input(|i| i.pointer.hover_pos()) {
        Some(pos) if resp.hovered() => resp.on_hover_text_at_pointer(hover(at(pos.x))),
        _ => resp,
    };
    (resp, input)
}

/// How a status line or a note reads: information (or something that worked),
/// or a failure the person should see. The player's status line, the account
/// and Settings notes and the empty states all use this one tone. (The live
/// search line has a third state, "asking", and its own `SearchActivity`.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusTone {
    #[default]
    Info,
    Failed,
}

impl StatusTone {
    /// The colour of a note in this tone on the account and Settings screens:
    /// the small accent text, or the error colour. The player's status line
    /// writes information in the dim text colour instead (`status_line`).
    pub fn colour(self) -> egui::Color32 {
        match self {
            StatusTone::Info => theme::ACCENT_TEXT,
            StatusTone::Failed => theme::ERROR_TEXT,
        }
    }

    /// A short mark in front of a failure, so the state does not rest on
    /// colour alone (WCAG 1.4.1).
    pub fn prefix(self) -> &'static str {
        match self {
            StatusTone::Info => "",
            StatusTone::Failed => "⚠ ",
        }
    }
}

/// Whether the status line reports a failure: no sound, or an album or artist
/// fetch that failed.
pub fn status_tone(line: &str) -> StatusTone {
    if line.starts_with("no sound") || line.contains(" failed: ") {
        StatusTone::Failed
    } else {
        StatusTone::Info
    }
}

/// The status line under the volume: at most two lines, shortened with "…",
/// the whole line in a tooltip, and in the error colour when it is a problem.
pub fn status_line(ui: &mut egui::Ui, line: &str, width: f32) {
    if line.is_empty() {
        return;
    }
    let colour = match status_tone(line) {
        StatusTone::Failed => theme::ERROR_TEXT,
        StatusTone::Info => TEXT_DIM,
    };
    let mut job = egui::text::LayoutJob::single_section(
        line.to_string(),
        egui::TextFormat {
            font_id: egui::FontId::proportional(theme::SIZE_XSMALL),
            color: colour,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: width,
        max_rows: 2,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    let galley = ui.fonts(|f| f.layout_job(job));
    let resp = ui.add(egui::Label::new(galley));
    resp.on_hover_text(line);
}

/// Whether Space should play or pause: not while a text field is being typed
/// in (it is a space there), not while a control has the focus (Space presses
/// it), and not while a row menu is open.
pub fn space_toggles_play(typing: bool, control_focused: bool, menu_open: bool) -> bool {
    !typing && !control_focused && !menu_open
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::View;

    fn counts() -> NavCounts {
        NavCounts {
            for_you: 21,
            quick_pick: 5,
            queue: 8,
            library: 18,
            playlists: 4,
            about_unseen: true,
        }
    }

    /// Every way into a screen the side bar had stays, in the same order and
    /// under the same name, and the numbers beside them are the same numbers:
    /// the menu was restyled, not reduced.
    #[test]
    fn the_side_bar_menu_keeps_every_entry_its_order_and_its_numbers() {
        let items = nav_items(&counts());
        let got: Vec<(View, String)> = items.iter().map(|i| (i.view, i.text())).collect();
        assert_eq!(
            got,
            vec![
                (View::Discover, "Discover".to_string()),
                (View::Search, "Search".to_string()),
                (View::ForYou, "For you  (21)".to_string()),
                (View::QuickPick, "Quick pick  (5)".to_string()),
                (View::Queue, "Queue  (8)".to_string()),
                (View::Library, "Library  (18)".to_string()),
                (View::Playlists, "Playlists  (4)".to_string()),
                (View::Account, "Qobuz account".to_string()),
                (View::Settings, "Settings".to_string()),
                (View::About, "About this build  ·  new".to_string()),
            ]
        );
        // The count is drawn apart from the name, so it can sit at the row's end.
        assert_eq!(items[2].label, "For you");
        assert_eq!(items[2].badge, Some(Badge::Count(21)));
        assert_eq!(items[9].badge, Some(Badge::New));
        assert_eq!(items[0].badge, None);
        // With nothing new to read, About is plain again.
        let read = NavCounts { about_unseen: false, ..counts() };
        assert_eq!(nav_items(&read)[9].text(), "About this build");
        assert_eq!(nav_items(&read)[9].badge, None);
    }

    /// A menu row is as wide as the side bar and tall enough to hit without
    /// aiming, rather than as wide as its own words.
    #[test]
    fn a_menu_row_is_hit_across_the_whole_side_bar() {
        let ctx = egui::Context::default();
        let mut seen = None;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(232.0, 600.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let width = ui.available_width();
                let item = &nav_items(&counts())[0];
                let resp = nav_item(ui, item, false);
                seen = Some((resp.rect, width));
            });
        });
        let (rect, width) = seen.expect("drawn");
        assert!((rect.width() - width).abs() < 0.5, "{} of {}", rect.width(), width);
        assert!(rect.height() >= NAV_ROW_HEIGHT && NAV_ROW_HEIGHT >= 32.0);
    }

    /// The player bar's three zones — what is playing, the controls with the
    /// seek bar, the volume with the status line — fit side by side at the
    /// narrowest window (900 points wide, 868 inside the bar's margins) without
    /// pushing the volume off the edge, and the controls do not sprawl on a
    /// wide window.
    #[test]
    fn the_player_bar_fits_from_the_narrowest_window_up() {
        for width in [868.0, 1000.0, 1408.0, 2528.0] {
            let l = PlayerLayout::for_width(width);
            let used = l.info + l.controls + l.volume + 2.0 * PLAYER_GAP;
            assert!(used <= width + 0.01, "{width}: {used}");
            assert!(l.info >= PlayerLayout::MIN_INFO, "{width}: info {}", l.info);
            assert!(l.controls >= PlayerLayout::MIN_CONTROLS, "{width}: controls {}", l.controls);
            assert!(l.controls <= PlayerLayout::MAX_CONTROLS, "{width}: controls {}", l.controls);
            assert!(l.volume >= PlayerLayout::MIN_VOLUME, "{width}: volume {}", l.volume);
            // The seek bar in the controls zone keeps a usable length.
            assert!(l.seek_width() >= 160.0, "{width}: seek {}", l.seek_width());
        }
        // Once there is room, the transport sits in the middle of the window,
        // where a music player puts it: the zones either side are equal.
        for width in [1408.0, 2528.0] {
            let l = PlayerLayout::for_width(width);
            assert!((l.info - l.volume).abs() < 0.01, "{width}: {l:?}");
        }
        // And the zones grow steadily with the window, without a jump.
        let mut last = PlayerLayout::for_width(868.0);
        for w in 869..2600 {
            let l = PlayerLayout::for_width(w as f32);
            assert!(l.info >= last.info - 0.01 && l.volume >= last.volume - 0.01, "{w}");
            assert!((l.info - last.info).abs() < 2.0 && (l.volume - last.volume).abs() < 2.0, "{w}");
            last = l;
        }
    }

    /// The arrow keys move the playhead by a fixed step and never past either
    /// end; a track with no known length cannot be moved.
    #[test]
    fn the_seek_bar_steps_within_the_track() {
        assert_eq!(seek_by(60.0, 200, SEEK_STEP_S), 60.0 + SEEK_STEP_S);
        assert_eq!(seek_by(60.0, 200, -SEEK_STEP_S), 60.0 - SEEK_STEP_S);
        assert_eq!(seek_by(2.0, 200, -SEEK_STEP_S), 0.0);
        assert_eq!(seek_by(198.0, 200, SEEK_STEP_S), 200.0);
        assert_eq!(seek_by(0.0, 0, SEEK_STEP_S), 0.0);
        assert_eq!(seek_fraction(50.0, 200), 0.25);
        assert_eq!(seek_fraction(500.0, 200), 1.0);
        assert_eq!(seek_fraction(5.0, 0), 0.0);
    }

    /// One list-header style everywhere: the title in upper case, the count
    /// as a plain number after it (no parentheses), none when there is none.
    #[test]
    fn a_section_header_is_the_title_in_capitals_and_a_plain_count() {
        assert_eq!(
            section_header_words("Saved tracks", Some(18)),
            ("SAVED TRACKS".to_string(), Some("18".to_string()))
        );
        assert_eq!(section_header_words("UPCOMING", Some(0)).1.as_deref(), Some("0"));
        assert_eq!(section_header_words("VERSION", None), ("VERSION".to_string(), None));
        assert_eq!(section_header_words("Releases", Some(1)).0, "RELEASES");
    }

    /// Draw `draw` for three passes with a click at `at` (move, press, let go)
    /// in an 800×400 window; returns what the last pass answered.
    fn click_at<R>(at: Option<egui::Pos2>, mut draw: impl FnMut(&mut egui::Ui) -> R) -> R {
        let ctx = egui::Context::default();
        let mut last = None;
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let passes: Vec<Vec<egui::Event>> = match at {
            Some(p) => vec![vec![], vec![egui::Event::PointerMoved(p)], vec![press(p, true)], vec![press(p, false)]],
            None => vec![vec![]],
        };
        for (n, events) in passes.into_iter().enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 400.0))),
                time: Some(n as f64 / 60.0),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| last = Some(draw(ui)));
            });
        }
        last.unwrap()
    }

    /// The empty state keeps every button its words point to, in order, and
    /// says which one was pressed; it never grows past the list width.
    #[test]
    fn an_empty_state_keeps_its_actions_and_answers_the_one_pressed() {
        let actions = [("Browse Discover", "its shelves"), ("Open Library", "")];
        let draw = |ui: &mut egui::Ui| {
            let out = empty_state(
                ui,
                EmptyLook { title: Some("Nothing here yet."), ..Default::default() },
                "Nothing else is queued up",
                &actions,
                5000.0,
            );
            (out.actions.iter().map(|r| r.rect).collect::<Vec<_>>(), out.pressed())
        };
        let (rects, pressed) = click_at(None, draw);
        assert_eq!(rects.len(), 2, "every action is drawn");
        assert_eq!(pressed, None);
        assert!(rects[0].right() < rects[1].left(), "in the order given");
        assert!(rects[1].right() <= theme::LIST_MAX_W + 20.0);
        let (_, pressed) = click_at(Some(rects[1].center()), draw);
        assert_eq!(pressed, Some(1));
        let (_, pressed) = click_at(Some(rects[0].center()), draw);
        assert_eq!(pressed, Some(0));
        // No actions: nothing to press.
        let none = click_at(None, |ui| {
            empty_state(ui, EmptyLook::default(), "no playlists on the account", &[], 600.0)
                .pressed()
        });
        assert_eq!(none, None);
    }

    /// A failure in an empty state says so in words, not by colour alone.
    #[test]
    fn a_failed_tone_says_so_in_words() {
        assert!(!StatusTone::Failed.prefix().is_empty());
        assert!(StatusTone::Info.prefix().is_empty());
        assert_eq!(StatusTone::Failed.colour(), theme::ERROR_TEXT);
        assert_eq!(StatusTone::Info.colour(), theme::ACCENT_TEXT);
        assert_eq!(StatusTone::default(), StatusTone::Info);
    }

    /// The primary button's white words read on its fill.
    #[test]
    fn the_primary_button_is_readable() {
        assert!(theme::contrast_ratio(egui::Color32::WHITE, ACCENT) >= 4.5);
        assert!(theme::contrast_ratio(egui::Color32::WHITE, lighten(ACCENT, 0.12)) >= 3.0);
    }

    /// A status line that says the sound failed reads as a failure; the rest
    /// is plain news.
    #[test]
    fn a_failure_on_the_status_line_is_told_apart_from_news() {
        assert_eq!(status_tone("no sound — the audio output is gone"), StatusTone::Failed);
        assert_eq!(status_tone("album/get failed: timeout"), StatusTone::Failed);
        assert_eq!(status_tone("artist/get failed: 404"), StatusTone::Failed);
        assert_eq!(status_tone("Added to queue."), StatusTone::Info);
        assert_eq!(status_tone("track finished — Nothing else is queued up"), StatusTone::Info);
        assert_eq!(status_tone(""), StatusTone::Info);
    }

    /// A screen reader turns a slider up and down with AccessKit's Increment
    /// and Decrement actions, as it does an `egui::Slider`; the level bar (the
    /// volume, the seek bar) answers both, one step each.
    #[test]
    fn a_level_bar_takes_a_screen_readers_increment_and_decrement() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
        let frame = |events: Vec<egui::Event>| {
            let mut out = None;
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    out = Some(level_bar(ui, 0.5, 200.0, "Volume", |f| format!("{f}")));
                });
            });
            out.expect("drawn")
        };
        let (resp, none) = frame(Vec::new());
        assert_eq!(none, None);
        let ask = |action| {
            egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                action,
                target: egui::accesskit::NodeId::from(resp.id.value()),
                data: None,
            })
        };
        let (_, up) = frame(vec![ask(egui::accesskit::Action::Increment)]);
        assert_eq!(up, Some(BarInput::Step(1.0)));
        let (_, down) = frame(vec![ask(egui::accesskit::Action::Decrement)]);
        assert_eq!(down, Some(BarInput::Step(-1.0)));
    }

    /// Space plays and pauses from anywhere, except where it already means
    /// something: typing in a text field, pressing a focused button, or an
    /// open row menu.
    #[test]
    fn space_plays_and_pauses_only_when_nothing_else_wants_it() {
        assert!(space_toggles_play(false, false, false));
        assert!(!space_toggles_play(true, false, false), "typing a space");
        assert!(!space_toggles_play(false, true, false), "a focused button");
        assert!(!space_toggles_play(false, false, true), "an open menu");
    }
}
