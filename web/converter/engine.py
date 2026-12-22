"""Donusturme motoru: alt surecler 180 s ile sinirlanir, cikti hep diske yazilir.

PDF/MD -> DOCX akilli hat `engine_cli.py` (tools/cli_math_engine.py kopyasi).
Goruntuler Pillow, PDF araclari pikepdf/PyMuPDF, ofis belgeleri LibreOffice,
medya FFmpeg (nice -n 10, -threads 1), arsivler stdlib + py7zr.
"""
from __future__ import annotations

import csv
import gzip
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tarfile
import zipfile
from dataclasses import dataclass, field
from pathlib import Path

import fitz  # PyMuPDF
import pikepdf
from PIL import Image, ImageOps

HERE = Path(__file__).resolve().parent
ENGINE = HERE / "engine_cli.py"
TIMEOUT = 180
MAX_OUTPUT = 150 * 1024 * 1024
MAX_EXTRACT_BYTES = 10 * 1024 * 1024 * 1024
MAX_EXTRACT_RATIO = 200

IMAGE_EXT = {".png", ".jpg", ".jpeg", ".webp", ".avif", ".bmp", ".tif", ".tiff", ".gif", ".ico"}
AUDIO_EXT = {".mp3", ".wav", ".flac", ".ogg", ".m4a", ".aac", ".opus"}
VIDEO_EXT = {".mp4", ".mkv", ".webm", ".mov", ".avi", ".flv", ".wmv"}
MEDIA_EXT = AUDIO_EXT | VIDEO_EXT
AUDIO_TARGETS = {target.lstrip(".") for target in AUDIO_EXT}  # hedefler noktasiz: "mp3"
ARCHIVE_EXT = {".zip", ".7z", ".tar", ".gz", ".tgz"}
MD_EXT = {".md", ".markdown"}
OFFICE_EXT = {".docx", ".doc", ".odt", ".rtf", ".txt", ".html", ".htm", ".pptx", ".xlsx", ".csv", ".epub"}

IMAGE_TARGETS = {"webp", "jpg", "png", "png_compress", "avif", "gif", "bmp", "tiff", "ico"}
PDF_TARGETS = {"docx", "txt", "png", "jpg", "pdf_compress", "pdf_split", "pdf_protect", "pdf_unlock", "pdf_strip_meta"}
MEDIA_TARGETS = {"mp4", "mkv", "webm", "mov", "mp3", "wav", "flac", "ogg", "m4a", "gif"}
ARCHIVE_TARGETS = {"zip", "7z", "tar.gz"}

# hedef adi -> gercek dosya uzantisi
OUT_EXT = {
    "png_compress": "png",
    "pdf_compress": "pdf",
    "pdf_split": "pdf",
    "pdf_protect": "pdf",
    "pdf_unlock": "pdf",
    "pdf_strip_meta": "pdf",
}

GIF_PRESETS = {"low": (10, 360), "medium": (15, 480), "high": (24, 720)}

# video hedefleri: yuv420p + cift boyut sarti + mp4/mov icin faststart
VIDEO_TARGETS = {"mp4", "mkv", "webm", "mov"}
EVEN_SCALE = "scale=trunc(iw/2)*2:trunc(ih/2)*2"
# ses hedefleri: kayipsizlar bitrate almaz, kayipli hepsi 192k
AUDIO_CODECS = {
    "mp3": ("libmp3lame", True),
    "m4a": ("aac", True),
    "ogg": ("libvorbis", True),
    "flac": ("flac", False),
    "wav": ("pcm_s16le", False),
}

PDF_LOCKED = "Bu PDF şifre korumalı, önce PDF Şifre Aç aracını kullanın"
OCR_WARN = "OCR için tesseract bulunamadı"

# PDF -> DOCX motor seridi: auto (3 seritli yonlendirici), math (denklem hatti), layout (pdf2docx)
PDF_MODES = {"auto": "--auto", "math": "--math", "layout": "--layout"}

MIME = {
    "pdf": "application/pdf",
    "docx": "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "xlsx": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "txt": "text/plain; charset=utf-8",
    "md": "text/markdown; charset=utf-8",
    "html": "text/html; charset=utf-8",
    "json": "application/json",
    "csv": "text/csv; charset=utf-8",
    "webp": "image/webp",
    "jpg": "image/jpeg",
    "png": "image/png",
    "avif": "image/avif",
    "gif": "image/gif",
    "bmp": "image/bmp",
    "tiff": "image/tiff",
    "ico": "image/x-icon",
    "mp4": "video/mp4",
    "mkv": "video/x-matroska",
    "webm": "video/webm",
    "mov": "video/quicktime",
    "mp3": "audio/mpeg",
    "wav": "audio/wav",
    "flac": "audio/flac",
    "ogg": "audio/ogg",
    "m4a": "audio/mp4",
    "zip": "application/zip",
    "7z": "application/x-7z-compressed",
    "tar.gz": "application/gzip",
}


