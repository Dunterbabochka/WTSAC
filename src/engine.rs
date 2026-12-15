//! One pool for all skins and textures. No nested OS thread pools.
use crate::{
    backup::{self, Backup},
    dds::{self, Settings, Spec},
    i18n::Text,
    pixels::{self, Encoder, check_cancel},
    tree::{self, BACKUP, display, name},
};
use anyhow::{Context, Result, ensure};
use rayon::prelude::*;
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

#[derive(Debug, Clone)]
pub enum Mode {
    Copy(PathBuf),
    Replace(Backup),
}

#[derive(Debug)]
pub struct Report {
    pub dest: PathBuf,
    pub skipped: bool,
    pub changed: usize,
    pub warnings: Vec<Text>,
    pub backup: Option<PathBuf>,
}

pub enum Event {
    Started(usize, u64),
    Progress(usize, f32, Text),
    Finished(usize, Result<Report>),
}

pub fn max_workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(32)
}
pub fn workers(s: Settings) -> usize {
    if s.workers == 0 {
        max_workers().div_ceil(2).min(8)
    } else {
        s.workers.min(max_workers())
    }
}

const MIB: u64 = 1024 * 1024;
fn available_ram() -> u64 {
    // SAFETY: MEMORYSTATUSEX is a plain integer structure. Windows requires its length.
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of_val(&status) as u32;
        if GlobalMemoryStatusEx(&mut status) != 0 {
            status.ullAvailPhys.min(status.ullAvailPageFile)
        } else {
            1024 * MIB
        }
    }
}
struct Budget {
    limit: u64,
    used: Mutex<u64>,
    free: Condvar,
}
struct Reservation<'a>(&'a Budget, u64);
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        *self.0.used.lock().unwrap() -= self.1;
        self.0.free.notify_all();
    }
}

impl Budget {
    fn reserve(&self, src: Spec, dst: Spec, cancel: &AtomicBool) -> Result<Reservation<'_>> {
        // Source and convolution scratch, destination, mipmaps, and the encoder process.
        let bytes = u64::from(src.w) * u64::from(src.h) * 8
            + u64::from(dst.w) * u64::from(dst.h) * 16
            + 64 * MIB;
        ensure!(
            bytes <= self.limit,
            msg!(
                "Недостаточно свободной памяти для {} (оценка {} МиБ, бюджет {} МиБ)",
                "Not enough memory for {} (estimated {} MiB, budget {} MiB)",
                src.size(),
                bytes / MIB,
                self.limit / MIB
            )
        );
        let mut used = self.used.lock().unwrap();
        while *used + bytes > self.limit {
            check_cancel(cancel)?;
            used = self
                .free
                .wait_timeout(used, Duration::from_millis(100))
                .unwrap()
                .0;
        }
        check_cancel(cancel)?;
        *used += bytes;
        Ok(Reservation(self, bytes))
    }
}

struct Batch<'a> {
    settings: Settings,
    mode: Mode,
    cancel: &'a AtomicBool,
    emit: &'a (dyn Fn(Event) + Sync),
    encoder: Encoder,
    memory: Budget,
}

