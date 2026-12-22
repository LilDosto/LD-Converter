import sys
import os
import json
import re
import warnings

if sys.stdout is None:
    sys.stdout = open(os.devnull, "w", encoding="utf-8")
if sys.stderr is None:
    sys.stderr = open(os.devnull, "w", encoding="utf-8")

warnings.filterwarnings("ignore", category=FutureWarning)

import shutil
import tempfile
import subprocess
import unicodedata
import fitz  # PyMuPDF
from pdf2docx import Converter as Pdf2DocxConverter
from docx import Document
from docx.shared import Pt, Inches, RGBColor
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.oxml import OxmlElement, parse_xml
from docx.oxml.ns import qn, nsdecls
import latex2mathml.converter
from lxml import etree

try:
    import pdfplumber
except ImportError:
    pdfplumber = None

try:
    import pypandoc
except ImportError:
    pypandoc = None


def get_resource_path(relative_path: str) -> str:
    """PyInstaller (_MEIPASS) veya yerel geliştirme ortamı için kaynak dosya yolunu çözer."""
    if hasattr(sys, '_MEIPASS'):
        candidate = os.path.join(sys._MEIPASS, relative_path)
        if os.path.exists(candidate):
            return candidate
    base_dir = os.path.dirname(os.path.abspath(__file__))
    candidate = os.path.join(base_dir, relative_path)
    if os.path.exists(candidate):
        return candidate
    return os.path.join(os.path.abspath("."), relative_path)


# ---------------------------------------------------------------------------
# 1. Matematiksel Karakter ve Sembol Haritası (Unicode -> LaTeX)
# ---------------------------------------------------------------------------

MATH_CHAR_MAP = {
    '𝑚': 'm', '𝑘': 'k', '𝑢': 'u', '𝑖': 'i', '𝑡': 't', '𝑥': 'x', '𝑦': 'y', '𝑧': 'z',
    '𝑎': 'a', '𝑏': 'b', '𝑐': 'c', '𝑤': 'w', '𝑗': 'j', '𝑑': 'd', '𝑉': 'V', '𝐾': 'K',
    '𝐽': 'J', '𝐼': 'I', '𝐺': 'G', '𝑞': 'q', '𝐿': 'L', '𝐹': 'F', '𝐸': 'E', '𝐴': 'A',
    '𝜃': r'\theta ', '𝝆': r'\rho ', '𝜌': r'\rho ', '𝑨': 'A', '𝑬': 'E',
    '𝜓': r'\psi ', '𝜙': r'\phi ', '𝝓': r'\phi ', '𝛾': r'\gamma ',
    '𝛼': r'\alpha ', '𝛽': r'\beta ', '𝛿': r'\delta ', '𝜀': r'\varepsilon ', '𝜆': r'\lambda ',
    '𝜇': r'\mu ', '𝜎': r'\sigma ', '𝜏': r'\tau ', '𝜔': r'\omega ',
    '𝒖': 'u', '𝒘': 'w', '𝒙': 'x', '𝒕': 't', '𝒌': 'k', '𝑰': 'I', '𝑮': 'G',
    '𝟐': '2', '𝟒': '4', '𝟎': '0', '𝟏': '1', '𝟑': '3',
    'α': r'\alpha ', 'β': r'\beta ', 'γ': r'\gamma ', 'δ': r'\delta ',
    'ε': r'\varepsilon ', 'ϵ': r'\epsilon ', 'ζ': r'\zeta ', 'η': r'\eta ',
    'θ': r'\theta ', 'ϑ': r'\vartheta ', 'ι': r'\iota ', 'κ': r'\kappa ',
    'λ': r'\lambda ', 'μ': r'\mu ', 'ν': r'\nu ', 'ξ': r'\xi ',
    'π': r'\pi ', 'ρ': r'\rho ', 'ϱ': r'\varrho ', 'σ': r'\sigma ',
    'τ': r'\tau ', 'υ': r'\upsilon ', 'φ': r'\varphi ', 'ϕ': r'\phi ',
    'χ': r'\chi ', 'ψ': r'\psi ', 'ω': r'\omega ',
    'Γ': r'\Gamma ', 'Δ': r'\Delta ', '∆': r'\Delta ', 'Θ': r'\Theta ', 'Λ': r'\Lambda ',
    'Ξ': r'\Xi ', 'Π': r'\Pi ', 'Σ': r'\Sigma ', 'Φ': r'\Phi ',
    'Ψ': r'\Psi ', 'Ω': r'\Omega ',
    '∂': r'\partial ', '𝜕': r'\partial ', '∇': r'\nabla ', '∞': r'\infty ',
    '∑': r'\sum ', '∏': r'\prod ', '∫': r'\int ', '∬': r'\iint ', '∭': r'\iiint ', '∮': r'\oint ',
    '√': r'\sqrt ',
    '−': '-', '–': '-', '⋅': r'\cdot ', '∙': r'\cdot ', '×': r'\times ', '÷': r'\div ',
    '±': r'\pm ', '∓': r'\mp ',
    '≤': r'\le ', '≥': r'\ge ', '≠': r'\ne ', '≈': r'\approx ', '≡': r'\equiv ', '∝': r'\propto ',
    '≪': r'\ll ', '≫': r'\gg ',
    '∈': r'\in ', '∉': r'\notin ', '⊂': r'\subset ', '⊃': r'\supset ', '⊆': r'\subseteq ', '⊇': r'\supseteq ',
    '∪': r'\cup ', '∩': r'\cap ', '∅': r'\emptyset ', '∀': r'\forall ', '∃': r'\exists ',
    '→': r'\to ', '←': r'\leftarrow ', '↔': r'\leftrightarrow ',
    '⇒': r'\Rightarrow ', '⇐': r'\Leftarrow ', '⇔': r'\Leftrightarrow ', '↦': r'\mapsto ',
    '⋯': r'\cdots ', '…': r'\dots ', '⋮': r'\vdots ', '⋱': r'\ddots ',
    '⟨': r'\langle ', '⟩': r'\rangle ',
    '⁰': '^{0}', '¹': '^{1}', '²': '^{2}', '³': '^{3}', '⁴': '^{4}',
    '⁵': '^{5}', '⁶': '^{6}', '⁷': '^{7}', '⁸': '^{8}', '⁹': '^{9}',
    '₀': '_{0}', '₁': '_{1}', '₂': '_{2}', '₃': '_{3}', '₄': '_{4}',
    '₅': '_{5}', '₆': '_{6}', '₇': '_{7}', '₈': '_{8}', '₉': '_{9}',
}


def is_math_char_or_font(c_dict: dict) -> bool:
    ch = c_dict["c"]
    if not ch.strip() or ch == '•':
        return False
    font = c_dict.get("font", "").lower()
    if any(k in font for k in ("math", "cmmi", "cmsy", "cmex", "symbol", "stix", "mt-extra")):
        return True
    if ch in MATH_CHAR_MAP or ch in "=+−±×÷∑∏∫√∂∇≤≥≠≈≡→←↔∞⏟":
        return True
    cp = ord(ch)
    return (0x1D400 <= cp <= 0x1D7FF) or (0x2200 <= cp <= 0x22FF) or (0x0300 <= cp <= 0x036F)


def map_char_to_tex(ch: str) -> str:
    if ch in MATH_CHAR_MAP:
        return MATH_CHAR_MAP[ch]
    cp = ord(ch)
    if 0x1D400 <= cp <= 0x1D7FF:
        norm = unicodedata.normalize('NFKD', ch)
        return MATH_CHAR_MAP.get(norm, norm)
    return ch


