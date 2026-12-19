//! SolidCraft (Android port): how warm the device is. A small thermometer in the view's bottom
//! right corner, above what else the corner shows; a tap opens a card that says what the app has
//! slowed down to let the device cool. Shown only where the host says how warm the device is
//! ([`SolveApp::device_heat`]); it repaints nothing by itself.

use egui::{Align2, Painter, Pos2, Rect, Sense, Stroke, pos2, vec2};
use solidcraft_ui_text::{format, tr};

use crate::SolveApp;
use crate::ui_kit::{self, Container, NavigationEdge as Edge, NavigationKind as Kind, Surface};

/// How warm the device is, in the steps the app slows down by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeatLevel {
    #[default]
    Normal,
    Warm,
    Hot,
}

impl HeatLevel {
    fn name(self) -> &'static str {
        match self {
            HeatLevel::Normal => tr("heat.normal"),
            HeatLevel::Warm => tr("heat.warm"),
            HeatLevel::Hot => tr("heat.hot"),
        }
    }

    /// The marks beside the thermometer: one to three, so the levels differ without colour.
    fn marks(self) -> u8 {
        match self {
            HeatLevel::Normal => 1,
            HeatLevel::Warm => 2,
            HeatLevel::Hot => 3,
        }
    }
}

/// What the host knows of the device's warmth; it writes this when something changes.
#[derive(Clone, Debug, Default)]
pub struct DeviceHeat {
    pub level: HeatLevel,
    /// The battery's temperature in tenths of a degree Celsius, when the device says: the only one
    /// an Android app may read.
    pub battery_tenths: Option<i32>,
    /// The most frames a second the screen draws at this level.
    pub refresh_hz: u32,
    /// The threads a long computation uses at this level.
    pub threads: usize,
    /// The card is open, and where it was drawn.
    open: bool,
    card: Option<Rect>,
}

impl DeviceHeat {
    /// Close the card (Android's Back); whether it was open.
    pub fn close(&mut self) -> bool {
        self.card = None;
        std::mem::take(&mut self.open)
    }

    /// What the card says under the level.
    fn lines(&self) -> Vec<String> {
        let mut lines = vec![match self.level {
            HeatLevel::Normal => tr("heat.full_speed").to_string(),
            HeatLevel::Warm | HeatLevel::Hot => format("heat.reduced", &[("hz", &self.refresh_hz.to_string()), ("n", &self.threads.to_string())]),
        }];
        if let Some(tenths) = self.battery_tenths {
            // Whole degrees, rounded: the sensor is no finer.
            let degrees = (f64::from(tenths) / 10.0).round();
            lines.push(format("heat.battery", &[("t", &degrees.to_string())]));
        }
        lines
    }
}

/// The button's place: the bottom right of `area`, moved up past each of `taken` in its way.
/// `None` when the column has no room left.
fn place(area: Rect, side: f32, gap: f32, taken: &[Rect]) -> Option<Rect> {
    let mut rect = Rect::from_min_size(area.right_bottom() - vec2(side + gap, side + gap), vec2(side, side));
    // Each pass clears at least one of them.
    for _ in 0..=taken.len() {
        match taken.iter().filter(|r| r.is_positive() && r.expand(gap / 2.0).intersects(rect)).map(|r| r.top()).reduce(f32::min) {
            Some(top) => rect = rect.translate(vec2(0.0, top - gap - rect.bottom())),
            None => return (rect.is_finite() && rect.top() >= area.top() && rect.left() >= area.left()).then_some(rect),
        }
    }
    None
}

/// Draw the button, and its card when open, in the free view above `viewport`'s bottom edge;
/// `taken` is what the corner already shows. Where the button is.
pub(crate) fn show(app: &mut SolveApp, ui: &egui::Ui, viewport: Rect, taken: &[Rect]) -> Option<Rect> {
    if app.device_heat.is_none() || app.home.open {
        return None;
    }
    let t = solidcraft_theme::Tokens::get();
    let size = app.preferences.navigation_bar.size;
    let side = ui_kit::NavigationMetrics::for_size(size).height();
    let area = crate::shell::workspace_content(app, crate::shell::content_rect(app, viewport));
    let mut taken = taken.to_vec();
    taken.extend(crate::shell::covered_rects(app));
    if let Some(layout) = &app.viewport.layout {
        taken.extend([layout.navigation, layout.axis_view]);
    }
    let heat = app.device_heat.as_mut()?;
    let Some(rect) = place(area, side, t.space_8, &taken) else {
        heat.close();
        return None;
    };
    let ctx = ui.ctx();
    let label = std::format!("{}: {}", tr("heat.title"), heat.level.name());
    let response = Container::new(ctx, Surface::Navigation)
        .area(egui::Id::unique("device_heat"))
        .order(egui::Order::Background)
        .movable(false)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(rect.size(), Sense::click());
            ui_kit::navigation_surface(ui, rect, size, false);
            let inner = rect.shrink(ui_kit::NAV_BORDER);
            let (fill, _) = ui_kit::navigation_visual(Kind::Menu, heat.open, response.hovered(), response.is_pointer_button_down_on(), false);
            if let Some(fill) = ui_kit::navigation_fill(&t, fill) {
                ui.painter().rect_filled(inner, ui_kit::NavigationMetrics::for_size(size).button_radius, fill);
            }
            let ink = match heat.level {
                HeatLevel::Normal => t.text_dim,
                HeatLevel::Warm => t.warning,
                HeatLevel::Hot => t.error,
            };
            thermometer(ui.painter(), inner, heat.level, ink);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            ui_kit::navigation_tooltip(&response, rect, Edge::Bottom, &label, None);
            response
        })
        .inner;
    crate::scenario::publish_target("heat:button", rect);
    if response.clicked() {
        heat.open = !heat.open;
        heat.card = None;
    } else if heat.open && closes(ctx, rect, heat.card) {
        heat.close();
    }
    if heat.open {
        let lines = heat.lines();
        let width = t.form_card_width.min(area.width() - t.space_8 * 2.0);
        let card = Container::new(ctx, Surface::Popup)
            .area(egui::Id::unique("device_heat_card"))
            .order(egui::Order::Foreground)
            .movable(false)
            .pivot(Align2::RIGHT_BOTTOM)
            .fixed_pos(rect.right_top() - vec2(0.0, t.space_8))
            .show(ctx, |ui| {
                let frame = Container::popup_frame(ui.style()).inner_margin(t.space_12);
                Container::show_backing(ui, frame, |ui| {
                    ui.set_width(width);
                    ui_kit::text(ui, &label, ui_kit::Text::Heading("heat_title"));
                    for line in &lines {
                        ui_kit::text(ui, line, ui_kit::Text::Note("heat_line"));
                    }
                });
            });
        heat.card = Some(card.response.rect);
        crate::scenario::publish_target("heat:card", card.response.rect);
    }
    Some(rect)
}