def real_suffix(path: Path) -> str:
    """Gerçek çıktı uzantısı: iki parçalı ekler (.tar.gz) bozulmadan döner."""
    name = path.name.lower()
    if name.endswith(".tar.gz"):
        return ".tar.gz"
    return path.suffix.lower()


def mime_for(path: Path) -> str:
    """İndirme MIME'i hedef etiketinden değil, gerçek çıktı dosyasından türetilir."""
    return MIME.get(real_suffix(path).lstrip("."), "application/octet-stream")


class ConvertError(Exception):
    """Donusum basarisiz: HTTP katmani bunu 422 olarak dondurur."""


@dataclass
class Result:
    path: Path
    warnings: list[str] = field(default_factory=list)
    output_size: int = 0


def targets_for(suffix: str) -> set[str]:
    suffix = suffix.lower()
    if suffix in IMAGE_EXT:
        return set(IMAGE_TARGETS)
    if suffix == ".pdf":
        return set(PDF_TARGETS)
    if suffix in MD_EXT:
        return {"docx", "pdf", "html"}
    if suffix in MEDIA_EXT:
        return set(MEDIA_TARGETS)
    if suffix in ARCHIVE_EXT:
        return set(ARCHIVE_TARGETS)
    if suffix == ".csv":
        return {"json", "xlsx"}
    if suffix == ".xlsx":
        return {"csv", "json"}
    if suffix == ".json":
        return {"csv", "xlsx"}
    if suffix in OFFICE_EXT:
        return {"pdf"}
    return set()


def supports(src_suffix: str, target: str) -> bool:
    return target in targets_for(src_suffix)


# --------------------------------------------------------------------------- surec


def _run(cmd: list[str], timeout: int = TIMEOUT) -> str:
    """Alt sureci calistirir; sure asilirsa surec grubunu SIGKILL ile oldurur."""
    proc = subprocess.Popen(
        cmd,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        errors="replace",
        start_new_session=True,  # killpg icin ayri surec grubu
    )
    try:
        out, err = proc.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
        except (ProcessLookupError, PermissionError, AttributeError):
            proc.kill()
        proc.communicate()
        raise ConvertError(f"{timeout} s zaman asimi; islem olduruldu") from None
    if proc.returncode != 0:
        detail = (err or out or "").strip()[-400:]
        raise ConvertError(f"motor hatasi ({proc.returncode}): {detail or 'ayrinti yok'}")
    return out or ""


def _warnings_from(text: str) -> list[str]:
    return [line.strip() for line in text.splitlines() if "[WARN" in line]


def _tool(name: str, *fallbacks: str) -> str | None:
    for candidate in (name, *fallbacks):
        found = shutil.which(candidate)
        if found:
            return found
    return None


def _engine(*args: str) -> list[str]:
    if not ENGINE.exists():
        raise ConvertError("engine_cli.py bulunamadi")
    python = os.environ.get("PYTHON") or sys.executable or "python3"
    return _warnings_from(_run([python, str(ENGINE), *args]))


def _soffice_to_pdf(src: Path, out: Path) -> None:
    soffice = _tool("soffice", "libreoffice")
    if not soffice:
        raise ConvertError("LibreOffice (soffice) bulunamadi")
    # Her cagriya izole kullanici profili: paralel isler birbirinin profil kilidini beklemez
    profile = out.parent / f"lo-{os.urandom(8).hex()}"
    profile.mkdir(parents=True, exist_ok=True)
    try:
        _run(
            [
                soffice,
                f"-env:UserInstallation={profile.as_uri()}",
                "--headless",
                "--norestore",
                "--convert-to",
                "pdf",
                "--outdir",
                str(out.parent),
                str(src),
            ]
        )
        produced = out.parent / f"{src.stem}.pdf"
        if produced != out and produced.exists():
            produced.replace(out)
    finally:
        shutil.rmtree(profile, ignore_errors=True)


# --------------------------------------------------------------------------- goruntu


def _convert_image(src: Path, out: Path, target: str, opts: dict, warnings: list[str]) -> None:
    quality = int(opts["quality"]) if opts.get("quality") is not None else 90
    if not 1 <= quality <= 100:
        raise ConvertError("quality 1-100 arasinda olmali")
    strip = bool(opts.get("strip_metadata", True))
    with Image.open(src) as img:
        if strip:
            if img.info.get("exif"):
                warnings.append("EXIF temizlendi")
            if img.info.get("icc_profile"):  # renk profili silinmez: AdobeRGB kaymasin
                warnings.append("ICC profili korundu")
        frames = getattr(img, "n_frames", 1) or 1
        if frames > 1 and target in ("gif", "webp"):
            _save_animation(img, out, target, quality, strip, frames)
            return
        if frames > 1:  # jpg/png/bmp/tiff/ico/avif/... tek kare tutar
            warnings.append("animasyon ilk kareye indirildi")
        img.seek(0)
        still = ImageOps.exif_transpose(img)  # dikey foto duzeltilir
        # meta cevirmeden SONRA okunur: Orientation etiketi tekrar donmesin
        _save_still(still, out, target, quality, _save_meta(still, strip))