def has_corrupted_glyphs(text: str) -> bool:
    """Metin katmanında bozuk karakter (CID/PUA/replacement char) olup olmadığını tespit eder."""
    if not text or not text.strip():
        return True
    for c in text:
        cp = ord(c)
        if c == '\ufffd' or (0xE000 <= cp <= 0xF8FF) or (0x0000 <= cp < 0x0009):
            return True
    if '(cid:' in text.lower():
        return True
    return False


# ---------------------------------------------------------------------------
# 2. Görsel Matematik OCR Motorları (RapidLaTeXOCR / Pix2Text / Mathpix)
# ---------------------------------------------------------------------------

_latex_ocr_engine = None
_latex_ocr_initialized = False


def get_visual_latex_ocr_engine():
    """Görselden LaTeX üreten yerel OCR motorunu (RapidLaTeXOCR veya Pix2Text) tembel (lazy) yükler."""
    global _latex_ocr_engine, _latex_ocr_initialized
    if _latex_ocr_initialized:
        return _latex_ocr_engine
    _latex_ocr_initialized = True

    try:
        from rapid_latex_ocr import LaTeXOCR
        _latex_ocr_engine = ("rapid_latex_ocr", LaTeXOCR())
        return _latex_ocr_engine
    except Exception:
        pass

    try:
        from pix2text import Pix2Text
        _latex_ocr_engine = ("pix2text", Pix2Text.from_config())
        return _latex_ocr_engine
    except Exception:
        pass

    return None


def ocr_formula_image_to_latex(png_bytes: bytes) -> str:
    """Kırpılan formül görselini (PNG bytes) OCR motoruna göndererek standart LaTeX kodu üretir."""
    if not png_bytes:
        return None

    app_id = os.environ.get("MATHPIX_APP_ID")
    app_key = os.environ.get("MATHPIX_APP_KEY")
    if app_id and app_key:
        try:
            import base64
            import json
            import urllib.request
            b64_img = base64.b64encode(png_bytes).decode("ascii")
            payload = json.dumps({
                "src": f"data:image/png;base64,{b64_img}",
                "formats": ["latex_simplified", "text"],
                "data_options": {"include_latex": True}
            }).encode("utf-8")
            req = urllib.request.Request(
                "https://api.mathpix.com/v3/text",
                data=payload,
                headers={
                    "app_id": app_id,
                    "app_key": app_key,
                    "Content-Type": "application/json"
                },
                method="POST"
            )
            with urllib.request.urlopen(req, timeout=10) as resp:
                data = json.loads(resp.read().decode("utf-8"))
                latex = data.get("latex_simplified") or data.get("text")
                if latex:
                    latex = latex.strip().strip("$").strip()
                    if latex:
                        return latex
        except Exception:
            pass

    engine_info = get_visual_latex_ocr_engine()
    if engine_info is None:
        return None

    engine_type, engine = engine_info
    try:
        if engine_type == "rapid_latex_ocr":
            res, _ = engine(png_bytes)
            if res and isinstance(res, str) and res.strip():
                return res.strip()
        elif engine_type == "pix2text":
            with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as tmp:
                tmp.write(png_bytes)
                tmp_path = tmp.name
            try:
                res = engine.recognize_formula(tmp_path)
                if res and isinstance(res, str) and res.strip():
                    return res.strip()
            finally:
                if os.path.exists(tmp_path):
                    os.unlink(tmp_path)
    except Exception:
        pass

    return None


# ---------------------------------------------------------------------------
# 3. Karakter ve Koordinat Tabanlı Hassas LaTeX Rekonstrüksiyonu (rawdict)
# ---------------------------------------------------------------------------

def chars_to_latex(chars: list) -> str:
    """Karakter listesini punto boyutu, dikey konum (alt/üst indis) ve birleşik aksanlara (ddot, dot) göre LaTeX'e çevirir."""
    if not chars:
        return ""
    non_comb = [c for c in chars if ord(c["c"]) not in (0x0307, 0x0308, 0x0304, 0x0302, 0x0306)]
    combs = [c for c in chars if ord(c["c"]) in (0x0307, 0x0308, 0x0304, 0x0302)]
    non_comb.sort(key=lambda c: c["x0"])

    sizes = [c["size"] for c in non_comb if c["c"].strip() and c["c"] not in ('∑', '⏟')]
    main_size = max(sizes) if sizes else 12.0

    # Birleşik aksanları (\u0308 -> \ddot, \u0307 -> \dot) en yakın baz karaktere bağla
    accents = {}
    for cb in combs:
        best_i = None
        best_dist = 999.0
        for i, nc in enumerate(non_comb):
            if nc["c"].strip() and (nc["c"].isalpha() or nc["c"] in MATH_CHAR_MAP):
                size_penalty = 0.0 if abs(nc["size"] - cb["size"]) < 1.5 else 6.0
                dist = abs(nc["xc"] - cb["xc"]) + size_penalty
                if dist < best_dist and dist < 18.0:
                    best_dist = dist
                    best_i = i
        if best_i is not None:
            accents[best_i] = ord(cb["c"])

    main_chars = [c for c in non_comb if c["c"].strip() and c["size"] >= main_size * 0.82 and c["c"] not in ('∑', '⏟')]
    base_yc = sum(c["yc"] for c in main_chars) / len(main_chars) if main_chars else (non_comb[0]["yc"] if non_comb else 0.0)

    out = []
    cur_script = None
    script_buf = []

    def flush_script():
        nonlocal cur_script, script_buf
        if cur_script and script_buf:
            s_txt = "".join(script_buf).strip()
            if s_txt:
                out.append(f"{cur_script}{{{s_txt}}}")
        cur_script = None
        script_buf = []

    for i, c in enumerate(non_comb):
        ch = c["c"]
        if not ch.strip():
            if cur_script is None:
                out.append(" ")
            continue

        tex = map_char_to_tex(ch)
        if i in accents:
            ac = accents[i]
            t_clean = tex.strip()
            if ac == 0x0308:
                tex = f"\\ddot{{{t_clean}}} "
            elif ac == 0x0307:
                tex = f"\\dot{{{t_clean}}} "
            elif ac == 0x0304:
                tex = f"\\bar{{{t_clean}}} "
            elif ac == 0x0302:
                tex = f"\\hat{{{t_clean}}} "

        is_small = c["size"] < main_size * 0.82
        if is_small:
            stype = '^' if c["yc"] < base_yc - 1.2 else '_'
            if cur_script == stype:
                script_buf.append(tex)
            else:
                flush_script()
                cur_script = stype
                script_buf.append(tex)
        else:
            flush_script()
            out.append(tex)
            base_yc = c["yc"]

    flush_script()
    res = "".join(out)
    res = re.sub(r'[ \t]+', ' ', res).strip()
    return res


