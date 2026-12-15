use super::*;
use egui::{
    Align, Align2, CursorIcon, FontId, PointerButton, Rect, Sense, Stroke, ViewportCommand as Cmd,
    vec2, viewport::ResizeDirection,
};

const EDGE: f32 = 5.;
const BAR: f32 = 60.;

impl App {
    pub(super) fn titlebar(&mut self, ctx: &egui::Context) {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if !maximized && !self.confirm {
            resize_edges(ctx);
        }
        egui::TopBottomPanel::top("top")
            .exact_height(BAR)
            .frame(panel().inner_margin(egui::Margin::symmetric(10, 8)))
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let l = self.lang;
                    ui.spacing_mut().item_spacing.x = 2.;
                    if caption(ui, Caption::Close, l.t("Закрыть", "Close")) {
                        if self.task.is_some() {
                            self.close_blocked();
                        } else {
                            ctx.send_viewport_cmd(Cmd::Close);
                        }
                    }
                    let (icon, label) = if maximized {
                        (Caption::Restore, l.t("Восстановить", "Restore"))
                    } else {
                        (Caption::Maximize, l.t("Развернуть", "Maximize"))
                    };
                    if caption(ui, icon, label) {
                        ctx.send_viewport_cmd(Cmd::Maximized(!maximized));
                    }
                    if caption(ui, Caption::Minimize, l.t("Свернуть", "Minimize")) {
                        ctx.send_viewport_cmd(Cmd::Minimized(true));
                    }
                    divider(ui);
                    language(ui, &mut self.lang);
                    ui.add_space(16.);
                    ui.spacing_mut().item_spacing.x = 8.;
                    ui.add_enabled_ui(self.task.is_none(), |ui| {
                        let label = l.t("Добавить папку со скинами", "Add skins folder");
                        if ui
                            .add(egui::Button::new(label).min_size(vec2(0., 32.)))
                            .clicked()
                            && let Some(p) = rfd::FileDialog::new().set_title(label).pick_folder()
                        {
                            self.add(vec![p], true, false);
                        }
                        let label = l.t("Добавить скин", "Add skin");
                        let add = egui::Button::new(format!("+  {label}"))
                            .min_size(vec2(0., 32.))
                            .fill(Color32::from_rgb(32, 90, 137));
                        if ui.add(add).clicked()
                            && let Some(p) = rfd::FileDialog::new().set_title(label).pick_folders()
                        {
                            self.add(p, false, false);
                        }
                    });

                    // Only the free part of the header starts a native drag.
                    let mut area = ui.available_rect_before_wrap();
                    area.min.x = EDGE;
                    area.min.y = EDGE;
                    area.max.y = BAR - 1.;
                    let drag = ui.interact(area, ui.id().with("drag"), Sense::click_and_drag());
                    if drag.double_clicked_by(PointerButton::Primary) {
                        ctx.send_viewport_cmd(Cmd::Maximized(!maximized));
                    } else if drag.drag_started_by(PointerButton::Primary) {
                        ctx.send_viewport_cmd(Cmd::StartDrag);
                    }
                    let center = area.left_center() - vec2(0., 2.);
                    self.emblem(ui, center + vec2(25., 0.), 34.);
                    let title = ui.painter().text(
                        center + vec2(50., 0.),
                        Align2::LEFT_CENTER,
                        "WTSAC",
                        FontId::proportional(23.),
                        Color32::WHITE,
                    );
                    if area.width() > 350. {
                        ui.painter().text(
                            title.right_center() + vec2(12., 1.),
                            Align2::LEFT_CENTER,
                            self.lang.t("Скины War Thunder", "War Thunder skins"),
                            FontId::proportional(15.),
                            MUTED,
                        );
                    }
                });
            });
    }
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(24., 24.), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range(),
        Stroke::new(1_f32, Color32::from_rgb(62, 82, 102)),
    );
}

