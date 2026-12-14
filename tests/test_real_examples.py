"""Optional large-file acceptance check using the user's original DDS files."""

from __future__ import annotations

import hashlib
import os
import shutil
import struct
from pathlib import Path

import pytest
from PIL import Image

from wtsac.core import inspect_dds, process_skin, scan_skin


EXAMPLES = Path(__file__).resolve().parents[1] / "Example"
pytestmark = pytest.mark.skipif(os.environ.get("WTSAC_REAL_TEST") != "1",
                                reason="Set WTSAC_REAL_TEST=1 for the large DDS conversion check")


def test_real_dxt5_and_rgba_conversion(tmp_path: Path) -> None:
    source = tmp_path / "Original" / "Real sample"
    source.mkdir(parents=True)
    dxt_source = EXAMPLES / "122B+ Аниме Ушки" / "Body_C.dds"
    rgba_source = EXAMPLES / "122B+ Аниме Чёрн" / "strv_122b_body_c.dds"
    blk_source = EXAMPLES / "122B+ Аниме Ушки" / "sw_strv_122b_plus.blk"
    if not all(path.is_file() for path in (dxt_source, rgba_source, blk_source)):
        pytest.skip("Original 122B samples are not available")
    shutil.copy2(dxt_source, source / "Body_C.dds")
    shutil.copy2(rgba_source, source / "strv_122b_body_c.dds")
    shutil.copy2(blk_source, source / "skin.blk")
    original_hashes = {
        file.name: hashlib.sha256(file.read_bytes()).hexdigest()
        for file in source.iterdir()
    }

    result = process_skin(scan_skin(source), tmp_path / "Output", 2048, True)
    assert result.status == "done", result.message
    assert result.changed_count == 2
    assert result.output_path is not None
    output = result.output_path
    assert (inspect_dds(output / "Body_C.dds", output).width,
            inspect_dds(output / "Body_C.dds", output).height,
            inspect_dds(output / "Body_C.dds", output).format) == (2048, 2048, "DXT5")
    with Image.open(output / "Body_C.dds") as image:
        red, green, blue, alpha = image.getpixel((1024, 1024))
        assert red + green + blue > 20
        assert alpha == 0
    with (output / "Body_C.dds").open("rb") as handle:
        header = handle.read(128)
    assert struct.unpack_from("<I", header, 20)[0] == 2048 * 2048
    assert (inspect_dds(output / "strv_122b_body_c.dds", output).width,
            inspect_dds(output / "strv_122b_body_c.dds", output).format) == (2048, "DXT5")
    assert (output / "skin.blk").read_bytes() == blk_source.read_bytes()
    assert {file.name: hashlib.sha256(file.read_bytes()).hexdigest()
            for file in source.iterdir()} == original_hashes


@pytest.mark.parametrize("quality", [False, True])
def test_real_su30_dxt1_conversion(tmp_path: Path, quality: bool) -> None:
    source = EXAMPLES / "СУ-30СМ Аниме Серый"
    if not source.is_dir():
        pytest.skip("Original SU-30 sample is not available")
    before = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in source.iterdir()}
    skin = scan_skin(source)
    assert len(skin.textures) == 20
    assert sum(t.format == "DXT1" for t in skin.textures) == 19
    assert all(t.warning is None for t in skin.textures)
    result = process_skin(skin, tmp_path / "Output", 2048, False, quality_rgba=quality)
    assert result.status == "done", result.message
    assert result.changed_count == 1
    assert not result.warnings
    assert result.output_path is not None
    output = result.output_path
    body = inspect_dds(output / "su_30sm_c.dds", output)
    assert (body.width, body.height, body.format) == (2048, 2048, "RGBA8" if quality else "DXT1")
    with Image.open(output / "su_30sm_c.dds") as image:
        image.load()
        assert image.convert("RGB").getbbox() is not None
    for p in source.iterdir():
        assert hashlib.sha256(p.read_bytes()).hexdigest() == before[p.name]
        if p.name != "su_30sm_c.dds":
            assert hashlib.sha256((output / p.name).read_bytes()).hexdigest() == before[p.name]


@pytest.mark.parametrize("compress", [False, True])
def test_real_m1a2_rgba_byte_order_conversion(tmp_path: Path, compress: bool) -> None:
    original_source = EXAMPLES / "M1A2 Аниме Чёрно-Белый"
    if not original_source.is_dir():
        pytest.skip("Original M1A2 sample is not available")
    original_skin = scan_skin(original_source)
    assert len(original_skin.textures) == 20
    assert all(t.format == "RGBA8" and t.warning is None for t in original_skin.textures)
    # Decode one real texture of each byte order; scan the entire large skin.
    source = tmp_path / "Original" / "M1A2 sample"
    source.mkdir(parents=True)
    for name in ("m1a2t_n.dds", "n.dds", "us_m1a2_abrams.blk"):
        shutil.copy2(original_source / name, source / name)
    before = {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in source.iterdir()}
    skin = scan_skin(source)
    result = process_skin(skin, tmp_path / "Output", 1024, compress)
    assert result.status == "done", result.message
    assert result.changed_count == 2
    assert not result.warnings
    assert result.output_path is not None
    checked = scan_skin(result.output_path)
    assert len(checked.textures) == 2
    assert all(t.format == ("DXT5" if compress else "RGBA8") and t.warning is None
               and max(t.width, t.height) == 1024 for t in checked.textures)
    for texture in checked.textures:
        with Image.open(texture.path) as image:
            image.load()
            assert image.mode == "RGBA"
            assert image.convert("RGB").getbbox() is not None
    for path in source.iterdir():
        assert hashlib.sha256(path.read_bytes()).hexdigest() == before[path.name]
        if path.suffix.lower() != ".dds":
            assert hashlib.sha256((result.output_path / path.name).read_bytes()).hexdigest() == before[path.name]