def reconstruct_row_math(chars: list, bars: list) -> str:
    """Bir satır veya denklem bloğundaki kesir çizgilerini, alt parantezleri (underbrace), toplam sembollerini ve indisleri LaTeX'e dönüştürür."""
    used = set()
    tokens = []

    # 1. Yatay kesir çizgileri (iç içe kesirler için en dar olandan başla)
    for bar in sorted(bars, key=lambda r: (r.width, r.x0)):
        bar_y = (bar.y0 + bar.y1) / 2.0
        num_idxs = [
            idx for idx, c in enumerate(chars)
            if idx not in used and (bar.x0 - 2.2 <= c["xc"] <= bar.x1 + 2.2) and (bar_y - 26.0 <= c["yc"] < bar_y - 0.5)
        ]
        den_idxs = [
            idx for idx, c in enumerate(chars)
            if idx not in used and (bar.x0 - 2.2 <= c["xc"] <= bar.x1 + 2.2) and (bar_y + 0.5 < c["yc"] <= bar_y + 26.0)
        ]
        # Pay veya paydada eşleşmemiş parantez ')' varsa dışarıda bırak
        if num_idxs:
            num_str = "".join(chars[i]["c"] for i in num_idxs)
            if num_str.endswith(")") and "(" not in num_str:
                num_idxs = [i for i in num_idxs if chars[i]["c"] != ")"]
        if num_idxs and den_idxs:
            for i in num_idxs + den_idxs:
                used.add(i)
            num_tex = chars_to_latex([chars[i] for i in num_idxs])
            den_tex = chars_to_latex([chars[i] for i in den_idxs])
            tokens.append({
                "x0": bar.x0,
                "x1": bar.x1,
                "yc": bar_y,
                "tex": f" \\frac{{{num_tex}}}{{{den_tex}}} "
            })

    # 2. Alt parantezler ('⏟' / underbrace)
    brace_chars = [(idx, c) for idx, c in enumerate(chars) if idx not in used and c["c"] == '⏟']
    for b_idx, bc in brace_chars:
        used.add(b_idx)
        lbl_idxs = [
            idx for idx, c in enumerate(chars)
            if idx not in used and c["yc"] > bc["y1"] - 1.0 and (bc["x0"] - 20.0 <= c["xc"] <= bc["x1"] + 75.0)
        ]
        if lbl_idxs:
            lx0 = min(chars[i]["x0"] for i in lbl_idxs) - 2.0
            lx1 = max(chars[i]["x1"] for i in lbl_idxs) + 2.0
        else:
            lx0, lx1 = bc["x0"] - 5.0, bc["x1"] + 55.0
        expr_idxs = [
            idx for idx, c in enumerate(chars)
            if idx not in used and c["yc"] <= bc["y1"] - 1.0 and (bc["x0"] - 4.0 <= c["xc"] <= lx1 + 2.0)
        ]
        for i in lbl_idxs + expr_idxs:
            used.add(i)
        expr_tex = chars_to_latex([chars[i] for i in expr_idxs])
        lbl_raw = "".join(chars[i]["c"] for i in sorted(lbl_idxs, key=lambda k: chars[k]["x0"]) if ord(chars[i]["c"]) != 0x0306).strip()
        lbl_raw = lbl_raw.replace("Sagdaki", "Sağdaki")
        tokens.append({
            "x0": bc["x0"],
            "x1": lx1,
            "yc": bc["yc"],
            "tex": f" \\underbrace{{{expr_tex}}}_{{\\text{{{lbl_raw}}}}} "
        })

    # 3. Toplam sembolleri ('∑') ve altındaki indisler
    for idx, c in enumerate(chars):
        if idx in used:
            continue
        if c["c"] == '∑':
            used.add(idx)
            sub_idxs = [
                k for k, sc in enumerate(chars)
                if k not in used and (c["x0"] - 6.0 <= sc["xc"] <= c["x1"] + 6.0) and (sc["yc"] > c["y1"] - 6.0)
            ]
            for k in sub_idxs:
                used.add(k)
            if sub_idxs:
                sub_tex = chars_to_latex([chars[k] for k in sub_idxs])
                tokens.append({"x0": c["x0"], "x1": c["x1"], "yc": c["yc"], "tex": f" \\sum_{{{sub_tex}}} "})
            else:
                tokens.append({"x0": c["x0"], "x1": c["x1"], "yc": c["yc"], "tex": r" \sum "})

    rem_chars = [chars[i] for i in range(len(chars)) if i not in used]
    if not tokens:
        tex = chars_to_latex(rem_chars)
    else:
        sorted_tokens = sorted(tokens, key=lambda t: t["x0"])
        token_xs = [t["x0"] for t in sorted_tokens]
        rem_chars.sort(key=lambda c: c["x0"])
        buckets = [[] for _ in range(len(sorted_tokens) + 1)]
        for rc in rem_chars:
            pos = 0
            for tx in token_xs:
                if rc["xc"] > tx:
                    pos += 1
                else:
                    break
            buckets[pos].append(rc)

        parts = []
        for i in range(len(sorted_tokens)):
            if buckets[i]:
                parts.append(chars_to_latex(buckets[i]))
            parts.append(sorted_tokens[i]["tex"])
        if buckets[-1]:
            parts.append(chars_to_latex(buckets[-1]))

        tex = re.sub(r'[ \t]+', ' ', " ".join(p for p in parts if p)).strip()

    # Düz metin olarak yazılmış 'u_i' veya 'x^2' kalıpları varsa normalize et
    tex = re.sub(r'\b([uwxymkF])_?\{([ij][+\-][0-9]+)\}', r'\1_{\2}', tex)
    return tex


def reconstruct_prose_row_with_inline_math(chars: list, bars: list) -> str:
    """Metin satırındaki gömülü matematik fontlu sembolleri ve satır içi kesirleri $...$ içine alır."""
    chars_sorted = sorted(chars, key=lambda c: c["x0"])

    flags = []
    for c in chars_sorted:
        in_bar = any((b.x0 - 3.0 <= c["xc"] <= b.x1 + 3.0) and ((b.y0 + b.y1) / 2.0 - 24.0 <= c["yc"] <= (b.y0 + b.y1) / 2.0 + 24.0) for b in bars)
        flags.append(in_bar or is_math_char_or_font(c))

    n = len(chars_sorted)
    for idx in range(n):
        if not flags[idx]:
            ch = chars_sorted[idx]["c"]
            if ch in " (),+-=/0123456789⋅.":
                l_idx = idx - 1
                while l_idx >= 0 and chars_sorted[l_idx]["c"] == " ":
                    l_idx -= 1
                r_idx = idx + 1
                while r_idx < n and chars_sorted[r_idx]["c"] == " ":
                    r_idx += 1
                if l_idx >= 0 and r_idx < n and flags[l_idx] and flags[r_idx]:
                    if chars_sorted[r_idx]["x0"] - chars_sorted[l_idx]["x1"] < 28.0:
                        flags[idx] = True
                elif l_idx >= 0 and flags[l_idx] and ch in "0123456789)" and (chars_sorted[idx]["x0"] - chars_sorted[l_idx]["x1"] < 8.0):
                    flags[idx] = True
                elif r_idx < n and flags[r_idx] and ch in "(" and (chars_sorted[r_idx]["x0"] - chars_sorted[idx]["x1"] < 8.0):
                    flags[idx] = True

    runs = []
    for c, f in zip(chars_sorted, flags):
        if not runs or runs[-1][0] != f:
            runs.append([f, [c]])
        else:
            runs[-1][1].append(c)

    out_parts = []
    for is_m, r_chars in runs:
        if not is_m:
            txt = "".join(c["c"] for c in r_chars if ord(c["c"]) != 0x0306)
            out_parts.append(txt)
        else:
            lead_sp = ""
            trail_sp = ""
            while r_chars and not r_chars[0]["c"].strip():
                lead_sp += r_chars.pop(0)["c"]
            while r_chars and not r_chars[-1]["c"].strip():
                trail_sp = r_chars.pop()["c"] + trail_sp
            if not r_chars:
                out_parts.append(lead_sp + trail_sp)
                continue
            rx0 = min(c["x0"] for c in r_chars)
            rx1 = max(c["x1"] for c in r_chars)
            r_bars = [b for b in bars if b.x0 >= rx0 - 6.0 and b.x1 <= rx1 + 6.0]
            tex = reconstruct_row_math(r_chars, r_bars)
            if tex:
                out_parts.append(f"{lead_sp}${tex}${trail_sp}")
            else:
                out_parts.append(lead_sp + trail_sp)

    line_str = "".join(out_parts)
    line_str = re.sub(r'[ \t]+', ' ', line_str).strip()
    # Düz metin olarak yazılmış (CambriaMath olmayan) u_i = k(...) gibi ifadeler varsa onları da yakala
    if '$' not in line_str and ('_' in line_str or '^' in line_str) and '=' in line_str:
        return f"$${line_str}$$"
    return line_str