fn language(ui: &mut Ui, current: &mut Lang) {
    egui::Frame::new()
        .corner_radius(6)
        .inner_margin(3)
        .fill(ui.visuals().extreme_bg_color)
        .show(ui, |ui| {
            for (lang, code, name) in [(Lang::En, "EN", "English"), (Lang::Ru, "RU", "Русский")]
            {
                let active = *current == lang;
                let button = egui::Button::new(RichText::new(code).size(13.).color(if active {
                    Color32::WHITE
                } else {
                    MUTED
                }))
                .min_size(vec2(37., 26.))
                .corner_radius(4)
                .fill(if active {
                    Color32::from_rgb(35, 91, 137)
                } else {
                    Color32::TRANSPARENT
                });
                if ui.add(button).on_hover_text(name).clicked() && !active {
                    *current = lang;
                    ui.ctx().request_repaint();
                }
            }
        });
}

#[derive(Clone, Copy)]
enum Caption {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn caption(ui: &mut Ui, icon: Caption, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(42., 36.), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let paint = ui.painter();
    let hover = response.hovered() || response.has_focus();
    if hover {
        let bg = if matches!(icon, Caption::Close) {
            Color32::from_rgb(201, 49, 64)
        } else {
            ui.visuals().widgets.hovered.weak_bg_fill
        };
        paint.rect_filled(rect, 5., bg);
    }
    let c = rect.center();
    let line = Stroke::new(1.35_f32, if hover { Color32::WHITE } else { TEXT });
    let segment = |a, b| paint.line_segment([c + a, c + b], line);
    match icon {
        Caption::Minimize => {
            segment(vec2(-6., 0.), vec2(6., 0.));
        }
        Caption::Maximize => {
            paint.rect_stroke(
                Rect::from_center_size(c, vec2(11., 11.)),
                1.,
                line,
                egui::StrokeKind::Middle,
            );
        }
        Caption::Restore => {
            paint.rect_stroke(
                Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(9., 9.)),
                1.,
                line,
                egui::StrokeKind::Middle,
            );
            paint.add(egui::Shape::line(
                vec![
                    c + vec2(-3., -4.),
                    c + vec2(-3., -6.),
                    c + vec2(6., -6.),
                    c + vec2(6., 3.),
                    c + vec2(4., 3.),
                ],
                line,
            ));
        }
        Caption::Close => {
            segment(vec2(-5.5, -5.5), vec2(5.5, 5.5));
            segment(vec2(-5.5, 5.5), vec2(5.5, -5.5));
        }
    }
    response.on_hover_text(label).clicked()
}

fn edge(rect: Rect, pos: egui::Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    use ResizeDirection::*;
    let x = pos.x - rect.left();
    let y = pos.y - rect.top();
    let w = rect.width();
    let h = rect.height();
    if !rect.contains(pos) || rect.shrink(EDGE).contains(pos) {
        return None;
    }
    let corner = EDGE * 2.;
    Some(
        match (x < corner, x > w - corner, y < corner, y > h - corner) {
            (true, _, true, _) => (NorthWest, CursorIcon::ResizeNwSe),
            (true, _, _, true) => (SouthWest, CursorIcon::ResizeNeSw),
            (_, true, true, _) => (NorthEast, CursorIcon::ResizeNeSw),
            (_, true, _, true) => (SouthEast, CursorIcon::ResizeNwSe),
            (true, _, _, _) => (West, CursorIcon::ResizeHorizontal),
            (_, true, _, _) => (East, CursorIcon::ResizeHorizontal),
            (_, _, true, _) => (North, CursorIcon::ResizeVertical),
            _ => (South, CursorIcon::ResizeVertical),
        },
    )
}

fn resize_edges(ctx: &egui::Context) {
    let (pos, pressed) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed()));
    if let Some((direction, cursor)) = pos.and_then(|p| edge(ctx.screen_rect(), p)) {
        ctx.set_cursor_icon(cursor);
        if pressed {
            ctx.send_viewport_cmd(Cmd::BeginResize(direction));
        }
    }
}
