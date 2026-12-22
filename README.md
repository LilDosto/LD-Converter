<div align="center">

<img src="./public/logo.png" alt="LD Converter Logo" width="96" />

# LD Converter

**Hızlı, çevrimdışı ve çok formatlı masaüstü dosya dönüştürücü • Fast, offline, multi-format desktop file converter**

[![License: MIT](https://img.shields.io/badge/License-MIT-10B981?style=for-the-badge)](./LICENSE)
[![Version](https://img.shields.io/badge/Version-v3.11.0-blue?style=for-the-badge)](https://github.com/LilDosto/LD-Converter/releases/latest)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=for-the-badge)](https://github.com/LilDosto/LD-Converter/releases/latest)
[![Stack](https://img.shields.io/badge/Stack-Tauri%20v2%20%7C%20Rust%20%7C%20React%2019-orange?style=for-the-badge)](https://v2.tauri.app)
[![Downloads](https://img.shields.io/github/downloads/LilDosto/LD-Converter/total?style=for-the-badge&color=8B5CF6)](https://github.com/LilDosto/LD-Converter/releases)

[🌐 Website](https://ttmadethat.shop/ld-converter) • [🇹🇷 Türkçe](#-türkçe) • [🇬🇧 English](#-english) • [📦 Releases](https://github.com/LilDosto/LD-Converter/releases/latest) • [📋 Changelog](./CHANGELOG.md) • [🤝 Contributing](./CONTRIBUTING.md)

</div>

---

## 🇹🇷 Türkçe

**LD Converter**, Windows 10/11 (x64) için **Tauri v2**, **Rust** ve **React 19** ile sıfırdan yeniden yazılmış; görsel, PDF, ofis belgesi, video/ses, arşiv, OCR ve QR işlemlerini tek bir çevrimdışı masaüstü uygulamasında birleştiren yüksek performanslı bir dosya dönüştürücüdür.

> Tüm dönüşümler bilgisayarınızda **%100 yerel ve çevrimdışı** gerçekleşir — dosyalarınız hiçbir harici sunucuya yüklenmez.

### Desteklenen Formatlar ve Özellikler

| Kategori | Girdi Formatları | Çıktı / İşlemler | Öne Çıkan Özellikler |
| :--- | :--- | :--- | :--- |
| **Görseller** | PNG, JPG, WebP, AVIF, JXL, BMP, TIFF, GIF, ICO, SVG, HEIC/HEIF, RAW (CR2/NEF/ARW) | PNG, JPG, WebP, AVIF, JXL, BMP, TIFF, ICO, GIF, PDF | Kayıpsız PNG / kayıplı WebP, JPEG XL (`cjxl`/`djxl`), `resvg` SVG rasterleştirme, kalite/boyut ayarı (varsayılan 90), yeniden boyutlandırma, **EXIF/GPS meta verisi temizleme** |
| **PDF & Denklem** | PDF | DOCX (Mizanpaj / Denklem / Otomatik), TXT, PNG, JPG, JXL | 3 şeritli yönlendirici (`pdf2docx` + PyMuPDF + OMML), taranmış sayfalarda otomatik **Tesseract OCR** (`tur+eng`), 150 / 300 / 600 DPI çıktı, birleştirme, bölme, sayfa aralığı çıkarma, döndürme (90°/180°/270°), sıkıştırma, şifreli PDF desteği ve **meta veri temizleme** |
| **Ofis Belgeleri** | DOCX, DOC, ODT, PPTX, PPT, XLSX, XLS, RTF, TXT, MD, HTML, EPUB, CSV, JSON | PDF, DOCX, TXT, HTML | **3 katmanlı Ofis → PDF render motoru** (Microsoft Office COM → LibreOffice → Edge/Chromium + MathML), Pandoc ile LaTeX/OMML denklem dönüşümü |
| **Video & Ses** | MP4, MKV, AVI, MOV, WebM, FLV, WMV, M4V, MP3, WAV, AAC, M4A, FLAC, OGG, Opus, WMA | MP4, MKV, WebM, GIF, MP3, WAV, AAC/M4A, FLAC, OGG | Donanım ivmesi (**NVENC / QSV / AMF** + otomatik CPU fallback), `yuv420p` & `faststart` uyumluluğu, 192 kbps ses kodlama, kırpma, sessize alma, CRF/preset/bitrate ve **GIF kalite ön ayarları** (Düşük/Orta/Yüksek) |
| **Arşivler** | ZIP, 7Z, TAR, GZ/TGZ, RAR | ZIP, 7Z (oluşturma ve çıkarma) | **Zip-Slip** ve **Zip-Bomb** korumalı çıkarma, `sevenz-rust2` + 7-Zip ile şifreli arşiv desteği |
| **OCR & QR** | Görseller & PDF | TXT, DOCX, panoya QR metni | Windows yerleşik OCR API ve dahili `rqrr` QR kod okuyucu |
| **Masaüstü** | Dosya & Klasör | — | Windows Gezgini sağ tık menüsü (**LD Converter ile Dönüştür**), sistem tepsisinde çalışma, Ayarlar'dan başlangıçta otomatik açılma, dönüşüm geçmişi, `--self-test` tanılama ve **Minisign** imzalı OTA güncelleme |

### Mimari ve Dizin Yapısı

```text
LD-Converter/
├── src/                      # React 19 + TypeScript + Tailwind CSS v4 + Zustand arayüzü
│   ├── components/           # Dönüştür, Kitaplık, Hızlı Araçlar, Ayarlar ve Güncelleme pencereleri
│   ├── lib/                  # Tauri IPC köprüsü ve tip tanımları
│   └── stores/               # Uygulama durumu (Zustand)
├── src-tauri/                # Tauri v2 + Rust çekirdek motoru
│   ├── src/
│   │   ├── catalog/          # Format kataloğu ve dönüşüm seçenekleri
│   │   ├── commands/         # Tauri komut işleyicileri
│   │   ├── models/           # Görev, tercih ve geçmiş modelleri
│   │   └── services/         # Görsel, PDF, Ofis, Medya, Arşiv, OCR, QR, OMML, Motor güncelleyici
│   └── tests/                # Birim ve uçtan uca entegrasyon testleri
├── tools/                    # Yardımcı motorlar ve betikler
│   ├── cli_math_engine.py    # PyMuPDF + pdf2docx + OMML PDF/Denklem motoru
│   ├── ld_pdf_math_engine.spec # PyInstaller paketleme spec dosyası
│   ├── cjxl.exe / djxl.exe   # JPEG XL kodlayıcı / çözücü (BSD-3-Clause)
│   ├── unimathsymbols.txt    # Unicode <-> LaTeX eşleme tablosu (LPPL)
│   └── selftest_*.py         # PDF sınıflandırıcı ve OCR sıra testleri
└── web/converter/            # Opsiyonel self-hosted FastAPI + Docker dönüştürme servisi
```

### Kurulum ve Kullanım

#### Son Kullanıcı
1. [GitHub Releases](https://github.com/LilDosto/LD-Converter/releases/latest) sayfasından `LD-Converter_3.11.0_x64-setup.exe` dosyasını indirin ve kurun (Microsoft Edge WebView2 Runtime gereklidir; Windows 11'de yerleşiktir).
2. İsteğe bağlı olarak `SHA256SUMS.txt` ile dosya bütünlüğünü doğrulayabilirsiniz.
3. Uygulama ilk açılışta eksik olan harici araçları (FFmpeg / Pandoc / 7-Zip) otomatik olarak `%LOCALAPPDATA%\LDConverter\tools` altına kurar. `ld_pdf_math_engine.exe`, `cjxl.exe` ve `djxl.exe` kurulum paketine gömülüdür.
4. Dosya veya klasörleri uygulama penceresine sürükleyip bırakın ya da Windows Gezgini'nde sağ tıklayıp **LD Converter ile Dönüştür** seçeneğini kullanın.

#### Geliştirici (Kaynaktan Derleme)
Gereksinimler: **Node.js 20+**, **Rust stable**, **Python 3.12+** (yalnızca PDF motorunu derlemek için).

```powershell
# 1. PDF & Denklem motorunu yerel olarak paketle (>100 MB olduğu için Git'te tutulmaz)
pip install pymupdf pdf2docx python-docx lxml latex2mathml pypandoc opencv-python-headless numpy fonttools pyinstaller
python -m PyInstaller --noconfirm --distpath tools --workpath build/pyi `
    --specpath tools tools/ld_pdf_math_engine.spec

# 2. Frontend ve Tauri masaüstü uygulamasını derle
npm install
npm run tauri dev      # Geliştirme modu
npm run tauri build    # Üretim kurulum paketi
```

Test ve kod kalitesi kontrolleri:
```powershell
npm run build
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test -- --test-threads=1
```

#### Opsiyonel Web API (`web/converter/`)
Aynı dönüştürme motoru, Docker üzerinden self-hosted FastAPI servisi (`8011` portu) olarak da çalıştırılabilir:
```bash
docker build -t ld-converter-api ./web/converter
docker run --rm -p 8011:8011 ld-converter-api
```

### Güvenlik ve Gizlilik
- **%100 Çevrimdışı İşleme:** Masaüstü uygulaması dosyalarınızı hiçbir sunucuya göndermez.
- **Arşiv Güvenliği:** Zip-Slip dizin geçişi ve Zip-Bomb sıkıştırma oranı korumaları.
- **Meta Veri Temizleme:** Görsellerde EXIF/GPS, PDF'lerde yazar/oluşturucu/XMP meta verisi temizleme.
- **İmzalı Güncellemeler:** OTA güncellemeleri **Minisign** açık anahtarı ile kriptografik olarak doğrulanır.

---

## 🇬🇧 English

**LD Converter** is a fast, offline, multi-format Windows 10/11 (x64) desktop file converter rebuilt from the ground up with **Tauri v2**, **Rust**, and **React 19**. It unifies image, PDF, office document, video/audio, archive, OCR, and QR workflows in a single native application.

> All conversions happen **100% locally and offline** on your machine — your files never leave your computer.

### Supported Formats & Capabilities

| Category | Input Formats | Output / Operations | Highlights |
| :--- | :--- | :--- | :--- |
| **Images** | PNG, JPG, WebP, AVIF, JXL, BMP, TIFF, GIF, ICO, SVG, HEIC/HEIF, RAW (CR2/NEF/ARW) | PNG, JPG, WebP, AVIF, JXL, BMP, TIFF, ICO, GIF, PDF | Lossless PNG / lossy WebP, JPEG XL (`cjxl`/`djxl`), `resvg` SVG rasterization, quality/resize controls (default 90), and **EXIF/GPS metadata stripping** |
| **PDF & Equations** | PDF | DOCX (Layout / Equation / Auto), TXT, PNG, JPG, JXL | 3-lane router (`pdf2docx` + PyMuPDF + OMML), automatic **Tesseract OCR** (`tur+eng`) on scanned pages, 150 / 300 / 600 DPI rendering, merge, split, extract ranges, rotate (90°/180°/270°), compress, encrypted PDF support, and **metadata stripping** |
| **Office Documents** | DOCX, DOC, ODT, PPTX, PPT, XLSX, XLS, RTF, TXT, MD, HTML, EPUB, CSV, JSON | PDF, DOCX, TXT, HTML | **3-layer Office → PDF render pipeline** (Microsoft Office COM → LibreOffice → Edge/Chromium + MathML) plus Pandoc LaTeX/OMML equation conversion |
| **Video & Audio** | MP4, MKV, AVI, MOV, WebM, FLV, WMV, M4V, MP3, WAV, AAC, M4A, FLAC, OGG, Opus, WMA | MP4, MKV, WebM, GIF, MP3, WAV, AAC/M4A, FLAC, OGG | Hardware acceleration (**NVENC / QSV / AMF** with automatic CPU fallback), `yuv420p` & `faststart` compatibility, 192 kbps audio, trim, mute, CRF/preset/bitrate, and **GIF quality presets** (Low/Medium/High) |
| **Archives** | ZIP, 7Z, TAR, GZ/TGZ, RAR | ZIP, 7Z (create & extract) | **Zip-Slip** and **Zip-Bomb** protected extraction, encrypted archive support via `sevenz-rust2` and 7-Zip |
| **OCR & QR** | Images & PDF | TXT, DOCX, QR text | Windows built-in OCR API and native `rqrr` QR code reader |
| **Desktop** | Files & Folders | — | Windows Explorer right-click menu (**Convert with LD Converter**), system tray, autostart toggle in Settings, history, `--self-test` diagnostics, and **Minisign**-verified OTA updates |

### Installation & Usage

#### End Users
1. Download `LD-Converter_3.11.0_x64-setup.exe` from [GitHub Releases](https://github.com/LilDosto/LD-Converter/releases/latest) and run the installer (requires Microsoft Edge WebView2 Runtime, preinstalled on Windows 11).
2. Optionally verify the checksum against `SHA256SUMS.txt`.
3. On first launch, missing external tools (FFmpeg / Pandoc / 7-Zip) are automatically provisioned into `%LOCALAPPDATA%\LDConverter\tools`. `ld_pdf_math_engine.exe`, `cjxl.exe`, and `djxl.exe` are bundled inside the installer.
4. Drag and drop files/folders into the app or right-click them in Windows Explorer.

#### Developers (Build from Source)
See [CONTRIBUTING.md](./CONTRIBUTING.md) for full setup details (including Windows paths containing spaces).

```powershell
# 1. Build the PyMuPDF + pdf2docx PDF & Equation engine (gitignored due to GitHub's 100 MB limit)
pip install pymupdf pdf2docx python-docx lxml latex2mathml pypandoc opencv-python-headless numpy fonttools pyinstaller
python -m PyInstaller --noconfirm --distpath tools --workpath build/pyi `
    --specpath tools tools/ld_pdf_math_engine.spec

# 2. Install dependencies and build / run
npm install
npm run tauri dev      # Development mode
npm run tauri build    # Production installer
```

Run checks and tests:
```powershell
npm run build
cd src-tauri
cargo clippy --all-targets -- -D warnings
cargo test -- --test-threads=1
```

---

## 📄 Lisans ve Üçüncü Taraf Bildirimleri / License & Third-Party Notices

- **LD Converter:** [MIT License](./LICENSE) — Copyright (c) 2026 LilDosto
- **JPEG XL (`tools/cjxl.exe`, `tools/djxl.exe`):** BSD-3-Clause — see [`tools/LICENSE.libjxl`](./tools/LICENSE.libjxl)
- **`unimathsymbols.txt`:** LaTeX Project Public License (LPPL) — © 2011 Günter Milde