def _save_meta(img: Image.Image, strip: bool) -> dict:
    """strip_metadata=true: EXIF silinir, ICC profili korunur (AdobeRGB kaymasin)."""
    meta: dict = {}
    icc = img.info.get("icc_profile")
    if icc:  # profilsiz kaynakta dokunulmaz
        meta["icc_profile"] = icc
    exif = img.info.get("exif")
    if exif and not strip:
        meta["exif"] = exif
    return meta


def _gray8(img: Image.Image) -> Image.Image:
    """16-bit tamsayi / kayan nokta gri kaynagi 8 bite indirir (aralik olceklenir).

    pillow point() ifadeyi tarifle inceler: karsilastirma degil yalniz olcek kullanilir,
    kirpma convert("L") tarafinda olur.
    """
    if img.mode == "F":
        return img.point(lambda value: value * 255).convert("L")
    return img.convert("I").point(lambda value: value / 256).convert("L")


def _white(img: Image.Image) -> Image.Image:
    """Alfayi beyaz zeminle harmanlar (jpg/bmp gibi alfa bilmeyen formatlar icin)."""
    rgba = img.convert("RGBA")
    canvas = Image.new("RGB", rgba.size, (255, 255, 255))
    canvas.paste(rgba, mask=rgba.split()[-1])
    return canvas


def _for_save(img: Image.Image, alpha: bool) -> Image.Image:
    """CMYK / I;16 / F / LA kaynagini hedefin kabul ettigi guvenli RGB(A)'ya cevirir."""
    if img.mode in ("CMYK", "LAB", "YCbCr"):
        img = img.convert("RGB")
    elif img.mode in ("I;16", "I;16B", "I;16L", "I;16N", "I", "F"):
        img = _gray8(img).convert("RGBA" if alpha else "RGB")
    if alpha:
        if img.mode == "LA":
            img = img.convert("RGBA")
        return img if img.mode in ("RGB", "RGBA", "L", "P") else img.convert("RGBA")
    if img.mode == "P":
        img = img.convert("RGBA")
    if img.mode in ("RGBA", "LA"):
        return _white(img)
    return img if img.mode == "RGB" else img.convert("RGB")


def _save_animation(img: Image.Image, out: Path, target: str, quality: int, strip: bool, frames: int) -> None:
    """Cok kareli kaynak -> gif/webp: tum kareler + kare bazli sure + loop korunur."""
    stills: list[Image.Image] = []
    durations: list[int] = []
    meta: dict = {}
    for index in range(frames):
        img.seek(index)
        durations.append(int(img.info.get("duration") or 100))
        frame = ImageOps.exif_transpose(img)
        if index == 0:
            meta = _save_meta(frame, strip)
        stills.append(_for_save(frame, alpha=True).convert("RGBA"))
    params = {
        "save_all": True,
        "append_images": stills[1:],
        "duration": durations,
        "loop": int(img.info.get("loop") or 0),
    }
    if target == "gif":
        stills[0].save(out, "GIF", optimize=True, **params)
    else:
        stills[0].save(out, "WEBP", quality=quality, method=6, **params, **meta)


def _save_still(img: Image.Image, out: Path, target: str, quality: int, meta: dict) -> None:
    """Tek kare kaydi: mod guvenli hale getirilir, meta secime gore eklenir."""
    if target == "jpg":
        _save_flat(img, out, "JPEG", quality=quality, optimize=True, progressive=True, **meta)
    elif target == "webp":
        _for_save(img, alpha=True).save(out, "WEBP", quality=quality, method=6, **meta)
    elif target == "avif":
        _for_save(img, alpha=True).save(out, "AVIF", quality=quality, **meta)
    elif target in ("png", "png_compress"):
        _for_save(img, alpha=True).save(out, "PNG", optimize=True, compress_level=9, **meta)
    elif target == "bmp":
        _save_flat(img, out, "BMP")
    elif target == "tiff":
        _for_save(img, alpha=True).save(out, "TIFF", compression="tiff_deflate", **meta)
    elif target == "ico":
        _for_save(img, alpha=True).convert("RGBA").save(
            out, "ICO", sizes=[(256, 256), (128, 128), (64, 64), (48, 48), (32, 32), (16, 16)]
        )
    else:  # gif, tek kare
        _for_save(img, alpha=True).convert("RGBA").convert("P", palette=Image.Palette.ADAPTIVE, colors=256).save(
            out, "GIF", optimize=True
        )


def _save_flat(img: Image.Image, out: Path, fmt: str, **kwargs) -> None:
    """Alfa kanali kabul etmeyen formatlar icin beyaz zemine yerlestirir."""
    _for_save(img, alpha=False).save(out, fmt, **kwargs)


# --------------------------------------------------------------------------- pdf


