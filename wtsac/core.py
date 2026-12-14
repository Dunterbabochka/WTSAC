"""DDS inspection, estimates and safe skin copying."""

from __future__ import annotations

import os
import hashlib
import shutil
import struct
import subprocess
import sys
import tempfile
import uuid
import zipfile
from dataclasses import dataclass, replace
from datetime import datetime
from pathlib import Path
from threading import Event, Lock
from typing import Callable, Literal

from PIL import Image


Format = Literal["DXT1", "DXT5", "RGBA8"]
FORMAT_LABELS: dict[Format, str] = {
    "DXT1": "DXT1 / BC1",
    "DXT5": "DXT5 / BC3",
    "RGBA8": "RGBA8 (без сжатия)",
}
PRESETS = (4096, 2048, 1024)
BACKUP_DIR_NAME = "WTSAC_Backup"
BackupMode = Literal["zip", "folder", "none"]
_backup_directory_lock = Lock()


@dataclass(frozen=True)
class TextureInfo:
    path: Path
    relative_path: Path
    size_bytes: int
    width: int | None
    height: int | None
    format: Format | None
    format_label: str
    vram_bytes: int | None
    warning: str | None = None
    mip_count: int = 1


@dataclass(frozen=True)
class SkinInfo:
    path: Path
    textures: tuple[TextureInfo, ...]

    @property
    def name(self) -> str:
        return self.path.name


@dataclass(frozen=True)
class Preview:
    width: int | None
    height: int | None
    format_label: str
    vram_bytes: int | None
    action: Literal["copy", "convert", "unsupported"]
    mip_count: int = 1
    format: Format | None = None


@dataclass(frozen=True)
class ProcessResult:
    skin_name: str
    status: Literal["done", "skipped", "cancelled", "error"]
    message: str
    output_path: Path | None = None
    changed_count: int = 0
    warnings: tuple[str, ...] = ()
    backup_path: Path | None = None
    updated_skin: SkinInfo | None = None


class Cancelled(Exception):
    pass


class CorruptTexture(Exception):
    pass


