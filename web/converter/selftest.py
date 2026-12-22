"""app.py + engine.py icin calistirilabilir kontrol (framework yok).

    python web/converter/selftest.py

Yerelde bulunan araclara gore kosar: ffmpeg/svg/7z yoksa o bolum atlanir.
"""
from __future__ import annotations

import io
import os
import shutil
import subprocess
import sys
import time
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
for extra in (ROOT / ".pylibs", HERE):  # yerel test bagimliliklari
    if extra.exists() and str(extra) not in sys.path:
        sys.path.insert(0, str(extra))

TMPDIR = HERE / ".selftest-tmp"
shutil.rmtree(TMPDIR, ignore_errors=True)
TMPDIR.mkdir(parents=True, exist_ok=True)
os.environ["CONV_TMP"] = str(TMPDIR)

import fitz
import pikepdf
from fastapi.testclient import TestClient
from PIL import Image, ImageDraw, ImageFont

import app as api
import engine

failures: list[str] = []


def check(name: str, condition: bool, detail: str = "") -> None:
    if condition:
        print(f"  ok   {name}")
    else:
        failures.append(f"{name} {detail}")
        print(f"  FAIL {name} {detail}")


def wait(client: TestClient, job_id: str, limit: float = 120.0) -> dict:
    deadline = time.time() + limit
    while time.time() < deadline:
        payload = client.get(f"/api/conv/jobs/{job_id}").json()
        if payload["status"] in ("done", "failed"):
            return payload
        time.sleep(0.2)
    raise AssertionError(f"is bitmedi: {job_id}")


def run_job(client: TestClient, *, name: str, target: str, data: bytes, query: str = "") -> dict:
    created = client.post(f"/api/conv/convert?target={target}&name={name}{query}", content=data)
    if created.status_code != 202:
        raise AssertionError(f"kabul edilmedi: {created.status_code} {created.text[:200]}")
    return wait(client, created.json()["id"])


def fresh_workdir() -> Path:
    """Her donusum icin ayri klasor: ayni adli cikti onceki kosuyu ezmesin."""
    _counter[0] += 1
    path = TMPDIR / f"w{_counter[0]:03d}"
    path.mkdir(parents=True, exist_ok=True)
    return path


_counter = [0]


def make_pdf(pages: int = 1, text: str = "Merhaba LD Converter") -> bytes:
    doc = fitz.open()
    for index in range(pages):
        page = doc.new_page()
        page.insert_text((72, 100), f"{text} - sayfa {index + 1}", fontsize=13)
    data = doc.tobytes()
    doc.close()
    return data


def png_bytes(size=(64, 48), mode="RGBA") -> bytes:
    buf = io.BytesIO()
    Image.new(mode, size, (200, 40, 90) if mode == "RGB" else (200, 40, 90, 255)).save(buf, "PNG")
    return buf.getvalue()


def _image_bytes(img: Image.Image, fmt: str) -> bytes:
    buf = io.BytesIO()
    img.save(buf, fmt)
    return buf.getvalue()


def jpeg_with_exif() -> bytes:
    buf = io.BytesIO()
    exif = Image.Exif()
    exif[0x010F] = "LD Test Kamera"
    Image.new("RGB", (32, 32), (10, 20, 30)).save(buf, "JPEG", exif=exif)
    return buf.getvalue()


def jpeg_orientation6() -> bytes:
    """EXIF Orientation=6 (90 derece dondurulmus) 40x20 JPEG: cikti 20x40 olmali."""
    buf = io.BytesIO()
    exif = Image.Exif()
    exif[0x0112] = 6
    Image.new("RGB", (40, 20), (10, 20, 30)).save(buf, "JPEG", exif=exif)
    return buf.getvalue()


def png_with_icc() -> bytes:
    """sRGB ICC profilli PNG: strip_metadata=true olsa da profil korunmali."""
    from PIL import ImageCms

    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    buf = io.BytesIO()
    Image.new("RGB", (8, 8), (1, 2, 3)).save(buf, "PNG", icc_profile=profile)
    return buf.getvalue()


def cmyk_jpeg() -> bytes:
    buf = io.BytesIO()
    Image.new("CMYK", (16, 16), (0, 255, 0, 0)).save(buf, "JPEG")
    return buf.getvalue()


def animated_gif() -> bytes:
    """3 kareli GIF, kare bazli sureler 100/200/300 ms."""
    frames = [Image.new("RGB", (12, 10), color) for color in ((255, 0, 0), (0, 255, 0), (0, 0, 255))]
    buf = io.BytesIO()
    frames[0].save(buf, "GIF", save_all=True, append_images=frames[1:], duration=[100, 200, 300], loop=0)
    return buf.getvalue()


def scanned_pdf(text: str = "MERHABA") -> bytes:
    """Yalniz gorsel iceren PDF: metin katmani yok, OCR olmadan cikti bos kalir."""
    doc = fitz.open()
    page = doc.new_page()
    page.insert_image(fitz.Rect(20, 20, 460, 140), stream=_scan_png(text))
    data = doc.tobytes()
    doc.close()
    return data


def mixed_pdf() -> bytes:
    """1. sayfa metinli, 2. sayfa yalniz gorsel: OCR uyarisi metinli sayfayi bozmamali."""
    doc = fitz.open()
    doc.new_page().insert_text((72, 100), "Merhaba LD Converter", fontsize=13)
    page = doc.new_page()
    page.insert_image(fitz.Rect(20, 20, 460, 140), stream=_scan_png("TARANMIS"))
    data = doc.tobytes()
    doc.close()
    return data


