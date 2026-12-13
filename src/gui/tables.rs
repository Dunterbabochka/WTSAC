use super::*;
use egui_extras::{Column, TableBuilder};

pub(super) fn mib(n: u64) -> String {
    format!("{:.1} МиБ", n as f64 / 1048576.)
}

fn head(row: &mut egui_extras::TableRow<'_, '_>, labels: &[&str]) {
    for label in labels {
        row.col(|ui| {
            ui.label(RichText::new(*label).color(MUTED).size(12.));
        });
    }
}
fn cell(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    let text = text.into();
    ui.add(egui::Label::new(RichText::new(&text).color(color).size(13.)).truncate())
        .on_hover_text(text);
}
impl App {
    pub(super) fn tables(&mut self, ui: &mut Ui) {
        let busy = self.task.is_some();
        ui.horizontal(|ui| {
            ui.heading(format!("Скины  ·  {}", self.items.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(!busy && !self.items.is_empty(), |ui| {
                    if ui.button("Убрать из списка").clicked() {
                        self.items.remove(self.current);
                        self.current = self.current.min(self.items.len().saturating_sub(1));
                    }
                    let all = self.items.iter().all(|i| i.checked);
                    if ui
                        .button(if all {
                            "Снять выбор"
                        } else {
                            "Выбрать все"
                        })
                        .clicked()
                    {
                        for item in &mut self.items {
                            item.checked = !all;
                        }
                    }
                });
            });
        });
        ui.separator();
        if self.items.is_empty() {
            let rect = ui.available_rect_before_wrap().shrink(8.);
            ui.painter()
                .rect_filled(rect, 12., Color32::from_rgb(25, 36, 49));
            ui.painter().rect_stroke(
                rect,
                12.,
                egui::Stroke::new(1_f32, Color32::from_rgb(53, 82, 107)),
                egui::StrokeKind::Inside,
            );
            let center = rect.center();
            emblem(ui, center - egui::vec2(0., 54.), 25.);
            for (y, text, size, color) in [
                (0., "Перетащите папки скинов в окно", 20., TEXT),
                (
                    32.,
                    "Можно добавить один скин или общую папку UserSkins",
                    14.,
                    MUTED,
                ),
                (60., "DXT1   /   DXT5   /   RGBA8", 12., BLUE),
            ] {
                ui.painter().text(
                    center + egui::vec2(0., y),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(size),
                    color,
                );
            }
            return;
        }
        let height = (ui.available_height() * 0.32)
            .clamp(70., 220.)
            .min(34. * self.items.len() as f32 + 6.);
        TableBuilder::new(ui)
            .id_salt("skins")
            .striped(true)
            .sense(egui::Sense::click())
            .max_scroll_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(24.))
            .column(Column::initial(202.).resizable(true).clip(true))
            .column(Column::exact(42.))
            .column(Column::exact(92.))
            .column(Column::remainder().clip(true))
            .header(24., |mut row| {
                head(&mut row, &["", "Скин", "DDS", "VRAM", "Папка"])
            })
            .body(|body| {
                body.rows(28., self.items.len(), |mut row| {
                    let index = row.index();
                    let item = &mut self.items[index];
                    row.set_selected(index == self.current);
                    row.col(|ui| {
                        if ui
                            .add_enabled(!busy, egui::Checkbox::without_text(&mut item.checked))
                            .changed()
                        {
                            self.current = index;
                        }
                    });
                    let skin = &item.skin;
                    row.col(|ui| cell(ui, tree::name(&skin.root), TEXT));
                    row.col(|ui| cell(ui, skin.textures.len().to_string(), TEXT));
                    let vram = skin
                        .textures
                        .iter()
                        .filter_map(|t| t.spec.as_ref().ok())
                        .map(|s| s.bytes())
                        .sum();
                    row.col(|ui| cell(ui, mib(vram), TEXT));
                    row.col(|ui| cell(ui, tree::display(&skin.root), MUTED));
                    if row.response().clicked() {
                        self.current = index;
                    }
                })
            });
        ui.add_space(12.);
        let skin = &self.items[self.current].skin;
        ui.horizontal(|ui| {
            ui.heading("Текстуры");
            ui.add(egui::Label::new(RichText::new(tree::name(&skin.root)).color(MUTED)).truncate());
        });
        ui.separator();
        let height = (ui.available_height() - 44.).max(60.);
        egui::ScrollArea::horizontal()
            .id_salt("texture_scroll")
            .show(ui, |ui| {
                ui.set_min_width(900.);
                ui.spacing_mut().item_spacing.x = 6.;
                TableBuilder::new(ui)
                    .id_salt(("dds", &skin.root))
                    .striped(true)
                    .max_scroll_height(height)
                    .min_scrolled_height(height)
                    .auto_shrink([false, false])
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .column(Column::remainder().at_least(142.).clip(true))
                    .column(Column::exact(84.))
                    .column(Column::exact(81.))
                    .columns(Column::exact(80.), 2)
                    .column(Column::exact(84.))
                    .column(Column::exact(81.))
                    .column(Column::exact(80.))
                    .column(Column::exact(104.))
                    .header(24., |mut row| {
                        head(
                            &mut row,
                            &[
                                "DDS-файл",
                                "Исходное",
                                "Формат",
                                "На диске",
                                "VRAM",
                                "После",
                                "Формат",
                                "VRAM",
                                "Действие",
                            ],
                        )
                    })
                    .body(|body| {
                        body.rows(25., skin.textures.len(), |mut row| {
                            let t = &skin.textures[row.index()];
                            let (fields, hint, accent) = match &t.spec {
                                Ok(src) => {
                                    let dst = src.plan(self.settings);
                                    let action = if dst != *src {
                                        "Обработать"
                                    } else {
                                        "Копировать"
                                    };
                                    (
                                        [
                                            t.path.display().to_string(),
                                            src.size(),
                                            src.fmt.label().into(),
                                            mib(t.len),
                                            mib(src.bytes()),
                                            dst.size(),
                                            dst.fmt.label().into(),
                                            mib(dst.bytes()),
                                            action.into(),
                                        ],
                                        format!(
                                            "{}\nMipmap до: {}   После: {}",
                                            t.path.display(),
                                            src.levels,
                                            dst.levels
                                        ),
                                        if dst != *src { BLUE } else { MUTED },
                                    )
                                }
                                Err(e) => (
                                    [
                                        t.path.display().to_string(),
                                        "—".into(),
                                        "—".into(),
                                        mib(t.len),
                                        "—".into(),
                                        "—".into(),
                                        "—".into(),
                                        "—".into(),
                                        "Без правки".into(),
                                    ],
                                    e.clone(),
                                    WARN,
                                ),
                            };
                            for (i, value) in fields.into_iter().enumerate() {
                                row.col(|ui| {
                                    cell(
                                        ui,
                                        value,
                                        if i >= 5 || accent == WARN {
                                            accent
                                        } else {
                                            TEXT
                                        },
                                    )
                                });
                            }
                            row.response().on_hover_text(hint);
                        })
                    });
            });
    }
}