def vram_bytes(width: int, height: int, format: Format) -> int:
    if format in ("DXT1", "DXT5"):
        block_bytes = 8 if format == "DXT1" else 16
        return ((width + 3) // 4) * ((height + 3) // 4) * block_bytes
    return width * height * 4


def mip_chain_bytes(width: int, height: int, format: Format, levels: int) -> int:
    return sum(vram_bytes(max(1, width >> level), max(1, height >> level), format)
               for level in range(levels))


def max_mip_levels(width: int, height: int) -> int:
    return max(width, height).bit_length()


def _unsupported(path: Path, base: Path, size: int, width: int | None,
                 height: int | None, label: str, reason: str) -> TextureInfo:
    return TextureInfo(path, path.relative_to(base), size, width, height,
                       None, label, None, reason)


def inspect_dds(path: Path, base: Path) -> TextureInfo:
    """Read the DDS header without decoding the full texture."""
    size = path.stat().st_size
    try:
        with path.open("rb") as handle:
            header = handle.read(148)
    except OSError as exc:
        return _unsupported(path, base, size, None, None, "Ошибка чтения", str(exc))

    if len(header) < 128 or header[:4] != b"DDS ":
        return _unsupported(path, base, size, None, None, "Повреждённый DDS", "Нет корректного DDS-заголовка")
    if struct.unpack_from("<I", header, 4)[0] != 124 or struct.unpack_from("<I", header, 76)[0] != 32:
        return _unsupported(path, base, size, None, None, "Повреждённый DDS", "Некорректная длина заголовка")

    height, width = struct.unpack_from("<II", header, 12)
    if not width or not height or width > 32768 or height > 32768:
        return _unsupported(path, base, size, width, height, "Повреждённый DDS", "Недопустимое разрешение")

    mip_count = struct.unpack_from("<I", header, 28)[0]
    pixel_flags = struct.unpack_from("<I", header, 80)[0]
    fourcc = header[84:88]
    bit_count = struct.unpack_from("<I", header, 88)[0]
    masks = struct.unpack_from("<IIII", header, 92)

    format: Format | None = None
    label: str
    if pixel_flags & 0x4 and fourcc in (b"DXT1", b"DXT5"):
        format = "DXT1" if fourcc == b"DXT1" else "DXT5"
        label = FORMAT_LABELS[format]
    elif (pixel_flags & 0x41) == 0x41 and not (pixel_flags & 0x4) \
            and bit_count == 32 and masks in (
                (0x00FF0000, 0x0000FF00, 0x000000FF, 0xFF000000),  # BGRA bytes
                (0x000000FF, 0x0000FF00, 0x00FF0000, 0xFF000000),  # RGBA bytes
            ):
        format = "RGBA8"
        label = FORMAT_LABELS[format]
    else:
        label = f"FourCC {fourcc.decode('ascii', errors='replace').strip(chr(0))}" if pixel_flags & 0x4 else f"RGB {bit_count} бит"
        return _unsupported(path, base, size, width, height, label, "Формат DDS пока не поддерживается")

    mip_count = max(1, mip_count)
    if mip_count > max_mip_levels(width, height):
        return _unsupported(path, base, size, width, height, label, "Некорректное число mipmap")
    expected_size = 128 + mip_chain_bytes(width, height, format, mip_count)
    if size < expected_size:
        return _unsupported(path, base, size, width, height, label, "Данные текстуры обрезаны")

    try:
        with Image.open(path) as image:
            if image.format != "DDS" or image.mode != "RGBA" or image.size != (width, height):
                raise ValueError("Декодер не распознал RGBA DDS")
    except (OSError, ValueError) as exc:
        return _unsupported(path, base, size, width, height, label, f"Ошибка декодера: {exc}")

    return TextureInfo(path, path.relative_to(base), size, width, height,
                       format, label, mip_chain_bytes(width, height, format, mip_count),
                       mip_count=mip_count)


def scan_skin(path: Path) -> SkinInfo:
    path = path.resolve()
    if not path.is_dir():
        raise ValueError(f"Папка не найдена: {path}")
    textures: list[TextureInfo] = []
    for root, dirs, files in os.walk(path, followlinks=False):
        dirs[:] = sorted(d for d in dirs if not (Path(root) / d).is_symlink())
        for filename in sorted(files):
            file_path = Path(root) / filename
            if file_path.suffix.lower() == ".dds" and not file_path.is_symlink():
                textures.append(inspect_dds(file_path, path))
    if not textures:
        raise ValueError(f"В папке нет DDS-текстур: {path}")
    return SkinInfo(path, tuple(textures))


def discover_skins(folder: Path, parent_folder: bool = False) -> list[Path]:
    """A skin folder contains direct DDS/BLK files; a parent contains skin folders."""
    folder = folder.resolve()
    if any(part.casefold() == BACKUP_DIR_NAME.casefold() for part in folder.parts):
        return []
    if not folder.is_dir():
        return []
    if parent_folder:
        candidates = [p for p in sorted(folder.iterdir()) if p.is_dir() and not p.is_symlink()
                      and p.name.casefold() != BACKUP_DIR_NAME.casefold()]
    elif any(p.is_file() and p.suffix.lower() in {".dds", ".blk"} for p in folder.iterdir()):
        candidates = [folder]
    else:
        candidates = [p for p in sorted(folder.iterdir()) if p.is_dir() and not p.is_symlink()
                      and p.name.casefold() != BACKUP_DIR_NAME.casefold()]
    return [candidate for candidate in candidates if any(candidate.rglob("*.dds")) or any(candidate.rglob("*.DDS"))]


def preview_texture(texture: TextureInfo, maximum: int, compress_uncompressed: bool,
                    quality_rgba: bool = False) -> Preview:
    if texture.format is None or texture.width is None or texture.height is None:
        return Preview(texture.width, texture.height, texture.format_label, None, "unsupported")
    factor = min(1.0, maximum / max(texture.width, texture.height))
    width = max(1, round(texture.width * factor))
    height = max(1, round(texture.height * factor))
    resized = (width, height) != (texture.width, texture.height)
    if quality_rgba:
        target_format: Format = "RGBA8" if resized else texture.format
    else:
        target_format = "DXT5" if compress_uncompressed and texture.format == "RGBA8" else texture.format
    action = "convert" if (width, height, target_format) != (texture.width, texture.height, texture.format) else "copy"
    mip_count = min(texture.mip_count, max_mip_levels(width, height))
    label = FORMAT_LABELS[target_format]
    return Preview(width, height, label, mip_chain_bytes(width, height, target_format, mip_count),
                   action, mip_count, target_format)


def _texconv_path() -> Path:
    root = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parents[1]))
    executable = root / "vendor" / "texconv.exe"
    if not executable.is_file():
        raise FileNotFoundError(f"Не найден DirectXTex: {executable}")
    return executable


