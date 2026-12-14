//! The Quick pick dial — the iPod-style picker, on the desktop program.
//!
//! A wheel of the top suggested releases: the sleeves sit round the rim, one is
//! highlighted, the middle of the wheel is a round screen showing the
//! highlighted sleeve with a play button over it. One tap on the middle plays
//! that release; **the button may go down anywhere on the wheel — the middle
//! included — and with it held down, moving through the suggestions makes each
//! one in turn the selected one, shown in the middle** (the person's own words
//! of 2026-11-13: *"finger down in the middle, and with finger down you go to
//! each of the suggestions and they are the 'selected' one, e.g. in the
//! centre"*). The two chevrons step round the ring for anyone who would rather
//! not aim at a sleeve, and shift + scroll does the same.
//!
//! Nothing is waved away by a gesture: the drag-off-the-wheel flick went out on
//! 2026-11-13 (*"the swipe to wave off should be removed, because it's fucking
//! annoying"*), and the same action is now only the **Replace suggestion**
//! button under the wheel.
//!
//! It is the phone copy's own `ui/Dial.kt`, rebuilt for a window: the same five
//! releases, the same places on the ring, the same gesture — because the person
//! asked for the picker on both apps and it had stopped being drawn on one of
//! them. `app/FEATURES.md` lists it, `--feature-check` fails if it goes away,
//! and `MECHANICS.md` §47 says where each number on the wheel comes from.
//!
//! Geometry, as shares of the wheel's own radius, so the wheel scales with the
//! window:
//!
//!   * `DIAL_SLEEVES` — how many releases ride the wheel at once (5);
//!   * `DIAL_SLEEVE_RING` — how far out their centres sit (0.755);
//!   * `DIAL_SLEEVE_SIZE` — how big a sleeve is drawn (0.40);
//!   * `DIAL_SCREEN` — the round screen in the middle (0.575);
//!   * `DIAL_CENTRE_HIT` — a click inside this share of the radius plays the
//!     highlighted release; outside it, the click picks a sleeve (0.60);
//!   * `DIAL_CORNER` — the rounding of a sleeve's corners (0.16).
//!
//! Straight from the phone's dial, numbers and all, so the two copies cannot
//! drift apart without the registry noticing.

use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};

/// How many releases the wheel offers at once. The person asked for the top
/// five on 2026-11-09; the phone keeps the same number as `ALBUM_DIAL_SIZE`.
pub const DIAL_SLEEVES: usize = 5;

/// Where a sleeve's centre sits, as a share of the wheel's radius.
pub const DIAL_SLEEVE_RING: f32 = 0.755;

/// How big a sleeve is drawn, as a share of the wheel's radius (0.4).
pub const DIAL_SLEEVE_SIZE: f32 = 0.4;

/// The round screen in the middle, as a share of the wheel's radius.
pub const DIAL_SCREEN: f32 = 0.575;

/// A click inside this share of the wheel's radius (0.6) plays the
/// highlighted release; outside it, the click picks whichever sleeve it landed
/// on.
pub const DIAL_CENTRE_HIT: f32 = 0.6;

/// The rounding of a sleeve's corners, as a share of the sleeve's side.
pub const DIAL_CORNER: f32 = 0.16;

/// How far out from the middle a held-down pointer selects a sleeve, as a share
/// of the wheel's radius (0.30). Inside this the pointer is over the round
/// screen, not the ring, so the selection stays where it is — the middle is the
/// one thing you *tap*. The button may still go **down** there: that is the
/// start of the gesture the person asked for, and the moving does the picking.
pub const DIAL_SCRUB_MIN: f32 = 0.30;

/// Whether a point this far from the middle picks a sleeve: out past the round
/// screen. There is no outer edge any more — the wheel used to stop picking past
/// its rim because letting go out there waved the sleeve away, and that gesture
/// is gone (2026-11-13) — so a pointer that has travelled out past the rim keeps
/// bringing the sleeve it is over to the middle, exactly as a wheel should.
pub fn on_the_ring(distance: f32, radius: f32) -> bool {
    distance >= radius * DIAL_SCRUB_MIN
}

/// What a click at `offset` from the middle lands on: the middle (play)
/// inside `DIAL_CENTRE_HIT` of the radius, otherwise the sleeve on that angle.
/// The click and the hover feedback that announces it both ask this, so what
/// the wheel lights up under the pointer is what a click there does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Middle,
    Sleeve(usize),
}

