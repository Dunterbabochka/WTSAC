//! Decode the base level, filter RGBA independently, then rebuild the DDS.
use crate::dds::{self, Format, Settings, Spec};
use anyhow::{Result, ensure};
use fast_image_resize::{
    CpuExtensions, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image,
};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::TempDir;

pub fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(
        !cancel.load(Ordering::Relaxed),
        msg!("Обработка отменена", "Processing cancelled")
    );
    Ok(())
}

pub fn cpu_name() -> &'static str {
    match CpuExtensions::default() {
        #[cfg(target_arch = "x86_64")]
        CpuExtensions::Avx2 => "AVX2",
        #[cfg(target_arch = "x86_64")]
        CpuExtensions::Sse4_1 => "SSE4.1",
        #[cfg(target_arch = "aarch64")]
        CpuExtensions::Neon => "NEON",
        _ => "Scalar",
    }
}

// Reduce complete 4x4 blocks before storing them. A typical 8K -> 2K conversion
// then needs a 64 MiB intermediate image instead of 256 MiB.
fn reduce_block<const N: usize>(block: &[u8; 64], out: &mut [u8; 64]) {
    const { assert!(N == 2 || N == 4) };
    for y in 0..4 / N {
        for x in 0..4 / N {
            for c in 0..4 {
                let mut sum = 0u16;
                for dy in 0..N {
                    for dx in 0..N {
                        sum += block[(y * N + dy) * 16 + (x * N + dx) * 4 + c] as u16;
                    }
                }
                out[(y * (4 / N) + x) * 4 + c] =
                    ((sum + (N * N / 2) as u16) / (N * N) as u16) as u8;
            }
        }
    }
}

fn decode_bc(
    input: &mut File,
    s: Spec,
    step: usize,
    cancel: &AtomicBool,
) -> Result<Image<'static>> {
    let (width, height) = (s.w as usize / step, s.h as usize / step);
    let stride = width * 4;
    let tile = 4 / step;
    let block_bytes = if s.fmt == Format::Bc1 { 8 } else { 16 };
    let mut image = Image::new(width as u32, height as u32, PixelType::U8x4);
    let mut row = vec![0; s.w.div_ceil(4) as usize * block_bytes];
    let mut previous = [0; 16];
    let mut valid = false;
    let mut pixels = [0; 64];
    for dest in image.buffer_mut().chunks_mut(tile * stride) {
        check_cancel(cancel)?;
        input.read_exact(&mut row)?;
        for (x, bc) in row.chunks_exact(block_bytes).enumerate() {
            if !valid || &previous[..block_bytes] != bc {
                previous[..block_bytes].copy_from_slice(bc);
                valid = true;
                let mut raw = [0; 64];
                if s.fmt == Format::Bc1 {
                    bcdec_rs::bc1(bc, &mut raw, 16);
                } else {
                    bcdec_rs::bc3(bc, &mut raw, 16);
                }
                match step {
                    2 => reduce_block::<2>(&raw, &mut pixels),
                    4 => reduce_block::<4>(&raw, &mut pixels),
                    _ => pixels = raw,
                }
            }
            let offset = x * tile * 4;
            let count = (tile * 4).min(stride - offset);
            for (dst, src) in dest
                .chunks_exact_mut(stride)
                .zip(pixels.chunks_exact(tile * 4))
            {
                dst[offset..offset + count].copy_from_slice(&src[..count]);
            }
        }
    }
    Ok(image)
}

fn filter(src: &Image<'_>, w: u32, h: u32, kind: FilterType, simd: bool) -> Result<Image<'static>> {
    let mut dst = Image::new(w, h, PixelType::U8x4);
    let mut resizer = Resizer::new();
    if !simd {
        // SAFETY: the scalar implementation has no target feature requirements.
        unsafe { resizer.set_cpu_extensions(CpuExtensions::None) };
    }
    // Never premultiply. Game textures can contain important RGB even at A=0.
    let opts = ResizeOptions::new()
        .use_alpha(false)
        .resize_alg(ResizeAlg::Convolution(kind));
    resizer.resize(src, &mut dst, &opts)?;
    Ok(dst)
}

pub fn decode(
    path: &Path,
    src: Spec,
    dst: Spec,
    settings: Settings,
    cancel: &AtomicBool,
) -> Result<Image<'static>> {
    let mut input = File::open(path)?;
    ensure!(
        dds::read_header(&mut input)? == src,
        msg!(
            "DDS изменился после сканирования",
            "DDS file changed after scanning"
        )
    );
    let ratio = (src.w / dst.w).min(src.h / dst.h);
    let step = if settings.contours || !src.w.is_multiple_of(4) || !src.h.is_multiple_of(4) {
        1
    } else if ratio >= 8 {
        4
    } else if ratio >= 4 {
        2
    } else {
        1
    };
    let mut image = if src.fmt.raw() {
        let mut data = Image::new(src.w, src.h, PixelType::U8x4);
        for chunk in data.buffer_mut().chunks_mut(1024 * 1024) {
            check_cancel(cancel)?;
            input.read_exact(chunk)?;
        }
        if step > 1 {
            filter(
                &data,
                src.w / step,
                src.h / step,
                FilterType::Box,
                settings.simd,
            )?
        } else {
            data
        }
    } else {
        decode_bc(&mut input, src, step as usize, cancel)?
    };
    check_cancel(cancel)?;
    if (image.width(), image.height()) != (dst.w, dst.h) {
        image = filter(&image, dst.w, dst.h, FilterType::Lanczos3, settings.simd)?;
    }
    if src.fmt == Format::Bgra {
        for p in image.buffer_mut().as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
    }
    Ok(image)
}