# ---------------------------------------------------------------------------
# 4. PDF Bölgeleme ve Yapılandırılmış Eleman Çıkarımı
# ---------------------------------------------------------------------------

def extract_structured_elements_from_pdf(pdf_path: str) -> list:
    """
    PDF sayfalarını karakter ve kesir çizgisi düzeyinde (rawdict + drawings) ayrıştırarak
    başlık, paragraf (satır içi $...$ denklemlerle) ve blok denklem ($$...$$) listesi döner.
    """
    doc = fitz.open(pdf_path)
    plumber_doc = None
    if pdfplumber is not None:
        try:
            plumber_doc = pdfplumber.open(pdf_path)
        except Exception:
            plumber_doc = None

    pages_elements = []

    try:
        for p_idx, page in enumerate(doc):
            page_rect = page.rect
            raw = page.get_text("rawdict")

            # Tam sayfa arka plan dikdörtgenlerini ve sayfa genişliğindeki ayırıcı çizgileri filtrele;
            # yalnızca yatay kesir çizgilerini (4pt..sayfa*0.55 genişlik, <=6pt yükseklik) tut.
            bars = []
            for d in page.get_drawings():
                r = d.get("rect")
                if r and 4.0 <= r.width <= page_rect.width * 0.55 and r.height <= 6.0:
                    bars.append(r)

            if plumber_doc is not None and p_idx < len(plumber_doc.pages):
                try:
                    p_page = plumber_doc.pages[p_idx]
                    for edge in p_page.edges:
                        if edge.get("orientation") == "h":
                            x0 = float(edge.get("x0", 0))
                            x1 = float(edge.get("x1", 0))
                            top = float(edge.get("top", 0))
                            bottom = float(edge.get("bottom", top + 1))
                            w = x1 - x0
                            h = max(1.0, bottom - top)
                            if 4.0 <= w <= page_rect.width * 0.55 and h <= 6.0:
                                candidate = fitz.Rect(x0, top, x1, max(top + 1.0, bottom))
                                if not any( abs(b.x0 - candidate.x0) < 3.0 and abs(b.y0 - candidate.y0) < 3.0 for b in bars ):
                                    bars.append(candidate)
                except Exception:
                    pass

            raw_lines = []
            for b in raw.get("blocks", []):
                if b.get("type") != 0:
                    continue
                for l in b.get("lines", []):
                    chars = []
                    for s in l.get("spans", []):
                        font = s.get("font", "")
                        size = float(s.get("size", 12.0))
                        flags = int(s.get("flags", 0))
                        for c in s.get("chars", []):
                            ch = c.get("c", "")
                            if ch:
                                cb = c["bbox"]
                                chars.append({
                                    "c": ch,
                                    "x0": cb[0], "y0": cb[1], "x1": cb[2], "y1": cb[3],
                                    "xc": (cb[0] + cb[2]) / 2.0,
                                    "yc": (cb[1] + cb[3]) / 2.0,
                                    "size": size,
                                    "font": font,
                                    "flags": flags,
                                })
                    if chars and "".join(c["c"] for c in chars).strip():
                        main_cs = [c for c in chars if c["c"].strip() and c["size"] >= 10.0 and c["c"] not in ('∑', '⏟')]
                        yc = sum(c["yc"] for c in main_cs) / len(main_cs) if main_cs else sum(c["yc"] for c in chars) / len(chars)
                        lx0 = min(c["x0"] for c in chars)
                        lx1 = max(c["x1"] for c in chars)
                        raw_lines.append({
                            "x0": lx0,
                            "y0": min(c["y0"] for c in chars),
                            "x1": lx1,
                            "y1": max(c["y1"] for c in chars),
                            "xc": (lx0 + lx1) / 2.0,
                            "yc": yc,
                            "anchor_y": yc,
                            "chars": chars
                        })

            # Adım 1: Kesir çizgilerinin pay/payda satırlarını kesir çizgisinin Y merkezine (bar_y) sabitle
            for rl in raw_lines:
                for bar in bars:
                    bar_y = (bar.y0 + bar.y1) / 2.0
                    ov_x = min(rl["x1"], bar.x1 + 3.0) - max(rl["x0"], bar.x0 - 3.0)
                    if (bar.x0 - 4.0 <= rl["xc"] <= bar.x1 + 4.0 or ov_x >= 4.0) and abs(rl["yc"] - bar_y) <= 18.0:
                        rl["anchor_y"] = bar_y
                        break

            # Adım 2: Toplam sembolü ('∑') alt indislerini ve alt parantez ('⏟') açıklamalarını ana denkleme sabitle
            sum_items = [(rl, c) for rl in raw_lines for c in rl["chars"] if c["c"] == '∑']
            brace_items = [(rl, c) for rl in raw_lines for c in rl["chars"] if c["c"] == '⏟']

            for rl in raw_lines:
                rl_txt = "".join(c["c"] for c in rl["chars"]).strip()
                if len(rl_txt) <= 6:
                    for parent_rl, sc in sum_items:
                        if abs(rl["xc"] - sc["xc"]) <= 12.0 and (0.0 <= rl["yc"] - sc["yc"] <= 28.0 or -4.0 <= rl["y0"] - sc["y1"] <= 12.0):
                            rl["anchor_y"] = parent_rl["anchor_y"]
                            break
                for parent_rl, bc in brace_items:
                    if '⏟' in rl_txt or ((bc["x0"] - 20.0 <= rl["xc"] <= bc["x1"] + 75.0) and -2.0 <= rl["yc"] - bc["yc"] <= 18.0):
                        above_lines = [
                            other for other in raw_lines
                            if other is not rl and '⏟' not in "".join(c["c"] for c in other["chars"])
                            and -3.0 <= bc["yc"] - other["yc"] <= 18.0
                            and min(other["x1"], bc["x1"] + 60.0) >= max(other["x0"], bc["x0"] - 10.0)
                        ]
                        if above_lines:
                            rl["anchor_y"] = above_lines[0]["anchor_y"]
                            break

            raw_lines.sort(key=lambda r: (r["anchor_y"], r["x0"]))

            # Gercek cizgili/ızgaralı tablolar (PyMuPDF) — denklem hattinda tablo korumasi.
            table_items = []
            table_rects = []
            try:
                for table in page.find_tables():
                    rows_raw = table.extract()
                    if not rows_raw or len(rows_raw) < 2:
                        continue
                    cols = max(len(row) for row in rows_raw)
                    if cols < 2:
                        continue
                    filled = sum(1 for row in rows_raw for cell in row if cell and str(cell).strip())
                    if filled < 4:
                        continue
                    bbox = fitz.Rect(table.bbox)
                    table_rects.append(bbox)
                    table_items.append({
                        "type": "table",
                        "y0": bbox.y0,
                        "y1": bbox.y1,
                        "x0": bbox.x0,
                        # Hucre ici satir sonlari markdown pipe tablosunu bozar: tek satira indir.
                        "rows": [[" ".join(str(cell or "").split()) for cell in row] for row in rows_raw],
                    })
            except Exception as err:
                if table_items == []:
                    print("[WARN] tablo: page.find_tables basarisiz (%s: %s)" % (type(err).__name__, err))

            rows = []
            for rl in raw_lines:
                placed = False
                for row in rows:
                    if abs(rl["anchor_y"] - row["anchor_y"]) <= 6.5:
                        row["lines"].append(rl)
                        row["x0"] = min(row["x0"], rl["x0"])
                        row["y0"] = min(row["y0"], rl["y0"])
                        row["x1"] = max(row["x1"], rl["x1"])
                        row["y1"] = max(row["y1"], rl["y1"])
                        placed = True
                        break
                if not placed:
                    rows.append({
                        "x0": rl["x0"], "y0": rl["y0"], "x1": rl["x1"], "y1": rl["y1"],
                        "anchor_y": rl["anchor_y"], "lines": [rl]
                    })

            page_items = []
            for r in rows:
                r_chars = [c for ln in r["lines"] for c in ln["chars"]]
                non_space = [c for c in r_chars if c["c"].strip()]
                if not non_space:
                    continue

                raw_str = "".join(c["c"] for c in non_space)
                # Tablo hucresindeki duz metin tabloya birakilir (ciftleme yok); denklem iceren
                # satirlar normal akista kalir ki OMML sayisi dusmesin.
                in_table = any(
                    rect.contains(fitz.Point((r["x0"] + r["x1"]) / 2.0, r["anchor_y"])) for rect in table_rects
                )
                if in_table and not any(is_math_char_or_font(c) for c in non_space):
                    continue
                brace_ys = [c["y1"] for c in non_space if c["c"] == '⏟']
                core_chars = [c for c in non_space if not (brace_ys and c["yc"] > min(brace_ys) - 1.0)]
                math_cnt = sum(1 for c in core_chars if is_math_char_or_font(c))
                ratio = math_cnt / max(1, len(core_chars))
                r_bars = [b for b in bars if abs((b.y0 + b.y1) / 2.0 - r["anchor_y"]) <= 12.0]

                # Düz metin olarak yazılmış formül satırı kontrolü (ör. m u_i = k(u_{i+1} - 2u_i + u_{i-1}))
                is_ascii_eq = (r["x0"] > 80.0 and '=' in raw_str and ('_' in raw_str or '^' in raw_str))
                is_eq = is_ascii_eq or (r["x0"] > 80.0 and ratio >= 0.45) or (ratio >= 0.82 and any(c["c"] in "=≈±−+" for c in core_chars))

                if is_eq:
                    if has_corrupted_glyphs(raw_str):
                        fb = fitz.Rect(max(0, r["x0"] - 6), max(0, r["y0"] - 6), min(page_rect.width, r["x1"] + 6), min(page_rect.height, r["y1"] + 6))
                        try:
                            pix = page.get_pixmap(clip=fb, dpi=300)
                            latex_str = ocr_formula_image_to_latex(pix.tobytes("png"))
                        except Exception:
                            latex_str = None
                        if not latex_str:
                            latex_str = reconstruct_row_math(r_chars, r_bars)
                    else:
                        latex_str = reconstruct_row_math(r_chars, r_bars)
                    page_items.append({
                        "type": "formula",
                        "y0": r["y0"],
                        "y1": r["y1"],
                        "x0": r["x0"],
                        "latex": latex_str
                    })
                else:
                    max_sz = max(c["size"] for c in non_space)
                    prose_chars = [c for c in non_space if not is_math_char_or_font(c) and c["c"].isalpha()]
                    is_bold = bool(prose_chars) and all("bold" in c.get("font", "").lower() or (c.get("flags", 0) & 16) != 0 for c in prose_chars)
                    line_md = reconstruct_prose_row_with_inline_math(r_chars, r_bars)
                    page_items.append({
                        "type": "text",
                        "y0": r["y0"],
                        "y1": r["y1"],
                        "x0": r["x0"],
                        "size": max_sz,
                        "bold": is_bold,
                        "text": line_md
                    })

            pages_elements.append((p_idx, sorted(page_items + table_items, key=lambda item: item["y0"])))
    finally:
        if plumber_doc is not None:
            try:
                plumber_doc.close()
            except Exception:
                pass
        doc.close()

    return pages_elements