pub fn click_target(offset: Vec2, radius: f32, count: usize) -> Target {
    if offset.length() <= radius * DIAL_CENTRE_HIT {
        Target::Middle
    } else {
        Target::Sleeve(index_at(offset, count))
    }
}

/// The size of the hint under the wheel, in points: the screens' caption size,
/// not fine print.
pub const HINT_SIZE: f32 = 11.5;

/// The colour of the "stretch:" reason under the wheel: the soft accent, lifted
/// towards the text colour just enough to read at AA on the wheel's lightest
/// surface — still blue, because the blue is what marks a stretch.
fn stretch_text(look: Look) -> Color32 {
    crate::theme::legible_on(look.accent_soft, look.text, look.surface)
}

/// The colour of the hint under the wheel: the dim text colour at full
/// strength.
fn hint_text(look: Look) -> Color32 {
    look.text_dim
}

/// The colours the wheel draws in, handed in by the screen so the dial uses the
/// same tokens as everything around it rather than a second palette.
#[derive(Clone, Copy)]
pub struct Look {
    pub background: Color32,
    pub panel: Color32,
    pub surface: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub text: Color32,
    pub text_dim: Color32,
}

/// One release on the wheel, in the words the wheel needs. Everything is owned:
/// the dial is drawn from a snapshot, so nothing on the screen can change
/// underneath it while a frame is being painted.
#[derive(Clone, Debug)]
pub struct DialItem {
    /// The catalogue's own id for the release — what a play or an open returns.
    pub key: usize,
    pub title: String,
    pub artist: String,
    /// Year · genre · size, one short line.
    pub meta: String,
    /// Why this release fits you, in one sentence.
    pub why: String,
    /// True when the release is a deliberate stretch outside your taste.
    pub stretch: bool,
    /// The seed for the drawn stand-in cover, used while a real one arrives.
    pub seed: usize,
    /// The remote cover's address, or nothing when Qobuz gave none.
    pub cover: Option<String>,
}

/// What the person did with the wheel this frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DialAction {
    /// Nothing.
    None,
    /// Play the whole release with this key.
    Play(usize),
    /// Open the release's page.
    Open(usize),
    /// Replace this suggestion: it never comes back on the wheel, its artist and
    /// genre fall with it, and another suggestion takes its place. Raised by the
    /// **Replace suggestion** button under the wheel and by nothing else — the
    /// drag-off-the-wheel gesture that used to raise it was removed on
    /// 2026-11-13 at the person's own request.
    ReplaceSuggestion(usize),
}

/// The wheel's own small state: which sleeve is the selected one, the one the
/// round screen in the middle is showing. Kept by the screen so the highlight
/// survives a redraw, and clamped to the releases on offer so a shrinking shelf
/// cannot leave it pointing at nothing.
///
/// There is nothing else to remember: the gesture reads the pointer's own
/// position while the button is held (the wheel needs no memory of where it went
/// down, because letting go no longer throws anything away) and egui itself
/// tells a tap from a drag.
#[derive(Clone, Copy, Debug, Default)]
pub struct QuickPick {
    pub selected: usize,
}

impl QuickPick {
    /// The highlighted index, inside `count`.
    pub fn chosen(&self, count: usize) -> usize {
        if count == 0 {
            0
        } else {
            self.selected.min(count - 1)
        }
    }

    /// Step the highlight by `by` places, round the ring.
    pub fn step(&mut self, by: isize, count: usize) {
        if count == 0 {
            self.selected = 0;
            return;
        }
        let n = count as isize;
        self.selected = (((self.chosen(count) as isize + by) % n + n) % n) as usize;
    }
}

