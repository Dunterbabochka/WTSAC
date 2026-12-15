use crate::dds::{self, Texture};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, Metadata},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};
use walkdir::WalkDir;

pub const BACKUP: &str = "WTSAC_Backup";

#[derive(Clone, Debug)]
pub struct Skin {
    pub root: PathBuf,
    pub textures: Vec<Texture>,
}

pub fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
pub fn display(path: &Path) -> String {
    let path = path.to_string_lossy();
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.trim_start_matches(r"\\?\").to_string()
    }
}
pub fn in_backup(path: &Path) -> bool {
    path.iter().any(|part| part.eq_ignore_ascii_case(BACKUP))
}
pub fn link(meta: &Metadata) -> bool {
    meta.file_attributes() & 0x400 != 0
}

pub fn check_dir(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_dir() && !link(&meta),
        msg!(
            "Недопустимая папка или ссылка: {}",
            "Invalid folder or link: {}",
            display(path)
        )
    );
    Ok(())
}

pub fn ext(path: &Path, suffix: &str) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(suffix))
}

#[derive(PartialEq, Eq, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub len: u64,
    pub modified: SystemTime,
}
#[derive(PartialEq, Eq, Debug, Default)]
pub struct Tree {
    pub dirs: Vec<PathBuf>,
    pub files: Vec<Entry>,
}

pub fn manifest(root: &Path) -> Result<Tree> {
    check_dir(root)?;
    let mut tree = Tree::default();
    for entry in WalkDir::new(root)
        .min_depth(1)
        .follow_links(false)
        .sort_by_file_name()
    {
        let entry = entry?;
        let path = entry.path();
        let meta = fs::symlink_metadata(path)?;
        ensure!(
            !link(&meta),
            msg!(
                "Ссылка в папке скина: {}",
                "Link inside skin folder: {}",
                display(path)
            )
        );
        let path = path.strip_prefix(root)?.to_owned();
        if meta.is_dir() {
            tree.dirs.push(path);
        } else {
            ensure!(
                meta.is_file(),
                msg!(
                    "Необычный тип файла: {}",
                    "Unexpected file type: {}",
                    display(&path)
                )
            );
            tree.files.push(Entry {
                path,
                len: meta.len(),
                modified: meta.modified()?,
            });
        }
    }
    Ok(tree)
}

pub fn scan(root: &Path) -> Result<Skin> {
    check_dir(root)?;
    let root = root.canonicalize()?;
    ensure!(
        !in_backup(&root) && root.parent().is_some(),
        msg!(
            "Недопустимый путь скина: {}",
            "Invalid skin path: {}",
            display(&root)
        )
    );
    let tree = manifest(&root)?;
    let textures: Vec<_> = tree
        .files
        .into_iter()
        .filter(|f| ext(&f.path, "dds") && !in_backup(&f.path))
        .map(|f| Texture {
            spec: dds::inspect(&root.join(&f.path)).map_err(|e| crate::i18n::Text::error(&e)),
            path: f.path,
            len: f.len,
        })
        .collect();
    ensure!(
        !textures.is_empty(),
        msg!(
            "В папке нет DDS: {}",
            "No DDS files in folder: {}",
            display(&root)
        )
    );
    Ok(Skin { root, textures })
}

pub fn discover(path: &Path, parent: bool) -> Result<Vec<PathBuf>> {
    check_dir(path)?;
    let mut dirs = vec![];
    for child in fs::read_dir(path).with_context(|| display(path))? {
        let child = child?.path();
        let meta = fs::symlink_metadata(&child)?;
        if link(&meta) || in_backup(&child) {
            continue;
        }
        if !parent && meta.is_file() && (ext(&child, "dds") || ext(&child, "blk")) {
            return Ok(vec![path.to_owned()]);
        }
        if meta.is_dir() {
            dirs.push(child);
        }
    }
    dirs.sort();
    Ok(dirs)
}

// Resolve existing ancestors before creating anything. A junction or '..' in the
// output path must not cause temporary files to appear inside a source skin.
pub fn output_path(path: &Path, sources: &[PathBuf]) -> Result<PathBuf> {
    ensure!(
        !path.as_os_str().is_empty(),
        msg!("Выберите папку результата", "Choose an output folder")
    );
    let absolute = std::path::absolute(path)?;
    let mut existing = absolute.as_path();
    while !existing.try_exists()? {
        existing = existing
            .parent()
            .ok_or_else(|| msg!("Нет родительской папки", "Missing parent folder"))?;
    }
    ensure!(
        existing.is_dir(),
        msg!("Путь не является папкой", "The path is not a folder")
    );
    let target = existing
        .canonicalize()?
        .join(absolute.strip_prefix(existing)?);
    for root in sources {
        ensure!(
            !target.starts_with(root),
            msg!(
                "Папка результата внутри скина «{}»",
                "The output folder is inside the skin “{}”",
                name(root)
            )
        );
    }
    Ok(target)
}