def _open_pdf(src: Path, **kwargs) -> pikepdf.Pdf:
    """Sifreli PDF'te kullaniciyi dogru araci kullanmaya yonlendirir."""
    try:
        return pikepdf.open(src, **kwargs)
    except pikepdf.PasswordError:
        raise ConvertError(PDF_LOCKED) from None


def _open_fitz(src: Path) -> fitz.Document:
    """PyMuPDF yolu: sifreli belgeyi de ayni Turkce mesajla reddeder."""
    doc = fitz.open(src)
    if doc.needs_pass:
        doc.close()
        raise ConvertError(PDF_LOCKED)
    return doc


def _ensure_openable(src: Path) -> None:
    """engine_cli kendi acar: sifreyi motorun ham hatasina dusurmeden once yakala."""
    with _open_pdf(src):
        pass


def _ocr_page(page: fitz.Page, scratch: Path, tesseract: str) -> tuple[str, str]:
    """300 dpi render + tesseract (tur+eng): taranmis sayfadan metin cikarir."""
    png = scratch.with_suffix(".png")
    png.write_bytes(page.get_pixmap(dpi=300).tobytes("png"))
    try:
        return _run([tesseract, str(png), "stdout", "-l", "tur+eng", "--psm", "3"]).strip(), ""
    except ConvertError as exc:
        return "", str(exc)


def _pdf_to_txt(src: Path, out: Path, workdir: Path) -> list[str]:
    with _open_fitz(src) as doc:  # sifreliyse burada anlasilir hata
        raw = workdir / "pages.json"
        warnings = _engine("--extract-pages", str(src), str(raw))
        pages = [str(page or "") for page in json.loads(raw.read_text(encoding="utf-8"))]
        tesseract = _tool("tesseract")
        for index, page in enumerate(doc):
            while len(pages) <= index:
                pages.append("")
            if len(pages[index].strip()) >= 15 or not page.get_images():
                continue  # metin var ya da gorsel yok: OCR'a gerek yok
            if not tesseract:
                if OCR_WARN not in warnings:  # sessiz bos dosya olmasin
                    warnings.append(OCR_WARN)
                continue
            text, error = _ocr_page(page, workdir / f"ocr{index:03d}", tesseract)
            if error:
                warnings.append(f"OCR basarisiz (sayfa {index + 1}): {error}")
            else:
                pages[index] = text  # metin ilgili sayfanin sirasina yazilir
    body = "\n\n".join(page.strip() for page in pages if page.strip())
    if not body.strip():  # sessiz bos dosya yerine sebebi soylenir
        raise ConvertError(OCR_WARN if not tesseract else "PDF'te metin katmani yok; OCR bos dondu")
    out.write_text(body, encoding="utf-8")
    return warnings


def _pdf_to_images(src: Path, workdir: Path, target: str, opts: dict) -> Result:
    dpi = int(opts.get("dpi") or 150)
    if not 50 <= dpi <= 600:
        raise ConvertError("dpi 50-600 arasinda olmali")
    with _open_fitz(src) as doc:
        count = doc.page_count
        if count == 1:
            path = workdir / f"out.{target}"
            path.write_bytes(doc[0].get_pixmap(dpi=dpi).tobytes(target))
            return Result(path, [f"1 sayfa {dpi} dpi"])
        path = workdir / "out.zip"
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as zf:
            for index, page in enumerate(doc, start=1):
                zf.writestr(f"sayfa-{index:03d}.{target}", page.get_pixmap(dpi=dpi).tobytes(target))
    return Result(path, [f"{count} sayfa tek ZIP'te, {dpi} dpi"])


def _pdf_compress(src: Path, out: Path) -> list[str]:
    """SMask/seffaflik korunur: yalniz akislar yeniden kodlanir, gorseller yerinde kalir."""
    before = src.stat().st_size
    with _open_pdf(src) as doc:
        doc.save(
            out,
            compress_streams=True,
            recompress_flate=True,
            object_stream_mode=pikepdf.ObjectStreamMode.generate,
            linearize=False,
        )
    after = out.stat().st_size
    if after >= before:  # kazanc yoksa kullaniciya buyumus dosya verme
        out.unlink(missing_ok=True)
        shutil.copyfile(src, out)
        return [f"sikistirma: {_kb(before)} -> {_kb(after)} (kazanç yok, orijinal korundu)"]
    change = (after - before) / before * 100 if before else 0
    return [f"sikistirma: {_kb(before)} -> {_kb(after)} (%{change:+.1f} kazanc)"]


def _kb(size: int) -> str:
    return f"{size / 1024:.0f} KB"


def parse_pages(spec: str, total: int) -> list[int]:
    """`1-3,5` -> [0,1,2,4]. 1 tabanli, sirali, tekrarsiz."""
    indices: list[int] = []
    spec = (spec or "").strip()
    if not spec:
        raise ConvertError("pages parametresi gerekli (ornek: 1-3,5)")
    for chunk in spec.split(","):
        chunk = chunk.strip()
        match = re.fullmatch(r"(\d+)(?:\s*-\s*(\d+))?", chunk)
        if not match:
            raise ConvertError(f"pages araligi gecersiz: {chunk!r}")
        start = int(match.group(1))
        end = int(match.group(2) or start)
        if start < 1 or end < start or end > total:
            raise ConvertError(f"pages araligi belge disinda: {chunk!r} (1-{total})")
        for page in range(start, end + 1):
            if page - 1 not in indices:
                indices.append(page - 1)
    return indices


