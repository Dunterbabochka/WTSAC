# WTSAC • Texture comparisons

[English guide](../../README.md) · [Инструкция на русском](../README.ru.md) · [Download offline comparisons](https://github.com/Dunterbabochka/WTSAC/releases/download/v1.1.0/WTSAC-v1.1.0-comparisons.zip)

## What fits in 16 MiB?

WTSAC processed the same 8K original twice, once at 2048 px without compression and once at 4096 px with DXT5. Both results use **16 MiB** at the base level. Look at the lettering in Flight 11 and the row of dots in the center of BlackGold. The 4K result retains more detail in these areas, with some block artifacts along the gold shading.

![Three versions of the BlackGold ornament, with enlarged details and base-level memory estimates](blackgold-en.png)

[По-русски](blackgold-ru.png) · [BlackGold on War Thunder Live](https://live.warthunder.com/post/1081234/en/) · [Nine settings tested on the full skin · RU](../blackgold/README.md)

![Flight 11 lettering in 2K BGRA8 and 4K DXT5](flight-11-en.png)

[По-русски](flight-11-ru.png) · [How to choose a preset](../../README.md#choose-a-preset)

## What changes with resolution alone?

Here all three versions use uncompressed BGRA8. Halving both dimensions cuts the base-level memory requirement to a quarter. Each output was made directly from the 8K original.

![Flight 11 at 8K, 4K and 2K in BGRA8](resolution-en.png)

[По-русски](resolution-ru.png) · [Как выбрать разрешение и формат](../compression.ru.md)

### Inspect the samples offline

Extract the [comparison ZIP](https://github.com/Dunterbabochka/WTSAC/releases/download/v1.1.0/WTSAC-v1.1.0-comparisons.zip) and open a file from **EN** or **RU** in your browser. The images are embedded. Drag the divider or use the arrow keys on its slider. **Detail ×4** enlarges the selected area.

- **WTSAC-Compare** lets you compare any two resolutions with the format held constant.
- **WTSAC-Compare-16MiB** keeps 4K DXT5 on the right. Select 2K on the left to match memory use, 4K to isolate compression artifacts, or 8K to compare against the original.

Распакуйте архив и откройте файл из папки **RU** в браузере. В первом сравнении меняется только разрешение. Во втором справа остаётся 4K DXT5, а слева можно выбрать несжатую версию. Нажмите **«Деталь ×4»**, чтобы рассмотреть надпись или орнамент.

### What the numbers mean

Each image shows the RGB channels from matching regions of the DDS files. The posters use bilinear interpolation to show the same area at a common size. The figures describe texture data for one square base level, excluding DDS headers. WTSAC's batch estimate includes existing mip levels for supported textures. Neither the posters nor the estimates measure game FPS or total GPU memory use.

Flight 11 is a test texture created for WTSAC. BlackGold examples are small crops from `leopard_2a5_body.dds`, credited to the [original skin on WT Live](https://live.warthunder.com/post/1081234/en/). The aircraft on the banners is an ImageGen illustration. It is separate from the DDS samples.

## Interface and artwork

| Image | English | Русский |
| --- | --- | --- |
| WTSAC 1.1.0 with three sample skins | [Screenshot](interface-en.png) | [Скриншот](interface-ru.png) |
| Widescreen header | [Banner](banner-en.png) | [Баннер](banner-ru.png) |
| Flight 11 at equal memory use | [16 MiB](flight-11-en.png) | [16 МиБ](flight-11-ru.png) |
| Flight 11 at three resolutions | [8K → 4K → 2K](resolution-en.png) | [8K → 4K → 2K](resolution-ru.png) |
| BlackGold with original | [8K and two outputs](blackgold-en.png) | [8K и две версии](blackgold-ru.png) |

[WT Live images](https://github.com/Dunterbabochka/WTSAC/releases/download/v1.1.0/WTSAC-v1.1.0-WT-Live.zip) include the banners and Flight 11 examples in both languages. The [full media kit](https://github.com/Dunterbabochka/WTSAC/releases/download/v1.1.0/WTSAC-v1.1.0-media.zip) also includes editable layouts, sample crops, screenshots and [all twelve logo designs](../branding/README.md).
