from __future__ import annotations

import hashlib
import struct
import zipfile
from pathlib import Path
from threading import Event

import pytest
from PIL import Image

from wtsac.core import (
    BACKUP_DIR_NAME, TextureInfo, _save_dxt1, _save_dxt5, discover_skins, inspect_dds,
    mip_chain_bytes, preview_texture, process_skin, process_skin_in_place,
    scan_skin, vram_bytes,
)


EXAMPLES = Path(__file__).resolve().parents[1] / "Example"


def make_dds(path: Path, size: tuple[int, int], compressed: bool = False) -> None:
    image = Image.new("RGBA", size, (90, 130, 190, 220))
    try:
        if compressed:
            image.save(path, format="DDS", pixel_format="DXT5")
        else:
            image.save(path, format="DDS")
    finally:
        image.close()


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def test_examples_are_discovered_and_supported() -> None:
    folders = discover_skins(EXAMPLES, parent_folder=True)
    assert folders
    skins = [scan_skin(path) for path in folders]
    assert sum(len(skin.textures) for skin in skins) == len(list(EXAMPLES.rglob("*.dds")))
    assert {texture.format for skin in skins for texture in skin.textures} <= {"DXT1", "DXT5", "RGBA8"}
    assert all(texture.warning is None for skin in skins for texture in skin.textures)


def make_rgba_order_dds(path: Path, size: tuple[int, int], alpha: int,
                        mip_levels: int = 1) -> None:
    """Write actual RGBA bytes and masks, rather than Pillow's BGRA layout."""
    with Image.new("RGBA", size, (200, 60, 20, alpha)) as image:
        image.save(path, format="DDS")
        header = bytearray(path.read_bytes()[:128])
        struct.pack_into("<IIII", header, 92, 0xFF, 0xFF00, 0xFF0000, 0xFF000000)
        struct.pack_into("<I", header, 28, mip_levels)
        if mip_levels > 1:
            struct.pack_into("<I", header, 8, struct.unpack_from("<I", header, 8)[0] | 0x20000)
            struct.pack_into("<I", header, 108, 0x401008)
        with path.open("wb") as handle:
            handle.write(header)
            for level in range(mip_levels):
                with Image.new("RGBA", (max(1, size[0] >> level), max(1, size[1] >> level)),
                               (200, 60, 20, alpha)) as mip:
                    handle.write(mip.tobytes())


@pytest.mark.parametrize("alpha", [0, 117, 255])
@pytest.mark.parametrize("mip_levels", [1, 12])
@pytest.mark.parametrize("compress,quality", [(False, False), (True, False), (True, True)])
def test_rgba_byte_order_resize_and_compression(tmp_path: Path, alpha: int,
                                               mip_levels: int, compress: bool,
                                               quality: bool) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    path = source / "body_c.dds"
    make_rgba_order_dds(path, (2048, 1024), alpha, mip_levels)
    original_hash = digest(path)
    original = inspect_dds(path, source)
    assert original.warning is None
    assert original.format == "RGBA8"
    assert original.vram_bytes == mip_chain_bytes(2048, 1024, "RGBA8", mip_levels)
    expected_format = "DXT5" if compress and not quality else "RGBA8"
    plan = preview_texture(original, 1024, compress, quality_rgba=quality)
    assert (plan.action, plan.format, plan.mip_count) == ("convert", expected_format, min(mip_levels, 11))
    assert plan.vram_bytes == mip_chain_bytes(1024, 512, expected_format, plan.mip_count)
    result = process_skin(scan_skin(source), tmp_path / "Output", 1024, compress,
                          quality_rgba=quality)
    assert result.status == "done", result.message
    assert result.changed_count == 1
    assert not result.warnings
    assert result.output_path is not None
    checked = inspect_dds(result.output_path / path.name, result.output_path)
    assert checked.warning is None
    assert (checked.width, checked.height, checked.format, checked.mip_count) == (
        1024, 512, expected_format, min(mip_levels, 11))
    with Image.open(checked.path) as image:
        actual = image.getpixel((256, 256))
        assert all(abs(value - expected) <= (8 if expected_format == "DXT5" else 0)
                   for value, expected in zip(actual, (200, 60, 20, alpha)))
    assert digest(path) == original_hash