def _pdf_split(src: Path, out: Path, opts: dict) -> list[str]:
    with _open_pdf(src) as doc:
        total = len(doc.pages)
        indices = parse_pages(opts.get("pages", ""), total)
        result = pikepdf.Pdf.new()
        try:
            for index in indices:
                result.pages.append(doc.pages[index])
            result.save(out)
        finally:
            result.close()
    return [f"{len(indices)}/{total} sayfa alindi"]


def _pdf_password(opts: dict) -> str:
    password = (opts.get("password") or "").strip()
    if not password:
        raise ConvertError("password parametresi gerekli")
    return password


def _pdf_protect(src: Path, out: Path, opts: dict) -> list[str]:
    password = _pdf_password(opts)
    with _open_pdf(src) as doc:
        doc.save(out, encryption=pikepdf.Encryption(owner=password, user=password, R=6))
    return ["AES-256 sifreleme uygulandi"]


def _pdf_unlock(src: Path, out: Path, opts: dict) -> list[str]:
    password = _pdf_password(opts)
    try:
        doc = pikepdf.open(src, password=password)
    except pikepdf.PasswordError:
        raise ConvertError("sifre yanlis veya dosya sifreli degil") from None
    with doc:
        encrypted = doc.is_encrypted
        doc.save(out)
    return ["sifre kaldirildi"] if encrypted else ["dosya zaten şifresizdi"]


def _pdf_strip_meta(src: Path, out: Path) -> list[str]:
    with _open_pdf(src) as doc:
        removed = []
        if len(doc.docinfo):
            removed.append("Info")
            doc.docinfo.clear()
        if "/Metadata" in doc.Root:
            removed.append("XMP")
            del doc.Root["/Metadata"]
        doc.save(out, object_stream_mode=pikepdf.ObjectStreamMode.generate)
    return [f"temizlenen: {', '.join(removed)}" if removed else "temizlenecek meta yoktu"]


def _pdf_to_docx(src: Path, out: Path, opts: dict) -> list[str]:
    mode = (opts.get("pdf_mode") or "auto").strip().lower() or "auto"
    flag = PDF_MODES.get(mode)
    if not flag:
        raise ConvertError("pdf_mode auto|math|layout olmali")
    _ensure_openable(src)  # sifreliyse motorun ham hatasi yerine anlasilir mesaj
    return _engine(flag, str(src), str(out))


def merge_pdfs(sources: list[Path], out: Path) -> list[str]:
    merged = pikepdf.Pdf.new()
    try:
        for source in sources:
            with _open_pdf(source) as doc:
                merged.pages.extend(doc.pages)
        merged.save(out)
    finally:
        merged.close()
    return [f"{len(sources)} PDF birlestirildi"]


# --------------------------------------------------------------------------- belge


def _md_to_html(src: Path, out: Path) -> list[str]:
    pandoc = _tool("pandoc")
    if not pandoc:
        raise ConvertError("pandoc bulunamadi")
    _run([pandoc, str(src), "-f", "markdown", "-t", "html5", "-s", "--metadata", "lang=tr", "-o", str(out)])
    return []


def _md_to_pdf(src: Path, out: Path, workdir: Path) -> list[str]:
    docx = workdir / "md.docx"
    _engine(str(src), str(docx))
    _soffice_to_pdf(docx, out)
    return ["Word uzerinden PDF: formuller OMML olarak korunur"]


def _rows_from_csv(src: Path) -> tuple[list[str], list[list[str]]]:
    with src.open(encoding="utf-8-sig", newline="") as handle:
        reader = csv.reader(handle)
        rows = [row for row in reader if any(cell.strip() for cell in row)]
    if not rows:
        raise ConvertError("CSV bos")
    return rows[0], rows[1:]


def _write_csv(out: Path, header: list[str], rows: list[list[str]]) -> None:
    with out.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.writer(handle)
        writer.writerow(header)
        writer.writerows(rows)


def _csv_to_json(src: Path, out: Path) -> list[str]:
    header, rows = _rows_from_csv(src)
    records = [dict(zip(header, (row + [""] * len(header))[: len(header)])) for row in rows]
    out.write_text(json.dumps(records, ensure_ascii=False, indent=2), encoding="utf-8")
    return [f"{len(records)} satir"]


