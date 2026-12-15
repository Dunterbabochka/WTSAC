mod tables;
mod titlebar;
use crate::{
    backup::Backup,
    dds::Settings,
    engine::{self, Event, Mode},
    i18n::{Lang, Text},
    pixels,
    tree::{self, Skin},
};
use eframe::egui::{self, Color32, RichText, Ui};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const TEXT: Color32 = Color32::from_rgb(227, 235, 245);
const MUTED: Color32 = Color32::from_rgb(151, 172, 194);
const BLUE: Color32 = Color32::from_rgb(104, 194, 255);
const WARN: Color32 = Color32::from_rgb(255, 191, 114);

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/wtsac.png")).expect("WTSAC icon")
}

struct Item {
    skin: Skin,
    checked: bool,
}

enum Message {
    Event(Event),
    End(anyhow::Result<()>),
}
struct Task {
    cancel: Arc<AtomicBool>,
    messages: mpsc::Receiver<Message>,
    roots: Vec<PathBuf>,
    fractions: Vec<f32>,
    start: Instant,
    errors: usize,
}

pub struct App {
    logo: std::cell::OnceCell<egui::TextureHandle>,
    items: Vec<Item>,
    current: usize,
    settings: Settings,
    replace: bool,
    backup: Backup,
    output: String,
    confirm: bool,
    task: Option<Task>,
    progress: f32,
    lang: Lang,
    status: Text,
    log: Vec<Text>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            logo: Default::default(),
            items: vec![],
            current: 0,
            settings: Settings::default(),
            replace: false,
            backup: Backup::Zip,
            output: String::new(),
            confirm: false,
            task: None,
            progress: 0.,
            lang: Lang::default(),
            status: msg!("Готово к работе", "Ready"),
            log: vec![],
        }
    }
}
impl App {
    fn emblem(&self, ui: &Ui, center: egui::Pos2, size: f32) {
        let texture = self.logo.get_or_init(|| {
            let icon = icon();
            let dimensions = [icon.width as usize, icon.height as usize];
            ui.ctx().load_texture(
                "WTSAC",
                egui::ColorImage::from_rgba_unmultiplied(dimensions, &icon.rgba),
                egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
            )
        });
        let rect = egui::Rect::from_center_size(center, egui::Vec2::splat(size));
        egui::Image::new(texture).paint_at(ui, rect);
    }

    fn selected(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter(|i| i.checked)
            .map(|i| i.skin.root.clone())
            .collect()
    }
    fn add(&mut self, paths: Vec<PathBuf>, parent: bool, drop: bool) {
        if self.task.is_some() || self.confirm {
            return;
        }
        let old = self.items.len();
        for path in paths {
            let folders = match tree::discover(&path, parent) {
                Ok(folders) => folders,
                Err(e) => {
                    self.log.push(file_error(&path, &e));
                    continue;
                }
            };
            let mut found = false;
            for folder in folders {
                match tree::scan(&folder) {
                    Ok(skin) => {
                        found = true;
                        if drop
                            && self.output.trim().is_empty()
                            && let Some(p) = skin.root.parent()
                        {
                            self.output = tree::display(p);
                        }
                        if !self.items.iter().any(|i| i.skin.root == skin.root) {
                            self.items.push(Item {
                                skin,
                                checked: true,
                            });
                        }
                    }
                    Err(e) => self.log.push(file_error(&folder, &e)),
                }
            }
            if !found {
                self.log.push(msg!(
                    "Нет скинов с DDS в {}",
                    "No skins with DDS files in {}",
                    tree::display(&path)
                ));
            }
        }
        let count = self.items.len() - old;
        if count > 0 {
            self.current = self.items.len() - 1;
            self.progress = 0.;
            self.status = msg!("Добавлено скинов: {count}", "Skins added: {count}");
            self.log.push(self.status.clone());
        }
    }

