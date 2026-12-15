use super::*;
use egui::{Event as Input, PointerButton, ViewportCommand as Cmd, pos2};

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Input>, maximized: bool) -> Vec<Cmd> {
    let mut input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_max(pos2(0., 0.), pos2(900., 600.))),
        events,
        ..Default::default()
    };
    input
        .viewports
        .get_mut(&egui::ViewportId::ROOT)
        .unwrap()
        .maximized = Some(maximized);
    let output = ctx.run(input, |ctx| app.frame(ctx));
    output.viewport_output[&egui::ViewportId::ROOT]
        .commands
        .clone()
}

fn press(pos: egui::Pos2, pressed: bool) -> Input {
    Input::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

fn click(ctx: &egui::Context, app: &mut App, x: f32, maximized: bool) -> Vec<Cmd> {
    let pos = pos2(x, 30.);
    frame(
        ctx,
        app,
        vec![Input::PointerMoved(pos), press(pos, true)],
        maximized,
    );
    frame(ctx, app, vec![press(pos, false)], maximized)
}

#[test]
fn language_and_caption_buttons_are_independent() {
    let ctx = egui::Context::default();
    configure(&ctx);
    let mut app = App::default();
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("Sample");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("Broken.dds"), [0; 128]).unwrap();
    app.add(vec![folder], false, false);
    app.settings.limit = 1024;
    app.output = tree::display(&app.items[0].skin.root.join("out"));
    frame(&ctx, &mut app, vec![], false);
    let commands = click(&ctx, &mut app, 709., false);
    assert!(!commands.contains(&Cmd::StartDrag));
    assert_eq!(app.lang, Lang::En);
    assert_eq!(app.log[0].get(app.lang), "Skins added: 1");
    assert_eq!(
        app.items[0].skin.textures[0]
            .spec
            .as_ref()
            .unwrap_err()
            .get(app.lang),
        "Invalid DDS header"
    );
    assert!(app.destination().1.contains("inside the skin"));
    click(&ctx, &mut app, 670., false);
    assert_eq!(app.lang, Lang::Ru);
    assert_eq!(app.log[0].get(app.lang), "Добавлено скинов: 1");
    assert_eq!(app.settings.limit, 1024);
    assert_eq!(app.selected().len(), 1);
    assert!(click(&ctx, &mut app, 780., false).contains(&Cmd::Minimized(true)));
    assert!(click(&ctx, &mut app, 824., false).contains(&Cmd::Maximized(true)));
    assert!(click(&ctx, &mut app, 824., true).contains(&Cmd::Maximized(false)));
    assert!(click(&ctx, &mut app, 868., false).contains(&Cmd::Close));
}

#[test]
fn close_during_processing_keeps_the_worker_alive() {
    let ctx = egui::Context::default();
    configure(&ctx);
    let (_sender, messages) = mpsc::channel();
    let mut app = App {
        task: Some(Task {
            messages,
            cancel: Arc::new(AtomicBool::new(false)),
            roots: vec![PathBuf::from("Demo")],
            fractions: vec![0.4],
            start: Instant::now(),
            errors: 0,
        }),
        ..Default::default()
    };
    frame(&ctx, &mut app, vec![], false);
    assert!(!click(&ctx, &mut app, 868., false).contains(&Cmd::Close));
    click(&ctx, &mut app, 709., false);
    assert_eq!(app.lang, Lang::En);
    assert!(
        app.log
            .last()
            .unwrap()
            .get(app.lang)
            .contains("Click Cancel")
    );
    assert_eq!(app.progress, 0.4);
    assert!(!app.task.unwrap().cancel.load(Ordering::Relaxed));
}

#[test]
fn header_drag_double_click_and_resize() {
    let ctx = egui::Context::default();
    configure(&ctx);
    let mut app = App::default();
    frame(&ctx, &mut app, vec![], false);
    click(&ctx, &mut app, 210., false);
    assert!(click(&ctx, &mut app, 210., false).contains(&Cmd::Maximized(true)));
    let p = pos2(140., 30.);
    frame(
        &ctx,
        &mut app,
        vec![Input::PointerMoved(p), press(p, true)],
        false,
    );
    assert!(
        frame(
            &ctx,
            &mut app,
            vec![Input::PointerMoved(pos2(164., 28.))],
            false
        )
        .contains(&Cmd::StartDrag)
    );
    frame(&ctx, &mut app, vec![press(p, false)], false);
    let corner = pos2(899., 599.);
    let cmds = frame(
        &ctx,
        &mut app,
        vec![Input::PointerMoved(corner), press(corner, true)],
        false,
    );
    assert!(cmds.contains(&Cmd::BeginResize(
        egui::viewport::ResizeDirection::SouthEast
    )));
}

#[test]
fn drag_preview_and_compact_layout() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = tmp.path().join("Skin");
    std::fs::create_dir(&folder).unwrap();
    pixels::write_raw(
        &folder.join("skin.dds"),
        64,
        16,
        crate::dds::Format::Rgba,
        &[150; 4096],
    )
    .unwrap();
    let mut app = App::default();
    app.add(vec![folder.clone(), folder.clone()], false, true);
    assert_eq!(app.items.len(), 1);
    assert_eq!(app.selected().len(), 1);
    assert!(!app.destination().0);
    app.output = tree::display(&tmp.path().join("copies"));
    assert!(app.destination().0);
    let ctx = egui::Context::default();
    configure(&ctx);
    for size in [[900., 600.], [1340., 860.]] {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size.into())),
            ..Default::default()
        };
        for replace in [false, true] {
            app.replace = replace;
            app.confirm = replace;
            let output = ctx.run(input.clone(), |ctx| app.frame(ctx));
            assert!(!output.shapes.is_empty());
        }
    }
}
