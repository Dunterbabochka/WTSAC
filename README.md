<p align="center">
  <img src="docs/banner.svg" width="100%" alt="WTSAC — War Thunder Skin Auto Compression for Windows x64">
</p>

<p align="center">
  <strong><a href="https://github.com/Dunterbabochka/WTSAC/releases/latest">Download for Windows x64</a></strong>
  &nbsp; · &nbsp; <a href="#quick-start">Quick start</a>
  &nbsp; · &nbsp; <a href="#choose-a-preset">Presets</a>
  &nbsp; · &nbsp; <a href="CHANGELOG.md">Changelog</a>
  &nbsp; · &nbsp; <a href="https://github.com/Dunterbabochka/WTSAC/tree/legacy/python">Python archive</a>
  &nbsp; · &nbsp; <a href="docs/README.ru.md">На русском</a>
</p>

# WTSAC

Resize a whole folder of **War Thunder user skins** in one pass. Preview the dimensions, format and estimated video memory of every DDS texture before writing a file. WTSAC keeps the folder structure and copies your `.blk` files unchanged.

One **8192 × 8192** DXT5 texture takes **64 MiB** at its base level. At **2048 × 2048** it takes **4 MiB** in the same format. The preview also counts mipmaps, so you can see what the change means across a collection.

![WTSAC showing a 2048 px batch of three sample skins, with estimated VRAM falling from 414 to 93 MiB](docs/preview.png)

*Preview with sample data. The interface is in Russian. The steps below include the exact button labels.*

## Quick start

1. Download the **Windows x64 ZIP** from [Releases](https://github.com/Dunterbabochka/WTSAC/releases/latest), extract it and run `WTSAC.exe`. No installer, Python or Rust toolchain is required.
2. Drag a skin folder, several folders or your entire `UserSkins` directory into the window. Tick the skins you want to process. Click a row to inspect its textures.
3. Choose **2048** for a first pass. Leave **Потоки** (threads) on **Авто** and **SIMD** enabled. Review the **VRAM до** (before) and **VRAM после** (after) estimates.
4. Select **Копии** (copies). Click **Обзор…** (browse) and pick a separate output directory, such as `C:\Skins\Optimized`.
5. Click **Обработать выбранные скины** (process selected skins). Check the report at the bottom, then try the processed copy in the game.

> [!TIP]
> **Start button disabled?** Dropping a folder can fill in its parent as the output path. WTSAC skips skin folders that already exist there. Choose a new destination outside the selected skins.

## Choose a preset

The preset caps the longest side and keeps the aspect ratio. Smaller textures stay at their original resolution.

| Longest side | When to use it | DXT1 / BC1 | DXT5 / BC3 | RGBA8 |
| --- | --- | ---: | ---: | ---: |
| **4096 px** | Keep fine lettering and panel lines | 8 MiB | 16 MiB | 64 MiB |
| **2048 px** | Balance detail and memory use | 2 MiB | 4 MiB | 16 MiB |
| **1024 px** | Minimize the texture footprint | 0.5 MiB | 1 MiB | 4 MiB |

*Values are for one square texture without mipmaps. Actual in-game VRAM usage can differ.*

### Choose the output format

| Setting | What happens |
| --- | --- |
| **Default** | DXT1 stays DXT1, DXT5 stays DXT5, and uncompressed RGBA8 stays uncompressed. Both RGBA and BGRA byte layouts are supported. |
| **Сжимать RGBA в DXT5** · Compress RGBA | Converts uncompressed textures to DXT5 even when they already fit the preset. This saves space at the cost of some detail. |
| **Контуры: RGBA8** · Preserve edges | Applies Lanczos3 at full input resolution and saves resized textures as uncompressed RGBA8. Useful for lettering and decals. Textures that fit the limit retain their format. |

WTSAC filters the color and alpha channels independently to preserve RGB data under fully transparent pixels. It rebuilds existing mip chains up to the number of levels the new dimensions allow. Yellow rows indicate unsupported formats or damaged DDS headers. Hover for details. WTSAC copies these files unchanged.

## Keep your originals

**Копии** writes to a separate destination. **Заменить на месте** replaces each selected folder after confirmation. The default backup is a ZIP in `WTSAC_Backup` next to the original skin. You can also choose a full folder copy or disable backups.

Before replacement, WTSAC stages the result, decodes converted textures, compares copied files and verifies the backup against the originals. If installation fails, it attempts to restore the original folder. Check the log for recovery paths.

- **Restore a skin** by extracting the ZIP to a temporary directory, moving the current skin aside and putting the original folder back under its original name.
- **Cancel a batch** with **Отмена**. Pending work stops and active operations finish or stop at a checkpoint. Completed skins remain on disk.
- **Keep folders local.** WTSAC rejects symbolic links and junctions inside a skin.

## Performance

One Rayon pool processes files within a single skin and across multiple skins. Automatic mode uses half the available logical processors, rounded up, with an eight-worker ceiling. A memory budget limits how many large textures run at once. You can also choose a worker count manually.

On x64, the resize filter selects **AVX2**, **SSE4.1** or a scalar fallback at runtime. For common 8K to 2K conversions, the standard path averages pixels while decoding BC blocks, reducing the intermediate image from 256 MiB to 64 MiB.

<details>
<summary><strong>Run the optional 8K benchmark</strong></summary>

Supply a folder with four 8192 × 8192 DXT5 textures named `Body_C.dds`, `Body_N.dds`, `Turret_C.dds` and `Turret_N.dds`. The test uses temporary copies, times one and four workers with SIMD on and off, and compares output bytes across runs.

```powershell
$env:WTSAC_BENCH = 'C:\Skins\Benchmark'
cargo test --release --locked benchmark_8k -- --ignored --nocapture
```

</details>

## Build from source

Use Windows x64, a recent stable Rust toolchain with the MSVC target, Visual Studio C++ Build Tools and the Windows SDK. Run the following in PowerShell from the repository root.

```powershell
.\build.ps1 -Test
```

The script runs the tests, builds the release executable and runs its self-test before copying the executable and the DirectXTex license into `dist\`. The optional large-file benchmark runs separately.

<details>
<summary><strong>Development commands</strong></summary>

```powershell
. .\rust-env.ps1
cargo fmt --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
cargo run --release --locked
& .\dist\WTSAC.exe --self-test | Out-Null
$LASTEXITCODE
```

The self-test uses temporary files to exercise the interface, DDS conversion and replacement with ZIP backup. Exit code `0` means it passed.

</details>

## Credits

The interface uses [egui](https://github.com/emilk/egui). Texture processing uses [bcdec_rs](https://crates.io/crates/bcdec_rs), [fast_image_resize](https://crates.io/crates/fast_image_resize) and [Rayon](https://github.com/rayon-rs/rayon). WTSAC embeds Microsoft's [DirectXTex Texconv](https://github.com/microsoft/DirectXTex) for BC encoding and mipmap generation. The [DirectXTex license](vendor/DirectXTex-LICENSE.txt) is included in the Windows package.

WTSAC is an independent community utility for local user skin files. It is not affiliated with or endorsed by Gaijin.
