//! Static labels are selected at paint time. Messages crossing the worker
//! boundary retain both translations, including the original filenames.
use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Lang {
    #[default]
    Ru,
    En,
}

impl Lang {
    pub fn t<'a>(self, ru: &'a str, en: &'a str) -> &'a str {
        match self {
            Self::Ru => ru,
            Self::En => en,
        }
    }

    fn path() -> Option<PathBuf> {
        let base = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        base.is_absolute()
            .then(|| base.join("WTSAC").join("language.txt"))
    }

    fn read(path: &Path) -> Option<Self> {
        match fs::read_to_string(path).ok()?.trim() {
            "ru" => Some(Self::Ru),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|path| Self::read(&path))
            .unwrap_or_else(|| {
                // SAFETY: this Windows API has no parameters or preconditions.
                let ui = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
                // Primary language ID, independent of the regional sublanguage.
                if ui & 0x3ff == 0x19 {
                    Self::Ru
                } else {
                    Self::En
                }
            })
    }

    fn write(self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, self.t("ru", "en"))
    }

    pub fn save(self) -> io::Result<()> {
        let path = Self::path().ok_or_else(|| io::Error::other("LOCALAPPDATA"))?;
        self.write(&path)
    }
}

#[derive(Clone, Debug)]
pub struct Text {
    ru: String,
    en: String,
}

impl Text {
    pub fn new(ru: impl Into<String>, en: impl Into<String>) -> Self {
        Self {
            ru: ru.into(),
            en: en.into(),
        }
    }

    pub fn get(&self, lang: Lang) -> &str {
        lang.t(&self.ru, &self.en)
    }

    pub fn error(error: &anyhow::Error) -> Self {
        let render = |lang| {
            error
                .chain()
                .map(|part| match part.downcast_ref::<Self>() {
                    Some(message) => message.get(lang).to_owned(),
                    None => part.to_string(),
                })
                .collect::<Vec<_>>()
                .join(": ")
        };
        Self::new(render(Lang::Ru), render(Lang::En))
    }

    pub fn prefix(self, ru: &str, en: &str) -> Self {
        Self::new(format!("{ru}{}", self.ru), format!("{en}{}", self.en))
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.ru)
    }
}

impl std::error::Error for Text {}

/// Use only for messages that must outlive the currently selected language.
macro_rules! msg {
    ($ru:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::Text::new(format!($ru $(, $arg)*), format!($en $(, $arg)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("WTSAC/language.txt");
        assert_eq!(Lang::read(&path), None);
        for lang in [Lang::En, Lang::Ru] {
            lang.write(&path).unwrap();
            assert_eq!(Lang::read(&path), Some(lang));
        }
        fs::write(&path, "??").unwrap();
        assert_eq!(Lang::read(&path), None);
    }

    #[test]
    fn error_context_preserves_user_paths() {
        let error = anyhow::Error::new(msg!("Ошибка DDS", "DDS error")).context("Пример.dds");
        let text = Text::error(&error);
        assert_eq!(text.get(Lang::En), "Пример.dds: DDS error");
        assert_eq!(text.get(Lang::Ru), "Пример.dds: Ошибка DDS");
    }
}