def _save_with_texconv(image: Image.Image, target: Path, format_name: str,
                       mip_levels: int, normal_map: bool = False) -> None:
    """Encode a DDS and generate its mip chain with DirectXTex."""
    with tempfile.TemporaryDirectory(prefix=".wtsac-encode-", dir=target.parent) as work:
        work_path = Path(work)
        source = work_path / "texture.dds"
        output = work_path / "encoded"
        output.mkdir()
        image.save(source, format="DDS")
        command = [str(_texconv_path()), "-nologo", "-f", format_name, "-m", str(mip_levels),
                   "-dx9", "-o", str(output), "-y"]
        if mip_levels > 1:
            command.append("-sepalpha")
        if normal_map:
            command.extend(["-bc", "u"])
        command.append(str(source))
        result = subprocess.run(command, capture_output=True, text=True,
                                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
        encoded = output / source.name
        if result.returncode != 0 or not encoded.is_file():
            message = (result.stderr or result.stdout).strip()
            raise OSError(f"DirectXTex не смог сохранить {format_name}: {message}")
        encoded.replace(target)


def _save_dxt5(image: Image.Image, target: Path, normal_map: bool,
               mip_levels: int = 1) -> None:
    """Encode with DirectXTex; Pillow's BC3 encoder damages thin, sharp edges."""
    _save_with_texconv(image, target, "BC3_UNORM", mip_levels, normal_map)


def _save_dxt1(image: Image.Image, target: Path, normal_map: bool,
               mip_levels: int = 1) -> None:
    """Encode BC1, including its one-bit alpha, with DirectXTex."""
    _save_with_texconv(image, target, "BC1_UNORM", mip_levels, normal_map)


def _copy_or_convert(source: Path, target: Path, info: TextureInfo,
                     maximum: int, compress_uncompressed: bool,
                     quality_rgba: bool = False) -> bool:
    plan = preview_texture(info, maximum, compress_uncompressed, quality_rgba)
    if plan.action != "convert":
        shutil.copy2(source, target)
        return False
    assert plan.width is not None and plan.height is not None
    assert plan.format is not None
    try:
        with Image.open(source) as image:
            image.load()
            if image.mode != "RGBA" or image.size != (info.width, info.height):
                raise ValueError("Разрешение или каналы DDS изменились после сканирования")
            if image.size == (plan.width, plan.height):
                resized = image.copy()
            else:
                # Pillow premultiplies RGBA by alpha while resizing. War Thunder
                # DDS files may store visible RGB under fully transparent alpha.
                # Resize each channel independently so those colors survive.
                # For reductions of at least 4x, use integer pre-reduction before
                # Lanczos. Keep a single Lanczos pass in the contour quality mode.
                channels = []
                reducing_gap = None if quality_rgba else 2.0
                try:
                    for band in "RGBA":
                        with image.getchannel(band) as channel:
                            channels.append(channel.resize((plan.width, plan.height), Image.Resampling.LANCZOS,
                                                           reducing_gap=reducing_gap))
                    resized = Image.merge("RGBA", channels)
                finally:
                    for channel in channels:
                        channel.close()
    except (OSError, ValueError) as exc:
        raise CorruptTexture(str(exc)) from exc
    try:
        if plan.format == "DXT1":
            _save_dxt1(resized, target, info.relative_path.stem.casefold().endswith("n"),
                       plan.mip_count)
        elif plan.format == "DXT5":
            _save_dxt5(resized, target, info.relative_path.stem.casefold().endswith("n"),
                       plan.mip_count)
        elif plan.mip_count > 1:
            _save_with_texconv(resized, target, "B8G8R8A8_UNORM", plan.mip_count)
        else:
            resized.save(target, format="DDS")
        # Pillow writes an incorrect dwPitchOrLinearSize for compressed DDS.
        # Some game loaders trust this value and render the texture incorrectly.
        size_field = (vram_bytes(plan.width, plan.height, plan.format)
                      if plan.format in ("DXT1", "DXT5") else plan.width * 4)
        with target.open("r+b") as handle:
            handle.seek(20)
            handle.write(struct.pack("<I", size_field))
            handle.seek(28)
            handle.write(struct.pack("<I", plan.mip_count))
    finally:
        resized.close()
    return True


def process_skin(skin: SkinInfo, output_root: Path, maximum: int,
                 compress_uncompressed: bool, cancel: Event | None = None,
                 on_file: Callable[[int, int, Path], None] | None = None,
                 quality_rgba: bool = False) -> ProcessResult:
    if maximum not in PRESETS:
        raise ValueError(f"Неизвестный пресет: {maximum}")
    source_root = skin.path.resolve()
    output_root = output_root.resolve()
    if output_root == source_root or source_root in output_root.parents:
        return ProcessResult(skin.name, "error", "Выходная папка находится внутри исходного скина")
    destination = output_root / skin.name
    if destination.exists():
        return ProcessResult(skin.name, "skipped", f"Уже существует: {destination}", destination)

    stage: Path | None = None
    try:
        output_root.mkdir(parents=True, exist_ok=True)
        stage = Path(tempfile.mkdtemp(prefix=f".{skin.name}.wtsac-", dir=output_root))
        files: list[Path] = []
        for root, dirs, names in os.walk(source_root, followlinks=False):
            if any((Path(root) / name).is_symlink() for name in dirs + names):
                raise ValueError("Скин содержит символические ссылки; копирование отменено")
            dirs.sort()
            for name in sorted(names):
                files.append(Path(root) / name)
        current = scan_skin(source_root)
        infos = {item.relative_path: item for item in current.textures}
        warnings = [f"{item.relative_path}: {item.warning}" for item in current.textures if item.warning]
        changed = 0
        for index, source in enumerate(files, 1):
            if cancel is not None and cancel.is_set():
                raise Cancelled()
            relative = source.relative_to(source_root)
            target = stage / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            info = infos.get(relative)
            if info is not None:
                try:
                    if _copy_or_convert(source, target, info, maximum, compress_uncompressed, quality_rgba):
                        changed += 1
                except CorruptTexture as exc:
                    shutil.copy2(source, target)
                    warnings.append(f"{relative}: ошибка чтения текстуры: {exc}")
            else:
                shutil.copy2(source, target)
            if on_file is not None:
                on_file(index, len(files), relative)
        if cancel is not None and cancel.is_set():
            raise Cancelled()
        if destination.exists():
            return ProcessResult(skin.name, "skipped", f"Уже существует: {destination}", destination)
        stage.rename(destination)
        stage = None
        return ProcessResult(skin.name, "done", f"Готово: {destination}", destination, changed, tuple(warnings))
    except Cancelled:
        return ProcessResult(skin.name, "cancelled", "Отменено")
    except Exception as exc:
        return ProcessResult(skin.name, "error", f"Ошибка: {exc}")
    finally:
        if stage is not None:
            shutil.rmtree(stage, ignore_errors=True)


def _source_manifest(source_root: Path) -> tuple[list[Path], list[Path], tuple]:
    """Collect the source tree and a cheap change detector before replacement."""
    if not source_root.is_dir():
        raise FileNotFoundError(f"Исходный скин не найден: {source_root}")
    files: list[Path] = []
    directories: list[Path] = []
    signature: list[tuple] = []
    def fail_walk(exc: OSError) -> None:
        raise exc

    for root, dirs, names in os.walk(source_root, followlinks=False, onerror=fail_walk):
        root_path = Path(root)
        dirs.sort()
        for name in dirs:
            path = root_path / name
            if path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction()):
                raise ValueError(f"Скин содержит ссылку на папку: {path}")
            relative = path.relative_to(source_root)
            directories.append(relative)
            signature.append(("dir", relative.as_posix()))
        for name in sorted(names):
            path = root_path / name
            if path.is_symlink():
                raise ValueError(f"Скин содержит ссылку на файл: {path}")
            stat = path.stat()
            relative = path.relative_to(source_root)
            files.append(path)
            signature.append(("file", relative.as_posix(), stat.st_size, stat.st_mtime_ns))
    return files, directories, tuple(signature)