    fn launch(&mut self) {
        let roots = self.selected();
        let settings = self.settings;
        let mode = if self.replace {
            Mode::Replace(self.backup)
        } else {
            Mode::Copy(self.output.trim().into())
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        self.task = Some(Task {
            cancel: cancel.clone(),
            messages: rx,
            roots: roots.clone(),
            fractions: vec![0.; roots.len()],
            errors: 0,
            start: Instant::now(),
        });
        self.status = msg!("Подготовка…", "Preparing…");
        self.progress = 0.;
        std::thread::spawn(move || {
            let result = engine::run(&roots, mode, settings, &cancel, |event| {
                let _ = tx.send(Message::Event(event));
            });
            let _ = tx.send(Message::End(result));
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(mut task) = self.task.take() else {
            return;
        };
        let cancelled = task.cancel.load(Ordering::Relaxed);
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_blocked();
        }
        loop {
            let event = match task.messages.try_recv() {
                Ok(Message::Event(ev)) => ev,
                Ok(Message::End(result)) => {
                    if let Err(e) = result {
                        self.log.push(Text::error(&e).prefix("Ошибка: ", "Error: "));
                        task.errors += 1;
                    }
                    self.status = if cancelled {
                        msg!("Обработка отменена", "Processing cancelled")
                    } else if task.errors > 0 {
                        msg!(
                            "Ошибок: {}. Подробности в журнале",
                            "Errors: {}. See the log for details",
                            task.errors
                        )
                    } else {
                        self.progress = 1.;
                        let seconds = task.start.elapsed().as_secs_f64();
                        msg!("Готово за {seconds:.2} с", "Finished in {seconds:.2} s")
                    };
                    self.log.push(self.status.clone());
                    return;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = msg!(
                        "Рабочий поток остановился с ошибкой",
                        "Worker stopped unexpectedly"
                    );
                    self.log.push(self.status.clone());
                    return;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            };
            match event {
                Event::Started(threads, memory) => {
                    let skins = task.roots.len();
                    let simd = |l: Lang| {
                        if self.settings.simd {
                            pixels::cpu_name()
                        } else {
                            l.t("выкл.", "off")
                        }
                    };
                    self.log.push(Text::new(
                        format!("Скинов: {skins}   ·   Потоков: {threads}   ·   SIMD: {}   ·   Бюджет памяти: {memory} МиБ", simd(Lang::Ru)),
                        format!("Skins: {skins}   ·   Threads: {threads}   ·   SIMD: {}   ·   Memory budget: {memory} MiB", simd(Lang::En)),
                    ));
                }
                Event::Progress(i, f, text) => {
                    task.fractions[i] = task.fractions[i].max(f);
                    self.status = text;
                }
                Event::Finished(i, result) => {
                    task.fractions[i] = 1.;
                    let root = &task.roots[i];
                    match result {
                        Err(e) => {
                            task.errors += 1;
                            let file = format!("{} — ", tree::name(root));
                            self.log.push(Text::error(&e).prefix(&file, &file));
                        }
                        Ok(report) => {
                            let action = if report.skipped {
                                msg!("Пропущено", "Skipped")
                            } else {
                                msg!("Изменено DDS: {}", "DDS files changed: {}", report.changed)
                            };
                            let dest = tree::display(&report.dest);
                            self.log.push(Text::new(
                                format!("{}   ·   {dest}", action.get(Lang::Ru)),
                                format!("{}   ·   {dest}", action.get(Lang::En)),
                            ));
                            if let Some(path) = report.backup {
                                self.log.push(msg!(
                                    "Резервная копия: {}",
                                    "Backup: {}",
                                    tree::display(&path)
                                ));
                            }
                            self.log.extend(report.warnings);
                            if self.replace {
                                for item in &mut self.items {
                                    if item.skin.root.starts_with(root)
                                        || root.starts_with(&item.skin.root)
                                    {
                                        match tree::scan(&item.skin.root) {
                                            Ok(skin) => item.skin = skin,
                                            Err(e) => self.log.push(Text::error(&e).prefix(
                                                "Не удалось обновить таблицу: ",
                                                "Could not refresh the table: ",
                                            )),
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.progress = task.fractions.iter().sum::<f32>() / task.fractions.len() as f32;
        if cancelled {
            self.status = msg!("Остановка активных задач…", "Stopping active tasks…");
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        self.task = Some(task);
    }

    fn close_blocked(&mut self) {
        self.log.push(msg!(
            "Перед закрытием нажмите «Отмена» и дождитесь завершения активных задач.",
            "Click Cancel and wait for active tasks to finish before closing."
        ));
    }

    fn options(&mut self, ui: &mut Ui) {
        let l = self.lang;
        ui.spacing_mut().item_spacing.y = 9.;
        ui.heading(l.t("Обработка", "Processing"));
        ui.label(RichText::new(l.t("Максимальная сторона, px", "Longest side, px")).color(MUTED));
        ui.horizontal(|ui| {
            for n in [4096, 2048, 1024] {
                let button = egui::Button::new(n.to_string()).selected(self.settings.limit == n);
                if ui.add_sized([83., 30.], button).clicked() {
                    self.settings.limit = n;
                }
            }
        });
        ui.add_enabled(
            !self.settings.contours,
            egui::Checkbox::new(
                &mut self.settings.compress,
                l.t("Сжимать RGBA в DXT5", "Compress RGBA to DXT5"),
            ),
        );
        let contours = ui.checkbox(
            &mut self.settings.contours,
            l.t("Контуры: RGBA8", "Preserve edges: RGBA8"),
        ).on_hover_text(l.t(
            "Ланцош по полному разрешению. Уменьшенные текстуры сохраняются без блочного сжатия и занимают больше VRAM.",
            "Apply Lanczos at full resolution. Resized textures stay uncompressed and use more VRAM.",
        ));
        if contours.changed() && self.settings.contours {
            self.settings.compress = false;
        }
        ui.separator();
        ui.heading(l.t("Производительность", "Performance"));
        ui.horizontal(|ui| {
            ui.label(l.t("Потоки", "Threads"));
            egui::ComboBox::from_id_salt("workers")
                .width(155.)
                .selected_text(if self.settings.workers == 0 {
                    format!(
                        "{} ({})",
                        l.t("Авто", "Auto"),
                        engine::workers(self.settings)
                    )
                } else {
                    self.settings.workers.to_string()
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.settings.workers, 0, l.t("Авто", "Auto"));
                    for n in 1..=engine::max_workers() {
                        ui.selectable_value(&mut self.settings.workers, n, n.to_string());
                    }
                });
        });
        ui.checkbox(
            &mut self.settings.simd,
            format!("SIMD  ·  {}", pixels::cpu_name()),
        )
        .on_hover_text(l.t(
            "Ускорение фильтрации пикселей. Инструкции процессора определяются автоматически.",
            "Speed up pixel filtering using automatically detected CPU instructions.",
        ));
        ui.separator();
        ui.heading(l.t("Сохранение", "Save mode"));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.replace, false, l.t("Копии", "Save copies"));
            ui.selectable_value(
                &mut self.replace,
                true,
                l.t("Заменить на месте", "Replace in place"),
            );
        });
        if self.replace {
            ui.label(l.t("Резервная копия", "Backup"));
            ui.horizontal(|ui| {
                for mode in [Backup::Zip, Backup::Folder, Backup::None] {
                    ui.selectable_value(&mut self.backup, mode, mode.label(l));
                }
            });
            let note = if self.backup == Backup::None {
                l.t(
                    "Оригиналы будут заменены без резервной копии.",
                    "Originals will be replaced without a backup.",
                )
            } else {
                l.t(
                    "Оригиналы будут сохранены в WTSAC_Backup рядом со скином.",
                    "Originals will be saved in WTSAC_Backup next to each skin.",
                )
            };
            ui.colored_label(WARN, note);
        } else {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.output)
                        .desired_width((ui.available_width() - 92.).max(60.))
                        .hint_text(l.t("Папка результата", "Output folder")),
                )
                .on_hover_text(&self.output);
                if ui.button(l.t("Обзор…", "Browse…")).clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .set_title(l.t("Выберите папку результата", "Choose an output folder"))
                        .pick_folder()
                {
                    self.output = tree::display(&p);
                }
            });
        }
        ui.separator();
        let (mut before, mut after, mut count, mut changed, mut warnings) = (0, 0, 0, 0, 0);
        for item in self.items.iter().filter(|i| i.checked) {
            for texture in &item.skin.textures {
                count += 1;
                if let Ok(spec) = texture.spec {
                    let dst = spec.plan(self.settings);
                    before += spec.bytes();
                    after += dst.bytes();
                    changed += usize::from(dst != spec);
                } else {
                    warnings += 1;
                }
            }
        }
        ui.columns(2, |cols| {
            for (ui, (label, bytes, color)) in cols.iter_mut().zip([
                (l.t("VRAM до", "VRAM before"), before, TEXT),
                (l.t("VRAM после", "VRAM after"), after, BLUE),
            ]) {
                ui.label(RichText::new(label).color(MUTED)).on_hover_text(
                    l.t("Расчёт включает mipmap известных форматов. Расход памяти в игре может отличаться.", "Estimates include mipmaps for supported formats. Actual in-game usage may vary."),
                );
                ui.label(RichText::new(l.mib(bytes)).size(17.).color(color));
            }
        });
        ui.label(format!(
            "{}: {changed}",
            l.t("Будут изменены", "Textures to change")
        ));
        ui.label(format!(
            "{}: {}  ·  DDS: {count}",
            l.t("Выбрано скинов", "Selected skins"),
            self.selected().len()
        ));
        if warnings > 0 {
            ui.colored_label(
                WARN,
                format!(
                    "{}: {warnings}. {}",
                    l.t("Без обработки", "Unchanged"),
                    l.t(
                        "Причина при наведении на строку.",
                        "Hover over a row to see why."
                    )
                ),
            );
        }
    }

    fn destination(&self) -> (bool, String) {
        let l = self.lang;
        let paths = self.selected();
        if paths.is_empty() {
            return (false, String::new());
        }
        if self.replace {
            return (true, String::new());
        }
        if self.output.trim().is_empty() {
            return (
                false,
                l.t("Выберите папку результата", "Choose an output folder")
                    .into(),
            );
        }
        let out = match tree::output_path(std::path::Path::new(self.output.trim()), &paths) {
            Ok(p) => p,
            Err(e) => return (false, Text::error(&e).get(l).to_owned()),
        };
        let skipped = paths
            .iter()
            .filter(|p| out.join(tree::name(p)).exists())
            .count();
        if skipped > 0 {
            return (
                skipped < paths.len(),
                format!(
                    "{}: {skipped}. {}",
                    l.t(
                        "Уже существуют и будут пропущены",
                        "Existing folders to skip"
                    ),
                    l.t(
                        "Выберите другую папку или замену на месте.",
                        "Choose another folder or replace in place."
                    )
                ),
            );
        }
        (true, String::new())
    }

    fn confirmation(&mut self, ctx: &egui::Context) {
        let l = self.lang;
        let mut accept = false;
        let mut dismiss = false;
        let response = egui::Modal::new("confirm".into()).show(ctx, |ui| {
            ui.set_width(510.);
            ui.heading(l.t("Заменить исходные скины?", "Replace the original skins?"));
            let paths = self.selected();
            ui.label(format!(
                "{}: {}",
                l.t("Папок для замены", "Folders to replace"),
                paths.len()
            ));
            egui::ScrollArea::vertical()
                .max_height(180.)
                .show(ui, |ui| {
                    for p in paths {
                        ui.label(tree::display(&p));
                    }
                });
            ui.separator();
            let s = self.settings;
            let yes = |v: bool| if v { l.t("да", "yes") } else { l.t("нет", "no") };
            ui.label(format!(
                "{} px   ·   {}: {}   ·   {}: {}",
                s.limit, l.t("Контуры RGBA8", "Preserve edges"),
                yes(s.contours), l.t("RGBA в DXT5", "RGBA to DXT5"),
                yes(s.compress)
            ));
            if self.backup == Backup::None {
                ui.colored_label(
                    WARN,
                    l.t("Резервная копия отключена. Восстановить оригиналы из программы не получится.", "Backups are off. WTSAC cannot restore the originals once they are replaced."),
                );
            } else {
                ui.label(format!(
                    "{} ({}) {}",
                    l.t("Резервная копия", "Backup"),
                    self.backup.label(l),
                    l.t("в WTSAC_Backup рядом с каждым скином", "in WTSAC_Backup next to each skin")
                ));
            }
            ui.horizontal(|ui| {
                dismiss = ui.button(l.t("Отмена", "Cancel")).clicked();
                accept = ui
                    .button(RichText::new(l.t("Заменить оригиналы", "Replace originals")).color(WARN))
                    .clicked();
            });
        });
        if accept || dismiss || response.should_close() {
            self.confirm = false;
        }
        if accept {
            self.launch();
        }
    }

    fn frame(&mut self, ctx: &egui::Context) {
        self.poll(ctx);
        let busy = self.task.is_some();
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        if !dropped.is_empty() {
            self.add(dropped, false, true);
        }
        self.titlebar(ctx);
        let l = self.lang;
        egui::TopBottomPanel::bottom("bottom")
            .resizable(true)
            .default_height(126.)
            .min_height(96.)
            .frame(panel())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(self.progress)
                            .desired_width(220.)
                            .show_percentage(),
                    );
                    ui.add(egui::Label::new(self.status.get(l)).truncate());
                });
                ui.separator();
                if self.log.len() > 1000 {
                    self.log.drain(..self.log.len() - 1000);
                }
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.log.is_empty() {
                            ui.colored_label(
                                MUTED,
                                l.t(
                                    "Здесь появится отчёт об обработке.",
                                    "Processing results will appear here.",
                                ),
                            );
                        }
                        for text in &self.log {
                            ui.label(RichText::new(text.get(l)).size(13.).color(MUTED));
                        }
                    });
            });
        egui::SidePanel::right("settings")
            .exact_width(300.)
            .frame(panel())
            .show(ctx, |ui| {
                let (ready, note) = if busy {
                    (false, String::new())
                } else {
                    self.destination()
                };
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let width = ui.available_width();
                    if let Some(task) = &self.task {
                        if ui
                            .add_sized([width, 40.], egui::Button::new(l.t("Отмена", "Cancel")))
                            .clicked()
                        {
                            task.cancel.store(true, Ordering::Relaxed);
                        }
                    } else {
                        let text = if self.replace {
                            l.t("Заменить выбранные скины", "Replace selected skins")
                        } else {
                            l.t("Обработать выбранные скины", "Process selected skins")
                        };
                        let button =
                            egui::Button::new(RichText::new(text).color(Color32::WHITE).size(15.))
                                .fill(Color32::from_rgb(27, 116, 181))
                                .min_size(egui::vec2(width, 40.));
                        if ui.add_enabled(ready, button).clicked() {
                            if self.replace {
                                self.confirm = true;
                            } else {
                                self.launch();
                            }
                        }
                    }
                    if !note.is_empty() {
                        ui.colored_label(WARN, note);
                    }
                    let space = ui.available_size();
                    ui.allocate_ui_with_layout(
                        space,
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.add_enabled_ui(!busy, |ui| self.options(ui));
                                });
                        },
                    );
                });
            });
        egui::CentralPanel::default()
            .frame(panel().fill(Color32::from_rgb(18, 26, 36)))
            .show(ctx, |ui| self.tables(ui));
        if self.confirm {
            self.confirmation(ctx);
        }
    }
}

