use super::*;
use anyhow::{Context, Result, ensure};
use backup::Backup;
use dds::{Format, Settings, Spec};
use engine::{Event, Mode};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

#[test]
fn smoke_test() -> Result<()> {
    smoke::run()
}

#[test]
fn plan_and_memory() {
    assert_eq!(Format::Bc1.bytes(5, 7), 32);
    assert_eq!(Format::Bc3.bytes(1, 1), 16);
    let src = Spec {
        w: 8192,
        h: 4096,
        fmt: Format::Bc1,
        levels: 14,
    };
    for limit in [4096, 2048, 1024] {
        let s = Settings {
            limit,
            compress: true,
            ..Default::default()
        };
        let dst = src.plan(s);
        assert_eq!(
            (dst.w, dst.h, dst.levels, dst.fmt),
            (limit, limit / 2, limit.ilog2() + 1, Format::Bc1)
        );
        assert_eq!(
            src.plan(Settings {
                contours: true,
                ..s
            })
            .fmt,
            Format::Bgra
        );
        assert_eq!(
            Spec {
                fmt: Format::Rgba,
                ..src
            }
            .plan(s)
            .fmt,
            Format::Bc3
        );
    }
    assert_eq!(
        Spec {
            w: 4,
            h: 2,
            fmt: Format::Bc1,
            levels: 3
        }
        .bytes(),
        24
    );
}

fn fixture(path: &Path) -> Result<PathBuf> {
    fs::create_dir_all(path.join("empty"))?;
    fs::write(path.join("skin.blk"), b"skin\r\n")?;
    pixels::write_raw(
        &path.join("body.dds"),
        64,
        16,
        Format::Rgba,
        &[200, 60, 20, 117].repeat(1024),
    )?;
    Ok(path.to_owned())
}

#[test]
fn raw_layouts_simd_and_alpha() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let cancel = AtomicBool::new(false);
    for order in [Format::Rgba, Format::Bgra] {
        let path = tmp.path().join("body.dds");
        let p = if order == Format::Bgra {
            [20, 60, 200, 0]
        } else {
            [200, 60, 20, 0]
        };
        pixels::write_raw(&path, 4096, 256, order, &p.repeat(4096 * 256))?;
        let spec = dds::inspect(&path)?;
        assert_eq!(spec.fmt, order);
        for simd in [false, true] {
            let s = Settings {
                limit: 1024,
                simd,
                ..Default::default()
            };
            let image = pixels::decode(&path, spec, spec.plan(s), s, &cancel)?;
            assert_eq!(image.buffer(), [200, 60, 20, 0].repeat(1024 * 64));
        }
    }
    Ok(())
}

#[test]
fn simd_matches_scalar_on_nonuniform_texture() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("varied.dds");
    let bytes: Vec<u8> = (0..2051 * 45 * 4)
        .map(|i| (i * 117 + i / 137) as u8)
        .collect();
    pixels::write_raw(&path, 2051, 45, Format::Rgba, &bytes)?;
    let spec = dds::inspect(&path)?;
    let resized = |simd| {
        let s = Settings {
            limit: 1024,
            simd,
            ..Default::default()
        };
        pixels::decode(&path, spec, spec.plan(s), s, &AtomicBool::new(false))
    };
    let (a, b) = (resized(true)?, resized(false)?);
    assert!(
        a.buffer()
            .iter()
            .zip(b.buffer())
            .all(|(v, w)| v.abs_diff(*w) <= 1)
    );
    Ok(())
}

#[test]
fn partial_bc_blocks_and_truncation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("odd.dds");
    let mut raw = dds::raw_header(5, 7, Format::Rgba).to_vec();
    raw[80..84].copy_from_slice(&4u32.to_le_bytes());
    raw[84..88].copy_from_slice(b"DXT1");
    raw.extend([0u8; 32]);
    fs::write(&file, &raw)?;
    let spec = dds::inspect(&file)?;
    let out = pixels::decode(
        &file,
        spec,
        spec,
        Settings::default(),
        &AtomicBool::new(false),
    )?;
    assert_eq!(out.buffer().len(), 140);
    raw.pop();
    fs::write(&file, raw)?;
    assert!(dds::inspect(&file).is_err());
    Ok(())
}

#[test]
fn copies_warn_preserve_and_skip() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = fixture(&tmp.path().join("Тест"))?;
    fs::write(root.join("broken.dds"), b"bad dds")?;
    let mode = Mode::Copy(tmp.path().join("out"));
    let first = smoke::once(&root, mode.clone(), Settings::default())?;
    assert_eq!(first.changed, 0);
    assert_eq!(first.warnings.len(), 1);
    for f in ["body.dds", "broken.dds", "skin.blk"] {
        assert_eq!(fs::read(root.join(f))?, fs::read(first.dest.join(f))?);
    }
    assert!(first.dest.join("empty").is_dir());
    assert!(smoke::once(&root, mode, Settings::default())?.skipped);
    assert!(smoke::once(&root, Mode::Copy(root.join("out")), Settings::default()).is_err());
    assert!(!root.join("out").exists());
    Ok(())
}

