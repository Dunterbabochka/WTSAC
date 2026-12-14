# WTSAC · Python archive

This branch preserves the Windows application as it stood after the **December 6, 2026** Python update. It contains the PySide6 interface, Pillow processing code, tests, PyInstaller build files and bundled DirectXTex encoder. The Python sources predate Git. The single archive commit records when the snapshot was imported.

**[Current Rust edition](https://github.com/Dunterbabochka/WTSAC/tree/main)** · [Project history](https://github.com/Dunterbabochka/WTSAC/blob/main/CHANGELOG.md) · [Original Russian README](README.ru.md)

> [!WARNING]
> Use test copies of your skins with this historical build. In the Python version, a failed rollback can remove the ZIP backup after only a partial restore. Keep an independent copy of the originals.

## Run on Windows

Use Python 3.14 in a separate environment. Copy the following commands into PowerShell from the root of this branch.

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -r requirements.txt
.\.venv\Scripts\python.exe -m wtsac
```

The interface is in Russian. Select **Копии** to write processed skins to a separate destination.

## Verify the snapshot

The self-test creates temporary data and does not require game files.

```powershell
$env:QT_QPA_PLATFORM = 'offscreen'
.\.venv\Scripts\python.exe -m wtsac --self-test
```

For the test suite, install `pytest` in the same environment. The discovery and drag-and-drop tests expect a local `Example` directory with at least two skin subfolders containing supported DDS textures. The larger conversion tests require specific local examples and an explicit `WTSAC_REAL_TEST=1`. No personal skins or generated executables are distributed with this branch.

The [DirectXTex license](vendor/DirectXTex-LICENSE.txt) covers the bundled Microsoft texture encoder.