impl Batch<'_> {
    fn process_file(
        &self,
        root: &Path,
        stage: &Path,
        relative: &Path,
    ) -> Result<(bool, Option<Text>)> {
        check_cancel(self.cancel)?;
        let source = root.join(relative);
        let target = stage.join(relative);
        let replacing = matches!(self.mode, Mode::Replace(_));
        let mut warning = None;
        if tree::ext(relative, "dds") && !tree::in_backup(relative) {
            match dds::inspect(&source) {
                Err(e) => {
                    let file = format!("{} — ", relative.display());
                    warning = Some(Text::error(&e).prefix(&file, &file));
                }
                Ok(src) => {
                    let dst = src.plan(self.settings);
                    if src != dst {
                        let _memory = self.memory.reserve(src, dst, self.cancel)?;
                        let pixels = pixels::decode(&source, src, dst, self.settings, self.cancel)?;
                        check_cancel(self.cancel)?;
                        let normal = relative
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .ends_with('n');
                        self.encoder.save(pixels, &target, dst, normal)?;
                        ensure!(
                            dds::inspect(&target)? == dst,
                            msg!(
                                "Ошибка проверки результата DDS",
                                "DDS output verification failed"
                            )
                        );
                        if replacing {
                            pixels::decode(&target, dst, dst, self.settings, self.cancel)?;
                        }
                        return Ok((true, None));
                    }
                }
            }
        }
        fs::copy(&source, &target)?;
        if replacing {
            backup::compare(&source, File::open(&target)?, self.cancel)?;
        }
        Ok((false, warning))
    }

    fn process(&self, index: usize, root: &Path) -> Result<Report> {
        check_cancel(self.cancel)?;
        let label = name(root);
        let (parent, dest, backup) = match &self.mode {
            Mode::Copy(out) => (out.clone(), out.join(&label), Backup::None),
            Mode::Replace(mode) => (
                root.parent()
                    .ok_or_else(|| msg!("Нет родительской папки", "Missing parent folder"))?
                    .join(BACKUP),
                root.to_owned(),
                *mode,
            ),
        };
        let mut report = Report {
            dest,
            skipped: false,
            changed: 0,
            warnings: vec![],
            backup: None,
        };
        let copying = matches!(self.mode, Mode::Copy(_));
        if copying && report.dest.try_exists()? {
            report.skipped = true;
            return Ok(report);
        }
        let tree = tree::manifest(root)?;
        ensure!(
            tree.files
                .iter()
                .any(|f| tree::ext(&f.path, "dds") && !tree::in_backup(&f.path)),
            msg!("В папке нет DDS", "Folder contains no DDS files")
        );
        fs::create_dir_all(&parent)?;
        tree::check_dir(&parent)?;
        let work = tempfile::Builder::new()
            .prefix(".wtsac-")
            .tempdir_in(&parent)?;
        let stage = work.path().join("stage");
        backup::create_dirs(&stage, &tree)?;
        let steps = tree.files.len() * (if backup == Backup::None { 1 } else { 2 }) + 1;
        let done = AtomicUsize::new(0);
        let tick = |step: Text| {
            let progress = (done.fetch_add(1, Ordering::Relaxed) + 1) as f32 / steps as f32;
            (self.emit)(Event::Progress(index, progress, step));
        };
        let results: Vec<_> = tree
            .files
            .par_iter()
            .map(|file| {
                let result = self
                    .process_file(root, &stage, &file.path)
                    .with_context(|| display(&file.path))?;
                let step = format!("{label}  /  {}", file.path.display());
                tick(Text::new(step.clone(), step));
                Ok(result)
            })
            .collect::<Result<_>>()?;
        for (converted, warning) in results {
            report.changed += usize::from(converted);
            if let Some(w) = warning {
                report.warnings.push(w);
            }
        }
        check_cancel(self.cancel)?;
        ensure!(
            tree::manifest(root)? == tree,
            msg!(
                "Исходный скин изменился во время обработки",
                "Source skin changed during processing"
            )
        );
        if copying {
            check_cancel(self.cancel)?;
            if report.dest.try_exists()? {
                report.skipped = true;
                report.changed = 0;
            } else {
                fs::rename(stage, &report.dest)?;
            }
        } else {
            report.backup = backup::make(root, work.path(), &tree, backup, self.cancel, &|path| {
                tick(msg!(
                    "{label}  /  Резервная копия  /  {}",
                    "{label}  /  Backup  /  {}",
                    path.display()
                ))
            })?;
            tick(msg!(
                "{label}  /  Проверка и замена",
                "{label}  /  Verifying and replacing"
            ));
            let hold = parent.join(format!("{}-original", name(work.path())));
            let install = || -> Result<Option<Text>> {
                ensure!(
                    tree::manifest(root)? == tree,
                    msg!(
                        "Исходный скин изменился во время резервного копирования",
                        "Source skin changed during backup"
                    )
                );
                check_cancel(self.cancel)?;
                backup::install(root, &stage, &hold, &tree)
            };
            let warning = install().map_err(|e| {
                let reason = Text::error(&e);
                match &report.backup {
                    Some(path) => {
                        let path = display(path);
                        reason.prefix(
                            &format!("Замена прервана. Проверенная копия: {path}. "),
                            &format!("Replacement stopped. Verified backup: {path}. "),
                        )
                    }
                    None => reason.prefix("Замена прервана: ", "Replacement stopped: "),
                }
            })?;
            if let Some(w) = warning {
                report.warnings.push(w);
            }
        }
        Ok(report)
    }
}

