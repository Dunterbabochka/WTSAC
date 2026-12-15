# WTSAC changelog

WTSAC started with a collection of War Thunder skins that used 8192 × 8192 textures. A single DXT5 texture at that size takes 64 MiB before mipmaps. The first goal was to see which files were using that memory and make smaller copies of several skins at once.

[Windows releases](https://github.com/Dunterbabochka/WTSAC/releases) · [Python source archive](https://github.com/Dunterbabochka/WTSAC/tree/legacy/python) · [User guide](README.md)

## [1.1.0](https://github.com/Dunterbabochka/WTSAC/releases/tag/v1.1.0) · 2026-12-15

- **English and Russian.** Switch languages from the title bar without restarting or losing a selection. The interface, processing messages and earlier log entries follow the selected language. WTSAC starts in Russian on Russian-language Windows and English elsewhere. The choice is saved in `%LOCALAPPDATA%\WTSAC\language.txt`.
- **Window controls.** Minimize, maximize, restore and close from the header. Drag a free area to move the window, double-click to maximize or restore, or drag an edge to resize. Closing during a batch prompts the user to cancel processing first.
- **Mipmap icon.** The executable, window, title bar and drop area use the [selected design](docs/branding/README.md).
- **Texture comparisons.** The [gallery](docs/media/README.md) compares 8K, 4K and 2K textures and shows when 4K DXT5 can preserve lettering at the same memory cost as 2K BGRA8. Both languages have updated [interface previews](docs/media/interface-en.png) and offline comparisons.

[Changes since 1.0.0](https://github.com/Dunterbabochka/WTSAC/compare/v1.0.0...v1.1.0) · [Original 1.0.0 screenshot](docs/preview.png)

## [1.0.0](https://github.com/Dunterbabochka/WTSAC/releases/tag/v1.0.0) · 2026-12-14

**First GitHub release.** The Windows application moved from Python, PySide6 and Pillow to Rust and egui. It kept the Russian interface, the three size presets, the DDS preview and both save modes. The portable ZIP includes the executable, a bilingual quick start and the DirectXTex license.

### Processing and performance

- A shared Rayon pool now processes textures within a single skin as well as across skins. Automatic and manual worker counts share a memory budget for large conversions.
- The resize filter selects AVX2, SSE4.1 or a scalar path at runtime. The interface lets users disable SIMD for comparison.
- For a standard 8K to 2K conversion, the decoder averages pixels inside BC blocks before the Lanczos3 pass. This cuts the intermediate RGBA buffer from 256 MiB to 64 MiB. Edge mode still filters the full image.
- Microsoft DirectXTex remains the encoder for DXT1 and DXT5 and regenerates mipmaps. The new decode and resize paths can produce slightly different pixel values from the Python version.

**One local comparison** used the same skin, a 2048 px limit and copy mode. Both builds resized 10 of 16 DDS files. The six remaining textures and the `.blk` file matched byte for byte.

| Build | Work distribution | Elapsed time |
| --- | --- | ---: |
| Final Python build | One skin, files processed in sequence | 10.41 s |
| Rust 1.0.0 | One skin, six automatic workers, AVX2 | 1.41 s |

That run was about **7.4× faster**. It measured the combined changes to decoding, filtering and scheduling on one machine. Other skins, CPUs and storage devices can give different results.

### File handling

- Both save modes now build a file list, preserve empty directories and check for source changes before publishing the result. Directory traversal errors stop the affected skin.
- Before replacing a skin, WTSAC verifies the staged textures and any requested backup. If installation fails, it keeps the completed backup and attempts to restore the original folder.
- Cubemaps and volume textures are flagged and copied unchanged so a resize cannot silently discard faces or slices.

## Before Git · Python development

These dates come from development notes, local builds and tests. They use Moscow time (UTC+3). The [archive commit](https://github.com/Dunterbabochka/WTSAC/commit/dc389b8e96cbddef4b5669d6afefa88dc2d1c480) preserves the final Python source in one snapshot. Earlier milestones have no separate Git tags.

### 2026-12-06 · Parallel batches

- Added an integer reduction pass for standard downscales of 4× or more. Edge mode retained the full-resolution Lanczos pass.
- Enabled up to four skins to run concurrently, with shared progress and cancellation. Overlapping replacement paths and matching output names stayed in selection order.
- Moved the minimize and close buttons into a draggable window header.

In a four-skin test with one 8K texture per skin, the time to resize the batch to 2K fell from **5.32 s to 2.03 s**. Files inside each skin still ran in sequence, so a single skin could only use one worker.

### 2026-10-09 · Two layouts for 32-bit DDS files

A skin with 20 uncompressed textures exposed a second channel order. The preview had treated valid RGBA data as unsupported “RGB 32 bit” files. WTSAC learned to recognize both RGBA and BGRA byte layouts, estimate their memory use, resize them and optionally encode them as DXT5. All 20 headers were recognized. Conversion tests covered a sample of each layout.

### 2026-10-03 · DXT1 / BC1 support

An orange warning on 19 of 20 textures revealed why a skin's memory estimate was too low. Only its DXT5 texture contributed to the total. WTSAC added BC1 block accounting, resizing, one-bit transparency and mipmap handling. Standard processing kept DXT1 output, even when RGBA-to-DXT5 compression was enabled.

### 2026-10-02 · Reliability review

The review identified three risks in the Python version. An incomplete rollback could trigger deletion of a verified ZIP backup, an unreadable subfolder could disappear from a copy, and a cubemap could be reduced to a single face. The Rust release addressed all three in its [file handling changes](#file-handling).

### 2026-09-26 · First Windows builds

- **Batch preview.** The first PySide6 application accepted dropped folders, showed texture dimensions and estimated VRAM, and wrote separate copies. The 4096, 2048 and 1024 px presets capped the longest side while preserving aspect ratio. Initial formats were DXT5 and uncompressed BGRA.
- **Black skins.** Resizing had erased RGB values where alpha was zero. Filtering each channel independently preserved colors the game still used. The DXT5 header also received the correct data size.
- **Fine edges.** Visible artifacts on an 8K to 2K resize led to the switch to DirectXTex for DXT5 encoding and an optional RGBA8 mode for sharp outlines. On one skin, the estimated footprint fell from 592 MiB to about 52 MiB in DXT5 or 160 MiB in RGBA8.
- **Replacement and recovery.** Added a confirmation step, staging, rollback and a verified ZIP backup by default. Users could also choose a folder backup. Copy mode remained the default.
- **Layout and mipmaps.** Moving settings to the right gave the skin and texture tables more room. A sample with 14 skipped DDS files prompted support for rebuilding mip chains and counting every level in the preview.

**BC7 experiment.** A trial DDS decoded correctly outside the game, but the test skin did not display the expected artwork in War Thunder. BC7 stayed out of the available presets.