def _json_to_table(src: Path) -> tuple[list[str], list[list[str]]]:
    data = json.loads(src.read_text(encoding="utf-8"))
    if isinstance(data, dict):
        data = [data]
    if not isinstance(data, list) or not data or not all(isinstance(item, dict) for item in data):
        raise ConvertError("JSON bir nesne dizisi olmali")
    header: list[str] = []
    for item in data:
        for key in item:
            if key not in header:
                header.append(key)
    rows = [[str(item.get(key, "")) for key in header] for item in data]
    return header, rows


def _write_xlsx(out: Path, header: list[str], rows: list[list[str]]) -> None:
    from openpyxl import Workbook

    book = Workbook()
    sheet = book.active
    sheet.title = "veri"
    sheet.append(header)
    for row in rows:
        sheet.append(row)
    sheet.freeze_panes = "A2"
    book.save(out)


def _read_xlsx(src: Path) -> tuple[list[str], list[list[str]]]:
    from openpyxl import load_workbook

    book = load_workbook(src, read_only=True, data_only=True)
    try:
        sheet = book.active
        values = [[("" if cell is None else str(cell)) for cell in row] for row in sheet.iter_rows(values_only=True)]
    finally:
        book.close()
    if not values:
        raise ConvertError("XLSX bos")
    return values[0], [row for row in values[1:] if any(cell.strip() for cell in row)]


# --------------------------------------------------------------------------- medya


def _ffmpeg_cmd(src: Path, out: Path, target: str, opts: dict) -> tuple[list[str], list[str]]:
    ffmpeg = _tool("ffmpeg")
    if not ffmpeg:
        raise ConvertError("ffmpeg bulunamadi")
    nice = _tool("nice")
    prefix = [nice, "-n", "10"] if nice else []  # sunucuda oncelik dusurulur
    cmd = [*prefix, ffmpeg, "-hide_banner", "-loglevel", "error", "-y"]
    warnings: list[str] = []

    start = opts.get("trim_start")
    end = opts.get("trim_end")
    for key, value in (("trim_start", start), ("trim_end", end)):
        if value is not None:
            if float(value) < 0:
                raise ConvertError(f"{key} negatif olamaz")
    if start is not None and end is not None and float(end) <= float(start):
        raise ConvertError("trim_end, trim_start'tan buyuk olmali")
    if start is not None:
        cmd += ["-ss", f"{float(start):.3f}"]
    cmd += ["-i", str(src), "-threads", "1"]
    if start is not None and end is not None:
        cmd += ["-t", f"{float(end) - float(start):.3f}"]
    elif end is not None:
        cmd += ["-to", f"{float(end):.3f}"]  # start yokken -to cikti secenegi olarak kalir
    if opts.get("mute") and target not in AUDIO_TARGETS:
        cmd += ["-an"]  # ses hedefinde -an hicbir akis birakmaz
    filters: list[str] = []
    if target in AUDIO_TARGETS:
        codec, lossy = AUDIO_CODECS.get(target, ("", False))
        cmd += ["-vn"]
        if codec:
            cmd += ["-c:a", codec]
        if lossy:
            cmd += ["-b:a", "192k"]
    elif target == "gif":
        preset = str(opts.get("gif_preset") or "medium").lower()
        if preset not in GIF_PRESETS:
            raise ConvertError("gif_preset low|medium|high olmali")
        fps, width = GIF_PRESETS[preset]
        filters.append(f"fps={fps},scale={width}:-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse")
        cmd += ["-loop", "0"]
        warnings.append(f"GIF {preset}: {fps} fps, {width}px")
    elif target in VIDEO_TARGETS:
        filters.append(EVEN_SCALE)  # tek sayili boyut yuv420p 4:2:0'yi bozmasin
        cmd += ["-pix_fmt", "yuv420p"]
        if target in ("mp4", "mov"):
            cmd += ["-movflags", "+faststart"]  # moov one: aninda oynatma
    if filters:  # varsa tek filtre zincirinde birlesir
        cmd += ["-vf", ",".join(filters)]
    return cmd + [str(out)], warnings


def _convert_media(src: Path, out: Path, target: str, opts: dict) -> Result:
    cmd, warnings = _ffmpeg_cmd(src, out, target, opts)
    _run(cmd)
    return Result(out, warnings)


# --------------------------------------------------------------------------- arsiv


def _safe_member(dest: Path, name: str) -> Path:
    parts = [part for part in name.replace("\\", "/").split("/") if part not in ("", ".")]
    if not parts or any(part == ".." for part in parts) or re.match(r"^[A-Za-z]:", parts[0]):
        raise ConvertError(f"arsivde guvensiz yol (zip slip): {name!r}")
    target = dest.joinpath(*parts).resolve()
    if dest.resolve() not in target.parents and target != dest.resolve():
        raise ConvertError(f"arsiv disina cikis engellendi: {name!r}")
    return target


def _guard_bomb(total: int, packed: int) -> None:
    if total > MAX_EXTRACT_BYTES:
        raise ConvertError("arsiv bombasi: acilmis boyut 10 GiB sinirini asti")
    if packed > 0 and total / max(packed, 1) > MAX_EXTRACT_RATIO:
        raise ConvertError(f"arsiv bombasi: sikistirma orani {total / packed:.0f}:1 (sinir 200:1)")