def _scan_png(text: str) -> bytes:
    canvas = Image.new("RGB", (480, 160), (255, 255, 255))
    ImageDraw.Draw(canvas).text((20, 50), text, fill=(0, 0, 0), font=ImageFont.load_default(size=48))
    image = io.BytesIO()
    canvas.save(image, "PNG")
    return image.getvalue()


def cp1254_zip() -> bytes:
    """UTF-8 bayragi olmayan eski arsiv: ad baytlari CP1254 (eski WinRAR/Zip Turkce)."""
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as archive:
        archive.writestr("dosya.txt", "bir")
        archive.writestr("gunluk.txt", "iki")
    # zipfile adlari ASCII yazar, bayt uzunlugu ayni kalir: yerinde CP1254 bayti koy
    data = buf.getvalue().replace(b"dosya.txt", "şifre.txt".encode("cp1254"))
    return data.replace(b"gunluk.txt", "ğünlük.txt".encode("cp1254"))


def make_encrypted_pdf(password: str = "gizli123") -> bytes:
    doc = fitz.open()
    doc.new_page().insert_text((72, 72), "gizli icerik")
    raw = doc.tobytes()
    doc.close()
    pdf = pikepdf.open(io.BytesIO(raw))
    buf = io.BytesIO()
    pdf.save(buf, encryption=pikepdf.Encryption(owner=password, user=password, R=6))
    pdf.close()
    return buf.getvalue()


def probe(path: Path, entries: str, stream: str = "v:0") -> str:
    """ffprobe tek satir: medya cikitisinin gercek ozellikleri."""
    ffprobe = shutil.which("ffprobe")
    if not ffprobe:
        return ""
    done = subprocess.run(
        [ffprobe, "-v", "error", "-select_streams", stream, "-show_entries", entries, "-of", "csv=p=0", str(path)],
        capture_output=True,
        text=True,
    )
    return done.stdout.strip()


def pdf_with_smask() -> bytes:
    """Seffaflikli (SMask) gorsel iceren PDF: sikistirma sonrasi SMask korunmali."""
    doc = pikepdf.Pdf.new()
    page = doc.add_blank_page(page_size=(200, 200))
    image = pikepdf.Stream(doc, bytes([255, 0, 0] * 4))
    image.Type = pikepdf.Name.XObject
    image.Subtype = pikepdf.Name.Image
    image.Width, image.Height = 2, 2
    image.ColorSpace, image.BitsPerComponent = pikepdf.Name.DeviceRGB, 8
    mask = pikepdf.Stream(doc, bytes([0, 128, 255, 255]))
    mask.Type = pikepdf.Name.XObject
    mask.Subtype = pikepdf.Name.Image
    mask.Width, mask.Height = 2, 2
    mask.ColorSpace, mask.BitsPerComponent = pikepdf.Name.DeviceGray, 8
    image.SMask = mask
    page.Resources = pikepdf.Dictionary(XObject=pikepdf.Dictionary(Im0=image))
    page.Contents = doc.make_stream(b"q 100 0 0 100 50 50 cm /Im0 Do Q")
    buf = io.BytesIO()
    doc.save(buf)
    return buf.getvalue()


def main() -> int:
    print("hedef matrisi")
    pairs = [
        (".png", "avif", True), (".png", "ico", True), (".pdf", "pdf_compress", True),
        (".pdf", "pdf_split", True), (".pdf", "pdf_protect", True), (".mp4", "mp3", True),
        (".zip", "tar.gz", True), (".csv", "xlsx", True), (".docx", "pdf", True),
        (".md", "html", True), (".docx", "webp", False), (".png", "docx", False),
        (".pdf", "webp", False), (".csv", "mp3", False),
    ]
    for suffix, target, expected in pairs:
        check(f"{suffix}->{target}", engine.supports(suffix, target) is expected)

    print("parse_pages")
    check("1-3,5", engine.parse_pages("1-3,5", 5) == [0, 1, 2, 4], str(engine.parse_pages("1-3,5", 5)))
    check("tek sayfa", engine.parse_pages("2", 3) == [1])
    for bad in ("", "0", "4-2", "1-9", "a"):
        try:
            engine.parse_pages(bad, 5)
        except engine.ConvertError:
            check(f"reddedilir {bad!r}", True)
        else:
            check(f"reddedilir {bad!r}", False)
    print("site arayuzu (converter.js)")
    js = (ROOT / "deploy" / "server" / "static" / "converter.js").read_text(encoding="utf-8")
    pdf_branch = js.find("isPdfSource() && (target === 'png' || target === 'jpg')")
    image_branch = js.find("if (IMAGE_TARGETS.indexOf(target) >= 0)")
    check("PDF DPI dali gorsel dalindan once", 0 <= pdf_branch < image_branch, f"{pdf_branch} vs {image_branch}")
    check("DPI secici 150/300", "selectField('dpi', 'DPI', ['150', '300'], '150'" in js, "dpi alani yok")
    return _suite()