# ---------------------------------------------------------------------------
# 5. Ara Format Olarak Yapılandırılmış Markdown / LaTeX (.md) Üretimi
# ---------------------------------------------------------------------------

def build_markdown_from_elements(pages_elements: list) -> str:
    """
    Ayrıştırılan sayfa elemanlarını başlıklar (#, ##), birleştirilmiş akıcı paragraflar ($...$)
    ve blok denklemler ($$...$$) halinde temiz bir Markdown (.md) metnine dönüştürür.
    """
    md_blocks = []
    in_references = False

    for p_idx, items in pages_elements:
        para_buf = []
        prev_y1 = None

        def flush_para():
            nonlocal para_buf
            if para_buf:
                md_blocks.append(" ".join(para_buf))
                para_buf = []

        for item in items:
            if item["type"] == "table":
                flush_para()
                rows = item.get("rows") or []
                if len(rows) >= 2:
                    lines = []
                    header = [cell.replace("|", "\\|") for cell in rows[0]]
                    lines.append("| " + " | ".join(header) + " |")
                    lines.append("|" + "|".join(["---"] * len(header)) + "|")
                    for row in rows[1:]:
                        cells = [cell.replace("|", "\\|") for cell in row][: len(header)]
                        cells += [""] * (len(header) - len(cells))
                        lines.append("| " + " | ".join(cells) + " |")
                    # Pipe tablosu tek blok olmali: satirlar arasina bos satir girerse
                    # pandoc tabloyu tanimaz (duz metin olur).
                    md_blocks.append("\n".join(lines))
                prev_y1 = item["y1"]
                continue

            if item["type"] == "formula":
                flush_para()
                latex = item.get("latex", "").strip()
                if latex:
                    md_blocks.append(f"$${latex}$$")
                prev_y1 = item["y1"]
                continue

            txt = item.get("text", "").strip()
            if not txt:
                continue

            sz = item.get("size", 12.0)
            is_bold = item.get("bold", False)
            y0 = item["y0"]
            y1 = item["y1"]

            if txt.lower() in ("kaynakça", "references"):
                flush_para()
                in_references = True
                md_blocks.append(f"## {txt}")
                prev_y1 = y1
                continue

            # Ana başlık
            if sz >= 15.5:
                flush_para()
                md_blocks.append(f"# {txt}")
                prev_y1 = y1
                continue

            # Kaynakça içindeki maddeler (1. Brillouin... vb.)
            if in_references:
                is_new_ref = bool(re.match(r'^[0-9]+\.\s+', txt))
                gap = (y0 - prev_y1) if prev_y1 is not None else 999.0
                if is_new_ref or gap > 8.5:
                    flush_para()
                para_buf.append(txt)
                prev_y1 = y1
                continue

            # Bölüm başlığı (1. Tek Boyutta..., 2. Euler-Bernoulli...)
            if is_bold and re.match(r'^[0-9]+\.', txt):
                flush_para()
                md_blocks.append(f"## {txt}")
                prev_y1 = y1
                continue

            if is_bold:
                flush_para()
                md_blocks.append(f"**{txt}**")
                prev_y1 = y1
                continue

            # Madde işareti veya numaralı satır
            is_bullet = txt.startswith("•") or bool(re.match(r'^[0-9]+\.\s+', txt))
            prev_was_bullet = bool(para_buf) and (para_buf[0].startswith("•") or bool(re.match(r'^[0-9]+\.\s+', para_buf[0])))
            prev_ended_colon = bool(para_buf) and para_buf[-1].endswith(":")
            gap = (y0 - prev_y1) if prev_y1 is not None else 999.0

            if is_bullet or prev_ended_colon or gap > 6.5 or (prev_was_bullet and gap > 4.5):
                flush_para()
                para_buf.append(txt)
            else:
                para_buf.append(txt)

            prev_y1 = y1

        flush_para()

    return "\n\n".join(md_blocks) + "\n"