def _digest(path: Path) -> bytes:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(block)
    return digest.digest()


def _prepare_stage(source_root: Path, stage: Path, files: list[Path],
                   directories: list[Path], maximum: int, compress_uncompressed: bool,
                   quality_rgba: bool, cancel: Event | None,
                   on_file: Callable[[int, int, Path], None] | None) -> tuple[int, list[str], dict[Path, TextureInfo], set[Path]]:
    for relative in directories:
        (stage / relative).mkdir(parents=True, exist_ok=True)
    current = scan_skin(source_root)
    infos = {item.relative_path: item for item in current.textures}
    warnings = [f"{item.relative_path}: {item.warning}" for item in current.textures if item.warning]
    changed = 0
    fallbacks: set[Path] = set()
    for index, source in enumerate(files, 1):
        if cancel is not None and cancel.is_set():
            raise Cancelled()
        relative = source.relative_to(source_root)
        target = stage / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        info = infos.get(relative)
        if info is not None:
            try:
                if _copy_or_convert(source, target, info, maximum, compress_uncompressed, quality_rgba):
                    changed += 1
            except CorruptTexture as exc:
                shutil.copy2(source, target)
                warnings.append(f"{relative}: ошибка чтения текстуры: {exc}")
                fallbacks.add(relative)
        else:
            shutil.copy2(source, target)
        if on_file is not None:
            on_file(index, len(files), relative)
    return changed, warnings, infos, fallbacks


