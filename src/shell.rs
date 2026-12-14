//! The window's frame: the side bar's menu, the player bar's layout and
//! controls, and the small shared pieces they are drawn with (a menu row, a
//! link, the seek bar, the focus ring).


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
/// pointer or the keyboard was on.
pub fn row_button(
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

/// A small caption over a group in the side bar ("YOUR TASTE", "RECENT
/// SEARCHES"): one size and colour for all of them.
pub fn group_caption(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(
        egui::RichText::new(text)
            .size(theme::SIZE_SMALL)
            .color(TEXT_DIM),
    );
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

/// How a status line reads: plain news, or a problem the person should see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusTone {
    News,
    Problem,
}

/// Whether the status line reports a failure: no sound, or an album or artist
/// fetch that failed.
pub fn status_tone(line: &str) -> StatusTone {
    if line.starts_with("no sound") || line.contains(" failed: ") {
        StatusTone::Problem
    } else {
        StatusTone::News
    }
}

/// The status line under the volume: at most two lines, shortened with "…",
/// the whole line in a tooltip, and in the error colour when it is a problem.
pub fn status_line(ui: &mut egui::Ui, line: &str, width: f32) {
    if line.is_empty() {
        return;
    }
    let colour = match status_tone(line) {
        StatusTone::Problem => theme::ERROR_TEXT,
        StatusTone::News => TEXT_DIM,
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

    /// A status line that says the sound failed reads as a failure; the rest
    /// is plain news.
    #[test]
    fn a_failure_on_the_status_line_is_told_apart_from_news() {
        assert_eq!(status_tone("no sound — the audio output is gone"), StatusTone::Problem);
        assert_eq!(status_tone("album/get failed: timeout"), StatusTone::Problem);
        assert_eq!(status_tone("artist/get failed: 404"), StatusTone::Problem);
        assert_eq!(status_tone("Added to queue."), StatusTone::News);
        assert_eq!(status_tone("track finished — Nothing else is queued up"), StatusTone::News);
        assert_eq!(status_tone(""), StatusTone::News);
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
