//! DDS metadata, memory accounting and conversion plans. Scanning never loads pixels.
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Bc1,
    Bc3,
    Rgba,
    Bgra,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bc1 => "DXT1 / BC1",
            Self::Bc3 => "DXT5 / BC3",
            Self::Rgba | Self::Bgra => "RGBA8",
        }
    }

    pub fn raw(self) -> bool {
        matches!(self, Self::Rgba | Self::Bgra)
    }

    pub fn bytes(self, w: u32, h: u32) -> u64 {
        let (w, h) = (u64::from(w), u64::from(h));
        if self.raw() {
            w * h * 4
        } else {
            w.div_ceil(4) * h.div_ceil(4) * if self == Self::Bc1 { 8 } else { 16 }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    pub w: u32,
    pub h: u32,
    pub fmt: Format,
    pub levels: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub limit: u32,
    pub compress: bool,
    pub contours: bool,
    pub simd: bool,
    pub workers: usize, // zero = automatic
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            limit: 4096,
            compress: false,
            contours: false,
            simd: true,
            workers: 0,
        }
    }
}

impl Spec {
    pub fn bytes(self) -> u64 {
        (0..self.levels)
            .map(|i| self.fmt.bytes((self.w >> i).max(1), (self.h >> i).max(1)))
            .sum()
    }
    pub fn plan(self, s: Settings) -> Self {
        let side = self.w.max(self.h);
        let shrink = side > s.limit;
        let scale = |v: u32| {
            if shrink {
                (v as f64 * s.limit as f64 / side as f64)
                    .round_ties_even()
                    .max(1.) as u32
            } else {
                v
            }
        };
        let (w, h) = (scale(self.w), scale(self.h));
        let fmt = if s.contours && shrink {
            Format::Bgra
        } else if !s.contours && s.compress && self.fmt.raw() {
            Format::Bc3
        } else if self.fmt.raw() && shrink {
            Format::Bgra
        } else {
            self.fmt
        };
        Self {
            w,
            h,
            fmt,
            levels: self.levels.min(w.max(h).ilog2() + 1),
        }
    }
    pub fn size(self) -> String {
        format!("{}×{}", self.w, self.h)
    }
}

#[derive(Clone, Debug)]
pub struct Texture {
    pub path: PathBuf,
    pub len: u64,
    pub spec: Result<Spec, crate::i18n::Text>,
}

fn parse(header: &[u8; 128], len: u64) -> Result<Spec> {
    let get = |pos: usize| u32::from_le_bytes(header[pos..pos + 4].try_into().unwrap());
    ensure!(
        &header[..4] == b"DDS " && get(4) == 124 && get(76) == 32,
        msg!("Некорректный заголовок DDS", "Invalid DDS header")
    );
    let (w, h) = (get(16), get(12));
    ensure!(
        (1..=32768).contains(&w) && (1..=32768).contains(&h),
        msg!(
            "Недопустимое разрешение {w}×{h}",
            "Invalid dimensions {w}×{h}"
        )
    );
    ensure!(
        get(112) == 0 && get(24) <= 1,
        msg!(
            "Кубические и объёмные текстуры не поддерживаются",
            "Cubemaps and volume textures are unsupported"
        )
    );
    let levels = get(28).max(1);
    ensure!(
        levels <= w.max(h).ilog2() + 1,
        msg!("Некорректное число mipmap", "Invalid mipmap count")
    );
    let flags = get(80);
    let fmt = if flags & 4 != 0 {
        match &header[84..88] {
            b"DXT1" => Format::Bc1,
            b"DXT5" => Format::Bc3,
            code => anyhow::bail!(msg!(
                "Не поддерживается FourCC {}",
                "Unsupported FourCC {}",
                String::from_utf8_lossy(code)
            )),
        }
    } else {
        ensure!(
            flags & 0x41 == 0x41 && get(88) == 32 && get(96) == 0xff00 && get(104) == 0xff000000,
            msg!(
                "Не поддерживается формат RGB ({} бит)",
                "Unsupported RGB format ({} bit)",
                get(88)
            )
        );
        ensure!(
            get(8) & 8 == 0 || get(20) == 0 || get(20) == w * 4,
            msg!("Нестандартный шаг строки DDS", "Unsupported DDS row pitch")
        );
        match (get(92), get(100)) {
            (0xff, 0xff0000) => Format::Rgba,
            (0xff0000, 0xff) => Format::Bgra,
            _ => anyhow::bail!(msg!(
                "Нестандартные маски RGBA",
                "Unsupported RGBA channel masks"
            )),
        }
    };
    let spec = Spec { w, h, fmt, levels };
    ensure!(
        len >= 128 + spec.bytes(),
        msg!("Данные текстуры обрезаны", "Truncated texture data")
    );
    Ok(spec)
}

pub fn read_header(input: &mut File) -> Result<Spec> {
    let mut header = [0; 128];
    if let Err(e) = input.read_exact(&mut header) {
        if e.kind() == std::io::ErrorKind::UnexpectedEof {
            anyhow::bail!(msg!("Неполный заголовок DDS", "Truncated DDS header"));
        }
        return Err(e.into());
    }
    parse(&header, input.metadata()?.len())
}

pub fn inspect(path: &Path) -> Result<Spec> {
    read_header(&mut File::open(path)?)
}

/// A single, tightly packed 32-bit image. Texconv generates the final mip chain if needed.
pub fn raw_header(w: u32, h: u32, order: Format) -> [u8; 128] {
    let mut header = [0u8; 128];
    header[..4].copy_from_slice(b"DDS ");
    let (r, b) = if order == Format::Bgra {
        (0xff0000, 0xff)
    } else {
        (0xff, 0xff0000)
    };
    for (pos, value) in [
        (4, 124),
        (8, 0x100f),
        (12, h),
        (16, w),
        (20, w * 4),
        (28, 1),
        (76, 32),
        (80, 0x41),
        (88, 32),
        (92, r),
        (96, 0xff00),
        (100, b),
        (104, 0xff000000),
        (108, 0x1000),
    ] {
        header[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
    }
    header
}