def _verify_stage(source_root: Path, stage: Path, files: list[Path],
                  infos: dict[Path, TextureInfo], maximum: int,
                  compress_uncompressed: bool, quality_rgba: bool,
                  cancel: Event | None, fallbacks: set[Path]) -> None:
    """Ensure replacements decode as planned and copied files kept their bytes."""
    for source in files:
        if cancel is not None and cancel.is_set():
            raise Cancelled()
        relative = source.relative_to(source_root)
        target = stage / relative
        info = infos.get(relative)
        if info is None:
            if _digest(source) != _digest(target):
                raise OSError(f"Копия файла отличается от оригинала: {relative}")
            continue
        plan = preview_texture(info, maximum, compress_uncompressed, quality_rgba)
        if plan.action != "convert" or relative in fallbacks:
            if _digest(source) != _digest(target):
                raise OSError(f"Копия DDS отличается от оригинала: {relative}")
            continue
        checked = inspect_dds(target, stage)
        if (checked.width, checked.height, checked.format, checked.mip_count) != (
                plan.width, plan.height, plan.format, plan.mip_count):
            raise OSError(f"Проверка обработанного DDS не пройдена: {relative}: {checked.warning or checked.format_label}")
        with Image.open(target) as image:
            image.load()


def _backup_target(source_root: Path, backup_dir: Path, mode: BackupMode) -> Path:
    stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
    suffix = ".zip" if mode == "zip" else ""
    return backup_dir / f"{source_root.name}__{stamp}-{uuid.uuid4().hex[:8]}{suffix}"


