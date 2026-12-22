# Changelog

All notable changes to **LD Converter** are documented in this file.

## [3.11.0] - 2026-11-26

### Added & Improved
- **Desktop Quality & Reliability Audit (12 critical/medium fixes):** Hardened media, PDF, office document, archive, and engine-resolver pipelines against silent errors and edge cases.
- **Media Quality Pack:** Preserved EXIF stripping consistency, enforced `yuv420p` + `faststart` for maximum MP4 player compatibility, upgraded default audio output to 192 kbps, and added proper MIME handling for ZIP outputs.
- **PDF & OCR Enhancements:** Added encrypted PDF handling, configurable 150 / 300 / 600 DPI PDF rendering, and automatic Tesseract OCR (`tur+eng`) for scanned pages in both desktop and web engines.
- **Self-Hosted Web API (`web/converter/`):** Optional FastAPI + Docker service with FIFO job queue, rate limiting, and full parity with desktop engine profiles.
- **Public Repository Reorganization:** Migrated public GitHub repository from legacy .NET `v2.0.0` to the Tauri v2 + Rust + React 19 architecture with portable `build.rs`, refreshed bilingual docs, and sanitized `.gitignore`.

## [3.10.3] - 2026-11-26

### Added
- **3-Layer Office → PDF Pipeline:** Added high-fidelity conversion cascade using Microsoft Office COM → LibreOffice → Edge/Chromium + MathML.
- **Pandoc Path Discovery:** Fixed candidate path resolution for local and system Pandoc installations.

## [3.10.2] - 2026-11-26

### Added & Fixed
- **3-Lane PDF → DOCX Router:** Introduced clean profile selection (Layout / Equation / Auto) with false-positive guards in the PDF classifier.
- **Equation Pipeline Tables:** Preserved real Word tables alongside native `<m:oMath>` equations in the equation DOCX pipeline.

## [3.10.1] / [3.10.0] - 2026-11-25

### Added & Fixed
- Removed silent error swallowing in the PDF engine and surfaced clear warning messages.
- Added `--auto` hybrid routing (layout vs equation) and automatic Tesseract OCR page ordering fixes.
- Added 4 new regression tests covering OCR page order, tables, and `<m:oMath>` output.

## [3.9.0] - 2026-11-25

### Added & Changed
- **GPU Video Presets & GIF Quality Selector:** Added NVENC / QSV / AMF preset mapping and Low / Medium / High presets for Video → GIF.
- **Security Hardening:** Added Zip-Bomb detection guards and PDF metadata stripping.
- **Defaults & Stability:** Raised default conversion quality to 90 (`settings_version` 3 migration), pinned writable `TEMP` for PyInstaller subprocesses, eliminated PyInstaller modal error dialogs, and added OCR error reporting for PDF → TXT.

## [3.8.2] - 2026-11-24

### Added & Fixed
- **PDF Resolution Selector:** Added 150 / 300 / 600 DPI user preference for PDF → Image conversion.
- **Media Reliability:** Added automatic CPU fallback when GPU video encoders fail and refactored `build_video_args` with unit tests.
- **Image & PDF Fidelity:** Fixed lossy WebP encoding, lossless PNG defaults, transparency-preserving PDF compression, and cancellable PDF subprocesses (preventing zombie processes).
- Removed silent low-quality conversion fallbacks.

## [3.8.1] - 2026-11-24

### Changed
- Reduced bundled `ld_pdf_math_engine.exe` size via trimmed PyInstaller spec (`tools/ld_pdf_math_engine.spec`) and fixed PyInstaller `TEMP` initialization.

## [3.8.0] - 2026-11-24

### Changed
- Restored the proven **PyMuPDF + `pdf2docx` + OMML** PDF → DOCX engine (`tools/cli_math_engine.py` / `ld_pdf_math_engine.exe`) as the primary conversion engine, replacing experimental Rust-only PDF layout extraction.
- Kept SVG (`resvg`), PNG compression, WebP/AVIF speedups, GPU hardware acceleration, `sevenz-rust2`, simplified UI (radial wheel removed), and Settings autostart toggle.

## [3.0.0] - 2026-11

### Changed (Major Rewrite)
- Complete rewrite from legacy C# / .NET to **Tauri v2**, **Rust**, and **React 19** with TypeScript, Tailwind CSS v4, and Zustand.
- Added native JPEG XL (`cjxl`/`djxl`), AVIF, SVG (`resvg`), `sevenz-rust2`, `rqrr` QR reader, Windows OCR API, and Minisign-verified OTA updates.

## [2.0.0] - 2026-10-29 (Legacy .NET)

- Final .NET release featuring parallel ImageMagick processing, timeout-aware `ProcessRunner`, retry-backed `ExportTransaction`, and temp-dir safe `cli_math_engine`.