/// The wheel. `side` is how wide it is drawn; `cover` answers with a ready
/// texture for an item (the same cover cache the cards use), and `None` draws
/// the stand-in. Returns what the person asked for, if anything.
pub fn quick_pick(
    ui: &mut egui::Ui,
    state: &mut QuickPick,
    items: &[DialItem],
    side: f32,
    look: Look,
    cover: &dyn Fn(&DialItem) -> Option<egui::TextureHandle>,
) -> DialAction {
    if items.is_empty() {
        return DialAction::None;
    }
    // The wheel carries at most DIAL_SLEEVES releases: five is the picker, not
    // a list — anything more and it is a shelf again.
    let count = items.len().min(DIAL_SLEEVES);
    let shown = &items[..count];
    let chosen = state.chosen(count);

    let mut action = DialAction::None;

    // Everything is drawn inside a column exactly as wide as the wheel, so the
    // title, the buttons and the stepper sit under the sleeve they describe
    // rather than under some other part of the window.
    ui.allocate_ui_with_layout(
        Vec2::new(side, 0.0),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            // ---- the wheel ----
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
            let radius = side / 2.0;
            let centre = rect.center();
            let painter = ui.painter_at(rect);

            // The disc, with a lit rim and a soft shadow inside it: the body of
            // the wheel.
            painter.circle_filled(centre, radius * 0.995, look.surface);
            painter.circle_stroke(
                centre,
                radius * 0.90,
                Stroke::new(radius * 0.12, look.background.gamma_multiply(0.55)),
            );
            painter.circle_stroke(centre, radius * 0.995, Stroke::new(1.5_f32, look.line));

            let ring = radius * DIAL_SLEEVE_RING;
            let sleeve = radius * DIAL_SLEEVE_SIZE;

            // What a click would do where the pointer rests, lit before the
            // click: the sleeve it would pick gets a faint ring, the middle a
            // brighter play disc. Not while the button is held — then the
            // selection itself follows the pointer.
            let hover = if resp.hovered() && !resp.dragged() {
                resp.hover_pos().map(|p| click_target(p - centre, radius, count))
            } else {
                None
            };

            for (i, item) in shown.iter().enumerate() {
                let angle = -std::f32::consts::FRAC_PI_2
                    + i as f32 * (std::f32::consts::TAU / count as f32);
                let pos = centre + Vec2::new(angle.cos() * ring, angle.sin() * ring);
                let lit = hover == Some(Target::Sleeve(i)) && i != chosen;
                draw_sleeve(ui, &painter, pos, sleeve, item, look, cover(item), i == chosen, lit);
            }

            // ---- the round screen in the middle ----
            let screen = radius * DIAL_SCREEN;
            painter.circle_filled(centre, screen * 1.10, look.panel);
            if let Some(texture) = cover(&shown[state.chosen(count)]) {
                // A round screen: the sleeve drawn into a square whose corner
                // rounding is half its side, which is a circle.
                egui::Image::from_texture(&texture)
                    .rounding(egui::Rounding::same(screen))
                    .paint_at(ui, Rect::from_center_size(centre, Vec2::splat(screen * 2.0)));
                painter.circle_filled(centre, screen, Color32::from_black_alpha(107));
            } else {
                painter.circle_filled(centre, screen, look.surface);
            }
            painter.circle_stroke(
                centre,
                screen,
                Stroke::new(1.5_f32, look.accent.gamma_multiply(0.55)),
            );

            // The play triangle, white, in the middle of the screen — on a
            // soft disc that brightens when the pointer is over the middle, so
            // the one place that plays looks like a button.
            let t = radius * 0.115;
            painter.circle_filled(
                centre,
                t * 1.9,
                Color32::from_black_alpha(if hover == Some(Target::Middle) { 40 } else { 70 }),
            );
            if hover == Some(Target::Middle) {
                painter.circle_stroke(centre, t * 1.9, Stroke::new(2.0_f32, look.accent));
            }
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(centre.x - t * 0.75, centre.y - t),
                    Pos2::new(centre.x + t * 0.95, centre.y),
                    Pos2::new(centre.x - t * 0.75, centre.y + t),
                ],
                Color32::WHITE,
                Stroke::NONE,
            ));

            // ---- what a click and a scroll mean ----
            if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    match click_target(pos - centre, radius, count) {
                        // The middle plays: one gesture from the wheel to music.
                        Target::Middle => action = DialAction::Play(shown[chosen].key),
                        Target::Sleeve(i) => state.selected = i,
                    }
                }
            }
            if resp.hovered() {
                // The click-wheel gesture, for a mouse: shift + scroll over the
                // wheel steps round the ring. Plain scrolling belongs to the page
                // the wheel sits on, so it is not stolen from it.
                let (scroll, shift) = ui.input(|i| (i.raw_scroll_delta.y, i.modifiers.shift));
                if shift {
                    if scroll > 1.0 {
                        state.step(-1, count);
                    } else if scroll < -1.0 {
                        state.step(1, count);
                    }
                }
            }

            // ---- the button held down: the wheel is a wheel ----
            // The person's own words, 2026-11-13: *"finger down in the middle, and
            // with finger down you go to each of the suggestions and they are the
            // 'selected' one, e.g. in the centre"*. So the button may go down
            // **anywhere** on the wheel — the middle included, which is where a
            // thumb naturally lands — and while it is held, moving through the
            // suggestions brings each one in turn to the middle as the selected
            // one. Nothing has to be aimed at and nothing has to be tapped: the
            // sleeve the pointer is over is the one the middle shows.
            //
            // Letting go means nothing at all now: the drag-off-the-wheel flick
            // that used to be the wave-off is gone (2026-11-13, *"the swipe to
            // wave off should be removed"*), and a press that never moved is a
            // plain click, which the middle answers above. Replacing a suggestion
            // is the button under the wheel.
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let offset = pos - centre;
                    if on_the_ring(offset.length(), radius) {
                        state.selected = index_at(offset, count);
                    }
                }
            }

            // The pointer over the wheel says it can be pressed, and a pause
            // names what a press there does.
            if let Some(target) = hover {
                let text = match target {
                    Target::Middle => format!("Play {}", shown[chosen].title),
                    Target::Sleeve(i) => format!("Bring {} to the middle", shown[i].title),
                };
                resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(text);
            }

            // ---- the words under the wheel ----
            let item = &shown[state.chosen(count)];
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(&item.title)
                    .size(19.0)
                    .strong()
                    .color(look.text),
            );
            ui.label(egui::RichText::new(&item.artist).size(13.0).color(look.text_dim));
            ui.label(egui::RichText::new(&item.meta).size(12.0).color(look.text_dim));
            if !item.why.is_empty() {
                ui.label(
                    egui::RichText::new(if item.stretch {
                        format!("stretch: {}", item.why)
                    } else {
                        item.why.clone()
                    })
                    .size(12.0)
                    .color(if item.stretch { stretch_text(look) } else { look.text_dim }),
                );
            }
            ui.add_space(10.0);
            // The three actions, at a height a pointer can hit; Play album is
            // the one the wheel exists for, so it is the filled one.
            let action_h = Vec2::new(0.0, 26.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Play album").color(Color32::WHITE),
                        )
                        .fill(look.accent)
                        .small()
                        .min_size(action_h),
                    )
                    .on_hover_text("Queue the whole release and start it.")
                    .clicked()
                {
                    action = DialAction::Play(item.key);
                }
                if ui
                    .add(egui::Button::new("Open album").small().min_size(action_h))
                    .on_hover_text("The release's own page.")
                    .clicked()
                {
                    action = DialAction::Open(item.key);
                }
                if ui
                    .add(egui::Button::new("Replace suggestion").small().min_size(action_h))
                    .on_hover_text(
                        "Ask for another record in this one's place. This one never comes \
                         back on the wheel, and its artist and genre drop with it.",
                    )
                    .clicked()
                {
                    action = DialAction::ReplaceSuggestion(item.key);
                }
            });
            ui.add_space(8.0);
            let chevron = Vec2::new(32.0, 26.0);
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new("\u{2039}").min_size(chevron))
                    .on_hover_text("The release before this one on the wheel.")
                    .clicked()
                {
                    state.step(-1, count);
                }
                ui.label(
                    egui::RichText::new(format!("{} of {count}", state.chosen(count) + 1))
                        .size(12.0)
                        .color(look.text_dim),
                );
                if ui
                    .add(egui::Button::new("\u{203a}").min_size(chevron))
                    .on_hover_text("The release after this one on the wheel.")
                    .clicked()
                {
                    state.step(1, count);
                }
            });
            ui.label(
                egui::RichText::new(
                    "press the button anywhere on the wheel — the middle too — and move to bring each suggestion to the middle \u{b7} tap the middle to play it \u{b7} Replace suggestion asks for another \u{b7} shift + scroll or the chevrons to step round",
                )
                .size(HINT_SIZE)
                .color(hint_text(look)),
            );
        },
    );

    action
}

