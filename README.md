<p align="center">
  <img src="docs/media/banner-en.png" width="100%" alt="WTSAC — resize War Thunder skins on Windows x64">
</p>

<p align="center">
  <strong><a href="https://github.com/Dunterbabochka/WTSAC/releases/download/v1.1.0/WTSAC-v1.1.0-windows-x64.zip">Download v1.1.0 · Windows x64</a></strong>
  &nbsp; · &nbsp; <a href="#quick-start">Quick start</a>
  &nbsp; · &nbsp; <a href="#compare-textures">Compare textures</a>
  &nbsp; · &nbsp; <a href="docs/media/README.md">Gallery</a>
  &nbsp; · &nbsp; <a href="CHANGELOG.md">Changelog</a>
  &nbsp; · &nbsp; <a href="docs/README.ru.md">На русском</a>
</p>

# War Thunder Skin Auto Compression

**WTSAC** resizes a whole folder of War Thunder user skins in one pass. Click a skin to see how each DDS texture will change, then save a separate copy or replace the original with a verified backup. Folder structure and `.blk` files are preserved.

![English interface showing the skin list, DDS conversion plan, and memory estimates before and after processing](docs/media/interface-en.png)

*Three sample skins, 30 DDS files. At 2048 px, WTSAC would resize 21 textures and copy the other nine. Estimated texture memory falls from **414 MiB to 93 MiB**. [View in Russian](docs/media/interface-ru.png).*

## Quick start

1. Extract the [Windows x64 ZIP](https://github.com/Dunterbabochka/WTSAC/releases/download/v1.1.0/WTSAC-v1.1.0-windows-x64.zip) and run `WTSAC.exe`. No installer is needed. Switch between **EN** and **RU** in the title bar at any time. WTSAC remembers your choice.
2. Drag a skin folder, several folders or your entire `UserSkins` directory into the window. Tick the skins you want to process. Click a row to inspect its textures.
3. Start with **2048** for DXT1 or DXT5 skins. For large RGBA8 textures, [compare 4096 with DXT5](#compare-textures). Check **VRAM before** and **VRAM after**.
4. Choose **Save copies → Browse…** and select a separate output directory, such as `C:\Skins\Optimized`.
5. Click **Process selected skins**. Read the report at the bottom and check the copy in the game before replacing originals.

> [!TIP]
> **Start button disabled?** Dropping a folder can fill in its parent as the output path. WTSAC skips skin folders that already exist there. Choose a new destination outside the selected skins.

## Compare textures

**2K BGRA8 and 4K DXT5 both use 16 MiB** for one square texture at the base level. In this example, the small “NO STEP” lettering is easier to read in 4K. DXT5 can add block artifacts to smooth shading.

![Flight 11 at equal memory use, with the same lettering enlarged on both sides](docs/media/flight-11-en.png)

To try this on an uncompressed 8K texture, make two copies from the original. Use **2048** with both checkboxes off, then **4096** with **Compress RGBA to DXT5** enabled. Use separate output folders. For mixed skins, compare the total estimate, which includes mipmaps.

[Compare with the 8K original](docs/media/README.md) · [Download offline comparisons · EN / RU](https://github.com/Dunterbabochka/WTSAC/releases/download/v1.1.0/WTSAC-v1.1.0-comparisons.zip)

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
| **Compress RGBA to DXT5** | Converts uncompressed textures to DXT5 even when they already fit the preset. Existing DXT1 and DXT5 files keep their formats. |
| **Preserve edges: RGBA8** | Applies Lanczos3 at full input resolution and saves resized textures as uncompressed RGBA8. Useful for lettering and decals. Textures that fit the limit retain their format. |

WTSAC filters the color and alpha channels independently to preserve RGB data under fully transparent pixels. It rebuilds existing mip chains up to the number of levels the new dimensions allow. Yellow rows indicate unsupported formats or damaged DDS headers. Hover for details. WTSAC copies these files unchanged.

## Keep your originals

**Save copies** writes to a separate destination. **Replace in place** replaces each selected folder after confirmation. The default backup is a ZIP in `WTSAC_Backup` next to the original skin. You can also choose a full folder copy or disable backups.

Before replacement, WTSAC stages the result, decodes converted textures, compares copied files and verifies the backup against the originals. If installation fails, it attempts to restore the original folder. Check the log for recovery paths.

- **Restore a skin** by extracting the ZIP to a temporary directory, moving the current skin aside and putting the original folder back under its original name.
- **Cancel a batch** with **Cancel**. Pending work stops and active operations finish or stop at a checkpoint. Completed skins remain on disk.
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

[Project history](CHANGELOG.md) · [Python source archive](https://github.com/Dunterbabochka/WTSAC/tree/legacy/python) · [Logo studies](docs/branding/README.md) · [Media and sample credits](docs/media/README.md)

The interface uses [egui](https://github.com/emilk/egui). Texture processing uses [bcdec_rs](https://crates.io/crates/bcdec_rs), [fast_image_resize](https://crates.io/crates/fast_image_resize) and [Rayon](https://github.com/rayon-rs/rayon). WTSAC embeds Microsoft's [DirectXTex Texconv](https://github.com/microsoft/DirectXTex) for BC encoding and mipmap generation. The [DirectXTex license](vendor/DirectXTex-LICENSE.txt) is included in the Windows package.

WTSAC is an independent community utility for local user skin files. It is not affiliated with or endorsed by Gaijin.