pub fn write_raw(path: &Path, w: u32, h: u32, fmt: Format, pixels: &[u8]) -> Result<()> {
    ensure!(
        fmt.raw() && pixels.len() as u64 == fmt.bytes(w, h),
        msg!(
            "Недопустимый размер буфера RGBA",
            "Invalid RGBA buffer size"
        )
    );
    let mut file = File::create(path)?;
    file.write_all(&dds::raw_header(w, h, fmt))?;
    file.write_all(pixels)?;
    Ok(())
}

/// One private copy per batch, shared read-only by all workers.
pub struct Encoder(TempDir);
impl Encoder {
    pub fn new() -> Result<Self> {
        let dir = tempfile::Builder::new().prefix("wtsac-").tempdir()?;
        fs::write(
            dir.path().join("texconv.exe"),
            include_bytes!("../vendor/texconv.exe"),
        )?;
        Ok(Self(dir))
    }

    pub fn save(&self, mut image: Image<'_>, target: &Path, s: Spec, normal: bool) -> Result<()> {
        ensure!(
            (image.width(), image.height()) == (s.w, s.h),
            msg!(
                "Неверные размеры результата",
                "Unexpected output dimensions"
            )
        );
        if s.fmt.raw() && s.levels == 1 {
            if s.fmt == Format::Bgra {
                for p in image.buffer_mut().as_chunks_mut::<4>().0 {
                    p.swap(0, 2);
                }
            }
            return write_raw(target, s.w, s.h, s.fmt, image.buffer());
        }
        let work = tempfile::tempdir_in(
            target
                .parent()
                .ok_or_else(|| msg!("Нет папки назначения", "Missing destination folder"))?,
        )?;
        let source = work.path().join("texture.dds");
        let out = work.path().join("output");
        fs::create_dir(&out)?;
        write_raw(&source, s.w, s.h, Format::Rgba, image.buffer())?;
        drop(image);
        let format = match s.fmt {
            Format::Bc1 => "BC1_UNORM",
            Format::Bc3 => "BC3_UNORM",
            Format::Bgra => "B8G8R8A8_UNORM",
            Format::Rgba => "R8G8B8A8_UNORM",
        };
        let mut command = Command::new(self.0.path().join("texconv.exe"));
        command
            .current_dir(work.path())
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .args([
                "-nologo",
                "-f",
                format,
                "-m",
                &s.levels.to_string(),
                "-dx9",
                "-o",
                "output",
                "-y",
            ]);
        if s.levels > 1 {
            command.arg("-sepalpha");
        }
        if normal && !s.fmt.raw() {
            command.args(["-bc", "u"]);
        }
        let result = command.arg("texture.dds").output().map_err(|e| {
            msg!(
                "Не удалось запустить DirectXTex: {e}",
                "Failed to launch DirectXTex: {e}"
            )
        })?;
        ensure!(
            result.status.success(),
            "DirectXTex ({format}): {} {}",
            String::from_utf8_lossy(&result.stderr),
            String::from_utf8_lossy(&result.stdout)
        );
        let encoded = out.join("texture.dds");
        {
            let mut file = File::options().write(true).open(&encoded)?;
            let pitch = if s.fmt.raw() {
                s.w * 4
            } else {
                s.fmt.bytes(s.w, s.h) as u32
            };
            file.seek(SeekFrom::Start(20))?;
            file.write_all(&pitch.to_le_bytes())?;
            file.seek(SeekFrom::Start(28))?;
            file.write_all(&s.levels.to_le_bytes())?;
        }
        ensure!(
            dds::inspect(&encoded)? == s,
            msg!(
                "Неверный формат результата DirectXTex",
                "Unexpected DirectXTex output format"
            )
        );
        fs::rename(encoded, target)?;
        Ok(())
    }
}