# ---------------------------------------------------------------------------
# 6. Pandoc (pypandoc / CLI) ve Yerel OMML ile Word (.docx) Üretimi
# ---------------------------------------------------------------------------

def _resolve_pandoc_binary(custom_pandoc_path: str = None) -> str:
    if custom_pandoc_path and os.path.exists(custom_pandoc_path):
        return custom_pandoc_path

    candidates = []
    local_app = os.environ.get("LOCALAPPDATA", "")
    prog_files = os.environ.get("ProgramFiles", "")
    prog_x86 = os.environ.get("ProgramFiles(x86)", "")

    if prog_files:
        candidates.append(os.path.join(prog_files, "Pandoc", "pandoc.exe"))
    if prog_x86:
        candidates.append(os.path.join(prog_x86, "Pandoc", "pandoc.exe"))
    if local_app:
        candidates.append(os.path.join(local_app, "LDConverter", "tools", "pandoc.exe"))
        candidates.append(os.path.join(local_app, "LD Converter", "tools", "pandoc.exe"))
        candidates.append(os.path.join(local_app, "Pandoc", "pandoc.exe"))
        candidates.append(os.path.join(local_app, "Programs", "Pandoc", "pandoc.exe"))
        candidates.append(os.path.join(local_app, "Microsoft", "WinGet", "Links", "pandoc.exe"))

    for c in candidates:
        if os.path.exists(c):
            return c

    which_p = shutil.which("pandoc")
    if which_p:
        return which_p

    return None


def convert_markdown_to_docx_via_pandoc(md_text: str, output_docx: str, custom_pandoc_path: str = None) -> bool:
    """
    Ara format olarak üretilen Markdown + LaTeX ($...$ ve $$...$$) içeriğini
    Pandoc (veya pypandoc) aracılığıyla doğrudan Word Native OMML (<m:oMath>) nesnelerine dönüştürür.
    """
    pandoc_bin = _resolve_pandoc_binary(custom_pandoc_path)
    input_format = "markdown+tex_math_dollars+tex_math_single_backslash+raw_tex"
    extra_args = ["--standalone"]

    if pypandoc is not None:
        try:
            if pandoc_bin and not os.environ.get("PYPANDOC_PANDOC"):
                os.environ["PYPANDOC_PANDOC"] = pandoc_bin
            pypandoc.convert_text(
                md_text,
                to="docx",
                format=input_format,
                outputfile=output_docx,
                extra_args=extra_args
            )
            if os.path.exists(output_docx) and os.path.getsize(output_docx) > 500:
                return True
        except Exception:
            pass

    if pandoc_bin and os.path.exists(pandoc_bin):
        tmp_md = None
        try:
            with tempfile.NamedTemporaryFile("w", suffix=".md", encoding="utf-8", delete=False) as f:
                f.write(md_text)
                tmp_md = f.name

            cmd = [
                pandoc_bin,
                tmp_md,
                "-f", input_format,
                "-t", "docx",
                "--standalone",
                "-o", output_docx
            ]
            res = subprocess.run(
                cmd,
                capture_output=True,
                text=True,
                timeout=120,
                creationflags=(0x08000000 if os.name == "nt" else 0),
            )
            if res.returncode == 0 and os.path.exists(output_docx) and os.path.getsize(output_docx) > 500:
                return True
        except Exception:
            pass
        finally:
            if tmp_md and os.path.exists(tmp_md):
                try:
                    os.unlink(tmp_md)
                except Exception:
                    pass

    return False


_xslt_transform = None


def _get_mml2omml_transform():
    global _xslt_transform
    if _xslt_transform is not None:
        return _xslt_transform
    xsl_path = get_resource_path('MML2OMML.XSL')
    if os.path.exists(xsl_path):
        xsl_doc = etree.parse(xsl_path)
        _xslt_transform = etree.XSLT(xsl_doc)
    return _xslt_transform


def latex_to_omml_element(latex_str: str):
    """Pandoc bulunmadığında latex2mathml + MML2OMML.XSL ile doğrudan yerel <m:oMath> XML ağacı üretir."""
    transform = _get_mml2omml_transform()
    if transform is None:
        return None
    mathml_str = latex2mathml.converter.convert(latex_str)
    mathml_xml = etree.fromstring(mathml_str.encode('utf-8'))
    omml_tree = transform(mathml_xml)
    return parse_xml(etree.tostring(omml_tree))


def _append_text_with_inline_omml(paragraph, text_with_dollars: str):
    parts = re.split(r'(\$[^\$]+\$)', text_with_dollars)
    for part in parts:
        if not part:
            continue
        if part.startswith('$') and part.endswith('$') and len(part) > 2:
            latex_code = part[1:-1].strip()
            try:
                omml_el = latex_to_omml_element(latex_code)
                if omml_el is not None:
                    paragraph._p.append(omml_el)
                    continue
            except Exception:
                pass
            r = paragraph.add_run(latex_code)
            r.font.italic = True
        else:
            paragraph.add_run(part)


def convert_markdown_via_native_omml_builder(md_text: str, output_docx: str):
    """Pandoc kurulu olmadığında Markdown metnini yerel OMML (<m:oMath>) ile .docx'e çevirir."""
    word_doc = Document()
    style = word_doc.styles['Normal']
    style.font.name = 'Segoe UI'
    style.font.size = Pt(11)

    for section in word_doc.sections:
        section.top_margin = Inches(0.8)
        section.bottom_margin = Inches(0.8)
        section.left_margin = Inches(0.85)
        section.right_margin = Inches(0.85)

    blocks = [b.strip() for b in md_text.split("\n\n") if b.strip()]
    for b in blocks:
        if b.startswith("$$") and b.endswith("$$") and len(b) > 4:
            latex_code = b[2:-2].strip()
            p = word_doc.add_paragraph()
            p.alignment = WD_ALIGN_PARAGRAPH.CENTER
            p.paragraph_format.space_before = Pt(6)
            p.paragraph_format.space_after = Pt(6)
            try:
                omml_el = latex_to_omml_element(latex_code)
                if omml_el is not None:
                    oMathPara = parse_xml(f'<m:oMathPara {nsdecls("m")}></m:oMathPara>')
                    oMathPara.append(omml_el)
                    p._p.append(oMathPara)
                    continue
            except Exception:
                pass
            r = p.add_run(latex_code)
            r.font.italic = True
        elif b.startswith("# "):
            p = word_doc.add_paragraph()
            r = p.add_run(b[2:].strip())
            r.bold = True
            r.font.size = Pt(16)
        elif b.startswith("## "):
            p = word_doc.add_paragraph()
            r = p.add_run(b[3:].strip())
            r.bold = True
            r.font.size = Pt(13)
        elif b.startswith("**") and b.endswith("**") and len(b) > 4:
            p = word_doc.add_paragraph()
            r = p.add_run(b[2:-2].strip())
            r.bold = True
        else:
            p = word_doc.add_paragraph()
            p.paragraph_format.space_after = Pt(4)
            _append_text_with_inline_omml(p, b)

    word_doc.save(output_docx)