/// One sleeve on the wheel: its soft shadow, its cover (or the drawn stand-in),
/// and the accent ring when it is the one the middle is showing.
fn draw_sleeve(
    ui: &egui::Ui,
    painter: &egui::Painter,
    pos: Pos2,
    side: f32,
    item: &DialItem,
    look: Look,
    texture: Option<egui::TextureHandle>,
    selected: bool,
    // The pointer rests on this sleeve: a click would bring it to the middle.
    lit: bool,
) {
    let rounding = egui::Rounding::same(side * DIAL_CORNER);
    let srect = Rect::from_center_size(pos, Vec2::splat(side));

    // A soft shadow under every sleeve, so the ring reads as objects on a wheel
    // rather than flat squares.
    painter.rect_filled(
        srect.translate(Vec2::new(0.0, 2.0)).expand(1.5),
        rounding,
        Color32::from_black_alpha(90),
    );

    if selected {
        painter.circle_filled(pos, side * 0.5 + 10.0, look.accent.gamma_multiply(0.22));
    }

    match texture {
        Some(texture) => {
            egui::Image::from_texture(&texture)
                .rounding(rounding)
                .paint_at(ui, srect);
        }
        None => {
            // The drawn stand-in, the same hue-by-title rule the rows and the
            // phone's wheel use.
            painter.rect_filled(srect, rounding, placeholder(item));
        }
    }

    if selected {
        painter.rect_stroke(srect, rounding, Stroke::new(2.5_f32, look.accent));
    } else if lit {
        painter.rect_stroke(srect, rounding, Stroke::new(1.5_f32, look.text_dim));
    }
}