def _suite() -> int:
    folder = TMPDIR / "src"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "kaynak.png").write_bytes(png_bytes())

    print("goruntu hedefleri")
    for target, expected in (("webp", "WEBP"), ("jpg", "JPEG"), ("png", "PNG"), ("avif", "AVIF"), ("bmp", "BMP"), ("tiff", "TIFF"), ("ico", "ICO"), ("gif", "GIF")):
        result = engine.convert(folder / "kaynak.png", target, fresh_workdir())
        try:
            with Image.open(result.path) as img:
                check(f"png->{target}", img.format == expected, f"{img.format}")
        except Exception as exc:  # noqa: BLE001
            check(f"png->{target}", False, str(exc))

    print("kalite ve meta")
    low = engine.convert(folder / "kaynak.png", "webp", fresh_workdir(), {"quality": 20})
    high = engine.convert(folder / "kaynak.png", "webp", fresh_workdir(), {"quality": 95})
    check("quality kucuk dosya uretir", low.output_size < high.output_size, f"{low.output_size} vs {high.output_size}")
    try:
        engine.convert(folder / "kaynak.png", "webp", fresh_workdir(), {"quality": 0})
        check("quality 0 reddedilir", False)
    except engine.ConvertError:
        check("quality 0 reddedilir", True)
    (folder / "exif.jpg").write_bytes(jpeg_with_exif())
    with Image.open(folder / "exif.jpg") as img:
        check("kaynakta EXIF var", bool(img.getexif()), "exif yok")
    stripped = engine.convert(folder / "exif.jpg", "webp", fresh_workdir())
    with Image.open(stripped.path) as img:
        check("EXIF temizlendi", not img.getexif(), "exif kaldi")
    check("temizleme uyarisi", any("EXIF" in warn for warn in stripped.warnings), str(stripped.warnings))
    kept = engine.convert(folder / "exif.jpg", "webp", fresh_workdir(), {"strip_metadata": False})
    with Image.open(kept.path) as img:
        check("strip_metadata=false EXIF korur", bool(img.getexif()), "exif kayboldu")

    print("exif dondurme, icc, renk uzayi")
    (folder / "dikey.jpg").write_bytes(jpeg_orientation6())
    upright = engine.convert(folder / "dikey.jpg", "png", fresh_workdir())
    with Image.open(upright.path) as img:
        check("orientation=6 duzeltildi (20x40)", img.size == (20, 40), str(img.size))
    upright_keep = engine.convert(folder / "dikey.jpg", "jpg", fresh_workdir(), {"strip_metadata": False})
    with Image.open(upright_keep.path) as img:
        check(
            "EXIF korunurken ikinci kez donmez",
            img.size == (20, 40) and img.getexif().get(0x0112) is None,
            f"{img.size} orientation={img.getexif().get(0x0112)}",
        )
    (folder / "icc.png").write_bytes(png_with_icc())
    icc_out = engine.convert(folder / "icc.png", "webp", fresh_workdir())
    with Image.open(icc_out.path) as img:
        check("strip_metadata=true ICC korur", bool(img.info.get("icc_profile")), str(list(img.info)))
    (folder / "cmyk.jpg").write_bytes(cmyk_jpeg())
    cmyk = engine.convert(folder / "cmyk.jpg", "png", fresh_workdir())
    with Image.open(cmyk.path) as img:
        check("CMYK -> PNG cokmedi", img.format == "PNG" and img.mode == "RGB", f"{img.format}/{img.mode}")
    gray16 = Image.new("I;16", (8, 8), 32768)
    (folder / "gri16.png").write_bytes(_image_bytes(gray16, "PNG"))
    gray16_out = engine.convert(folder / "gri16.png", "png", fresh_workdir())
    with Image.open(gray16_out.path) as img:
        check("I;16 -> PNG guvenli mod", img.mode in ("RGB", "RGBA"), img.mode)
    (folder / "ondalik.tiff").write_bytes(_image_bytes(Image.new("F", (8, 8), 0.5), "TIFF"))
    float_out = engine.convert(folder / "ondalik.tiff", "webp", fresh_workdir())
    check("F -> webp cokmedi", float_out.output_size > 0, str(float_out.output_size))
    (folder / "la.png").write_bytes(_image_bytes(Image.new("LA", (8, 8), (10, 128)), "PNG"))
    la_out = engine.convert(folder / "la.png", "jpg", fresh_workdir())
    check("LA -> JPEG cokmedi", la_out.output_size > 0, str(la_out.output_size))

    print("animasyon")
    (folder / "anim.gif").write_bytes(animated_gif())
    anim_gif = engine.convert(folder / "anim.gif", "gif", fresh_workdir())
    with Image.open(anim_gif.path) as img:
        frames = getattr(img, "n_frames", 1)
        check("gif->gif 3 kare korunur", frames == 3, str(frames))
        durations = []
        for index in range(frames):
            img.seek(index)
            durations.append(img.info.get("duration"))
        check("kare sureleri korunur", durations == [100, 200, 300], str(durations))
    anim_webp = engine.convert(folder / "anim.gif", "webp", fresh_workdir())
    with Image.open(anim_webp.path) as img:
        frames = getattr(img, "n_frames", 1)
        check("gif->webp animasyon korunur", frames == 3, str(frames))
    still = engine.convert(folder / "anim.gif", "png", fresh_workdir())
    check("statik hedefte animasyon uyarisi", any("animasyon ilk kareye indirildi" in warn for warn in still.warnings), str(still.warnings))
    with Image.open(still.path) as img:
        check("statik hedef tek kare", getattr(img, "n_frames", 1) == 1)

    print("pdf araclari")
    (folder / "cok.pdf").write_bytes(make_pdf(3))
    (folder / "tek.pdf").write_bytes(make_pdf(1))
    single = engine.convert(folder / "tek.pdf", "png", fresh_workdir(), {"dpi": 150})
    with Image.open(single.path) as img:
        check("tek sayfa dogrudan png", img.format == "PNG")
    multi = engine.convert(folder / "cok.pdf", "png", fresh_workdir(), {"dpi": 300})
    check("cok sayfa zip", multi.path.suffix == ".zip", multi.path.name)
    with zipfile.ZipFile(multi.path) as archive:
        names = archive.namelist()
        check("3 sayfa zip icinde", len(names) == 3, str(names))
        check("300 dpi buyuk", len(archive.read(names[0])) > len(open(single.path, "rb").read()), "kucuk")
    per_page = engine.convert(folder / "cok.pdf", "jpg", fresh_workdir())
    check("jpg de zip", per_page.path.suffix == ".zip", per_page.path.name)
    try:
        engine.convert(folder / "cok.pdf", "png", fresh_workdir(), {"dpi": 10})
        check("dpi 10 reddedilir", False)
    except engine.ConvertError:
        check("dpi 10 reddedilir", True)

    split = engine.convert(folder / "cok.pdf", "pdf_split", fresh_workdir(), {"pages": "1-2"})
    with pikepdf.open(split.path) as doc:
        check("split 2 sayfa", len(doc.pages) == 2, str(len(doc.pages)))
    check("split uyarisi", any("2/3" in warn for warn in split.warnings), str(split.warnings))
    try:
        engine.convert(folder / "cok.pdf", "pdf_split", fresh_workdir(), {"pages": "1-9"})
        check("sayfa disi reddedilir", False)
    except engine.ConvertError:
        check("sayfa disi reddedilir", True)

    protected = engine.convert(folder / "cok.pdf", "pdf_protect", fresh_workdir(), {"password": "gizli123"})
    with pikepdf.open(protected.path, password="gizli123") as doc:
        check("sifreli pdf", doc.is_encrypted)
    try:
        pikepdf.open(protected.path)
        check("sifresiz acilamaz", False)
    except pikepdf.PasswordError:
        check("sifresiz acilamaz", True)
    unlocked = engine.convert(protected.path, "pdf_unlock", fresh_workdir(), {"password": "gizli123"})
    with pikepdf.open(unlocked.path) as doc:
        check("sifre kaldirildi", not doc.is_encrypted)
    try:
        engine.convert(protected.path, "pdf_unlock", fresh_workdir(), {"password": "yanlis"})
        check("yanlis sifre reddedilir", False)
    except engine.ConvertError:
        check("yanlis sifre reddedilir", True)
    for target in ("pdf_protect", "pdf_unlock"):
        try:
            engine.convert(folder / "cok.pdf", target, fresh_workdir())
            check(f"{target} sifresiz reddedilir", False)
        except engine.ConvertError:
            check(f"{target} sifresiz reddedilir", True)

    meta = engine.convert(folder / "cok.pdf", "pdf_strip_meta", fresh_workdir())
    with pikepdf.open(meta.path) as doc:
        check("Info bosaldi", len(doc.docinfo) == 0, str(dict(doc.docinfo)))
    compressed = engine.convert(folder / "cok.pdf", "pdf_compress", fresh_workdir())
    check("sikistirma uyarisi", any("%" in warn or "kazanç yok" in warn for warn in compressed.warnings), str(compressed.warnings))
    with pikepdf.open(compressed.path) as doc:
        check("sikistirma sayfa korur", len(doc.pages) == 3)

    print("sikistirma kazanc yok")
    again = engine.convert(compressed.path, "pdf_compress", fresh_workdir())
    if again.output_size >= compressed.output_size:
        check("kazanc yok uyarisi", any("kazanç yok" in warn for warn in again.warnings), str(again.warnings))
        check("orijinal korundu (bayt ayni)", again.path.read_bytes() == compressed.path.read_bytes())
    else:
        print("  skip kazanc yok: ikinci sikistirma yine kazanc sagladi")

    print("sifreli pdf")
    (folder / "kilit.pdf").write_bytes(make_encrypted_pdf())
    for target, extra in (
        ("txt", {}),
        ("docx", {}),
        ("png", {}),
        ("pdf_compress", {}),
        ("pdf_split", {"pages": "1"}),
        ("pdf_strip_meta", {}),
        ("pdf_protect", {"password": "yeni"}),
    ):
        try:
            engine.convert(folder / "kilit.pdf", target, fresh_workdir(), extra)
            check(f"sifreli pdf -> {target} reddedilir", False, "kabul edildi")
        except engine.ConvertError as exc:
            check(f"sifreli pdf -> {target} turkce mesaj", "şifre korumalı" in str(exc), str(exc))
    try:
        engine.merge_pdfs([folder / "cok.pdf", folder / "kilit.pdf"], fresh_workdir() / "birlesik.pdf")
        check("sifreli pdf merge reddedilir", False, "kabul edildi")
    except engine.ConvertError as exc:
        check("sifreli pdf merge turkce mesaj", "şifre korumalı" in str(exc), str(exc))
    plain_unlock = engine.convert(folder / "cok.pdf", "pdf_unlock", fresh_workdir(), {"password": "x"})
    check("sifresiz unlock uyarisi", any("zaten şifresizdi" in warn for warn in plain_unlock.warnings), str(plain_unlock.warnings))

    print("pdf -> txt + OCR")
    plain_txt = engine.convert(folder / "tek.pdf", "txt", fresh_workdir())
    check("metinli pdf -> txt", "Merhaba" in plain_txt.path.read_text(encoding="utf-8"))
    (folder / "taranmis.pdf").write_bytes(scanned_pdf())
    (folder / "karma.pdf").write_bytes(mixed_pdf())
    if shutil.which("tesseract"):
        scanned = engine.convert(folder / "taranmis.pdf", "txt", fresh_workdir())
        check("OCR metni kendi sayfasina yazildi", "MERHABA" in scanned.path.read_text(encoding="utf-8").upper(), "")
    else:
        print("  skip OCR pozitif kontrol: tesseract bu makinede yok")
        try:
            engine.convert(folder / "taranmis.pdf", "txt", fresh_workdir())
            check("tesseract yoksa anlasilir hata", False, "bos dosya uretildi")
        except engine.ConvertError as exc:
            check("tesseract yoksa anlasilir hata", "tesseract" in str(exc), str(exc))
        mixed = engine.convert(folder / "karma.pdf", "txt", fresh_workdir())
        mixed_body = mixed.path.read_text(encoding="utf-8")
        check("kismi OCR uyarisi", any("tesseract" in warn for warn in mixed.warnings), str(mixed.warnings))
        check("metinli sayfa korunur", "Merhaba" in mixed_body, mixed_body[:60])

    (folder / "seffaf.pdf").write_bytes(pdf_with_smask())
    squeezed = engine.convert(folder / "seffaf.pdf", "pdf_compress", fresh_workdir())
    with pikepdf.open(squeezed.path) as doc:
        image = doc.pages[0].Resources.XObject.Im0
        check("SMask korunur", "/SMask" in image, str(list(image.keys())))
        check("SMask verisi ayni", bytes(image.SMask.read_bytes()) == bytes([0, 128, 255, 255]), "veri degisti")

    merged_path = fresh_workdir() / "birlesik.pdf"
    warnings = engine.merge_pdfs([folder / "cok.pdf", folder / "cok.pdf"], merged_path)
    with pikepdf.open(merged_path) as doc:
        check("merge 6 sayfa", len(doc.pages) == 6, str(len(doc.pages)))
    check("merge uyarisi", any("2 PDF" in warn for warn in warnings), str(warnings))

    print("pdf -> docx (akilli hat)")
    docx = engine.convert(folder / "cok.pdf", "docx", fresh_workdir())
    check("docx uretildi", docx.path.suffix == ".docx" and docx.output_size > 500, str(docx.output_size))

    print("pdf_mode seritleri")
    for mode in ("math", "layout"):
        variant = engine.convert(folder / "cok.pdf", "docx", fresh_workdir(), {"pdf_mode": mode})
        check(f"pdf_mode={mode} docx", variant.path.suffix == ".docx" and variant.output_size > 500, str(variant.output_size))
    try:
        engine.convert(folder / "cok.pdf", "docx", fresh_workdir(), {"pdf_mode": "bozuk"})
        check("gecersiz pdf_mode reddedilir", False)
    except engine.ConvertError as exc:
        check("gecersiz pdf_mode reddedilir", "auto|math|layout" in str(exc), str(exc))
    ignored = engine.convert(folder / "kaynak.png", "webp", fresh_workdir(), {"pdf_mode": "bozuk"})
    check("pdf_mode diger hedeflerde yok sayilir", ignored.output_size > 0, str(ignored.output_size))

    print("md / tablo")
    (folder / "not.md").write_text("# Baslik\n\nMetin **kalin**.\n", encoding="utf-8")
    html = engine.convert(folder / "not.md", "html", fresh_workdir())
    check("md->html", "Baslik" in html.path.read_text(encoding="utf-8"))
    (folder / "tablo.csv").write_text("ad,yas\nAda,30\nDeniz,25\n", encoding="utf-8")
    as_json = engine.convert(folder / "tablo.csv", "json", fresh_workdir())
    check("csv->json", '"Ada"' in as_json.path.read_text(encoding="utf-8"))
    as_xlsx = engine.convert(folder / "tablo.csv", "xlsx", fresh_workdir())
    from openpyxl import load_workbook

    book = load_workbook(as_xlsx.path)
    check("csv->xlsx satir", book.active.max_row == 3, str(book.active.max_row))
    from_xlsx = engine.convert(as_xlsx.path, "csv", fresh_workdir())
    check("xlsx->csv", "Ada" in from_xlsx.path.read_text(encoding="utf-8"))
    from_json = engine.convert(as_json.path, "csv", fresh_workdir())
    check("json->csv", "Deniz" in from_json.path.read_text(encoding="utf-8"))

    print("libreoffice izolasyonu")
    saved_tool, saved_run = engine._tool, engine._run
    captured: list[list[str]] = []
    shared = fresh_workdir()
    try:
        engine._tool = lambda *names: "soffice"
        engine._run = lambda cmd, timeout=None: captured.append(cmd) or ""
        engine._soffice_to_pdf(folder / "not.md", shared / "out.pdf")
        engine._soffice_to_pdf(folder / "not.md", shared / "out.pdf")
    finally:
        engine._tool, engine._run = saved_tool, saved_run
    profiles = [next(arg for arg in cmd if arg.startswith("-env:UserInstallation=file://")) for cmd in captured]
    check("soffice her cagride izole profil", len(profiles) == 2 and profiles[0] != profiles[1], str(profiles))
    check("soffice headless", all("--headless" in cmd for cmd in captured), str(captured[:1]))
    check("soffice profil klasoru temizlendi", not any(shared.glob("lo-*")), str(list(shared.glob("lo-*"))))

    print("arsivler")
    source_zip = folder / "kaynak.zip"
    with zipfile.ZipFile(source_zip, "w") as archive:
        archive.writestr("a.txt", "bir")
        archive.writestr("alt/b.txt", "iki")
    tgz = engine.convert(source_zip, "tar.gz", fresh_workdir())
    check("zip->tar.gz", tgz.path.name.endswith(".tar.gz"), tgz.path.name)
    seven = engine.convert(source_zip, "7z", fresh_workdir())
    check("zip->7z", seven.output_size > 0)
    back = engine.convert(seven.path, "zip", fresh_workdir())
    with zipfile.ZipFile(back.path) as archive:
        check("7z->zip icerik", sorted(archive.namelist()) == ["a.txt", "alt/b.txt"], str(archive.namelist()))

    evil = folder / "evil.zip"
    with zipfile.ZipFile(evil, "w") as archive:
        archive.writestr("../../kacak.txt", "kotu")
    try:
        engine.convert(evil, "tar.gz", fresh_workdir())
        check("zip slip reddedilir", False)
    except engine.ConvertError as exc:
        check("zip slip reddedilir", "zip slip" in str(exc) or "engellendi" in str(exc), str(exc))

    bomb = folder / "bomb.zip"
    with zipfile.ZipFile(bomb, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("buyuk.bin", b"\0" * (40 * 1024 * 1024))
    try:
        engine.convert(bomb, "zip", fresh_workdir())
        check("zip bomb reddedilir", False)
    except engine.ConvertError as exc:
        check("zip bomb reddedilir", "bombasi" in str(exc), str(exc))

    print("cp1254 arsiv adlari")
    legacy = folder / "eski.zip"
    legacy.write_bytes(cp1254_zip())
    legacy_out = engine.convert(legacy, "zip", fresh_workdir())
    with zipfile.ZipFile(legacy_out.path) as archive:
        names = sorted(archive.namelist())
        check("cp1254 ad cozuldu (ş)", "şifre.txt" in names, str(names))
        check("cp1254 ad cozuldu (ğ)", "ğünlük.txt" in names, str(names))

    print("medya argumanlari")
    if shutil.which("ffmpeg"):
        video_cmd, _ = engine._ffmpeg_cmd(Path("in.mov"), Path("out.mp4"), "mp4", {})
        check("mp4: yuv420p", video_cmd[video_cmd.index("-pix_fmt") + 1] == "yuv420p", str(video_cmd))
        check("mp4: faststart", video_cmd[video_cmd.index("-movflags") + 1] == "+faststart", str(video_cmd))
        check("mp4: cift boyut filtresi", engine.EVEN_SCALE in video_cmd[video_cmd.index("-vf") + 1], str(video_cmd))
        check("mp4: tek -vf", video_cmd.count("-vf") == 1, str(video_cmd))
        mov_cmd, _ = engine._ffmpeg_cmd(Path("in.mkv"), Path("out.mov"), "mov", {})
        check("mov: faststart", "+faststart" in mov_cmd, str(mov_cmd))
        webm_cmd, _ = engine._ffmpeg_cmd(Path("in.mp4"), Path("out.webm"), "webm", {})
        check("webm: movflags yok", "-movflags" not in webm_cmd, str(webm_cmd))
        gif_cmd, _ = engine._ffmpeg_cmd(Path("in.mp4"), Path("out.gif"), "gif", {"gif_preset": "low"})
        check("gif: tek filtre zinciri", gif_cmd.count("-vf") == 1 and "paletteuse" in gif_cmd[gif_cmd.index("-vf") + 1], str(gif_cmd))
        for target, codec, lossy in (
            ("mp3", "libmp3lame", True),
            ("m4a", "aac", True),
            ("ogg", "libvorbis", True),
            ("flac", "flac", False),
            ("wav", "pcm_s16le", False),
        ):
            cmd, _ = engine._ffmpeg_cmd(Path("in.mp4"), Path(f"out.{target}"), target, {"mute": True})
            ok = cmd[cmd.index("-c:a") + 1] == codec
            ok = ok and (("192k" in cmd) == lossy)
            ok = ok and "-an" not in cmd  # ses hedefine asla -an
            check(f"ses {target}: {codec} 192k={lossy}", ok, str(cmd))
        trim_cmd, _ = engine._ffmpeg_cmd(Path("in.mp4"), Path("out.mp3"), "mp3", {"trim_end": 5})
        check("tek basina trim_end -> -to", "-to" in trim_cmd and "-ss" not in trim_cmd, str(trim_cmd))
        both_cmd, _ = engine._ffmpeg_cmd(Path("in.mp4"), Path("out.mp3"), "mp3", {"trim_start": 1, "trim_end": 3})
        check("start+end -> -t", "-t" in both_cmd and "-to" not in both_cmd, str(both_cmd))
    else:
        print("  skip medya argumanlari: ffmpeg yok")

    print("medya")
    if shutil.which("ffmpeg"):
        video = folder / "klip.mp4"
        engine._run(
            [
                shutil.which("ffmpeg"), "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=duration=1:size=321x241:rate=15",  # tek sayili boyut
                "-f", "lavfi", "-i", "sine=frequency=440:duration=1",
                "-shortest", "-c:v", "libx264", "-pix_fmt", "yuv444p", str(video),
            ]
        )
        gif = engine.convert(video, "gif", fresh_workdir(), {"gif_preset": "low"})
        with Image.open(gif.path) as img:
            check("mp4->gif", img.format == "GIF", str(img.format))
            check("gif genislik 360", img.size[0] == 360, str(img.size))
        check("gif uyarisi", any("10 fps" in warn for warn in gif.warnings), str(gif.warnings))
        reencoded = engine.convert(video, "mp4", fresh_workdir())
        payload = reencoded.path.read_bytes()
        check("mp4 moov mdat'tan once (faststart)", payload.index(b"moov") < payload.index(b"mdat"), "faststart yok")
        size = probe(reencoded.path, "stream=width,height")
        width, height = (int(part) for part in size.split(",")) if "," in size else (0, 0)
        check("mp4 boyutlari cift", width % 2 == 0 and height % 2 == 0 and width > 0, f"{width}x{height}")
        check("mp4 yuv420p", "yuv420p" in probe(reencoded.path, "stream=pix_fmt"), probe(reencoded.path, "stream=pix_fmt"))
        mp3 = engine.convert(video, "mp3", fresh_workdir(), {"trim_start": 0.25, "trim_end": 0.75, "mute": True})
        check("mp4->mp3 (mute ses hedefinde yok sayilir)", mp3.output_size > 0)
        check("mp3 192k", int(probe(mp3.path, "stream=bit_rate", "a:0") or 0) >= 150000, probe(mp3.path, "stream=bit_rate", "a:0"))
        trimmed = engine.convert(video, "mp3", fresh_workdir(), {"trim_end": 0.5})
        check("tek basina trim_end calisir", trimmed.output_size > 0)
        try:
            engine.convert(video, "gif", fresh_workdir(), {"gif_preset": "ultra"})
            check("gecersiz gif_preset", False)
        except engine.ConvertError:
            check("gecersiz gif_preset", True)
        try:
            engine.convert(video, "mp3", fresh_workdir(), {"trim_start": 2, "trim_end": 1})
            check("ters trim", False)
        except engine.ConvertError:
            check("ters trim", True)
    else:
        print("  skip medya: ffmpeg bu makinede yok")

    return _http_suite(folder)


def _http_suite(folder: Path) -> int:
    with TestClient(api.app) as client:
        print("health")
        body = client.get("/api/conv/health").json()
        check("surum 2", body["version"] == 2, str(body.get("version")))
        check("batch limiti 95 MB (nginx/Cloudflare hizali)", body["limits"]["batch_max_mb"] == 95, str(body["limits"]))

        print("tek dosya + parametreler")
        split = run_job(client, name="cok.pdf", target="pdf_split", data=make_pdf(3), query="&pages=2-3")
        check("split done", split["status"] == "done", str(split))
        check("split input_size", split["input_size"] > 0)
        check("split output_size", split["output_size"] > 0)
        check("split uyarisi", any("2/3" in warn for warn in split["warnings"]), str(split["warnings"]))
        check("kazanc yuzdesi", "saved_percent" in split)
        downloaded = client.get(split["download"])
        check("split indirilir", downloaded.status_code == 200)
        check(
            "split indirme adi _sayfalar",
            "_sayfalar.pdf" in downloaded.headers.get("content-disposition", ""),
            downloaded.headers.get("content-disposition"),
        )

        print("cok sayfa pdf -> zip indirme")
        multi = run_job(client, name="cok.pdf", target="png", data=make_pdf(3), query="&dpi=150")
        check("cok sayfa done", multi["status"] == "done", str(multi))
        archive_file = client.get(multi["download"])
        check(
            "zip indirme adi .zip",
            ".zip" in archive_file.headers.get("content-disposition", ""),
            archive_file.headers.get("content-disposition"),
        )
        check(
            "zip indirme MIME application/zip",
            archive_file.headers.get("content-type", "") == "application/zip",
            archive_file.headers.get("content-type"),
        )
        single_png = run_job(client, name="tek.pdf", target="png", data=make_pdf(1))
        check(
            "tek sayfa png MIME",
            client.get(single_png["download"]).headers.get("content-type", "") == "image/png",
            client.get(single_png["download"]).headers.get("content-type"),
        )

        print("sifreli pdf (HTTP)")
        locked = run_job(client, name="kilit.pdf", target="pdf_compress", data=make_encrypted_pdf())
        check("sifreli pdf job failed", locked["status"] == "failed", str(locked))
        check("sifreli pdf turkce mesaj", "şifre korumalı" in (locked["error"] or ""), str(locked.get("error")))

        no_pw = run_job(client, name="cok.pdf", target="pdf_protect", data=make_pdf(1))
        check("sifresiz protect basarisiz", no_pw["status"] == "failed" and "password" in (no_pw["error"] or ""), str(no_pw.get("error")))
        with_pw = run_job(client, name="cok.pdf", target="pdf_protect", data=make_pdf(1), query="&password=abc123")
        check("sifreli protect done", with_pw["status"] == "done", str(with_pw))

        bad_quality = client.post("/api/conv/convert?target=webp&name=a.png&quality=0", content=png_bytes())
        check("quality 0 -> 400", bad_quality.status_code == 400, str(bad_quality.status_code))

        print("pdf_mode (HTTP)")
        for mode in ("auto", "math", "layout"):
            job = run_job(client, name="cok.pdf", target="docx", data=make_pdf(2), query=f"&pdf_mode={mode}")
            check(f"pdf_mode={mode} docx done", job["status"] == "done", str(job.get("error")))
        bad_mode = client.post("/api/conv/convert?target=docx&name=a.pdf&pdf_mode=bozuk", content=make_pdf(1))
        check("gecersiz pdf_mode 400", bad_mode.status_code in (400, 422), str(bad_mode.status_code))
        bad_flag = client.post("/api/conv/convert?target=webp&name=a.png&strip_metadata=belki", content=png_bytes())
        check("bozuk boolean -> 400", bad_flag.status_code == 400, str(bad_flag.status_code))
        unsupported = client.post("/api/conv/convert?target=webp&name=a.pdf", content=make_pdf(1))
        check("desteklenmeyen 415", unsupported.status_code == 415, str(unsupported.status_code))

        print("batch")
        files = [
            ("files", ("bir.pdf", make_pdf(1), "application/pdf")),
            ("files", ("iki.pdf", make_pdf(2), "application/pdf")),
        ]
        created = client.post("/api/conv/batch?op=pdf_merge", files=files)
        check("merge 202", created.status_code == 202, created.text[:200])
        merged = wait(client, created.json()["id"])
        check("merge done", merged["status"] == "done", str(merged))
        merged_file = client.get(merged["download"])
        check("merge adi", "birlestirilmis.pdf" in merged_file.headers.get("content-disposition", ""), merged_file.headers.get("content-disposition"))
        payload = merged_file.content
        with pikepdf.open(io.BytesIO(payload)) as doc:
            check("merge 3 sayfa", len(doc.pages) == 3, str(len(doc.pages)))

        zipped = client.post(
            "/api/conv/batch?op=archive_zip",
            files=[("files", ("a.txt", b"bir", "text/plain")), ("files", ("b.txt", b"iki", "text/plain"))],
        )
        archive_job = wait(client, zipped.json()["id"])
        check("zip batch done", archive_job["status"] == "done", str(archive_job))
        with zipfile.ZipFile(io.BytesIO(client.get(archive_job["download"]).content)) as archive:
            check("zip batch icerik", sorted(archive.namelist()) == ["a.txt", "b.txt"], str(archive.namelist()))

        seven = client.post(
            "/api/conv/batch?op=archive_7z",
            files=[("files", ("a.txt", b"bir", "text/plain"))],
        )
        seven_job = wait(client, seven.json()["id"])
        check("7z batch done", seven_job["status"] == "done", str(seven_job))
        seven_file = client.get(seven_job["download"])
        check("7z dosya adi", "arsiv.7z" in seven_file.headers.get("content-disposition", ""), seven_file.headers.get("content-disposition"))
        check("7z imzasi", seven_file.content[:2] == b"7z", str(seven_file.content[:4]))

        check("gecersiz op 400", client.post("/api/conv/batch?op=bozuk", files=[("files", ("a.txt", b"x", "text/plain"))]).status_code == 400)
        check("bos files 400", client.post("/api/conv/batch?op=archive_zip", files=[]).status_code == 400)
        check(
            "merge pdf olmayan 415",
            client.post("/api/conv/batch?op=pdf_merge", files=[("files", ("a.txt", b"x", "text/plain"))]).status_code == 415,
        )

        print("TTL ve rate limit")
        stale = api._new_job("eski.png", "webp", 10)
        stale.update(status="done", finished_at=time.time() - api.TTL - 5)
        api.JOBS[stale["id"]] = stale
        (api.TMP / stale["id"]).mkdir(parents=True, exist_ok=True)
        check("sweep sildi", api._sweep_once() >= 1)

        saved_rate, saved_hits = api.RATE_LIMIT, dict(api.HITS)
        api.RATE_LIMIT, api.HITS = 2, {}
        for _ in range(2):
            client.post("/api/conv/convert?target=webp&name=a.png", content=png_bytes())
        check("3. istek 429", client.post("/api/conv/convert?target=webp&name=a.png", content=png_bytes()).status_code == 429)
        check("health sinirsiz", client.get("/api/conv/health").status_code == 200)

        print("rate limit IP spoof")
        api.RATE_LIMIT, api.HITS = 2, {}

        def hit(headers: dict) -> int:
            return client.post("/api/conv/convert?target=webp&name=a.png", content=png_bytes(), headers=headers).status_code

        hit({"X-Forwarded-For": "1.1.1.1, 9.9.9.9"})
        hit({"X-Forwarded-For": "2.2.2.2, 9.9.9.9"})
        spoofed = hit({"X-Forwarded-For": "3.3.3.3, 9.9.9.9"})
        check("XFF ilk ogesi degistirilerek limit atlanamaz", spoofed == 429, str(spoofed))
        api.RATE_LIMIT, api.HITS = 1, {}
        first_cf = hit({"CF-Connecting-IP": "8.8.8.8", "X-Forwarded-For": "1.1.1.1"})
        second_cf = hit({"CF-Connecting-IP": "8.8.8.8", "X-Forwarded-For": "2.2.2.2"})
        check("CF-Connecting-IP oncelikli (XFF yok sayilir)", first_cf == 202 and second_cf == 429, f"{first_cf}/{second_cf}")
        api.HITS["eski.ip"] = [time.time() - api.RATE_WINDOW - 10]
        api._sweep_once()
        check("suresi dolmus HITS anahtari temizlendi", "eski.ip" not in api.HITS, str(list(api.HITS)))
        api.RATE_LIMIT, api.HITS = saved_rate, saved_hits

    print()
    if failures:
        print(f"BASARISIZ: {len(failures)} kontrol")
        for item in failures:
            print(f"  - {item}")
        return 1
    print("TUM KONTROLLER GECTI")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