# ---------------------------------------------------------------------------
# 7. Ana Boru Hattı (Pipeline Entrypoint)
# ---------------------------------------------------------------------------

def convert_pdf_with_math_pipeline(pdf_path: str, output_path: str, custom_pandoc_path: str = None):
    """
    Uçtan uca PDF Matematik Dönüşüm Boru Hattı:
      1. PDF Bölgeleme, rawdict Karakter/Geometri Analizi ve Görsel Matematik OCR -> LaTeX
      2. Ara Format: Yapılandırılmış Markdown / LaTeX (.md)
      3. Çıkış:
         - Hedef .md ise doğrudan Markdown/LaTeX olarak kaydeder.
         - Hedef .docx ise Pandoc (pypandoc / pandoc CLI) ile yerel Word OMML (<m:oMath>) üretir;
           Pandoc bulunamazsa dahili XSLT (MML2OMML.XSL) OMML üreticisine düşer.
    """
    pages_elements = extract_structured_elements_from_pdf(pdf_path)
    md_text = build_markdown_from_elements(pages_elements)

    if output_path.lower().endswith(".md"):
        with open(output_path, "w", encoding="utf-8") as f:
            f.write(md_text)
        return

    if convert_markdown_to_docx_via_pandoc(md_text, output_path, custom_pandoc_path):
        return

    convert_markdown_via_native_omml_builder(md_text, output_path)



def _page_break_elements(doc):
    """Belgedeki <w:br w:type="page"/> dugumlerini sirali dondurur."""
    from docx.oxml.ns import qn

    breaks = []
    try:
        for br in doc.element.body.iter(qn("w:br")):
            if br.get(qn("w:type")) == "page":
                breaks.append(br)
    except Exception:
        return []
    return breaks


def _apply_page_ocr(pdf_path: str, output_docx: str):
    """Metin katmani olmayan (taranmis) sayfalar icin Tesseract OCR ekler.

    Tesseract yoksa uyari loglar, mizanpaj (gomulu sayfa goruntusu) korunur.
    """
    import os
    import shutil
    import subprocess
    import tempfile

    tesseract = shutil.which("tesseract")
    pages = []
    try:
        doc = fitz.open(pdf_path)
        for index, page in enumerate(doc):
            text = (page.get_text() or "").strip()
            if len(text) >= 15:
                continue
            if not page.get_images(full=True):
                continue
            pages.append((index, page.rect))
    except Exception as err:
        print("[WARN] OCR: sayfa analizi basarisiz: %s" % err)
        return

    if not pages:
        return
    if not tesseract:
        print("[WARN] OCR: %d taranmis sayfa var ama tesseract bulunamadi (sayfa goruntuleri korundu)" % len(pages))
        return

    try:
        from docx import Document as _Document

        out_doc = _Document(output_docx)
        ok = 0
        breaks = _page_break_elements(out_doc)
        pdf = fitz.open(pdf_path)
        for index, _rect in pages:
            page = pdf[index]
            pix = page.get_pixmap(dpi=300)
            tmp_dir = tempfile.mkdtemp(prefix="ld_ocr_")
            png = os.path.join(tmp_dir, "page.png")
            out_base = os.path.join(tmp_dir, "page")
            pix.save(png)
            try:
                subprocess.run(
                    [tesseract, png, out_base, "-l", "tur+eng", "--psm", "3"],
                    check=True,
                    stdout=subprocess.DEVNULL,
                    stderr=subprocess.DEVNULL,
                )
                with open(out_base + ".txt", encoding="utf-8", errors="ignore") as fh:
                    text = fh.read().strip()
            except Exception:
                text = ""
            finally:
                shutil.rmtree(tmp_dir, ignore_errors=True)
            if not text:
                continue
            inserted = [
                out_doc.add_paragraph(line.strip())
                for line in text.splitlines()
                if line.strip()
            ]
            if not inserted:
                continue
            if index < len(breaks):
                # i numarali sayfanin metni, o sayfayi bitiren kirilmanin hemen oncesine girer
                for paragraph in inserted:
                    breaks[index].addprevious(paragraph._p)
            # son sayfa ya da hic kirilma yoksa: paragraflar belge sonunda kalir
            ok += 1
        if ok:
            out_doc.save(output_docx)
        print("[INFO] OCR: %d/%d taranmis sayfa metne cevrildi" % (ok, len(pages)))
    except Exception as err:
        print("[WARN] OCR: docx yazimi basarisiz: %s" % err)


def convert_pdf_layout_via_pdf2docx(pdf_path: str, output_docx: str, custom_pandoc_path: str = None):
    """
    PDF -> Word (.docx) tam sayfa düzeni dönüşümü (tablolar, görseller, çok sütun, başlıklar):
    Birincil motor olarak `pdf2docx` + PyMuPDF kullanır; başarısız olursa yerleşik denklem/düzen boru hattına düşer.
    """
    cv = None
    try:
        cv = Pdf2DocxConverter(pdf_path)
        cv.convert(output_docx, start=0, end=None)
    except Exception as err:
        # Sessiz yutma yok: pdf2docx neden dustugunu loglayip gercek denklem hattina geciyoruz.
        print("[WARN] pdf2docx mizanpaj basarisiz (%s: %s); denklem hattina geciliyor" % (type(err).__name__, err))
        if os.path.exists(output_docx):
            try:
                os.unlink(output_docx)
            except Exception:
                pass
        convert_pdf_with_math_pipeline(pdf_path, output_docx, custom_pandoc_path)
        return
    finally:
        if cv is not None:
            try:
                cv.close()
            except Exception:
                pass

    if not os.path.exists(output_docx) or os.path.getsize(output_docx) <= 500:
        print("[WARN] pdf2docx bos cikti (%s bayt); denklem hattina geciliyor"
              % (os.path.getsize(output_docx) if os.path.exists(output_docx) else 0))
        convert_pdf_with_math_pipeline(pdf_path, output_docx, custom_pandoc_path)
        return
    # Akilli OMML yamasi kaldirildi: pdf2docx paragraflarinin run'larini silip
    # map_char_to_tex ile tek OMML'e cevirmek normal metin+formul satirlarini bozuyordu.
    # Denklemli belgelerde gercek hat `convert_pdf_with_math_pipeline` kullanilir (--auto).
    _apply_page_ocr(pdf_path, output_docx)


def _docx_stats(path: str) -> dict:
    """DOCX icindeki denklem/tablo/paragraf sayilari (auto mod karar vermek icin)."""
    import re
    import zipfile

    try:
        with zipfile.ZipFile(path) as archive:
            xml = archive.read("word/document.xml").decode("utf-8")
    except Exception as err:
        print("[WARN] auto: docx okunamadi (%s: %s)" % (type(err).__name__, err))
        return {"oMath": 0, "tbl": 0, "p": 0}
    return {
        "oMath": xml.count("<m:oMath"),
        "tbl": xml.count("<w:tbl>"),
        "p": len(re.findall(r"<w:p[ >]", xml)),
    }