# cp437 cozucusu bazi sembolleri geri kodlayamaz: adi ham bayta cevirmek icin tablo
_CP437_BYTES = {char: value for value, char in enumerate(bytes(range(256)).decode("cp437"))}
# CP1254 Turkce baytlari cp437'de kutu/blok sembolu olarak gorunur (mojibake isareti)
_CP437_NOISE = set("░▒▓█■□▪▫▬▲►▼◄◆◇○●☺☻♥♦♣♠•◘◙♂♀♪♫☼↕‼¶§↨↑↓→←∟↔²³")


def _zip_noise(name: str) -> int:
    """cp437 cozumunde adi bozan sembol sayisi: kutu/blok, Yunan ve matematik isaretleri.

    CP1254 Turkce baytlari cp437'de bu araliklara dusar; Latin-1 harfleri (é, ü) bozulmaz.
    """
    return sum(1 for char in name if char in _CP437_NOISE or ord(char) > 0x24F)


def _zip_name(info: zipfile.ZipInfo) -> str:
    """UTF-8 bayragi olmayan eski arsivlerde adi CP1254/CP857 ile kurtarir.

    Once varsayilan cozum kullanilir; ad mojibake gorunuyorsa ham bayt yeniden cozulur.
    """
    name = info.orig_filename
    if info.flag_bits & 0x800 or name.isascii():  # modern arsiv ya da salt ASCII
        return name
    try:
        raw = bytes(_CP437_BYTES[char] for char in name)
    except KeyError:
        return name
    for encoding in ("cp1254", "cp857"):  # eski Turkce arsivler
        try:
            decoded = raw.decode(encoding)
        except UnicodeDecodeError:
            continue
        if _zip_noise(decoded) < _zip_noise(name):
            return decoded
    return name


def _extract_zip(src: Path, dest: Path) -> int:
    with zipfile.ZipFile(src) as archive:
        infos = [info for info in archive.infolist() if not info.is_dir()]
        _guard_bomb(sum(info.file_size for info in infos), src.stat().st_size)
        count = 0
        for info in infos:
            target = _safe_member(dest, _zip_name(info))
            target.parent.mkdir(parents=True, exist_ok=True)
            with archive.open(info) as reader, target.open("wb") as writer:
                shutil.copyfileobj(reader, writer)
            count += 1
    return count


def _extract_tar(src: Path, dest: Path) -> int:
    with tarfile.open(src) as archive:
        members = [member for member in archive.getmembers() if member.isfile()]
        for member in archive.getmembers():
            if member.issym() or member.islnk() or member.isdev():
                raise ConvertError("arsivde baglanti/aygit girdisi reddedildi")
        _guard_bomb(sum(member.size for member in members), src.stat().st_size)
        for member in members:
            target = _safe_member(dest, member.name)
            target.parent.mkdir(parents=True, exist_ok=True)
            reader = archive.extractfile(member)
            if reader is None:
                continue
            with reader, target.open("wb") as writer:
                shutil.copyfileobj(reader, writer)
    return len(members)


def _extract_7z(src: Path, dest: Path) -> int:
    import py7zr

    with py7zr.SevenZipFile(src) as archive:
        listed = archive.list()  # py7zr surumune gore dict ya da list
        pairs = list(listed.items()) if isinstance(listed, dict) else [(info.filename, info) for info in listed]
        entries = [(name, info.uncompressed or 0) for name, info in pairs if not info.is_directory]
        _guard_bomb(sum(size for _, size in entries), src.stat().st_size)
        for name, _ in entries:
            _safe_member(dest, name)  # yollari once dogrula
        archive.extractall(path=str(dest))
    return len(entries)


def extract_archive(src: Path, dest: Path) -> int:
    suffix = src.suffix.lower()
    if suffix == ".zip":
        return _extract_zip(src, dest)
    if suffix == ".7z":
        return _extract_7z(src, dest)
    if suffix in (".tar", ".tgz") or src.name.lower().endswith(".tar.gz"):
        return _extract_tar(src, dest)
    if suffix == ".gz":
        target = _safe_member(dest, src.name[:-3])
        target.parent.mkdir(parents=True, exist_ok=True)
        with gzip.open(src, "rb") as reader, target.open("wb") as writer:
            shutil.copyfileobj(reader, writer)
        return 1
    raise ConvertError(f"arsiv formati desteklenmiyor: {suffix or src.name}")


def _write_archive(entries: list[tuple[Path, str]], out: Path, target: str) -> list[str]:
    """(dosya, arsiv icindeki ad) ciftlerini hedef formatta paketler."""
    if target == "zip":
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
            for path, arcname in entries:
                archive.write(path, arcname)
    elif target == "tar.gz":
        with tarfile.open(out, "w:gz") as archive:
            for path, arcname in entries:
                archive.add(path, arcname=arcname)
    elif target == "7z":
        import py7zr

        with py7zr.SevenZipFile(out, "w") as archive:
            for path, arcname in entries:
                archive.write(path, arcname)
    else:
        raise ConvertError(f"arsiv hedefi desteklenmiyor: {target}")
    return [f"{len(entries)} dosya -> {target}"]


