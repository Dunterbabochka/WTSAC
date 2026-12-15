//! Verification and reversible installation. Never put the displaced original
//! inside an auto-deleted TempDir.
use crate::{
    i18n::{Lang, Text},
    pixels::check_cancel,
    tree::{self, Tree, display},
};
use anyhow::{Result, bail, ensure};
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
    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::Folder => lang.t("Папка", "Folder"),
            Self::None => lang.t("Без копии", "None"),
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
                msg!(
                    "Лишние данные в копии {}",
                    "Unexpected extra data in the copy of {}",
                    display(path)
                )
            );
            break;
        }
        other.read_exact(&mut b[..n])?;
        ensure!(
            a[..n] == b[..n],
            msg!(
                "Копия отличается от {}",
                "Copy differs from {}",
                display(path)
            )
        );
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
    let top = root
        .file_name()
        .ok_or_else(|| msg!("Нет имени скина", "Missing skin name"))?;
    let archive_name = |path: &Path| -> Result<String> {
        Ok(Path::new(top)
            .join(path)
            .to_str()
            .ok_or_else(|| {
                msg!(
                    "Имя файла не представимо в ZIP",
                    "Filename cannot be stored in a ZIP file"
                )
            })?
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
        msg!("Неверное число записей ZIP", "Incorrect ZIP entry count")
    );
    for file in &tree.files {
        let item = zip.by_name(&archive_name(&file.path)?)?;
        ensure!(
            item.size() == file.len,
            msg!("Неверный размер файла в ZIP", "Incorrect file size in ZIP")
        );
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
    let final_path = work
        .parent()
        .ok_or_else(|| msg!("Нет папки Backup", "Missing backup folder"))?
        .join(filename);
    ensure!(
        !final_path.try_exists()?,
        msg!("Имя резервной копии занято", "Backup name already in use")
    );
    fs::rename(target, &final_path)?;
    Ok(Some(final_path))
}

pub fn install(root: &Path, stage: &Path, hold: &Path, tree: &Tree) -> Result<Option<Text>> {
    ensure!(
        !hold.try_exists()?,
        msg!(
            "Место для оригинала занято",
            "The original folder's temporary location is already occupied"
        )
    );
    fs::rename(root, hold).map_err(|e| {
        msg!(
            "Не удалось переместить оригинал: {e}",
            "Could not move original: {e}"
        )
    })?;
    if let Err(error) = fs::rename(stage, root) {
        if let Err(rollback) = fs::rename(hold, root) {
            let recovery = copy_tree(hold, root, tree, &AtomicBool::new(false), &|_| {});
            let status = match recovery {
                Ok(()) => msg!("Скин восстановлен копированием", "Skin restored by copying"),
                Err(e) => Text::error(&e).prefix("Ошибка восстановления: ", "Recovery failed: "),
            };
            let original = display(hold);
            bail!(Text::new(
                format!(
                    "Замена: {error}. Возврат: {rollback}. {}. Оригинал сохранён: {original}",
                    status.get(Lang::Ru)
                ),
                format!(
                    "Replacement: {error}. Rollback: {rollback}. {}. Original kept at {original}",
                    status.get(Lang::En)
                ),
            ));
        }
        bail!(msg!(
            "Замена отменена, оригинал возвращён: {error}",
            "Replacement cancelled, original restored: {error}"
        ));
    }
    Ok(fs::remove_dir_all(hold).err().map(|e| {
        msg!(
            "Старая папка осталась в {}: {e}",
            "Old folder retained at {}: {e}",
            display(hold)
        )
    }))
}
