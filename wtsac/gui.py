"""Windows desktop interface for batch skin inspection and conversion."""

from __future__ import annotations

import os
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event

from PySide6.QtCore import Qt, QThread, Signal
from PySide6.QtGui import QColor, QDragEnterEvent, QDropEvent
from PySide6.QtWidgets import (
    QApplication, QCheckBox, QComboBox, QFileDialog, QFrame, QGridLayout,
    QHBoxLayout, QLabel, QLineEdit, QMainWindow, QMessageBox, QPlainTextEdit,
    QProgressBar, QPushButton, QScrollArea, QSplitter, QTableWidget, QTableWidgetItem,
    QVBoxLayout, QWidget, QHeaderView, QAbstractItemView,
)

from .core import (BACKUP_DIR_NAME, PRESETS, ProcessResult, SkinInfo, discover_skins,
                   preview_texture, process_skin, process_skin_in_place, scan_skin)


def mib(value: int | None) -> str:
    return "—" if value is None else f"{value / (1024 * 1024):.1f} МиБ"


class DropZone(QFrame):
    paths_dropped = Signal(list)

    def __init__(self) -> None:
        super().__init__()
        self.setObjectName("dropZone")
        self.setAcceptDrops(True)
        layout = QVBoxLayout(self)
        title = QLabel("Перетащите сюда папку со скинами или несколько папок скинов")
        title.setAlignment(Qt.AlignmentFlag.AlignCenter)
        hint = QLabel("Папки из Проводника можно добавлять по одной и группой")
        hint.setAlignment(Qt.AlignmentFlag.AlignCenter)
        hint.setObjectName("muted")
        layout.addWidget(title)
        layout.addWidget(hint)

    def dragEnterEvent(self, event: QDragEnterEvent) -> None:
        if event.mimeData().hasUrls() and any(url.isLocalFile() for url in event.mimeData().urls()):
            event.acceptProposedAction()
        else:
            event.ignore()

    def dropEvent(self, event: QDropEvent) -> None:
        paths = [Path(url.toLocalFile()) for url in event.mimeData().urls() if url.isLocalFile()]
        self.paths_dropped.emit(paths)
        event.acceptProposedAction()


class WindowHeader(QWidget):
    def mousePressEvent(self, event) -> None:
        if event.button() == Qt.MouseButton.LeftButton:
            handle = self.window().windowHandle()
            if handle is not None and handle.startSystemMove():
                event.accept()
                return
        super().mousePressEvent(event)

    def mouseDoubleClickEvent(self, event) -> None:
        if event.button() == Qt.MouseButton.LeftButton:
            window = self.window()
            if window.isMaximized():
                window.showNormal()
            else:
                window.showMaximized()
            event.accept()
            return
        super().mouseDoubleClickEvent(event)


class ProcessingThread(QThread):
    progress = Signal(int, int, int, int, str)
    skin_result = Signal(object)

    def __init__(self, skins: list[SkinInfo], destination: Path | None, maximum: int,
                 compress_uncompressed: bool, quality_rgba: bool,
                 replace_originals: bool = False, backup_mode: str = "zip") -> None:
        super().__init__()
        self.skins = skins
        self.destination = destination
        self.maximum = maximum
        self.compress_uncompressed = compress_uncompressed
        self.quality_rgba = quality_rgba
        self.replace_originals = replace_originals
        self.backup_mode = backup_mode
        self.cancel_event = Event()

    def run(self) -> None:
        groups: dict[str | Path, list[tuple[int, SkinInfo]]] = {}
        selected_paths = {skin.path for skin in self.skins}
        for skin_index, skin in enumerate(self.skins):
            if self.replace_originals:
                # Replacing a parent and its child must keep the original selection order.
                key = next((p for p in reversed(skin.path.parents) if p in selected_paths), skin.path)
            else:
                # Copies with the same name share a destination.
                key = skin.name.casefold()
            groups.setdefault(key, []).append((skin_index, skin))
        if not groups:
            return
        with ThreadPoolExecutor(max_workers=min(4, os.cpu_count() or 2, len(groups))) as pool:
            jobs = [pool.submit(self._process_group, group) for group in groups.values()]
            for job in jobs:
                job.result()

    def _process_group(self, group: list[tuple[int, SkinInfo]]) -> None:
        for skin_index, skin in group:
            if self.cancel_event.is_set():
                return
            result = self._process_one(skin_index, skin)
            self.skin_result.emit(result)
            if result.status == "cancelled":
                return
            self.progress.emit(skin_index, len(self.skins), 1, 1, result.message)

    def _process_one(self, skin_index: int, skin: SkinInfo) -> ProcessResult:
        def on_file(index: int, total: int, relative: Path) -> None:
            self.progress.emit(skin_index, len(self.skins), index, total + 1,
                               f"{skin.name} / {relative}")

        try:
            if self.replace_originals:
                return process_skin_in_place(skin, self.maximum, self.compress_uncompressed,
                                             self.backup_mode, self.cancel_event, on_file,
                                             quality_rgba=self.quality_rgba)
            assert self.destination is not None
            return process_skin(skin, self.destination, self.maximum,
                                self.compress_uncompressed, self.cancel_event, on_file,
                                quality_rgba=self.quality_rgba)
        except Exception as exc:
            return ProcessResult(skin.name, "error", f"Ошибка: {exc}")