def count_math_lines(pdf_path: str) -> int:
    """Moturun kendi tespit sozlesmesiyle (is_math_char_or_font) denklem satiri sayisi."""
    try:
        total = 0
        with fitz.open(pdf_path) as doc:
            for page in doc:
                for block in page.get_text("dict").get("blocks", []):
                    if block.get("type") != 0:
                        continue
                    for line in block.get("lines", []):
                        chars = [
                            {"c": ch, "font": span.get("font", "")}
                            for span in line.get("spans", [])
                            for ch in span.get("text", "")
                        ]
                        math_chars = [c for c in chars if is_math_char_or_font(c)]
                        if len(math_chars) >= 2 and len(math_chars) / max(1, len(chars)) >= 0.06:
                            total += 1
        return total
    except Exception as err:
        print("[WARN] auto: denklem satiri sayilamadi (%s: %s)" % (type(err).__name__, err))
        return 0


# Yalniz saf matematik fontlari. "symbol" BILEREK yok: Word'den cikan ofis/CV PDF'leri
# madde imi (•) icin Symbol fontunu kullanir ve tek basina math seridini tetiklememeli.
MATH_FONT_SIGNATURES = ("cmmi", "cmsy", "cmex", "cambriemath", "stix", "latinmodern", "mtextra")
MATH_LINE_THRESHOLD = 2


def _has_unicode_math(text: str) -> bool:
    for ch in text or "":
        cp = ord(ch)
        if 0x2200 <= cp <= 0x22FF or 0x1D400 <= cp <= 0x1D7FF:
            return True
    return False


def classify_pdf(pdf_path: str) -> dict:
    """~50 ms'lik on siniflandirici: pdf2docx calistirmadan serit secimi.

    Serit C (scanned): sayfalarin cogu <15 karakter metin + tam sayfa gorsel.
    Serit A (math): matematik font imzasi veya Unicode matematik blogu + count_math_lines >= 2.
    Serit B (layout): digerleri (saf ofis/mizanpaj PDF'i).
    """
    math_fonts = 0
    scanned_pages = 0
    total = 0
    try:
        with fitz.open(pdf_path) as doc:
            total = doc.page_count
            for page in doc:
                names = {(f[3] or "").lower().replace(" ", "") for f in page.get_fonts()}
                text = page.get_text() or ""
                if any(sig in name for name in names for sig in MATH_FONT_SIGNATURES) or _has_unicode_math(text):
                    math_fonts += 1
                if len(text.strip()) < 15 and page.get_images(full=True):
                    scanned_pages += 1
    except Exception as err:
        print("[WARN] router: siniflandirma basarisiz (%s: %s)" % (type(err).__name__, err))
        return {"lane": "layout", "math_fonts": 0, "math_lines": 0, "scanned_pages": 0, "pages": 0}

    math_lines = count_math_lines(pdf_path)
    if total and scanned_pages * 2 > total:
        lane = "scanned"
    elif math_lines >= MATH_LINE_THRESHOLD:
        # Font imzasi tek basina yetmez: en az 2 denklem satiri sart.
        # Izole tek sembol (dipnot ∫) veya madde imi (Symbol) serit actirmaz.
        lane = "math"
    else:
        lane = "layout"
    print("[INFO] router: lane=%s math_fonts=%d math_lines=%d scanned_pages=%d/%d"
          % (lane, math_fonts, math_lines, scanned_pages, total))
    return {"lane": lane, "math_fonts": math_fonts, "math_lines": math_lines,
            "scanned_pages": scanned_pages, "pages": total}


def convert_pdf_auto(pdf_path: str, output_docx: str, custom_pandoc_path: str = None):
    """3 seritli yonlendirici: math -> denklem hatti, scanned -> pdf2docx+OCR, layout -> pdf2docx."""
    if os.path.exists(output_docx):
        os.unlink(output_docx)
    lane = classify_pdf(pdf_path)["lane"]
    if lane == "math":
        print("[INFO] auto: lane=math -> convert_pdf_with_math_pipeline")
        convert_pdf_with_math_pipeline(pdf_path, output_docx, custom_pandoc_path)
    else:
        print("[INFO] auto: lane=%s -> pdf2docx mizanpaj" % lane)
        convert_pdf_layout_via_pdf2docx(pdf_path, output_docx, custom_pandoc_path)
    stats = _docx_stats(output_docx)
    print("[INFO] auto: secilen yol=%s oMath=%d tbl=%d paragraf=%d"
          % (lane, stats["oMath"], stats["tbl"], stats["p"]))


def extract_pdf_pages_to_json(pdf_path: str, output_json: str):
    """PyMuPDF kullanarak tüm PDF sayfalarının okunabilir metnini JSON dizisi olarak yazar."""
    doc = fitz.open(pdf_path)
    try:
        pages = [page.get_text("text") or "" for page in doc]
    finally:
        doc.close()
    with open(output_json, "w", encoding="utf-8") as f:
        json.dump(pages, f, ensure_ascii=False)


def convert_markdown_to_docx_pipeline(md_path: str, output_path: str, custom_pandoc_path: str = None):
    """Markdown dosyasını formül korumalı Word (.docx) veya Markdown (.md) çıktısına dönüştürür."""
    with open(md_path, "r", encoding="utf-8") as f:
        md_text = f.read()

    if output_path.lower().endswith(".md"):
        with open(output_path, "w", encoding="utf-8") as f:
            f.write(md_text)
        return

    if convert_markdown_to_docx_via_pandoc(md_text, output_path, custom_pandoc_path):
        return

    convert_markdown_via_native_omml_builder(md_text, output_path)


if __name__ == '__main__':
    if len(sys.argv) < 3:
        print("Usage: cli_math_engine.py [--auto|--layout|--extract-pages] <input.pdf|input.md> <output> [custom_pandoc_path]")
        sys.exit(1)

    try:
        mode = sys.argv[1]
        if mode == "--auto":
            if len(sys.argv) < 4:
                print("Usage: cli_math_engine.py --auto <input.pdf> <output.docx> [custom_pandoc_path]")
                sys.exit(1)
            in_file = sys.argv[2]
            out_file = sys.argv[3]
            custom_pandoc = sys.argv[4] if len(sys.argv) >= 5 else None
            convert_pdf_auto(in_file, out_file, custom_pandoc)
        elif mode == "--math":
            if len(sys.argv) < 4:
                print("Usage: cli_math_engine.py --math <input.pdf> <output.docx> [custom_pandoc_path]")
                sys.exit(1)
            in_file = sys.argv[2]
            out_file = sys.argv[3]
            custom_pandoc = sys.argv[4] if len(sys.argv) >= 5 else None
            convert_pdf_with_math_pipeline(in_file, out_file, custom_pandoc)
        elif mode == "--layout":
            if len(sys.argv) < 4:
                print("Usage: cli_math_engine.py --layout <input.pdf> <output.docx> [custom_pandoc_path]")
                sys.exit(1)
            in_file = sys.argv[2]
            out_file = sys.argv[3]
            custom_pandoc = sys.argv[4] if len(sys.argv) >= 5 else None
            convert_pdf_layout_via_pdf2docx(in_file, out_file, custom_pandoc)
        elif mode == "--extract-pages":
            if len(sys.argv) < 4:
                print("Usage: cli_math_engine.py --extract-pages <input.pdf> <output.json>")
                sys.exit(1)
            extract_pdf_pages_to_json(sys.argv[2], sys.argv[3])
        else:
            in_file = sys.argv[1]
            out_file = sys.argv[2]
            custom_pandoc = sys.argv[3] if len(sys.argv) >= 4 else None
            if in_file.lower().endswith((".md", ".markdown")):
                convert_markdown_to_docx_pipeline(in_file, out_file, custom_pandoc)
            else:
                convert_pdf_with_math_pipeline(in_file, out_file, custom_pandoc)
        print("SUCCESS")
        sys.exit(0)
    except Exception as e:
        print(f"ERROR: {e}", file=sys.stderr)
        sys.exit(2)
