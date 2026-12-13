use crate::{
    backup::Backup,
    dds::{self, Format, Settings, Spec},
    engine::{self, Event, Mode, Report},
    pixels::{self, Encoder},
    tree,
};
use anyhow::{Context, Result, ensure};
use fast_image_resize::{PixelType, images::Image};
use std::{
    fs,
    path::Path,
    sync::{Mutex, atomic::AtomicBool},
};

pub fn once(root: &Path, mode: Mode, settings: Settings) -> Result<Report> {
    let result = Mutex::new(None);
    engine::run(
        &[root.to_owned()],
        mode,
        settings,
        &AtomicBool::new(false),
        |ev| {
            if let Event::Finished(_, res) = ev {
                *result.lock().unwrap() = Some(res);
            }
        },
    )?;
    result
        .into_inner()
        .unwrap()
        .context("Нет результата обработки")?
}

pub fn sample(encoder: &Encoder, path: &Path, fmt: Format, levels: u32) -> Result<()> {
    let (w, h) = (2048, 1024);
    let mut image = Image::new(w, h, PixelType::U8x4);
    for (i, p) in image
        .buffer_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let alpha = if fmt == Format::Bc1 && i % 2048 < 1024 {
            255
        } else {
            0
        };
        p.copy_from_slice(&[200, 60, 20, alpha]);
    }
    encoder.save(image, path, Spec { w, h, fmt, levels }, false)
}

pub fn run() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("Проверка");
    fs::create_dir(&root)?;
    let encoder = Encoder::new()?;
    sample(&encoder, &root.join("bc1.dds"), Format::Bc1, 12)?;
    sample(&encoder, &root.join("bc3.dds"), Format::Bc3, 12)?;
    pixels::write_raw(
        &root.join("rgba.dds"),
        32,
        16,
        Format::Rgba,
        &[200, 60, 20, 0].repeat(512),
    )?;
    let s = Settings {
        limit: 1024,
        compress: true,
        ..Default::default()
    };
    let copy = once(&root, Mode::Copy(tmp.path().join("out")), s)?;
    ensure!(
        copy.changed == 3 && copy.warnings.is_empty(),
        "Ошибка при создании копии"
    );
    for (file, fmt) in [("bc1.dds", Format::Bc1), ("bc3.dds", Format::Bc3)] {
        let target = copy.dest.join(file);
        let spec = dds::inspect(&target)?;
        ensure!(
            spec == Spec {
                w: 1024,
                h: 512,
                fmt,
                levels: 11
            },
            "Неверный формат {file}"
        );
        let image = pixels::decode(&target, spec, spec, s, &AtomicBool::new(false))?;
        let data = image.buffer();
        let alpha = if fmt == Format::Bc1 { 255 } else { 0 };
        ensure!(
            data[0] > 150 && data[3] == alpha && data[4095] == 0,
            "Ошибка каналов {file}"
        );
    }
    let report = once(
        &root,
        Mode::Replace(Backup::Zip),
        Settings {
            contours: true,
            ..s
        },
    )?;
    ensure!(
        report.changed == 2 && report.backup.is_some_and(|p| p.is_file()),
        "Ошибка создания ZIP"
    );
    ensure!(
        tree::scan(&root)?.textures.len() == 3,
        "Ошибка сканирования"
    );
    let target = root.join("bc3.dds");
    let spec = dds::inspect(&target)?;
    ensure!(
        spec == Spec {
            w: 1024,
            h: 512,
            fmt: Format::Bgra,
            levels: 11
        },
        "Ошибка RGBA8"
    );
    let image = pixels::decode(&target, spec, spec, s, &AtomicBool::new(false))?;
    ensure!(
        image.buffer()[0] > 150 && image.buffer()[3] == 0,
        "Потерян цвет под прозрачностью"
    );
    Ok(())
}