def test_rgba_byte_order_copy_and_truncation(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    path = source / "small.dds"
    make_rgba_order_dds(path, (32, 16), 117, mip_levels=6)
    result = process_skin(scan_skin(source), tmp_path / "Output", 4096, False)
    assert result.status == "done", result.message
    assert result.changed_count == 0
    assert not result.warnings
    assert result.output_path is not None
    assert digest(result.output_path / path.name) == digest(path)
    path.write_bytes(path.read_bytes()[:-1])
    assert inspect_dds(path, source).warning == "Данные текстуры обрезаны"


def test_rgba_byte_order_replacement_and_backup(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    path = source / "body_c.dds"
    make_rgba_order_dds(path, (2048, 1024), 117)
    original_hash = digest(path)
    result = process_skin_in_place(scan_skin(source), 1024, False)
    assert result.status == "done", result.message
    assert result.changed_count == 1
    assert not result.warnings
    assert result.updated_skin is not None
    assert result.updated_skin.textures[0].format == "RGBA8"
    with Image.open(path) as image:
        assert image.size == (1024, 512)
        assert image.getpixel((256, 256)) == (200, 60, 20, 117)
    assert result.backup_path is not None
    with zipfile.ZipFile(result.backup_path) as archive:
        assert hashlib.sha256(archive.read("Skin/body_c.dds")).hexdigest() == original_hash


@pytest.mark.parametrize("maximum,expected", [
    (4096, (4096, 2048)), (2048, (2048, 1024)), (1024, (1024, 512)),
])
def test_presets_preserve_aspect_ratio(maximum: int, expected: tuple[int, int]) -> None:
    texture = TextureInfo(Path("a.dds"), Path("a.dds"), 0, 8192, 4096,
                          "DXT5", "DXT5 / BC3", vram_bytes(8192, 4096, "DXT5"))
    preview = preview_texture(texture, maximum, False)
    assert (preview.width, preview.height) == expected
    assert preview.action == "convert"
    assert preview.vram_bytes == vram_bytes(*expected, "DXT5")


@pytest.mark.parametrize("size,expected", [((1, 1), 8), ((4, 4), 8), ((5, 7), 32),
                                         ((2048, 2048), 2 * 1024 * 1024)])
def test_bc1_memory_accounts_for_whole_blocks(size: tuple[int, int], expected: int) -> None:
    assert vram_bytes(*size, "DXT1") == expected


@pytest.mark.parametrize("quality", [False, True])
def test_dxt1_resize_preserves_alpha_mips_and_backup(tmp_path: Path, quality: bool) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    with Image.new("RGBA", (2048, 1024), (200, 60, 20, 255)) as image:
        image.paste((0, 0, 0, 0), (1024, 0, 2048, 1024))
        _save_dxt1(image, source / "body.dds", normal_map=False, mip_levels=12)
    original = inspect_dds(source / "body.dds", source)
    assert original.warning is None
    assert original.format == "DXT1"
    assert original.vram_bytes == mip_chain_bytes(2048, 1024, "DXT1", 12)
    before = digest(source / "body.dds")
    copied = process_skin(scan_skin(source), tmp_path / "Unchanged", 4096, True)
    assert copied.status == "done", copied.message
    assert copied.changed_count == 0
    assert copied.output_path is not None
    assert digest(copied.output_path / "body.dds") == before

    expected_format = "RGBA8" if quality else "DXT1"
    plan = preview_texture(original, 1024, True, quality_rgba=quality)
    assert plan.format == expected_format
    assert plan.vram_bytes == mip_chain_bytes(1024, 512, expected_format, 11)
    result = process_skin_in_place(scan_skin(source), 1024, True, quality_rgba=quality)
    assert result.status == "done", result.message
    assert result.changed_count == 1
    assert not result.warnings
    assert result.updated_skin is not None
    checked = inspect_dds(source / "body.dds", source)
    assert (checked.width, checked.height, checked.format, checked.mip_count) == (
        1024, 512, expected_format, 11)
    with Image.open(source / "body.dds") as image:
        assert image.getpixel((256, 256))[0] > 150
        assert image.getpixel((256, 256))[3] == 255
        assert image.getpixel((768, 256))[3] == 0
    header = (source / "body.dds").read_bytes()[:128]
    expected_pitch = 1024 * 4 if quality else vram_bytes(1024, 512, "DXT1")
    assert struct.unpack_from("<I", header, 20)[0] == expected_pitch
    assert result.backup_path is not None
    with zipfile.ZipFile(result.backup_path) as archive:
        assert hashlib.sha256(archive.read("Skin/body.dds")).hexdigest() == before


def test_truncated_dxt1_is_copied_with_warning(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    path = source / "broken.dds"
    with Image.new("RGBA", (16, 16), (100, 120, 160, 255)) as image:
        _save_dxt1(image, path, normal_map=False)
    path.write_bytes(path.read_bytes()[:-1])
    assert inspect_dds(path, source).warning == "Данные текстуры обрезаны"
    result = process_skin(scan_skin(source), tmp_path / "Output", 1024, False)
    assert result.status == "done", result.message
    assert result.warnings
    assert result.output_path is not None
    assert digest(result.output_path / "broken.dds") == digest(path)


def test_mipmapped_dxt5_is_resized_with_mips_in_both_formats(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    with Image.new("RGBA", (2048, 1024), (200, 60, 20, 0)) as image:
        _save_dxt5(image, source / "body.dds", normal_map=False, mip_levels=12)
    original = inspect_dds(source / "body.dds", source)
    assert original.warning is None
    assert original.mip_count == 12
    assert original.vram_bytes == mip_chain_bytes(2048, 1024, "DXT5", 12)
    assert preview_texture(original, 4096, False).action == "copy"
    copied = process_skin(scan_skin(source), tmp_path / "Unchanged", 4096, False)
    assert copied.status == "done"
    assert copied.output_path is not None
    assert digest(copied.output_path / "body.dds") == digest(source / "body.dds")

    dxt_preview = preview_texture(original, 1024, False)
    rgba_preview = preview_texture(original, 1024, False, quality_rgba=True)
    assert dxt_preview.mip_count == rgba_preview.mip_count == 11
    assert dxt_preview.vram_bytes == mip_chain_bytes(1024, 512, "DXT5", 11)
    assert rgba_preview.vram_bytes == mip_chain_bytes(1024, 512, "RGBA8", 11)

    for quality, output_name, expected_format in (
            (False, "DXT", "DXT5"), (True, "RGBA", "RGBA8")):
        result = process_skin(scan_skin(source), tmp_path / output_name, 1024, False,
                              quality_rgba=quality)
        assert result.status == "done", result.message
        assert result.output_path is not None
        texture = inspect_dds(result.output_path / "body.dds", result.output_path)
        assert (texture.width, texture.height, texture.format, texture.mip_count) == (
            1024, 512, expected_format, 11)
        with Image.open(result.output_path / "body.dds") as image:
            assert image.getpixel((256, 256))[0] > 140

    replaced = process_skin_in_place(scan_skin(source), 1024, False, quality_rgba=True)
    assert replaced.status == "done", replaced.message
    assert replaced.backup_path is not None
    assert inspect_dds(source / "body.dds", source).mip_count == 11


def test_process_preserves_originals_and_other_files(tmp_path: Path) -> None:
    source = tmp_path / "Оригиналы" / "Тестовый скин"
    source.mkdir(parents=True)
    make_dds(source / "body_c.dds", (2048, 1024))
    make_dds(source / "body_n.dds", (2048, 1024), compressed=True)
    make_dds(source / "small.dds", (16, 8))
    blk = source / "skin.blk"
    blk.write_bytes(b'name:t="user"\r\n')
    before = {p.name: digest(p) for p in source.iterdir()}

    skin = scan_skin(source)
    result = process_skin(skin, tmp_path / "Выход", 1024, True)
    assert result.status == "done"
    assert result.changed_count == 3
    assert result.output_path is not None
    output = result.output_path
    assert {p.name: digest(p) for p in source.iterdir()} == before
    assert (output / "skin.blk").read_bytes() == blk.read_bytes()
    assert (inspect_dds(output / "body_c.dds", output).width,
            inspect_dds(output / "body_c.dds", output).height) == (1024, 512)
    assert inspect_dds(output / "body_c.dds", output).format == "DXT5"
    assert inspect_dds(output / "body_n.dds", output).format == "DXT5"
    assert inspect_dds(output / "small.dds", output).format == "DXT5"

    second = process_skin(skin, tmp_path / "Выход", 1024, True)
    assert second.status == "skipped"


def test_unchanged_dds_is_copied_byte_for_byte(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "small.dds", (32, 16))
    result = process_skin(scan_skin(source), tmp_path / "Output", 4096, False)
    assert result.status == "done"
    assert result.changed_count == 0
    assert result.output_path is not None
    assert digest(result.output_path / "small.dds") == digest(source / "small.dds")


@pytest.mark.parametrize("factor", [2, 4])
def test_resize_preserves_rgb_under_zero_alpha_and_correct_dds_header(tmp_path: Path,
                                                                    factor: int) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    with Image.new("RGBA", (1024 * factor, 512 * factor), (200, 60, 20, 0)) as image:
        image.save(source / "color.dds", format="DDS", pixel_format="DXT5")

    result = process_skin(scan_skin(source), tmp_path / "Output", 1024, False)
    assert result.status == "done", result.message
    assert result.output_path is not None
    output = result.output_path / "color.dds"
    with Image.open(output) as image:
        assert image.size == (1024, 512)
        red, green, blue, alpha = image.getpixel((256, 256))
        assert red > 150 and 30 < green < 100 and blue < 60
        assert alpha == 0
    header = output.read_bytes()[:128]
    assert struct.unpack_from("<I", header, 20)[0] == 1024 * 512
    assert struct.unpack_from("<I", header, 28)[0] == 1


def test_quality_mode_avoids_bc3_blocks_for_resized_texture(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    with Image.new("RGBA", (2048, 1024), (210, 70, 25, 0)) as image:
        image.save(source / "detail.dds", format="DDS", pixel_format="DXT5")
    skin = scan_skin(source)
    preview = preview_texture(skin.textures[0], 1024, False, quality_rgba=True)
    assert preview.format_label == "RGBA8 (без сжатия)"
    assert preview.vram_bytes == 1024 * 512 * 4

    result = process_skin(skin, tmp_path / "Output", 1024, False, quality_rgba=True)
    assert result.status == "done", result.message
    assert result.output_path is not None
    output = result.output_path / "detail.dds"
    assert inspect_dds(output, result.output_path).format == "RGBA8"
    with Image.open(output) as image:
        assert image.getpixel((256, 256))[0] > 150


def test_corrupt_dds_is_copied_with_warning(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "good.dds", (32, 32))
    (source / "broken.dds").write_bytes(b"not a DDS")
    result = process_skin(scan_skin(source), tmp_path / "Output", 1024, True)
    assert result.status == "done"
    assert any("broken.dds" in warning for warning in result.warnings)
    assert result.output_path is not None
    assert (result.output_path / "broken.dds").read_bytes() == b"not a DDS"


def test_cancellation_removes_partial_output(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "a.dds", (32, 32))
    make_dds(source / "b.dds", (32, 32))
    event = Event()

    def cancel_after_first(index: int, total: int, relative: Path) -> None:
        event.set()

    result = process_skin(scan_skin(source), tmp_path / "Output", 1024, True,
                          cancel=event, on_file=cancel_after_first)
    assert result.status == "cancelled"
    assert not (tmp_path / "Output" / "Skin").exists()
    assert list((tmp_path / "Output").iterdir()) == []


@pytest.mark.parametrize("backup_mode", ["zip", "folder", "none"])
def test_replace_in_place_preserves_name_and_creates_backup(tmp_path: Path, backup_mode: str) -> None:
    source = tmp_path / "UserSkins" / "Skin"
    source.mkdir(parents=True)
    make_dds(source / "body.dds", (2048, 1024), compressed=True)
    (source / "skin.blk").write_bytes(b"skin-original\r\n")
    old_dds = digest(source / "body.dds")
    result = process_skin_in_place(scan_skin(source), 1024, False, backup_mode)
    assert result.status == "done", result.message
    assert result.output_path == source
    assert result.updated_skin is not None
    assert inspect_dds(source / "body.dds", source).width == 1024
    assert inspect_dds(source / "body.dds", source).format == "DXT5"
    assert (source / "skin.blk").read_bytes() == b"skin-original\r\n"
    if backup_mode == "none":
        assert result.backup_path is None
    elif backup_mode == "zip":
        assert result.backup_path is not None
        with zipfile.ZipFile(result.backup_path) as archive:
            assert archive.testzip() is None
            assert hashlib.sha256(archive.read("Skin/body.dds")).hexdigest() == old_dds
            assert archive.read("Skin/skin.blk") == b"skin-original\r\n"
    else:
        assert result.backup_path is not None
        assert digest(result.backup_path / "body.dds") == old_dds
    assert discover_skins(source.parent, parent_folder=True) == [source]


def test_repeat_replace_keeps_unique_backups(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "body.dds", (1024, 512))
    first = process_skin_in_place(scan_skin(source), 1024, False)
    second = process_skin_in_place(scan_skin(source), 1024, False)
    assert first.status == second.status == "done"
    assert first.backup_path != second.backup_path
    assert first.backup_path is not None and first.backup_path.is_file()
    assert second.backup_path is not None and second.backup_path.is_file()


def test_replace_quality_mode_writes_rgba8(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "body.dds", (2048, 1024), compressed=True)
    result = process_skin_in_place(scan_skin(source), 1024, False, quality_rgba=True)
    assert result.status == "done", result.message
    texture = inspect_dds(source / "body.dds", source)
    assert (texture.width, texture.height, texture.format) == (1024, 512, "RGBA8")


def test_replace_cancel_and_corrupt_dds(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "good.dds", (2048, 1024))
    (source / "broken.dds").write_bytes(b"bad dds")
    before = digest(source / "good.dds")
    event = Event()

    def stop(index: int, total: int, relative: Path) -> None:
        event.set()

    cancelled = process_skin_in_place(scan_skin(source), 1024, False, cancel=event, on_file=stop)
    assert cancelled.status == "cancelled"
    assert digest(source / "good.dds") == before
    backup_dir = tmp_path / BACKUP_DIR_NAME
    assert not backup_dir.exists() or not list(backup_dir.iterdir())
    completed = process_skin_in_place(scan_skin(source), 1024, False)
    assert completed.status == "done", completed.message
    assert (source / "broken.dds").read_bytes() == b"bad dds"
    assert any("broken.dds" in warning for warning in completed.warnings)


def test_replace_backup_failure_keeps_original(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    import wtsac.core as core

    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "body.dds", (2048, 1024))
    original = digest(source / "body.dds")
    monkeypatch.setattr(core, "_make_backup", lambda *args: (_ for _ in ()).throw(OSError("backup failed")))
    result = process_skin_in_place(scan_skin(source), 1024, False)
    assert result.status == "error"
    assert "backup failed" in result.message
    assert digest(source / "body.dds") == original


@pytest.mark.parametrize("fail_stage", [False, True])
def test_replace_rename_failure_restores_original(tmp_path: Path,
                                                  monkeypatch: pytest.MonkeyPatch,
                                                  fail_stage: bool) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "body.dds", (2048, 1024))
    original = digest(source / "body.dds")
    real_rename = Path.rename

    def fail_once(path: Path, target: Path) -> Path:
        if (fail_stage and path.name.startswith(".Skin.wtsac-stage-")) or (not fail_stage and path == source):
            raise OSError("rename failed")
        return real_rename(path, target)

    monkeypatch.setattr(Path, "rename", fail_once)
    result = process_skin_in_place(scan_skin(source), 1024, False)
    assert result.status == "error"
    assert digest(source / "body.dds") == original


def test_replace_rollback_copy_fallback(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "body.dds", (2048, 1024))
    original = digest(source / "body.dds")
    real_rename = Path.rename

    def fail_install_and_rollback(path: Path, target: Path) -> Path:
        if path.name.startswith(".Skin.wtsac-stage-") or ".wtsac-original-" in path.name:
            raise OSError("rename unavailable")
        return real_rename(path, target)

    monkeypatch.setattr(Path, "rename", fail_install_and_rollback)
    result = process_skin_in_place(scan_skin(source), 1024, False)
    assert result.status == "error"
    assert "восстановлен копированием" in result.message
    assert digest(source / "body.dds") == original


def test_replace_detects_source_change(tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    make_dds(source / "body.dds", (2048, 1024))
    (source / "skin.blk").write_bytes(b"before")

    def change(index: int, total: int, relative: Path) -> None:
        if index == total:
            (source / "skin.blk").write_bytes(b"after")

    result = process_skin_in_place(scan_skin(source), 1024, False, on_file=change)
    assert result.status == "error"
    assert (source / "skin.blk").read_bytes() == b"after"
    assert inspect_dds(source / "body.dds", source).width == 2048