def _make_backup(source_root: Path, backup_dir: Path, files: list[Path],
                 directories: list[Path], mode: BackupMode,
                 cancel: Event | None,
                 on_file: Callable[[int, Path], None] | None = None) -> Path:
    target = _backup_target(source_root, backup_dir, mode)
    temporary = backup_dir / f".wtsac-backup-{uuid.uuid4().hex}"
    try:
        if mode == "zip":
            with zipfile.ZipFile(temporary, "w", compression=zipfile.ZIP_DEFLATED,
                                 compresslevel=6, allowZip64=True) as archive:
                archive.write(source_root, arcname=source_root.name)
                for relative in directories:
                    if cancel is not None and cancel.is_set():
                        raise Cancelled()
                    archive.write(source_root / relative, arcname=str(Path(source_root.name) / relative))
                for index, source in enumerate(files, 1):
                    if cancel is not None and cancel.is_set():
                        raise Cancelled()
                    archive.write(source, arcname=str(Path(source_root.name) / source.relative_to(source_root)))
                    if on_file is not None:
                        on_file(index, source.relative_to(source_root))
            with zipfile.ZipFile(temporary) as archive:
                if archive.testzip() is not None:
                    raise OSError("ZIP Backup не прошёл проверку CRC")
                archived_files = {name: item.file_size for name, item in
                                  ((item.filename, item) for item in archive.infolist()) if not name.endswith("/")}
                expected = {str(Path(source_root.name) / source.relative_to(source_root)).replace("\\", "/"):
                            source.stat().st_size for source in files}
                if archived_files != expected:
                    raise OSError("ZIP Backup содержит не все исходные файлы")
        else:
            temporary.mkdir()
            for relative in directories:
                (temporary / relative).mkdir(parents=True, exist_ok=True)
            for index, source in enumerate(files, 1):
                if cancel is not None and cancel.is_set():
                    raise Cancelled()
                target_file = temporary / source.relative_to(source_root)
                target_file.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(source, target_file)
                if _digest(source) != _digest(target_file):
                    raise OSError(f"Backup отличается от оригинала: {source.name}")
                if on_file is not None:
                    on_file(index, source.relative_to(source_root))
        if cancel is not None and cancel.is_set():
            raise Cancelled()
        temporary.rename(target)
        return target
    finally:
        if temporary.is_dir():
            shutil.rmtree(temporary, ignore_errors=True)
        elif temporary.exists():
            temporary.unlink(missing_ok=True)


