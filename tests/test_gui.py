from __future__ import annotations

from pathlib import Path
from threading import Barrier
import time

import pytest

pytest.importorskip("PySide6")

from PySide6.QtCore import QMimeData, QPointF, Qt, QUrl
from PySide6.QtGui import QDropEvent
from PySide6.QtWidgets import QApplication, QMessageBox
from PIL import Image

from wtsac import gui
from wtsac.core import ProcessResult, _save_dxt1, discover_skins
from wtsac.gui import MainWindow


EXAMPLES = Path(__file__).resolve().parents[1] / "Example"


@pytest.fixture(scope="module")
def app() -> QApplication:
    instance = QApplication.instance()
    return instance if instance is not None else QApplication([])


def test_parent_scan_duplicate_and_drop(app: QApplication) -> None:
    window = MainWindow()
    folders = discover_skins(EXAMPLES, parent_folder=True)
    assert folders
    window.add_folders([EXAMPLES], parent_folder=True)
    assert len(window.skins) == len(folders)
    assert window.skin_table.rowCount() == len(folders)
    assert sum(len(skin.textures) for skin in window.skins) == len(list(EXAMPLES.rglob("*.dds")))
    window.add_folders([EXAMPLES], parent_folder=True)
    assert len(window.skins) == len(folders)
    window.close()


def test_drop_multiple_skin_folders(app: QApplication) -> None:
    window = MainWindow()
    mime = QMimeData()
    mime.setUrls([QUrl.fromLocalFile(str(path)) for path in EXAMPLES.iterdir() if path.is_dir()])
    event = QDropEvent(QPointF(0, 0), Qt.DropAction.CopyAction, mime,
                       Qt.MouseButton.NoButton, Qt.KeyboardModifier.NoModifier)
    window.drop_zone.dropEvent(event)
    assert len(window.skins) == len(discover_skins(EXAMPLES, parent_folder=True))
    assert window.texture_table.columnCount() == 9
    assert window.output_edit.text() == str(EXAMPLES)
    assert not window.start_button.isEnabled()
    assert "Заменить на месте" in window.destination_note.text()
    window.output_edit.setText(str(EXAMPLES / "My Output"))
    window.drop_zone.dropEvent(event)
    assert window.output_edit.text() == str(EXAMPLES / "My Output")
    window.close()