fn file_error(path: &std::path::Path, err: &anyhow::Error) -> Text {
    let path = format!("{} — ", tree::display(path));
    Text::error(err).prefix(&path, &path)
}

fn panel() -> egui::Frame {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(16, 12))
        .fill(Color32::from_rgb(26, 37, 50))
        .stroke(egui::Stroke::new(1_f32, Color32::from_rgb(47, 64, 83)))
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let previous = self.lang;
        self.frame(ctx);
        if self.lang != previous
            && let Err(e) = self.lang.save()
        {
            self.log.push(msg!(
                "Не удалось сохранить язык: {e}",
                "Could not save language preference: {e}"
            ));
        }
    }
}

fn configure(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = Color32::from_rgb(33, 81, 119);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(45, 64, 84);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(53, 91, 124);
    visuals.extreme_bg_color = Color32::from_rgb(16, 25, 34);
    visuals.faint_bg_color = Color32::from_rgb(24, 35, 48);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.button_padding = egui::vec2(10., 6.);
        style.spacing.item_spacing = egui::vec2(8., 6.);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.));
        style
            .text_styles
            .insert(egui::TextStyle::Heading, egui::FontId::proportional(18.));
    });
}
pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1340., 860.])
            .with_min_inner_size([900., 600.])
            .with_drag_and_drop(true)
            .with_decorations(false)
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        "WTSAC — War Thunder Skin Auto Compression",
        options,
        Box::new(|cc| {
            configure(&cc.egui_ctx);
            Ok(Box::new(App {
                lang: Lang::load(),
                ..Default::default()
            }))
        }),
    )
}

pub fn check() {
    let ctx = egui::Context::default();
    configure(&ctx);
    for lang in [Lang::Ru, Lang::En] {
        let mut app = App {
            lang,
            ..Default::default()
        };
        let _ = ctx.run(Default::default(), |ctx| app.frame(ctx));
    }
}

#[cfg(test)]
mod tests;