def process_skin_in_place(skin: SkinInfo, maximum: int, compress_uncompressed: bool,
                          backup_mode: BackupMode = "zip", cancel: Event | None = None,
                          on_file: Callable[[int, int, Path], None] | None = None,
                          quality_rgba: bool = False) -> ProcessResult:
    """Stage and verify a skin, then swap directories with rollback on failure."""
    if maximum not in PRESETS:
        raise ValueError(f"Неизвестный пресет: {maximum}")
    if backup_mode not in ("zip", "folder", "none"):
        raise ValueError(f"Неизвестный формат Backup: {backup_mode}")
    source_root = skin.path.resolve()
    backup_dir = source_root.parent / BACKUP_DIR_NAME
    stage: Path | None = None
    backup_path: Path | None = None
    installed = False
    result: ProcessResult
    try:
        files, directories, signature = _source_manifest(source_root)
        with _backup_directory_lock:
            if backup_dir.is_symlink() or (hasattr(backup_dir, "is_junction") and backup_dir.is_junction()):
                raise ValueError(f"Папка Backup является ссылкой: {backup_dir}")
            backup_dir.mkdir(parents=True, exist_ok=True)
            stage = Path(tempfile.mkdtemp(prefix=f".{source_root.name}.wtsac-stage-", dir=backup_dir))
        total_steps = len(files) * (2 if backup_mode != "none" else 1) + 1

        def on_stage_file(index: int, total: int, relative: Path) -> None:
            if on_file is not None:
                on_file(index, total_steps, relative)

        changed, warnings, infos, fallbacks = _prepare_stage(source_root, stage, files, directories,
                                                              maximum, compress_uncompressed, quality_rgba,
                                                              cancel, on_stage_file)
        _verify_stage(source_root, stage, files, infos, maximum,
                      compress_uncompressed, quality_rgba, cancel, fallbacks)
        if _source_manifest(source_root)[2] != signature:
            raise OSError("Исходный скин изменился во время обработки; замена отменена")
        if backup_mode != "none":
            def on_backup_file(index: int, relative: Path) -> None:
                if on_file is not None:
                    on_file(len(files) + index, total_steps, Path("Backup") / relative)

            backup_path = _make_backup(source_root, backup_dir, files, directories,
                                       backup_mode, cancel, on_backup_file)
        if on_file is not None:
            on_file(total_steps, total_steps, Path("Проверка и замена"))
        if cancel is not None and cancel.is_set():
            raise Cancelled()
        if _source_manifest(source_root)[2] != signature:
            raise OSError("Исходный скин изменился во время создания Backup; замена отменена")
        hold = backup_dir / f".{source_root.name}.wtsac-original-{uuid.uuid4().hex}"
        source_root.rename(hold)
        try:
            stage.rename(source_root)
        except Exception as exc:
            try:
                hold.rename(source_root)
            except Exception as rollback_exc:
                try:
                    shutil.copytree(hold, source_root)
                except Exception as copy_exc:
                    raise OSError(
                        f"Не удалось вернуть исходный скин: {rollback_exc}; копирование тоже не удалось: "
                        f"{copy_exc}. Оригинал сохранён в {hold}") from exc
                raise OSError(f"Замена не удалась: {exc}. Исходный скин восстановлен копированием; "
                              f"временная копия осталась в {hold}") from exc
            raise
        stage = None
        installed = True
        try:
            shutil.rmtree(hold)
        except OSError as exc:
            warnings.append(f"Старая папка осталась в {hold}: {exc}")
        try:
            updated = scan_skin(source_root)
        except (OSError, ValueError) as exc:
            updated = None
            warnings.append(f"Не удалось обновить таблицу скина: {exc}")
        result = ProcessResult(skin.name, "done", f"Заменено: {source_root}", source_root,
                               changed, tuple(warnings), backup_path, updated)
    except Cancelled:
        result = ProcessResult(skin.name, "cancelled", "Отменено; исходный скин не изменён")
    except Exception as exc:
        recovery = "" if source_root.exists() else f" Оригинал может находиться в {backup_dir}"
        result = ProcessResult(skin.name, "error", f"Ошибка замены: {exc}.{recovery}", backup_path=backup_path)
    finally:
        if stage is not None:
            shutil.rmtree(stage, ignore_errors=True)
        if not installed and source_root.exists() and backup_path is not None:
            try:
                if backup_path.is_dir():
                    shutil.rmtree(backup_path)
                else:
                    backup_path.unlink(missing_ok=True)
                backup_path = None
                result = replace(result, backup_path=None)
            except OSError as exc:
                result = ProcessResult(skin.name, "error",
                                       f"{result.message} Не удалось удалить созданный Backup: {exc}",
                                       backup_path=backup_path)
        with _backup_directory_lock:
            try:
                backup_dir.rmdir()
            except OSError:
                pass
    return result