def _transcode_archive(src: Path, out: Path, target: str, workdir: Path) -> list[str]:
    dropzone = workdir / "extracted"
    dropzone.mkdir(parents=True, exist_ok=True)
    count = extract_archive(src, dropzone)
    entries = sorted(
        ((path, path.relative_to(dropzone).as_posix()) for path in dropzone.rglob("*") if path.is_file()),
        key=lambda pair: pair[1],
    )
    if not entries:
        raise ConvertError("arsiv bos")
    return [f"{count} girdi acildi"] + _write_archive(entries, out, target)


def make_archive(sources: list[Path], out: Path, target: str, names: list[str] | None = None) -> list[str]:
    entries = [(path, names[index] if names else path.name) for index, path in enumerate(sources)]
    return _write_archive(entries, out, target)


# --------------------------------------------------------------------------- dagitim


def convert(src: Path, target: str, workdir: Path, opts: dict | None = None) -> Result:
    """`src` -> tek cikti. Cikti yolu ve uyarilari dondurur."""
    opts = opts or {}
    suffix = src.suffix.lower()
    if not supports(suffix, target):
        raise ConvertError(f"{suffix or 'uzantisiz'} -> {target} desteklenmiyor")

    ext = OUT_EXT.get(target, target)
    out = workdir / f"out.{ext}"

    if suffix in IMAGE_EXT:
        warnings: list[str] = []
        _convert_image(src, out, target, opts, warnings)
        result = Result(out, warnings)
    elif suffix == ".pdf" and target == "txt":
        result = Result(out, _pdf_to_txt(src, out, workdir))
    elif suffix == ".pdf" and target == "docx":
        result = Result(out, _pdf_to_docx(src, out, opts))
    elif suffix == ".pdf" and target in ("png", "jpg"):
        result = _pdf_to_images(src, workdir, target, opts)
    elif suffix == ".pdf" and target == "pdf_compress":
        result = Result(out, _pdf_compress(src, out))
    elif suffix == ".pdf" and target == "pdf_split":
        result = Result(out, _pdf_split(src, out, opts))
    elif suffix == ".pdf" and target == "pdf_protect":
        result = Result(out, _pdf_protect(src, out, opts))
    elif suffix == ".pdf" and target == "pdf_unlock":
        result = Result(out, _pdf_unlock(src, out, opts))
    elif suffix == ".pdf" and target == "pdf_strip_meta":
        result = Result(out, _pdf_strip_meta(src, out))
    elif suffix in MD_EXT and target == "docx":
        result = Result(out, _engine(str(src), str(out)))
    elif suffix in MD_EXT and target == "pdf":
        result = Result(out, _md_to_pdf(src, out, workdir))
    elif suffix in MD_EXT and target == "html":
        result = Result(out, _md_to_html(src, out))
    elif suffix == ".csv" and target == "json":
        result = Result(out, _csv_to_json(src, out))
    elif suffix == ".csv" and target == "xlsx":
        header, rows = _rows_from_csv(src)
        _write_xlsx(out, header, rows)
        result = Result(out, [f"{len(rows)} satir"])
    elif suffix == ".json" and target == "csv":
        header, rows = _json_to_table(src)
        _write_csv(out, header, rows)
        result = Result(out, [f"{len(rows)} satir"])
    elif suffix == ".json" and target == "xlsx":
        header, rows = _json_to_table(src)
        _write_xlsx(out, header, rows)
        result = Result(out, [f"{len(rows)} satir"])
    elif suffix == ".xlsx" and target == "csv":
        header, rows = _read_xlsx(src)
        _write_csv(out, header, rows)
        result = Result(out, [f"{len(rows)} satir"])
    elif suffix == ".xlsx" and target == "json":
        header, rows = _read_xlsx(src)
        records = [dict(zip(header, (row + [""] * len(header))[: len(header)])) for row in rows]
        out.write_text(json.dumps(records, ensure_ascii=False, indent=2), encoding="utf-8")
        result = Result(out, [f"{len(records)} satir"])
    elif suffix in ARCHIVE_EXT:
        result = Result(out, _transcode_archive(src, out, target, workdir))
    elif suffix in MEDIA_EXT:
        result = _convert_media(src, out, target, opts)
    else:  # ofis belgesi -> pdf
        _soffice_to_pdf(src, out)
        result = Result(out, [])

    path = result.path
    if not path.exists() or path.stat().st_size == 0:
        raise ConvertError("motor bos cikti uretti")
    if path.stat().st_size > MAX_OUTPUT:
        path.unlink(missing_ok=True)
        raise ConvertError(f"cikti {MAX_OUTPUT // (1024 * 1024)} MB sinirini asti")
    result.output_size = path.stat().st_size
    return result
