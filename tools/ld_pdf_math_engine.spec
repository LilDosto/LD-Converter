# -*- mode: python ; coding: utf-8 -*-
"""PyMuPDF + pdf2docx PDF motoru — üretim spec'i (v3.8.1+).

Bu spec, motoru **ince** paketler (129 MB -> ~77 MB):
  * pdfminer.six / chardet / cryptography / pypdfium2 / tokenizers / PIL._avif
    motor tarafından kullanılmıyor (pdf2docx yalnızca PyMuPDF kullanır),
  * opencv'in videoio ffmpeg köprüleri PDF->DOCX yolunda hiç çağrılmıyor.

Veri dosyaları zorunlu:
  * MML2OMML.XSL        -> çalışma dizini (MathML -> OMML dönüşümü)
  * unimathsymbols.txt  -> latex2mathml paketinin beklediği yol

Kullanım (depo kökünden):
    python -m PyInstaller --noconfirm --distpath tools --workpath build/pyi \
        --specpath tools tools/ld_pdf_math_engine.spec
"""

from PyInstaller.utils.hooks import collect_data_files  # noqa: F401  (gerekirse)

_tools = SPECPATH  # spec'in bulunduğu klasör (tools/)

a = Analysis(
    [os.path.join(_tools, 'cli_math_engine.py')],
    pathex=[],
    binaries=[],
    datas=[
        (os.path.join(_tools, 'MML2OMML.XSL'), '.'),
        (os.path.join(_tools, 'unimathsymbols.txt'), 'latex2mathml'),
    ],
    hiddenimports=[],
    hookspath=[],
    hooksconfig={},
    runtime_hooks=[],
    excludes=[
        'pdfminer',
        'pdfplumber',
        'pypdfium2',
        'pypdfium2_raw',
        'cryptography',
        'chardet',
        'tokenizers',
        'fire',
        'tkinter',
        'matplotlib',
        'pandas',
        'scipy',
        'IPython',
        'onnxruntime',
        'torch',
        'transformers',
        'huggingface_hub',
        'PIL.AvifImagePlugin',
    ],
    noarchive=False,
    optimize=0,
)

# opencv videoio ffmpeg köprüleri yalnızca video kodlama için; bu motorda kullanılmıyor.
a.binaries = [b for b in a.binaries if 'opencv_videoio_ffmpeg' not in b[0]]

pyz = PYZ(a.pure)

exe = EXE(
    pyz,
    a.scripts,
    a.binaries,
    a.datas,
    [],
    name='ld_pdf_math_engine',
    debug=False,
    bootloader_ignore_signals=False,
    strip=False,
    upx=True,
    upx_exclude=[],
    runtime_tmpdir=None,
    console=True,
    disable_windowed_traceback=False,
    argv_emulation=False,
    target_arch=None,
    codesign_identity=None,
    entitlements_file=None,
)
