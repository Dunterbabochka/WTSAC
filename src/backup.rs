//! Verification and reversible installation. Never put the displaced original
//! inside an auto-deleted TempDir.
use crate::{
    pixels::check_cancel,
    tree::{self, Tree, display},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backup {
    Zip,
    Folder,
    None,
}
impl Backup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Folder => "Папка",
            Self::None => "Без копии",
        }
    }
}

pub fn compare(path: &Path, mut other: impl Read, cancel: &AtomicBool) -> Result<()> {
    let mut source = File::open(path)?;
    let mut a = vec![0; 256 * 1024];
    let mut b = vec![0; a.len()];
    loop {
        check_cancel(cancel)?;
        let n = source.read(&mut a)?;
        if n == 0 {
            ensure!(
                other.read(&mut b)? == 0,
                "Лишние данные в копии {}",
                display(path)
            );
            break;
        }
        other.read_exact(&mut b[..n])?;
        ensure!(a[..n] == b[..n], "Копия отличается от {}", display(path));
    }
    Ok(())
}

pub fn create_dirs(target: &Path, tree: &Tree) -> Result<()> {
    fs::create_dir(target)?;
    for dir in &tree.dirs {
        fs::create_dir(target.join(dir))?;
    }
    Ok(())
}

fn copy_tree(
    root: &Path,
    target: &Path,
    tree: &Tree,
    cancel: &AtomicBool,
    tick: &dyn Fn(&Path),
) -> Result<()> {
    create_dirs(target, tree)?;
    for file in &tree.files {
        check_cancel(cancel)?;
        let src = root.join(&file.path);
        let dst = target.join(&file.path);
        fs::copy(&src, &dst)?;
        compare(&src, File::open(&dst)?, cancel)?;
        tick(&file.path);
    }
    Ok(())
}

fn zip_tree(
    root: &Path,
    target: &Path,
    tree: &Tree,
    cancel: &AtomicBool,
    tick: &dyn Fn(&Path),
) -> Result<()> {
    let top = root.file_name().context("Нет имени скина")?;
    let archive_name = |path: &Path| -> Result<String> {
        Ok(Path::new(top)
            .join(path)
            .to_str()
            .context("Имя файла не представимо в ZIP")?
            .replace('\\', "/"))
    };
    let mut archive = ZipWriter::new(File::create_new(target)?);
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(6));
    archive.add_directory(archive_name(Path::new(""))?, options)?;
    for dir in &tree.dirs {
        archive.add_directory(archive_name(dir)?, options)?;
    }
    let mut buf = vec![0; 256 * 1024];
    for file in &tree.files {
        check_cancel(cancel)?;
        let mut source = File::open(root.join(&file.path))?;
        archive.start_file(
            archive_name(&file.path)?,
            options.large_file(file.len >= u32::MAX as u64),
        )?;
        loop {
            check_cancel(cancel)?;
            let n = source.read(&mut buf)?;
            if n == 0 {
                break;
            }
            archive.write_all(&buf[..n])?;
        }
        tick(&file.path);
    }
    archive.finish()?.sync_all()?;
    let mut zip = ZipArchive::new(File::open(target)?)?;
    ensure!(
        zip.len() == 1 + tree.dirs.len() + tree.files.len(),
        "Неверное число записей ZIP"
    );
    for file in &tree.files {
        let item = zip.by_name(&archive_name(&file.path)?)?;
        ensure!(item.size() == file.len, "Неверный размер файла в ZIP");
        compare(&root.join(&file.path), item, cancel)?;
    }
    Ok(())
}

pub fn make(
    root: &Path,
    work: &Path,
    tree: &Tree,
    mode: Backup,
    cancel: &AtomicBool,
    tick: &dyn Fn(&Path),
) -> Result<Option<PathBuf>> {
    let target = work.join("backup");
    match mode {
        Backup::Zip => zip_tree(root, &target, tree, cancel, tick)?,
        Backup::Folder => copy_tree(root, &target, tree, cancel, tick)?,
        Backup::None => return Ok(None),
    }
    let suffix = if mode == Backup::Zip { ".zip" } else { "" };
    let filename = format!(
        "{}__{}-{}{}",
        tree::name(root),
        chrono::Local::now().format("%Y%m%d-%H%M%S"),
        tree::name(work),
        suffix
    );
    let final_path = work.parent().context("Нет папки Backup")?.join(filename);
    ensure!(!final_path.try_exists()?, "Имя резервной копии занято");
    fs::rename(target, &final_path)?;
    Ok(Some(final_path))
}

pub fn install(root: &Path, stage: &Path, hold: &Path, tree: &Tree) -> Result<Option<String>> {
    ensure!(!hold.try_exists()?, "Место для оригинала занято");
    fs::rename(root, hold).context("Не удалось переместить оригинал")?;
    if let Err(error) = fs::rename(stage, root) {
        if let Err(rollback) = fs::rename(hold, root) {
            let recovery = copy_tree(hold, root, tree, &AtomicBool::new(false), &|_| {});
            let status = match recovery {
                Ok(()) => "Скин восстановлен копированием".to_owned(),
                Err(e) => format!("Ошибка восстановления: {e}"),
            };
            bail!(
                "Замена: {error}. Возврат: {rollback}. {status}. Оригинал сохранён: {}",
                display(hold)
            );
        }
        bail!("Замена отменена, оригинал возвращён: {error}");
    }
    Ok(fs::remove_dir_all(hold)
        .err()
        .map(|e| format!("Старая папка осталась в {}: {e}", display(hold))))
}
