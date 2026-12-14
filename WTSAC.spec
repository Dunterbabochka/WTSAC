# -*- mode: python ; coding: utf-8 -*-

import os


a = Analysis(
    ['run_wtsac.py'],
    pathex=['.'],
    binaries=[],
    datas=[('vendor/texconv.exe', 'vendor'), ('vendor/DirectXTex-LICENSE.txt', 'vendor')],
    hiddenimports=[],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[],
    noarchive=False,
    optimize=0,
)
# Qt uses the Windows ICU runtime. Other tools on PATH can contribute an
# incompatible ICU DLL during binary discovery; do not bundle that copy.
a.binaries = [
    entry for entry in a.binaries
    if not (entry[0].casefold() == 'icuuc.dll' and 'pyside6' not in entry[1].casefold())
    and not (entry[0].casefold().startswith('icudt') and 'pyside6' not in entry[1].casefold())
]
pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    [],
    name=os.environ.get('WTSAC_EXE_NAME', 'WTSAC'),
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=True,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=False,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
)