class MainWindow(QMainWindow):
    def __init__(self) -> None:
        super().__init__()
        self.setWindowTitle("WTSAC — War Thunder Skin Auto Compression")
        self.setWindowFlag(Qt.WindowType.FramelessWindowHint)
        self.resize(1200, 800)
        self.skins: list[SkinInfo] = []
        self.known_paths: set[str] = set()
        self.worker: ProcessingThread | None = None
        self._updating_table = False
        self._skin_progress: dict[int, float] = {}

        body = QWidget()
        self.setCentralWidget(body)
        layout = QVBoxLayout(body)
        layout.setContentsMargins(18, 16, 18, 16)
        layout.setSpacing(12)

        header = WindowHeader()
        header_layout = QHBoxLayout(header)
        header_layout.setContentsMargins(0, 0, 0, 0)
        header_layout.setSpacing(6)
        title = QLabel("Скины War Thunder")
        title.setObjectName("title")
        title.setAttribute(Qt.WidgetAttribute.WA_TransparentForMouseEvents)
        header_layout.addWidget(title, 1)
        self.minimize_button = QPushButton("−")
        self.minimize_button.setObjectName("minimizeButton")
        self.minimize_button.clicked.connect(self.showMinimized)
        self.close_button = QPushButton("×")
        self.close_button.setObjectName("closeButton")
        self.close_button.clicked.connect(self.close)
        for button, label in ((self.minimize_button, "Свернуть"), (self.close_button, "Закрыть")):
            button.setFixedSize(44, 32)
            button.setAccessibleName(label)
            button.setToolTip(label)
            header_layout.addWidget(button)
        layout.addWidget(header)
        subtitle = QLabel("Проверьте текстуры, выберите предел разрешения и сохраните уменьшенные копии.")
        subtitle.setObjectName("muted")
        layout.addWidget(subtitle)

        buttons = QHBoxLayout()
        self.parent_button = QPushButton("Добавить папку со скинами")
        self.parent_button.clicked.connect(self.add_parent_folder)
        self.skin_button = QPushButton("Добавить папку скина")
        self.skin_button.clicked.connect(self.add_skin_folder)
        self.remove_button = QPushButton("Убрать из списка")
        self.remove_button.clicked.connect(self.remove_current_skin)
        self.select_button = QPushButton("Выбрать все")
        self.select_button.clicked.connect(self.select_all_skins)
        for widget in (self.parent_button, self.skin_button, self.remove_button, self.select_button):
            buttons.addWidget(widget)
        buttons.addStretch()
        layout.addLayout(buttons)

        self.drop_zone = DropZone()
        self.drop_zone.paths_dropped.connect(self.add_dropped_paths)
        layout.addWidget(self.drop_zone)

        splitter = QSplitter(Qt.Orientation.Vertical)
        self.skin_table = QTableWidget(0, 5)
        self.skin_table.setHorizontalHeaderLabels(["Выбор", "Скин", "DDS", "VRAM", "Путь"])
        self.skin_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.skin_table.setSelectionMode(QAbstractItemView.SelectionMode.SingleSelection)
        self.skin_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        self.skin_table.verticalHeader().setVisible(False)
        self.skin_table.horizontalHeader().setSectionResizeMode(4, QHeaderView.ResizeMode.Stretch)
        self.skin_table.setColumnWidth(0, 70)
        self.skin_table.setColumnWidth(1, 220)
        self.skin_table.setColumnWidth(2, 65)
        self.skin_table.setColumnWidth(3, 95)
        self.skin_table.itemChanged.connect(self.on_skin_item_changed)
        self.skin_table.itemSelectionChanged.connect(self.refresh_textures)
        splitter.addWidget(self.skin_table)

        self.texture_table = QTableWidget(0, 9)
        self.texture_table.setHorizontalHeaderLabels([
            "DDS-файл", "Исходное", "Формат", "На диске", "VRAM",
            "После", "Формат после", "После VRAM", "Действие",
        ])
        self.texture_table.setSelectionBehavior(QAbstractItemView.SelectionBehavior.SelectRows)
        self.texture_table.setEditTriggers(QAbstractItemView.EditTrigger.NoEditTriggers)
        self.texture_table.verticalHeader().setVisible(False)
        self.texture_table.horizontalHeader().setSectionResizeMode(0, QHeaderView.ResizeMode.Stretch)
        for col, width in {1: 105, 2: 150, 3: 95, 4: 95, 5: 105, 6: 150, 7: 105, 8: 140}.items():
            self.texture_table.setColumnWidth(col, width)
        splitter.addWidget(self.texture_table)
        splitter.setChildrenCollapsible(False)
        splitter.setSizes([180, 260])

        settings = QFrame()
        settings.setObjectName("settings")
        grid = QGridLayout(settings)
        grid.addWidget(QLabel("Макс. сторона:"), 0, 0, 1, 2)
        self.preset = QComboBox()
        for value in PRESETS:
            self.preset.addItem(f"{value} px", value)
        self.preset.currentIndexChanged.connect(self.refresh_preview)
        grid.addWidget(self.preset, 1, 0, 1, 2)
        self.compress = QCheckBox("Сжимать RGBA в DXT5")
        self.compress.setChecked(False)
        self.compress.toggled.connect(self.refresh_preview)
        grid.addWidget(self.compress, 2, 0, 1, 2)
        self.quality = QCheckBox("Контуры: RGBA8")
        self.quality.setChecked(False)
        self.quality.setToolTip("Режим качества контуров без блоков DXT1/DXT5. Текстура 2048×2048 занимает 16 МиБ вместо 2 МиБ в DXT1 или 4 МиБ в DXT5.")
        self.quality.toggled.connect(self.on_quality_toggled)
        grid.addWidget(self.quality, 3, 0, 1, 2)

        grid.addWidget(QLabel("Сохранение:"), 4, 0, 1, 2)
        self.mode = QComboBox()
        self.mode.addItem("Сохранить копии", "copy")
        self.mode.addItem("Заменить на месте", "replace")
        self.mode.currentIndexChanged.connect(self.on_mode_changed)
        grid.addWidget(self.mode, 5, 0, 1, 2)

        self.output_label = QLabel("Папка результата:")
        grid.addWidget(self.output_label, 6, 0, 1, 2)
        self.output_edit = QLineEdit()
        self.output_edit.setPlaceholderText("Выберите отдельную папку для обработанных скинов")
        self.output_edit.textChanged.connect(self.refresh_preview)
        grid.addWidget(self.output_edit, 7, 0)
        self.output_button = QPushButton("Обзор…")
        self.output_button.clicked.connect(self.choose_output)
        grid.addWidget(self.output_button, 7, 1)

        self.backup = QCheckBox("Создать Backup")
        self.backup.setChecked(True)
        self.backup.toggled.connect(self.on_backup_toggled)
        grid.addWidget(self.backup, 8, 0, 1, 2)
        self.backup_format = QComboBox()
        self.backup_format.addItem("ZIP (рекомендуется)", "zip")
        self.backup_format.addItem("Папка", "folder")
        grid.addWidget(self.backup_format, 9, 0, 1, 2)

        side = QWidget()
        side_layout = QVBoxLayout(side)
        side_layout.setContentsMargins(0, 0, 0, 0)
        side_layout.setSpacing(8)
        side_layout.addWidget(settings)

        self.summary = QLabel("Добавьте папки скинов для просмотра оценки.")
        self.summary.setWordWrap(True)
        side_layout.addWidget(self.summary)
        self.destination_note = QLabel("")
        self.destination_note.setWordWrap(True)
        self.destination_note.setStyleSheet("color: #ffbf72;")
        side_layout.addWidget(self.destination_note)
        note = QLabel("Жёлтые строки — DDS без обработки; наведите курсор для причины. VRAM рассчитан по всем mipmap-уровням и может отличаться от расхода памяти в игре.")
        note.setObjectName("muted")
        note.setWordWrap(True)
        side_layout.addWidget(note)
        side_layout.addStretch()

        side_scroll = QScrollArea()
        side_scroll.setWidgetResizable(True)
        side_scroll.setFrameShape(QFrame.Shape.NoFrame)
        side_scroll.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        side_scroll.setWidget(side)
        content = QSplitter(Qt.Orientation.Horizontal)
        content.setChildrenCollapsible(False)
        content.addWidget(splitter)
        content.addWidget(side_scroll)
        content.setStretchFactor(0, 3)
        content.setStretchFactor(1, 1)
        content.setSizes([780, 380])
        layout.addWidget(content, 1)

        action_bar = QHBoxLayout()
        self.start_button = QPushButton("Обработать выбранные скины")
        self.start_button.setObjectName("primary")
        self.start_button.clicked.connect(self.start_processing)
        self.cancel_button = QPushButton("Отмена")
        self.cancel_button.setEnabled(False)
        self.cancel_button.clicked.connect(self.cancel_processing)
        self.progress = QProgressBar()
        self.progress.setRange(0, 100)
        self.progress.setValue(0)
        action_bar.addWidget(self.start_button)
        action_bar.addWidget(self.cancel_button)
        action_bar.addWidget(self.progress, 1)
        layout.addLayout(action_bar)

        self.log = QPlainTextEdit()
        self.log.setReadOnly(True)
        self.log.setMaximumBlockCount(1000)
        self.log.setPlaceholderText("Здесь появится отчёт об обработке.")
        self.log.setFixedHeight(82)
        layout.addWidget(self.log)

        self.statusBar().setSizeGripEnabled(True)
        self.setStyleSheet("""
            QMainWindow, QWidget { background: #141a22; color: #edf2f7; font-size: 13px; }
            QLabel#title { font-size: 25px; font-weight: bold; }
            QLabel#muted { color: #94a4b9; }
            QFrame#dropZone { border: 2px dashed #4d789e; border-radius: 10px; background: #1b2836; min-height: 72px; }
            QFrame#settings { background: #1b2530; border-radius: 8px; padding: 5px; }
            QPushButton { background: #2b3b4f; border: 1px solid #45617d; border-radius: 6px; padding: 7px 12px; }
            QPushButton:hover { background: #38536d; }
            QPushButton:disabled { color: #748499; background: #26313d; }
            QPushButton#minimizeButton, QPushButton#closeButton {
                background: transparent; border-color: transparent; padding: 0; font-size: 22px;
            }
            QPushButton#minimizeButton:hover, QPushButton#minimizeButton:pressed { background: #2b3b4f; }
            QPushButton#closeButton:hover, QPushButton#closeButton:pressed { background: #b73b46; }
            QPushButton#minimizeButton:focus, QPushButton#closeButton:focus { border-color: #4d789e; }
            QPushButton#primary { background: #2273a9; border-color: #368bc1; font-weight: bold; }
            QPushButton#primary:hover { background: #2c8bc8; }
            QTableWidget, QPlainTextEdit, QLineEdit, QComboBox { background: #1b2530; border: 1px solid #334454; border-radius: 5px; }
            QHeaderView::section { background: #263646; color: #edf2f7; border: 0; padding: 5px; }
            QTableWidget::item:selected { background: #285579; }
            QLineEdit, QComboBox { padding: 5px; }
            QProgressBar { background: #263646; border-radius: 5px; text-align: center; }
            QProgressBar::chunk { background: #3284b9; border-radius: 5px; }
        """)
        self.on_mode_changed()
        self.parent_button.setFocus()

    def add_parent_folder(self) -> None:
        path = QFileDialog.getExistingDirectory(self, "Выберите папку, содержащую скины")
        if path:
            self.add_folders([Path(path)], parent_folder=True)

    def add_skin_folder(self) -> None:
        path = QFileDialog.getExistingDirectory(self, "Выберите папку скина")
        if path:
            self.add_folders([Path(path)])

    def add_dropped_paths(self, paths: list[Path]) -> None:
        self.add_folders(paths, autofill_output=True)

    def add_folders(self, paths: list[Path], parent_folder: bool = False,
                    autofill_output: bool = False) -> None:
        if self.worker is not None:
            return
        previously_checked = {str(skin.path).casefold() for skin in self.selected_skins()}
        added = 0
        first_parent: Path | None = None
        for path in paths:
            if not path.is_dir():
                self.log.appendPlainText(f"Не папка: {path}")
                continue
            try:
                candidates = discover_skins(path, parent_folder=parent_folder)
            except OSError as exc:
                self.log.appendPlainText(f"Не удалось прочитать папку {path}: {exc}")
                continue
            if not candidates:
                self.log.appendPlainText(f"Скины с DDS не найдены: {path}")
            for candidate in candidates:
                if first_parent is None:
                    first_parent = candidate.parent
                key = str(candidate.resolve()).casefold()
                if key in self.known_paths:
                    continue
                try:
                    skin = scan_skin(candidate)
                except (OSError, ValueError) as exc:
                    self.log.appendPlainText(str(exc))
                    continue
                self.known_paths.add(key)
                self.skins.append(skin)
                previously_checked.add(str(skin.path).casefold())
                added += 1
        if added:
            self.populate_skin_table(previously_checked)
            self.log.appendPlainText(f"Добавлено скинов: {added}")
        if autofill_output and first_parent is not None and not self.output_edit.text().strip():
            self.output_edit.setText(str(first_parent))

    def populate_skin_table(self, checked_paths: set[str] | None = None) -> None:
        if checked_paths is None:
            checked_paths = {str(skin.path).casefold() for skin in self.skins}
        self._updating_table = True
        self.skin_table.setRowCount(len(self.skins))
        for row, skin in enumerate(self.skins):
            check = QTableWidgetItem()
            check.setFlags(Qt.ItemFlag.ItemIsEnabled | Qt.ItemFlag.ItemIsUserCheckable | Qt.ItemFlag.ItemIsSelectable)
            check.setCheckState(Qt.CheckState.Checked if str(skin.path).casefold() in checked_paths else Qt.CheckState.Unchecked)
            total_vram = sum(t.vram_bytes or 0 for t in skin.textures)
            fields = [check, QTableWidgetItem(skin.name), QTableWidgetItem(str(len(skin.textures))),
                      QTableWidgetItem(mib(total_vram)), QTableWidgetItem(str(skin.path))]
            for col, item in enumerate(fields):
                self.skin_table.setItem(row, col, item)
        self._updating_table = False
        if self.skins:
            self.skin_table.selectRow(len(self.skins) - 1)
        self.refresh_preview()

    def selected_skins(self) -> list[SkinInfo]:
        return [skin for row, skin in enumerate(self.skins)
                if self.skin_table.item(row, 0) is not None
                and self.skin_table.item(row, 0).checkState() == Qt.CheckState.Checked]

    def on_skin_item_changed(self, item: QTableWidgetItem) -> None:
        if not self._updating_table and item.column() == 0:
            self.refresh_preview()

    def remove_current_skin(self) -> None:
        row = self.skin_table.currentRow()
        if row < 0 or self.worker is not None:
            return
        checked_paths = {str(skin.path).casefold() for skin in self.selected_skins()}
        skin = self.skins.pop(row)
        self.known_paths.discard(str(skin.path.resolve()).casefold())
        checked_paths.discard(str(skin.path).casefold())
        self.populate_skin_table(checked_paths)
        if not self.skins:
            self.texture_table.setRowCount(0)

    def select_all_skins(self) -> None:
        for row in range(self.skin_table.rowCount()):
            self.skin_table.item(row, 0).setCheckState(Qt.CheckState.Checked)

    def choose_output(self) -> None:
        path = QFileDialog.getExistingDirectory(self, "Выберите отдельную папку результата")
        if path:
            self.output_edit.setText(path)

    def on_mode_changed(self) -> None:
        replacing = self.mode.currentData() == "replace"
        available = self.worker is None
        self.output_label.setEnabled(not replacing)
        self.output_edit.setEnabled(available and not replacing)
        self.output_button.setEnabled(available and not replacing)
        self.backup.setEnabled(available and replacing)
        self.backup_format.setEnabled(available and replacing and self.backup.isChecked())
        self.start_button.setText("Заменить выбранные скины" if replacing else "Обработать выбранные скины")
        self.refresh_preview()

    def on_backup_toggled(self, checked: bool) -> None:
        self.backup_format.setEnabled(checked and self.worker is None and self.mode.currentData() == "replace")
        self.refresh_preview()

    def on_quality_toggled(self, checked: bool) -> None:
        if checked:
            self.compress.setChecked(False)
        self.compress.setEnabled(not checked and self.worker is None)
        self.refresh_preview()

    def refresh_preview(self) -> None:
        maximum = int(self.preset.currentData())
        selected = self.selected_skins()
        textures = [texture for skin in selected for texture in skin.textures]
        source_vram = sum(texture.vram_bytes or 0 for texture in textures)
        previews = [preview_texture(texture, maximum, self.compress.isChecked(), self.quality.isChecked())
                    for texture in textures]
        output_vram = sum(preview.vram_bytes or 0 for preview in previews)
        changed = sum(preview.action == "convert" for preview in previews)
        unsupported = sum(preview.action == "unsupported" for preview in previews)
        self.summary.setText(
            f"Выбрано скинов: {len(selected)} · DDS: {len(textures)} · будут изменены: {changed} · "
            f"неподдерживаемых: {unsupported} · VRAM известных текстур: {mib(source_vram)} → {mib(output_vram)}"
        )
        replacing = self.mode.currentData() == "replace"
        output_text = self.output_edit.text().strip()
        blocked = False
        if replacing:
            backup_text = ("без Backup" if not self.backup.isChecked() else
                           f"Backup: {self.backup_format.currentText()} в {BACKUP_DIR_NAME} рядом с каждым скином")
            self.destination_note.setText(f"Исходные папки будут заменены. {backup_text}.")
        elif output_text:
            try:
                destination = Path(output_text).expanduser().resolve()
                invalid = [skin for skin in selected if destination == skin.path or skin.path in destination.parents]
                skipped = [skin for skin in selected if (destination / skin.name).exists()]
                if invalid:
                    blocked = True
                    self.destination_note.setText("Папка результата находится внутри исходного скина. Выберите другой путь.")
                elif skipped:
                    names = ", ".join(skin.name for skin in skipped[:3])
                    more = "…" if len(skipped) > 3 else ""
                    self.destination_note.setText(
                        f"Уже существует: {len(skipped)} скин(ов) ({names}{more}). Они будут пропущены. "
                        "Для замены выберите «Заменить на месте» или другую папку результата.")
                    blocked = len(skipped) == len(selected)
                else:
                    self.destination_note.setText("")
            except (OSError, ValueError) as exc:
                blocked = True
                self.destination_note.setText(f"Неверная папка результата: {exc}")
        else:
            self.destination_note.setText("")
        if self.worker is None:
            self.start_button.setEnabled(bool(selected) and (replacing or bool(output_text)) and not blocked)
        self.refresh_textures()

    def refresh_textures(self) -> None:
        row = self.skin_table.currentRow()
        if row < 0 or row >= len(self.skins):
            self.texture_table.setRowCount(0)
            return
        skin = self.skins[row]
        maximum = int(self.preset.currentData())
        self.texture_table.setRowCount(len(skin.textures))
        for index, texture in enumerate(skin.textures):
            preview = preview_texture(texture, maximum, self.compress.isChecked(), self.quality.isChecked())
            current_size = f"{texture.width}×{texture.height}" if texture.width and texture.height else "—"
            target_size = f"{preview.width}×{preview.height}" if preview.width and preview.height else "—"
            action = {"copy": "Без изменений", "convert": "Обработать", "unsupported": "Копия без правки"}[preview.action]
            fields = [str(texture.relative_path), current_size, texture.format_label,
                      mib(texture.size_bytes), mib(texture.vram_bytes), target_size,
                      preview.format_label, mib(preview.vram_bytes), action]
            for col, value in enumerate(fields):
                item = QTableWidgetItem(value)
                if texture.warning:
                    item.setToolTip(texture.warning)
                    item.setForeground(QColor("#ffbf72"))
                elif texture.mip_count > 1:
                    item.setToolTip(f"Mipmap-уровней: {texture.mip_count}")
                self.texture_table.setItem(index, col, item)

    def start_processing(self) -> None:
        selected = self.selected_skins()
        if not selected or self.worker is not None:
            return
        replacing = self.mode.currentData() == "replace"
        destination: Path | None = None
        if replacing:
            backup_mode = str(self.backup_format.currentData()) if self.backup.isChecked() else "none"
            lines = "\n".join(str(skin.path) for skin in selected)
            backups = ("Backup выключен" if backup_mode == "none" else
                       f"Backup: {backup_mode.upper()} в папке {BACKUP_DIR_NAME} рядом с каждым скином")
            answer = QMessageBox.question(
                self, "Подтвердите замену",
                f"Будут заменены исходные папки ({len(selected)}):\n{lines}\n\n"
                f"Максимальная сторона: {self.preset.currentData()} px\n"
                f"Качество контуров: {'да' if self.quality.isChecked() else 'нет'}\n"
                f"Сжимать несжатые DDS: {'да' if self.compress.isChecked() else 'нет'}\n"
                f"{backups}\n\nПродолжить?",
                QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No,
                QMessageBox.StandardButton.No,
            )
            if answer != QMessageBox.StandardButton.Yes:
                return
        else:
            backup_mode = "none"
            output_text = self.output_edit.text().strip()
            if not output_text:
                return
            destination = Path(output_text).expanduser().resolve()
            for skin in selected:
                if destination == skin.path or skin.path in destination.parents:
                    QMessageBox.warning(self, "Неверная папка", f"Папка результата находится внутри скина: {skin.name}")
                    return
        self.worker = ProcessingThread(selected, destination, int(self.preset.currentData()),
                                       self.compress.isChecked(), self.quality.isChecked(),
                                       replacing, backup_mode)
        self.worker.progress.connect(self.on_progress)
        self.worker.skin_result.connect(self.on_result)
        self.worker.finished.connect(self.on_finished)
        for button in (self.parent_button, self.skin_button, self.remove_button, self.select_button,
                       self.output_button, self.start_button):
            button.setEnabled(False)
        self.output_edit.setEnabled(False)
        self.preset.setEnabled(False)
        self.compress.setEnabled(False)
        self.quality.setEnabled(False)
        self.mode.setEnabled(False)
        self.backup.setEnabled(False)
        self.backup_format.setEnabled(False)
        self.cancel_button.setEnabled(True)
        self._skin_progress.clear()
        self.progress.setValue(0)
        self.log.appendPlainText(f"Начата {'замена' if replacing else 'обработка'} {len(selected)} скинов"
                                 + ("" if replacing else f" в {destination}"))
        self.worker.start()

    def cancel_processing(self) -> None:
        if self.worker is not None:
            self.worker.cancel_event.set()
            self.cancel_button.setEnabled(False)
            self.log.appendPlainText("Ожидание остановки активных задач…")
            self.statusBar().showMessage("Отмена обработки…")

    def on_progress(self, skin_index: int, skin_count: int, file_index: int,
                    file_count: int, message: str) -> None:
        self._skin_progress[skin_index] = file_index / file_count
        value = int(100 * sum(self._skin_progress.values()) / skin_count)
        self.progress.setValue(value)
        if self.worker is not None and not self.worker.cancel_event.is_set():
            self.statusBar().showMessage(message)

    def on_result(self, result: ProcessResult) -> None:
        self.log.appendPlainText(f"{result.skin_name}: {result.message}")
        if result.status == "done":
            self.log.appendPlainText(f"  Изменено DDS: {result.changed_count}")
        if result.backup_path is not None:
            self.log.appendPlainText(f"  Backup: {result.backup_path}")
        if result.updated_skin is not None:
            for row, skin in enumerate(self.skins):
                if skin.path == result.updated_skin.path:
                    self.skins[row] = result.updated_skin
                    self.skin_table.item(row, 2).setText(str(len(result.updated_skin.textures)))
                    total_vram = sum(t.vram_bytes or 0 for t in result.updated_skin.textures)
                    self.skin_table.item(row, 3).setText(mib(total_vram))
                    if self.skin_table.currentRow() == row:
                        self.refresh_textures()
                    break
        for warning in result.warnings:
            self.log.appendPlainText(f"  Без обработки: {warning}")

    def on_finished(self) -> None:
        cancelled = self.worker is not None and self.worker.cancel_event.is_set()
        self.worker = None
        for button in (self.parent_button, self.skin_button, self.remove_button, self.select_button,
                       self.output_button):
            button.setEnabled(True)
        self.output_edit.setEnabled(True)
        self.preset.setEnabled(True)
        self.compress.setEnabled(not self.quality.isChecked())
        self.quality.setEnabled(True)
        self.mode.setEnabled(True)
        self.cancel_button.setEnabled(False)
        self.on_mode_changed()
        self.refresh_preview()
        self.statusBar().showMessage("Обработка отменена" if cancelled else "Обработка завершена")

    def closeEvent(self, event) -> None:
        if self.worker is not None:
            QMessageBox.information(self, "Обработка идёт", "Нажмите «Отмена» и дождитесь остановки перед закрытием окна.")
            event.ignore()
            return
        super().closeEvent(event)