// A selected parent and its descendants share a queue during replacement.
// In copy mode filenames can collide even when their source folders differ.
fn groups(roots: &[PathBuf], mode: &Mode) -> Vec<Vec<usize>> {
    let mut groups = Vec::<(String, Vec<usize>)>::new();
    for (i, p) in roots.iter().enumerate() {
        let key = match mode {
            Mode::Copy(_) => name(p).to_lowercase(),
            Mode::Replace(_) => display(
                roots
                    .iter()
                    .filter(|q| p.starts_with(q))
                    .min_by_key(|q| q.components().count())
                    .unwrap(),
            )
            .to_lowercase(),
        };
        if let Some((_, items)) = groups.iter_mut().find(|(k, _)| *k == key) {
            items.push(i);
        } else {
            groups.push((key, vec![i]));
        }
    }
    groups.into_iter().map(|(_, v)| v).collect()
}

pub fn run(
    roots: &[PathBuf],
    mut mode: Mode,
    settings: Settings,
    cancel: &AtomicBool,
    emit: impl Fn(Event) + Sync,
) -> Result<()> {
    ensure!(
        matches!(settings.limit, 4096 | 2048 | 1024),
        msg!("Неверный предел разрешения", "Invalid size limit")
    );
    ensure!(
        !roots.is_empty(),
        msg!("Не выбран скин", "No skin selected")
    );
    let roots = roots
        .iter()
        .map(|path| {
            tree::check_dir(path)?;
            let root = path.canonicalize()?;
            ensure!(
                root.parent().is_some() && !tree::in_backup(&root),
                msg!("Недопустимый путь скина", "Invalid skin path")
            );
            Ok(root)
        })
        .collect::<Result<Vec<_>>>()?;
    if let Mode::Copy(out) = &mut mode {
        *out = tree::output_path(out, &roots)?;
    }
    let threads = workers(settings);
    let memory = Budget {
        limit: available_ram() * 2 / 3,
        used: Mutex::new(0),
        free: Condvar::new(),
    };
    emit(Event::Started(threads, memory.limit / MIB));
    let queues = groups(&roots, &mode);
    let batch = Batch {
        settings,
        mode,
        cancel,
        emit: &emit,
        memory,
        encoder: Encoder::new()?,
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()?;
    pool.install(|| {
        queues.into_par_iter().for_each(|queue| {
            for i in queue {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let result = batch.process(i, &roots[i]);
                emit(Event::Finished(i, result));
            }
        })
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_roots_share_one_queue_and_keep_order() {
        let paths = ["pack/skin", "other", "pack", "pack/next"].map(PathBuf::from);
        assert_eq!(
            groups(&paths, &Mode::Replace(Backup::Zip)),
            vec![vec![0, 2, 3], vec![1]]
        );
    }

    #[test]
    fn memory_reservations_release_and_respect_cancellation() {
        let memory = Budget {
            limit: 100 * MIB,
            used: Mutex::new(0),
            free: Condvar::new(),
        };
        let cancel = AtomicBool::new(false);
        let spec = Spec {
            w: 1024,
            h: 1024,
            fmt: dds::Format::Bc3,
            levels: 1,
        };
        let first = memory.reserve(spec, spec, &cancel).unwrap();
        assert_eq!(*memory.used.lock().unwrap(), 88 * MIB);
        cancel.store(true, Ordering::Relaxed);
        assert!(memory.reserve(spec, spec, &cancel).is_err());
        drop(first);
        assert_eq!(*memory.used.lock().unwrap(), 0);
        cancel.store(false, Ordering::Relaxed);
        assert!(
            memory
                .reserve(
                    Spec {
                        w: 8192,
                        h: 8192,
                        ..spec
                    },
                    spec,
                    &cancel
                )
                .is_err()
        );
        assert!(memory.reserve(spec, spec, &cancel).is_ok());
    }
}
