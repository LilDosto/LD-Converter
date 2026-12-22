"""OCR sayfa sirasi kontrolu (Tesseract gerektirmez; sahte motor enjekte edilir).

    python tools/selftest_ocr_order.py

3 sayfalik "taranmis" PDF + 3 sayfalik DOCX uretir, `_apply_page_ocr` sonrasi
paragraf sirasini dogrular: her sayfanin OCR metni o sayfayi bitiren kirilmanin
hemen oncesine, son sayfanin metni ise belgenin sonuna gelmelidir.
"""
import io
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path[:0] = [str(ROOT), str(ROOT.parent / ".pylibs")]

import fitz  # noqa: E402
from PIL import Image  # noqa: E402
from docx import Document  # noqa: E402
from docx.oxml.ns import qn  # noqa: E402

import cli_math_engine as engine  # noqa: E402


def main() -> int:
    work = ROOT.parent / "temp_out" / "ocr_order_selftest"
    work.mkdir(parents=True, exist_ok=True)

    buffer = io.BytesIO()
    Image.new("RGB", (60, 40), (10, 90, 160)).save(buffer, "PNG")
    png = buffer.getvalue()

    pdf_path = work / "taranmis.pdf"
    with fitz.open() as pdf:
        for _ in range(3):
            page = pdf.new_page()
            page.insert_image(fitz.Rect(20, 20, 200, 140), stream=png)
        pdf.save(pdf_path)

    docx_path = work / "sag.docx"
    doc = Document()
    for index, mark in enumerate(("MARK1", "MARK2", "MARK3")):
        doc.add_paragraph(mark)
        if index < 2:
            doc.add_page_break()
    doc.save(docx_path)

    calls = {"n": 0}
    real_run = subprocess.run

    def fake_run(cmd, *args, **kwargs):
        Path(cmd[2] + ".txt").write_text("OCR%d\n" % calls["n"], encoding="utf-8")
        calls["n"] += 1
        return subprocess.CompletedProcess(cmd, 0)

    engine.shutil.which = lambda name: "tesseract" if name == "tesseract" else None
    subprocess.run = fake_run
    try:
        engine._apply_page_ocr(str(pdf_path), str(docx_path))
    finally:
        subprocess.run = real_run

    order = []
    for child in Document(docx_path).element.body.iterchildren():
        if child.tag != qn("w:p"):
            continue
        text = "".join(node.text or "" for node in child.iter(qn("w:t"))).strip()
        if text:
            order.append(text)
        if any(br.get(qn("w:type")) == "page" for br in child.iter(qn("w:br"))):
            order.append("<PAGEBREAK>")

    expected = ["MARK1", "OCR0", "<PAGEBREAK>", "MARK2", "OCR1", "<PAGEBREAK>", "MARK3", "OCR2"]
    print("sira:", order)
    if order != expected:
        print("BASARISIZ: beklenen", expected)
        return 1
    print("OK: OCR metinleri dogru sayfalara yerlestirildi")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
