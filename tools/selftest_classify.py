"""Siniflandirici regresyon testi (False-Positive korumasi).

    python tools/selftest_classify.py

1) Madde imi icin Symbol fontu kullanan duz ofis PDF'i + dipnotta tek '∫' satiri -> lane=layout
2) Gercek iki denklem satiri iceren PDF -> lane=math
3) Metinsiz/gorselli sayfalar -> lane=scanned
"""
import io
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path[:0] = [str(ROOT), str(ROOT.parent / ".pylibs")]

import fitz  # noqa: E402
from PIL import Image  # noqa: E402

import cli_math_engine as engine  # noqa: E402

FONT = r"C:\Windows\Fonts\segoeui.ttf"


def office_pdf(path: Path) -> None:
    """CV/ofis benzeri: Symbol madde imleri + tek izole matematik sembolu (dipnot)."""
    doc = fitz.open()
    page = doc.new_page()
    page.insert_text((60, 70), "OZGECMIS", fontsize=16, fontfile=FONT, fontname="SGU")
    for index in range(4):
        page.insert_text((60, 110 + index * 24), "\u2022 deneyim satiri %d" % (index + 1),
                         fontsize=11, fontfile=FONT, fontname="SGU")
    # Symbol fontu (madde imi) — motor bunu tek basina math sanmamali
    page.insert_text((400, 300), "z", fontsize=12, fontname="symb")
    # Dipnotta tek izole sembol
    page.insert_text((60, 700), "Denklem (1): \u222b x dx", fontsize=9, fontfile=FONT, fontname="SGU")
    doc.save(path)
    doc.close()


def math_pdf(path: Path) -> None:
    doc = fitz.open()
    page = doc.new_page()
    page.insert_text((60, 90), "Matematik", fontsize=14, fontfile=FONT, fontname="SGU")
    page.insert_text((60, 130), "\u2211 xi\u00b2 + \u221ay \u2264 \u221e", fontsize=14, fontfile=FONT, fontname="SGU")
    page.insert_text((60, 170), "f(x) = \u222b \u2202u/\u2202t dt", fontsize=14, fontfile=FONT, fontname="SGU")
    doc.save(path)
    doc.close()


def scanned_pdf(path: Path) -> None:
    buffer = io.BytesIO()
    Image.new("RGB", (600, 800), (250, 250, 245)).save(buffer, "PNG")
    png = buffer.getvalue()
    doc = fitz.open()
    for _ in range(2):
        page = doc.new_page()
        page.insert_image(fitz.Rect(0, 0, page.rect.width, page.rect.height), stream=png)
    doc.save(path)
    doc.close()


def main() -> int:
    work = ROOT.parent / "temp_out" / "classify_selftest"
    work.mkdir(parents=True, exist_ok=True)
    failures = []

    office = work / "ofis.pdf"
    office_pdf(office)
    info = engine.classify_pdf(str(office))
    print("ofis:", {k: info[k] for k in ("lane", "math_fonts", "math_lines")})
    if info["lane"] != "layout":
        failures.append("Symbol madde imi + tek sembol lane=layout olmali, bulunan: %s" % info["lane"])

    math = work / "matematik.pdf"
    math_pdf(math)
    info = engine.classify_pdf(str(math))
    print("matematik:", {k: info[k] for k in ("lane", "math_fonts", "math_lines")})
    if info["lane"] != "math":
        failures.append("iki denklem satiri lane=math olmali, bulunan: %s" % info["lane"])

    scanned = work / "taranmis.pdf"
    scanned_pdf(scanned)
    info = engine.classify_pdf(str(scanned))
    print("taranmis:", {k: info[k] for k in ("lane", "scanned_pages", "pages")})
    if info["lane"] != "scanned":
        failures.append("gorselli/temkinsiz sayfalar lane=scanned olmali, bulunan: %s" % info["lane"])

    if "symbol" in engine.MATH_FONT_SIGNATURES:
        failures.append("MATH_FONT_SIGNATURES icinde 'symbol' olmamali")

    if failures:
        for item in failures:
            print("FAIL:", item)
        return 1
    print("OK: siniflandirici kurallari dogru")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