/// Which sleeve a point on the wheel belongs to. The sleeves sit at
/// −90° + i·(360/n), so the inverse is a plain angle division — the same rule
/// the phone's dial uses.
fn index_at(offset: Vec2, count: usize) -> usize {
    let deg = offset.y.atan2(offset.x).to_degrees();
    let step = 360.0 / count as f32;
    let mut i = ((deg + 90.0) / step).round() as isize;
    let n = count as isize;
    i = ((i % n) + n) % n;
    i as usize
}

/// The drawn stand-in for a sleeve whose cover has not arrived: a colour off the
/// release's own id, so the wheel is not five grey squares while the network
/// catches up — and the same colour rule the shelf's cards use (`app::seed_colors`,
/// the same mixer and the same 2654435761, so a sleeve and the card for the same
/// release agree). The phone's wheel does the same thing with a hue off the title.
fn placeholder(item: &DialItem) -> Color32 {
    let hash = hash_u64(item.seed as u64 * 2_654_435_761);
    hue_color((hash % 360) as f32, 0.55, 0.62)
}

/// The mixer `app::seed_colors` hashes with, so the two agree on a colour.
fn hash_u64(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^= x >> 33;
    x
}

/// A colour from a hue, saturation and value, in egui's own terms.
fn hue_color(h: f32, s: f32, v: f32) -> Color32 {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    Color32::from_rgb(
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The five numbers the wheel is drawn from are the phone's numbers, written
    /// once. A pass that changes one of them has to change the sheet with it.
    #[test]
    fn the_wheel_keeps_the_geometry_the_phone_uses() {
        assert_eq!(DIAL_SLEEVES, 5);
        assert!((DIAL_SLEEVE_RING - 0.755).abs() < f32::EPSILON);
        assert!((DIAL_SLEEVE_SIZE - 0.4).abs() < f32::EPSILON);
        assert!((DIAL_SCREEN - 0.575).abs() < f32::EPSILON);
        assert!((DIAL_CENTRE_HIT - 0.6).abs() < f32::EPSILON);
        assert!((DIAL_CORNER - 0.16).abs() < f32::EPSILON);
        // the held button picks a sleeve from this share of the radius outwards
        assert!((DIAL_SCRUB_MIN - 0.30).abs() < f32::EPSILON);
    }

    /// A held button picks from the screen's edge outwards and has no outer edge:
    /// inside that share the pointer is over the round screen and the selection
    /// stays where it is, and a pointer that has travelled past the rim keeps
    /// bringing the sleeve it is over to the middle (the wheel used to stop
    /// picking out there, because letting go out there threw the sleeve away).
    #[test]
    fn the_held_button_picks_from_the_screen_outwards() {
        let radius = 200.0f32;
        assert!(!on_the_ring(0.0, radius), "the middle picked something up");
        assert!(!on_the_ring(radius * 0.29, radius));
        assert!(on_the_ring(radius * 0.30, radius));
        assert!(on_the_ring(radius * 0.755, radius), "a sleeve's own place is on the ring");
        assert!(on_the_ring(radius * 1.05, radius));
        assert!(on_the_ring(radius * 2.0, radius), "there is no outer edge any more");
    }

    /// The wheel remembers nothing but which sleeve the middle is showing: the
    /// gesture that used to carry a sleeve off the wheel is gone, so this
    /// exhaustive struct literal is also the pin that says so — re-adding a drag
    /// field is a deliberate act, not a quiet one.
    #[test]
    fn the_wheel_keeps_no_gesture_that_throws_a_sleeve_away() {
        let state = QuickPick { selected: 2 };
        assert_eq!(state.chosen(5), 2);
    }

    /// The gesture the person asked for: with the button held down, going to a
    /// sleeve makes it the selected one — wherever along its own spoke the
    /// pointer is, one step out from the middle included. That is what makes
    /// "finger down in the middle, and with finger down you go to each of the
    /// suggestions" work: the same sleeve answers at every distance past the
    /// screen, so travelling outward reaches it.
    #[test]
    fn a_held_button_moving_over_a_sleeve_makes_it_the_selected_one() {
        let radius = 200.0f32;
        for n in [3usize, 5] {
            for i in 0..n {
                let angle = -std::f32::consts::FRAC_PI_2
                    + i as f32 * (std::f32::consts::TAU / n as f32);
                let spoke = Vec2::new(angle.cos(), angle.sin());
                // on the sleeve's own place, and just past the screen on a way
                // out from the middle
                for share in [DIAL_SLEEVE_RING, DIAL_SCRUB_MIN + 0.001, 1.4] {
                    let at = spoke * (radius * share);
                    assert!(on_the_ring(at.length(), radius), "n = {n}, sleeve {i}");
                    assert_eq!(index_at(at, n), i, "n = {n}, sleeve {i}, share {share}");
                }
                // right in the middle nothing is picked: that is the tap area
                let centre = Vec2::new(0.0, 0.0);
                assert!(!on_the_ring(centre.length(), radius));
            }
        }
    }

    /// The middle of the wheel and the ring cannot be confused: the round screen
    /// is inside the place a held button starts picking, that place is inside the
    /// middle's own tap area, and the middle's tap area is inside the sleeves'
    /// ring. The person's gesture puts the button down on the middle (which is
    /// inside the tap area, and inside the no-picking zone) and then travels out
    /// through the ring.
    #[test]
    fn the_middle_is_where_the_button_goes_down_and_the_ring_is_outside_it() {
        assert!(DIAL_SCRUB_MIN < DIAL_CENTRE_HIT, "the picking ring starts inside the tap area");
        assert!(DIAL_CENTRE_HIT < DIAL_SLEEVE_RING, "the tap area swallows the sleeves");
        assert!(DIAL_SCREEN < DIAL_SLEEVE_RING, "a sleeve sits on the round screen");
    }

    /// A point on a sleeve's own angle picks that sleeve: the inverse of the
    /// placement, checked on both of the wheel's halves.
    #[test]
    fn a_point_on_a_sleeve_picks_that_sleeve() {
        for n in [3usize, 5, 8] {
            for i in 0..n {
                let angle = -std::f32::consts::FRAC_PI_2
                    + i as f32 * (std::f32::consts::TAU / n as f32);
                let offset = Vec2::new(angle.cos() * 100.0, angle.sin() * 100.0);
                assert_eq!(index_at(offset, n), i, "n = {n}, sleeve {i}");
            }
        }
    }

    /// What a click lands on is one rule, shared by the click itself and by the
    /// hover feedback that says beforehand what the click will do: inside
    /// `DIAL_CENTRE_HIT` of the radius it is the middle (play), anywhere else
    /// on the wheel it is the sleeve on that angle.
    #[test]
    fn a_click_is_the_middle_inside_the_tap_area_and_a_sleeve_outside_it() {
        let radius = 200.0f32;
        assert_eq!(click_target(Vec2::ZERO, radius, 5), Target::Middle);
        assert_eq!(
            click_target(Vec2::new(radius * DIAL_CENTRE_HIT, 0.0), radius, 5),
            Target::Middle,
            "the tap area's own edge still plays"
        );
        for i in 0..5usize {
            let angle = -std::f32::consts::FRAC_PI_2
                + i as f32 * (std::f32::consts::TAU / 5.0);
            let at = Vec2::new(angle.cos(), angle.sin()) * (radius * DIAL_SLEEVE_RING);
            assert_eq!(click_target(at, radius, 5), Target::Sleeve(i), "sleeve {i}");
        }
    }

    /// The "stretch:" reason under the wheel is small text, so it has to reach
    /// WCAG AA (4.5:1) on the panels the wheel sits on — the soft accent alone
    /// reaches only about 3.7:1 there. Whatever the wheel draws it in stays a
    /// blue, not a grey: the colour is what says "stretch".
    #[test]
    fn the_stretch_reason_is_readable_on_the_wheel_panel() {
        let look = test_look();
        let c = stretch_text(look);
        for bg in [look.background, look.panel, look.surface] {
            let ratio = crate::theme::contrast_ratio(c, bg);
            assert!(ratio >= 4.5, "stretch text at {ratio:.2}:1 on {bg:?}");
        }
        let [r, _, b, _] = c.to_array();
        assert!(b > r + 60, "the stretch colour lost its blue: {c:?}");
    }

    /// The hint under the wheel is drawn at full dim-text strength: faded to
    /// 70% it would be under AA on the wheel's panel.
    #[test]
    fn the_hint_under_the_wheel_is_readable() {
        let look = test_look();
        for bg in [look.background, look.panel] {
            let ratio = crate::theme::contrast_ratio(hint_text(look), bg);
            assert!(ratio >= 4.5, "hint at {ratio:.2}:1");
        }
        assert!(HINT_SIZE >= 11.5, "the hint is still fine print: {HINT_SIZE}");
    }

    fn test_look() -> Look {
        Look {
            background: crate::app::BG,
            panel: crate::app::PANEL,
            surface: crate::app::PANEL_HI,
            line: crate::app::LINE,
            accent: crate::app::ACCENT,
            accent_soft: crate::app::ACCENT_DIM,
            text: crate::app::TEXT,
            text_dim: crate::app::TEXT_DIM,
        }
    }

    /// Stepping wraps round the ring in both directions — the wheel has no ends.
    #[test]
    fn stepping_wraps_round_the_ring() {
        let mut state = QuickPick::default();
        state.step(-1, 5);
        assert_eq!(state.selected, 4);
        state.step(1, 5);
        assert_eq!(state.selected, 0);
        state.step(2, 5);
        assert_eq!(state.selected, 2);
    }

    /// A shelf that shrinks cannot leave the highlight pointing past its end.
    #[test]
    fn the_highlight_stays_inside_the_shelf() {
        let mut state = QuickPick::default();
        state.selected = 4;
        assert_eq!(state.chosen(2), 1);
        assert_eq!(state.chosen(0), 0);
    }

    /// The stand-in sleeve is a colour, not black, and two releases get two
    /// different ones — the wheel never draws five identical squares.
    #[test]
    fn the_stand_in_cover_varies_with_the_release() {
        let item = |seed: usize| DialItem {
            key: 0,
            title: String::new(),
            artist: String::new(),
            meta: String::new(),
            why: String::new(),
            stretch: false,
            seed,
            cover: None,
        };
        let a = placeholder(&item(seed_of_qobuz_id("a7y1n2m3")));
        let b = placeholder(&item(seed_of_qobuz_id("z2k4p9q1")));
        assert_ne!(a.to_array(), b.to_array());
        for c in a.to_array().iter().chain(b.to_array().iter()) {
            assert!(*c > 0, "a placeholder channel came out black");
        }
    }

    /// The seed `app::seed_of` gives a release: FNV-1a over its Qobuz id, cut to
    /// the low 31 bits — the same rule the shelf's cards are coloured from.
    fn seed_of_qobuz_id(id: &str) -> usize {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in id.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        (h & 0x7fff_ffff) as usize
    }
}