def test_window_processes_selected_skin(app: QApplication, tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    with Image.new("RGBA", (32, 16), (100, 120, 160, 255)) as image:
        image.save(source / "body.dds", format="DDS")
    window = MainWindow()
    window.add_folders([source])
    window.output_edit.setText(str(tmp_path / "Output"))
    assert window.start_button.isEnabled()
    window.start_processing()
    deadline = time.monotonic() + 10
    while window.worker is not None and time.monotonic() < deadline:
        app.processEvents()
        time.sleep(0.01)
    app.processEvents()
    assert window.worker is None
    assert (tmp_path / "Output" / "Skin" / "body.dds").exists()
    assert "Готово" in window.log.toPlainText()
    window.close()


def test_window_buttons(app: QApplication) -> None:
    window = MainWindow()
    window.show()
    app.processEvents()
    assert window.windowFlags() & Qt.WindowType.FramelessWindowHint
    assert window.minimize_button.x() < window.close_button.x()
    window.minimize_button.click()
    assert window.isMinimized()
    window.showNormal()
    window.close_button.click()
    assert not window.isVisible()


@pytest.mark.parametrize("replacing", [False, True])
def test_skins_run_in_parallel(app: QApplication, tmp_path: Path,
                               monkeypatch: pytest.MonkeyPatch, replacing: bool) -> None:
    folders = [tmp_path / "Original" / name for name in ("Skin A", "Skin B")]
    for folder in folders:
        folder.mkdir(parents=True)
        with Image.new("RGBA", (32, 16), (100, 120, 160, 255)) as image:
            image.save(folder / "body.dds", format="DDS")

    process_name = "process_skin_in_place" if replacing else "process_skin"
    process = getattr(gui, process_name)
    started = Barrier(2, timeout=5)

    def synchronized_process(*args, **kwargs):
        started.wait()
        return process(*args, **kwargs)

    monkeypatch.setattr(gui.os, "cpu_count", lambda: 2)
    monkeypatch.setattr(gui, process_name, synchronized_process)
    monkeypatch.setattr(QMessageBox, "question", lambda *args: QMessageBox.StandardButton.Yes)
    window = MainWindow()
    window.add_folders(folders)
    window.mode.setCurrentIndex(int(replacing))
    window.output_edit.setText(str(tmp_path / "Output"))
    progress: list[int] = []
    window.progress.valueChanged.connect(progress.append)
    window.start_processing()
    deadline = time.monotonic() + 10
    while window.worker is not None and time.monotonic() < deadline:
        app.processEvents()
        time.sleep(0.01)
    assert window.worker is None
    assert progress == sorted(progress)
    assert window.progress.value() == 100
    assert window.log.toPlainText().count("Изменено DDS:") == 2
    if replacing:
        assert len(list((folders[0].parent / gui.BACKUP_DIR_NAME).glob("*.zip"))) == 2
    else:
        assert all((tmp_path / "Output" / folder.name / "body.dds").is_file() for folder in folders)
    window.close()


def test_cancel_does_not_start_queued_skins(app: QApplication, tmp_path: Path,
                                            monkeypatch: pytest.MonkeyPatch) -> None:
    folders = [tmp_path / name for name in ("Skin A", "Skin B", "Skin C")]
    for folder in folders:
        folder.mkdir()
        with Image.new("RGBA", (32, 16)) as image:
            image.save(folder / "body.dds", format="DDS")

    started = Barrier(3, timeout=5)
    processed: list[Path] = []

    def wait_for_cancel(skin, output, maximum, compress, cancel, on_file, *, quality_rgba):
        processed.append(skin.path)
        started.wait()
        assert cancel.wait(5)
        return ProcessResult(skin.name, "cancelled", "Отменено")

    monkeypatch.setattr(gui.os, "cpu_count", lambda: 2)
    monkeypatch.setattr(gui, "process_skin", wait_for_cancel)
    window = MainWindow()
    window.add_folders(folders)
    window.output_edit.setText(str(tmp_path / "Output"))
    window.start_processing()
    started.wait()
    window.cancel_processing()
    deadline = time.monotonic() + 10
    while window.worker is not None and time.monotonic() < deadline:
        app.processEvents()
        time.sleep(0.01)
    assert window.worker is None
    assert set(processed) == set(folders[:2])
    assert window.progress.value() == 0
    assert window.statusBar().currentMessage() == "Обработка отменена"
    window.close()


def test_quality_checkbox_updates_preview(app: QApplication, tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    with Image.new("RGBA", (2048, 1024), (100, 120, 160, 255)) as image:
        image.save(source / "body.dds", format="DDS", pixel_format="DXT5")
    window = MainWindow()
    window.add_folders([source])
    window.preset.setCurrentIndex(2)
    window.compress.setChecked(True)
    window.quality.setChecked(True)
    assert not window.compress.isChecked()
    assert not window.compress.isEnabled()
    assert "RGBA8" in window.texture_table.item(0, 6).text()
    window.close()


def test_dxt1_has_memory_and_resize_preview_without_warning(app: QApplication, tmp_path: Path) -> None:
    source = tmp_path / "Skin"
    source.mkdir()
    with Image.new("RGBA", (4096, 4096), (100, 120, 160, 255)) as image:
        _save_dxt1(image, source / "su_30sm_c.dds", normal_map=False)
    window = MainWindow()
    window.add_folders([source])
    window.preset.setCurrentIndex(1)
    row = next(index for index, texture in enumerate(window.skins[0].textures)
               if texture.relative_path.name == "su_30sm_c.dds")
    assert window.texture_table.item(row, 2).text() == "DXT1 / BC1"
    assert window.texture_table.item(row, 4).text() == "8.0 МиБ"
    assert window.texture_table.item(row, 5).text() == "2048×2048"
    assert window.texture_table.item(row, 7).text() == "2.0 МиБ"
    assert window.texture_table.item(row, 8).text() == "Обработать"
    assert window.texture_table.item(row, 0).toolTip() == ""
    window.quality.setChecked(True)
    assert window.texture_table.item(row, 6).text() == "RGBA8 (без сжатия)"
    assert window.texture_table.item(row, 7).text() == "16.0 МиБ"
    window.close()


def test_rgba_byte_order_has_memory_and_conversion_preview(app: QApplication) -> None:
    source = EXAMPLES / "M1A2 Аниме Чёрно-Белый"
    if not source.is_dir():
        pytest.skip("M1A2 sample is not available")
    window = MainWindow()
    window.add_folders([source])
    window.preset.setCurrentIndex(1)
    row = next(index for index, texture in enumerate(window.skins[0].textures)
               if texture.relative_path.name == "m1a2_abrams_turret_c.dds")
    assert window.texture_table.item(row, 2).text() == "RGBA8 (без сжатия)"
    assert window.texture_table.item(row, 4).text() == "64.0 МиБ"
    assert window.texture_table.item(row, 5).text() == "2048×2048"
    assert window.texture_table.item(row, 7).text() == "16.0 МиБ"
    assert window.texture_table.item(row, 8).text() == "Обработать"
    assert window.texture_table.item(row, 0).toolTip() == ""
    window.compress.setChecked(True)
    assert window.texture_table.item(row, 6).text() == "DXT5 / BC3"
    assert window.texture_table.item(row, 7).text() == "4.0 МиБ"
    window.close()


def test_tables_remain_usable_at_compact_window_size(app: QApplication) -> None:
    window = MainWindow()
    window.resize(1193, 788)
    window.show()
    app.processEvents()
    assert window.skin_table.height() >= 140
    assert window.texture_table.height() >= 200
    window.close()


def test_replace_from_different_parents(app: QApplication, tmp_path: Path,
                                        monkeypatch: pytest.MonkeyPatch) -> None:
    folders = [tmp_path / "one" / "Skin A", tmp_path / "two" / "Skin B"]
    for folder in folders:
        folder.mkdir(parents=True)
        with Image.new("RGBA", (32, 16), (100, 120, 160, 255)) as image:
            image.save(folder / "body.dds", format="DDS")
    window = MainWindow()
    window.add_dropped_paths(folders)
    assert window.output_edit.text() == str(folders[0].parent)
    window.mode.setCurrentIndex(1)
    assert window.start_button.isEnabled()
    assert not window.output_edit.isEnabled()
    shown: list[str] = []

    def confirm(*args, **kwargs):
        shown.append(args[2])
        return QMessageBox.StandardButton.Yes

    monkeypatch.setattr(QMessageBox, "question", confirm)
    window.start_processing()
    deadline = time.monotonic() + 10
    while window.worker is not None and time.monotonic() < deadline:
        app.processEvents()
        time.sleep(0.01)
    app.processEvents()
    assert window.worker is None
    assert all(str(folder) in shown[0] for folder in folders)
    assert all((folder.parent / "WTSAC_Backup").is_dir() for folder in folders)
    assert window.log.toPlainText().count("Backup:") >= 2
    window.close()