def main() -> int:
    if "--self-test" in sys.argv:
        from PIL import Image
        from .core import _save_dxt1, _save_dxt5, inspect_dds

        app = QApplication([])
        window = MainWindow()
        with tempfile.TemporaryDirectory(prefix="wtsac-smoke-") as directory:
            root = Path(directory)
            target = root / "smoke.dds"
            with Image.new("RGBA", (4, 4), (50, 100, 150, 200)) as image:
                _save_dxt5(image, target, normal_map=False)
            with target.open("rb") as handle:
                handle.seek(84)
                format_code = handle.read(4)
            source = root / "Skin"
            source.mkdir()
            with Image.new("RGBA", (32, 16), (50, 100, 150, 200)) as image:
                image.save(source / "body.dds", format="DDS")
            copied = process_skin(scan_skin(source), root / "Copies", 1024, True)
            replaced = process_skin_in_place(scan_skin(source), 1024, True)
            mip_source = root / "MipSkin"
            mip_source.mkdir()
            with Image.new("RGBA", (2048, 1024), (180, 70, 30, 0)) as image:
                _save_dxt5(image, mip_source / "body.dds", normal_map=False, mip_levels=12)
            mip_result = process_skin(scan_skin(mip_source), root / "MipOutput", 1024,
                                      False, quality_rgba=True)
            mip_texture = (inspect_dds(mip_result.output_path / "body.dds", mip_result.output_path)
                           if mip_result.output_path else None)
            bc1_source = root / "BC1Skin"
            bc1_source.mkdir()
            with Image.new("RGBA", (2048, 1024), (180, 70, 30, 255)) as image:
                _save_dxt1(image, bc1_source / "body.dds", normal_map=False, mip_levels=12)
            bc1_result = process_skin_in_place(scan_skin(bc1_source), 1024, False)
            bc1_texture = inspect_dds(bc1_source / "body.dds", bc1_source)
            success = (format_code == b"DXT5" and copied.status == "done"
                       and replaced.status == "done" and replaced.backup_path is not None
                       and replaced.backup_path.is_file()
                       and inspect_dds(source / "body.dds", source).format == "DXT5"
                       and mip_result.status == "done" and mip_texture is not None
                       and mip_texture.format == "RGBA8" and mip_texture.mip_count == 11
                       and bc1_result.status == "done" and bc1_result.changed_count == 1
                       and bc1_texture.warning is None and bc1_texture.format == "DXT1"
                       and (bc1_texture.width, bc1_texture.height, bc1_texture.mip_count) == (1024, 512, 11))
        window.close()
        return 0 if success else 1

    app = QApplication(sys.argv)
    window = MainWindow()
    window.show()
    return app.exec()