#[test]
fn verified_backup_modes_and_repeat() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = fixture(&tmp.path().join("Скин"))?;
    let old = fs::read(root.join("body.dds"))?;
    let mut backups = vec![];
    for mode in [Backup::Zip, Backup::Zip, Backup::Folder, Backup::None] {
        let report = smoke::once(&root, Mode::Replace(mode), Settings::default())?;
        assert!(root.join("empty").is_dir());
        if let Some(path) = report.backup {
            if mode == Backup::Folder {
                assert_eq!(fs::read(path.join("body.dds"))?, old);
            } else {
                let mut zip = zip::ZipArchive::new(File::open(&path)?)?;
                assert_eq!(
                    std::io::read_to_string(zip.by_name("Скин/skin.blk")?)?,
                    "skin\r\n"
                );
                backup::compare(
                    &root.join("body.dds"),
                    zip.by_name("Скин/body.dds")?,
                    &AtomicBool::new(false),
                )?;
            }
            assert!(!backups.contains(&path));
            backups.push(path);
        } else {
            assert_eq!(mode, Backup::None);
        }
    }
    assert_eq!(backups.len(), 3);
    assert_eq!(tree::discover(tmp.path(), true)?, vec![root]);
    Ok(())
}

#[test]
fn cancelled_and_changed_sources_are_never_published() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = fixture(&tmp.path().join("Skin"))?;
    let old = fs::read(root.join("body.dds"))?;
    for (mode, change) in [
        (Mode::Copy(tmp.path().join("out")), false),
        (Mode::Replace(Backup::Zip), false),
        (Mode::Replace(Backup::None), true),
    ] {
        let cancel = AtomicBool::new(false);
        let failed = AtomicBool::new(false);
        engine::run(
            std::slice::from_ref(&root),
            mode,
            Settings {
                compress: true,
                ..Default::default()
            },
            &cancel,
            |ev| match ev {
                Event::Progress(_, _, _) if !change => cancel.store(true, Ordering::Relaxed),
                Event::Progress(_, 1.0, _) => fs::write(root.join("skin.blk"), b"updated").unwrap(),
                Event::Finished(_, res) => failed.store(res.is_err(), Ordering::Relaxed),
                _ => (),
            },
        )?;
        assert!(failed.load(Ordering::Relaxed));
        assert_eq!(fs::read(root.join("body.dds"))?, old);
        assert_eq!(fs::read_dir(tmp.path().join("out"))?.count(), 0);
    }
    assert_eq!(fs::read(root.join("skin.blk"))?, b"updated");
    Ok(())
}

#[test]
fn rollback_on_failed_install() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = fixture(&tmp.path().join("Skin"))?;
    let before = tree::manifest(&root)?;
    assert!(
        backup::install(
            &root,
            &tmp.path().join("missing"),
            &tmp.path().join("hold"),
            &before
        )
        .is_err()
    );
    assert_eq!(tree::manifest(&root)?, before);
    fs::write(tmp.path().join(tree::BACKUP), b"occupied")?;
    assert!(smoke::once(&root, Mode::Replace(Backup::Zip), Settings::default()).is_err());
    assert_eq!(tree::manifest(&root)?, before);
    Ok(())
}

#[test]
fn same_destination_preserves_selection_order() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let a = fixture(&temp.path().join("A/Skin"))?;
    let b = fixture(&temp.path().join("B/Skin"))?;
    let states = Mutex::new(vec![]);
    engine::run(
        &[a, b],
        Mode::Copy(temp.path().join("out")),
        Settings::default(),
        &AtomicBool::new(false),
        |ev| {
            if let Event::Finished(i, res) = ev {
                states.lock().unwrap().push((i, res.unwrap().skipped));
            }
        },
    )?;
    assert_eq!(states.into_inner().unwrap(), vec![(0, false), (1, true)]);
    Ok(())
}

/// Set WTSAC_BENCH to a directory with the four 8K samples. Never writes to it.
#[test]
#[ignore]
fn benchmark_8k() -> Result<()> {
    let input = PathBuf::from(std::env::var_os("WTSAC_BENCH").context("WTSAC_BENCH")?);
    let tmp = tempfile::tempdir_in(".")?;
    let root = tmp.path().join("Skin");
    fs::create_dir(&root)?;
    let files = ["Body_C.dds", "Body_N.dds", "Turret_C.dds", "Turret_N.dds"];
    for name in files {
        let file = input.join(name);
        let s = dds::inspect(&file)?;
        ensure!(
            s.w == 8192 && s.h == 8192 && s.fmt == Format::Bc3,
            "Expected BC3 8K"
        );
        fs::copy(file, root.join(name))?;
    }
    let mut reference = None;
    for (i, (workers, simd)) in [
        (1, false),
        (1, true),
        (4, true),
        (4, false),
        (4, false),
        (4, true),
        (1, true),
        (1, false),
    ]
    .into_iter()
    .enumerate()
    {
        let settings = Settings {
            limit: 2048,
            workers,
            simd,
            ..Default::default()
        };
        let start = Instant::now();
        let report = smoke::once(&root, Mode::Copy(tmp.path().join(i.to_string())), settings)?;
        let elapsed = start.elapsed().as_secs_f64();
        assert_eq!(report.changed, 4);
        let data = files
            .iter()
            .map(|name| fs::read(report.dest.join(name)))
            .collect::<std::io::Result<Vec<_>>>()?;
        let same = reference.get_or_insert_with(|| data.clone()) == &data;
        println!(
            "{}  threads={}  simd={}  {:.3}s  same={same}",
            pixels::cpu_name(),
            workers,
            simd,
            elapsed
        );
    }
    Ok(())
}
