# Contributing to LD Converter

Thank you for your interest in contributing to **LD Converter**! Below is everything you need to set up a local development environment, build the application, and submit changes.

---

## Prerequisites

- **OS:** Windows 10 / 11 (x64)
- **Node.js:** 20+ (with `npm`)
- **Rust:** Stable toolchain (`rustup` — `x86_64-pc-windows-msvc` or `gnu` matching your Tauri setup)
- **Python:** 3.12+ (only required to rebuild the bundled PyMuPDF / `pdf2docx` PDF engine)
- **WebView2 Runtime:** Included on Windows 11 and most Windows 10 installations
- **C/C++ Build Tools:** Required by Cargo / Tauri on Windows

---

## 1. Build the PDF & Equation Engine (`tools/ld_pdf_math_engine.exe`)

Because the PyInstaller bundle exceeds GitHub's 100 MB git object limit, `tools/ld_pdf_math_engine.exe` is excluded from Git and must be built locally before running `npm run tauri dev` or `npm run tauri build` (`tauri-build` checks `bundle.resources` at compile time).

```powershell
pip install pymupdf pdf2docx python-docx lxml latex2mathml pypandoc opencv-python-headless numpy fonttools pyinstaller
python -m PyInstaller --noconfirm --distpath tools --workpath build/pyi `
    --specpath tools tools/ld_pdf_math_engine.spec
```

> **Note (Windows integrity / subsystem):** `tools/ld_pdf_math_engine.spec` intentionally sets `console=True` so Windows does not fail with `0xC0000142` during windowless spawns. The Rust backend launches it with `CREATE_NO_WINDOW` (`0x08000000`).

---

## 2. Frontend & Tauri Development

```powershell
npm install
npm run build         # Type-check (tsc) and build React frontend to dist-ui/
npm run tauri dev     # Launch desktop app in dev mode
npm run tauri build   # Build production NSIS / MSI installers
```

### Windows Tip: Project Paths Containing Spaces

If your cloned repository path contains spaces (e.g., `C:\Users\you\My Projects\LD Converter`), `windres` / `cc` can fail while embedding the Windows manifest. You can work around this locally by creating an **ignored** `src-tauri/.cargo/config.toml`:

```toml
[build]
target-dir = "C:/path-without-spaces/target_ld"
rustflags = ["-C", "link-arg=C:/path-without-spaces/comctl6.o"]

[profile.dev]
debug = "line-tables-only"
```

Generate `comctl6.o` once from `src-tauri/`:

```powershell
windres comctl6.rc -O coff -o C:/path-without-spaces/comctl6.o
```

`src-tauri/build.rs` automatically detects `comctl6.o` in `CARGO_ENCODED_RUSTFLAGS` and skips Tauri's default manifest to prevent duplicate manifest linker errors. Standard clones without spaces need no extra configuration.

---

## 3. Code Quality & Tests

Before opening a pull request, make sure all checks pass:

```powershell
# Frontend type-check + build
npm run build

# Rust lints (zero warnings allowed)
cd src-tauri
cargo clippy --all-targets -- -D warnings

# Rust unit & integration tests (sequential due to shared engine TEMP)
cargo test -- --test-threads=1
```

You can also run the desktop engine self-test suite directly inside `tools/`:

```powershell
python tools/selftest_classify.py
python tools/selftest_ocr_order.py
```

---

## 4. Pull Request Guidelines

- Keep changes focused and well-scoped.
- Do **not** commit machine-specific paths, `.keys/`, `*.sig`, `.env`, built executables (`tools/ld_pdf_math_engine.exe`), or temporary outputs (`temp_out/`, `dist-updates/`, `dist-ui/`).
- Update `CHANGELOG.md` and `README.md` if you add or change user-facing features.
- Run `npm run build`, `cargo clippy --all-targets -- -D warnings`, and `cargo test -- --test-threads=1` before submitting.