/// A press outside the button and the card, or Escape, closes the card.
fn closes(ctx: &egui::Context, button: Rect, card: Option<Rect>) -> bool {
    let outside = |p: Pos2| !button.contains(p) && !card.is_some_and(|c| c.contains(p));
    ctx.input(|i| i.key_pressed(egui::Key::Escape) || (i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(outside)))
}

/// A thermometer filled as far as the level, with one to three marks beside it.
fn thermometer(painter: &Painter, rect: Rect, level: HeatLevel, ink: egui::Color32) {
    let unit = rect.height() / 32.0;
    let at = |x: f32, y: f32| pos2(rect.center().x + x * unit, rect.center().y + y * unit);
    let line = Stroke::new(1.5 * unit.max(0.7), ink);
    let marks = level.marks();
    // The glass: a narrow tube and the bulb under it.
    let tube = Rect::from_min_max(at(-5.0, -10.0), at(0.0, 5.0));
    painter.rect_stroke(tube, 2.5 * unit, line, egui::StrokeKind::Middle);
    painter.circle_filled(at(-2.5, 6.5), 4.5 * unit, ink);
    // What it shows: a third of the tube for each mark.
    let top = 5.0 - 4.2 * f32::from(marks);
    painter.line_segment([at(-2.5, top), at(-2.5, 6.0)], Stroke::new(2.2 * unit, ink));
    for mark in 0..marks {
        let y = 1.5 - 4.5 * f32::from(mark);
        painter.line_segment([at(3.5, y), at(7.5, y)], line);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_thermometer_moves_above_what_the_corner_shows() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0));
        let free = place(area, 36.0, 8.0, &[]).unwrap();
        assert_eq!(free.max, pos2(392.0, 292.0));
        let panel = Rect::from_min_max(pos2(200.0, 240.0), pos2(390.0, 290.0));
        let readout = Rect::from_min_max(pos2(250.0, 180.0), pos2(390.0, 235.0));
        let above = place(area, 36.0, 8.0, &[panel, readout]).unwrap();
        assert!(above.bottom() < readout.top(), "{above:?}");
        assert!(!above.intersects(panel) && !above.intersects(readout));
        assert_eq!(place(area, 36.0, 8.0, &[Rect::from_min_max(pos2(0.0, 10.0), pos2(400.0, 300.0))]), None, "no room: not shown");
    }

    #[test]
    fn the_device_heat_button_says_what_is_slowed_down() {
        let mut h = crate::scenario::Harness::new();
        h.app.home.open = false;
        h.frames(3);
        assert!(crate::scenario::handle_at("heat:button").is_none(), "a host that says nothing of it shows none");
        h.app.device_heat = Some(DeviceHeat { level: HeatLevel::Warm, battery_tenths: Some(384), refresh_hz: 60, threads: 3, ..Default::default() });
        h.frames(3);
        let button = crate::scenario::handle_at("heat:button").expect("the thermometer is in the view");
        let click = |h: &mut crate::scenario::Harness, at: Pos2| {
            let press =
                |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            h.frame_with(vec![egui::Event::PointerMoved(at), press(true)]);
            h.frame_with(vec![press(false)]);
            h.frames(2);
        };
        click(&mut h, button);
        assert!(h.app.device_heat.as_ref().unwrap().open, "a tap opens the card");
        let card = h.app.device_heat.as_ref().unwrap().card.unwrap();
        assert!(card.is_positive() && !card.contains(button));
        let lines = h.app.device_heat.as_ref().unwrap().lines();
        assert!(lines[0].contains("60") && lines[0].contains('3'), "{lines:?}");
        assert!(lines[1].contains("38"), "{lines:?}");
        click(&mut h, button);
        assert!(!h.app.device_heat.as_ref().unwrap().open, "and another closes it");
        click(&mut h, button);
        assert!(h.app.device_heat.as_mut().unwrap().close(), "Back closes it");
        assert!(!h.app.device_heat.as_mut().unwrap().close());
        // At full speed it says so, with no numbers.
        let cool = DeviceHeat::default().lines();
        assert_eq!(cool, [tr("heat.full_speed")]);
    }
}
