//! Saf Rust LaTeX -> MathML -> Word OMML (`<m:oMath>`) dönüştürücü motor.
//!
//! Microsoft'un `MML2OMML.XSL` kurallarını harici Python / XSLT / Pandoc süreci
//! başlatmadan doğrudan bellek içinde uygular.

use std::collections::HashMap;
use std::sync::OnceLock;

use roxmltree::Node;

use crate::error::{AppError, AppResult};

const UNIMATH_SYMBOLS: &str = include_str!("../../../tools/unimathsymbols.txt");

fn unimath_map() -> &'static HashMap<String, (&'static str, String)> {
    static TABLE: OnceLock<HashMap<String, (&'static str, String)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut map = HashMap::with_capacity(2048);
        for line in UNIMATH_SYMBOLS.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split('^').collect();
            let Some(hex_cp) = parts.first().map(|s| s.trim()) else {
                continue;
            };
            let Ok(cp) = u32::from_str_radix(hex_cp, 16) else {
                continue;
            };
            let Some(ch) = char::from_u32(cp) else {
                continue;
            };
            let ch_str = ch.to_string();
            let category = parts.get(5).map(|s| s.trim()).unwrap_or("");
            let tag = if category == "mathalpha" { "mi" } else { "mo" };

            for idx in [2usize, 3usize] {
                if let Some(cmd_raw) = parts.get(idx).map(|s| s.trim()) {
                    if let Some(cmd) = cmd_raw.strip_prefix('\\') {
                        if !cmd.is_empty()
                            && !cmd.contains('{')
                            && !cmd.contains(' ')
                            && !map.contains_key(cmd)
                        {
                            map.insert(cmd.to_string(), (tag, ch_str.clone()));
                        }
                    }
                }
            }
        }
        map
    })
}

const OMML_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

/// N-ary (büyük işleç) karakter listesi — MML2OMML.XSL `isNaryOper` ile birebir uyumlu.
fn is_nary_char(ch: &str) -> bool {
    matches!(
        ch.trim(),
        "∫" | "∬" | "∭" | "∮" | "∯" | "∰" | "∱" | "∲" | "∳" | "∩" | "∪" | "∏" | "∐" | "∑"
            | "⋀" | "⋁" | "⋂" | "⋃" | "⨁" | "⨂" | "⨀" | "⨄" | "⨆"
    )
}

/// Standart matematik fonksiyon isimleri (düz/dik font ile yazılır).
fn is_known_function(name: &str) -> bool {
    matches!(
        name.trim(),
        "sin" | "cos" | "tan" | "cot" | "sec" | "csc"
            | "arcsin" | "arccos" | "arctan"
            | "sinh" | "cosh" | "tanh" | "coth"
            | "log" | "ln" | "lg" | "exp"
            | "lim" | "limsup" | "liminf" | "sup" | "inf"
            | "max" | "min" | "arg" | "det" | "dim" | "gcd" | "hom" | "ker" | "Pr" | "deg"
    )
}

/// Non-combining aksan karakterlerini OMML `<m:accPr><m:chr m:val="..."/></m:accPr>`
/// birleştirici (combining) karşılıklarına dönüştürür (`MML2OMML.XSL` `ToUpperCombining`).
fn to_combining_accent(ch: &str) -> Option<&'static str> {
    match ch.trim() {
        "^" | "ˆ" | "\u{0302}" => Some("\u{0302}"),       // hat / circumflex
        "~" | "˜" | "\u{0303}" => Some("\u{0303}"),       // tilde
        "." | "˙" | "\u{0307}" => Some("\u{0307}"),       // dot
        "¨" | ".." | "\u{0308}" => Some("\u{0308}"),      // ddot / diaeresis
        "˘" | "\u{0306}" => Some("\u{0306}"),             // breve
        "ˇ" | "\u{030C}" => Some("\u{030C}"),             // check / caron
        "´" | "\u{0301}" => Some("\u{0301}"),             // acute
        "`" | "\u{0300}" => Some("\u{0300}"),             // grave
        "→" | "⟶" | "\u{20D7}" => Some("\u{20D7}"),       // vec (right arrow)
        "←" | "\u{20D6}" => Some("\u{20D6}"),             // left arrow
        "↔" | "\u{20E1}" => Some("\u{20E1}"),             // overleftrightarrow
        _ => None,
    }
}

fn is_overbar_char(ch: &str) -> bool {
    matches!(ch.trim(), "¯" | "‾" | "\u{0304}" | "\u{0305}" | "─" | "-")
}

fn is_underbar_char(ch: &str) -> bool {
    matches!(ch.trim(), "_" | "\u{0332}" | "\u{0333}" | "‾")
}

fn is_group_brace_char(ch: &str) -> bool {
    matches!(ch.trim(), "⏟" | "⏞" | "︸" | "︷" | "⎵" | "⎴")
}

/// LaTeX metnini `latex2mathml` / OMML uyumlu hale getirir.
pub fn preprocess_latex(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if ((s.starts_with("$$") && s.ends_with("$$"))
        || (s.starts_with("\\[") && s.ends_with("\\]"))
        || (s.starts_with("\\(") && s.ends_with("\\)")))
        && s.len() >= 4
    {
        s = s[2..s.len() - 2].trim().to_string();
    } else if s.starts_with('$') && s.ends_with('$') && s.len() >= 2 {
        s = s[1..s.len() - 1].trim().to_string();
    }

    // Yaygın LaTeX eşanlamlılarını normalize et
    s = s
        .replace("\\dfrac", "\\frac")
        .replace("\\tfrac", "\\frac")
        .replace("\\cfrac", "\\frac")
        .replace("\\dbinom", "\\binom")
        .replace("\\tbinom", "\\binom")
        .replace("\\implies", "\\Rightarrow")
        .replace("\\iff", "\\Leftrightarrow")
        .replace("\\gets", "\\leftarrow")
        .replace("\\leqslant", "\\le")
        .replace("\\geqslant", "\\ge")
        .replace("\\ne ", "\\neq ")
        .replace("\\,", "\\;");
    s
}

/// LaTeX formülünü doğrudan geçerli Word OMML (`<m:oMath>` veya `<m:oMathPara>`) XML'ine çevirir.
pub fn latex_to_omml(latex: &str, is_display: bool) -> AppResult<String> {
    let cleaned = preprocess_latex(latex);
    if cleaned.is_empty() {
        return Err(AppError::Engine("Boş LaTeX formülü".to_string()));
    }

    let mathml = latex_to_mathml_with_fallback(&cleaned, is_display)?;
    mathml_to_omml(&mathml, is_display)
}

/// LaTeX -> Presentation MathML dönüşümü.
/// Önce genişletilmiş LaTeX özelliklerini (`\underbrace`, `\overbrace`, `\ddot`, `\sqrt[n]`,
/// `\binom`, `\begin{pmatrix|bmatrix|...}`) güvenli şekilde destekler; `latex2mathml`
/// başarısız olursa yerleşik dayanıklı parser devreye girer.
pub fn latex_to_mathml_with_fallback(latex: &str, is_display: bool) -> AppResult<String> {
    let needs_custom_parser = contains_extended_latex(latex);
    if !needs_custom_parser {
        let style = if is_display {
            latex2mathml::DisplayStyle::Block
        } else {
            latex2mathml::DisplayStyle::Inline
        };
        if let Ok(mml) = latex2mathml::latex_to_mathml(latex, style) {
            if roxmltree::Document::parse(&mml).is_ok() {
                return Ok(mml);
            }
        }
    }

    // Genişletilmiş yapılar veya latex2mathml yedeği için kendi recursive-descent LaTeX->MathML motorumuz
    let inner = parse_latex_to_mathml_nodes(latex);
    let display_attr = if is_display { " display=\"block\"" } else { "" };
    let mml = format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"{}>{}</math>",
        display_attr, inner
    );
    if roxmltree::Document::parse(&mml).is_ok() {
        return Ok(mml);
    }

    // Son güvenlik: metni mtext içine al
    Ok(format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"{}><mtext>{}</mtext></math>",
        display_attr,
        escape_xml(latex)
    ))
}

fn contains_extended_latex(latex: &str) -> bool {
    if latex.contains('_') && latex.contains('^') {
        return true;
    }
    [
        "\\underbrace",
        "\\overbrace",
        "\\ddot",
        "\\dot",
        "\\widehat",
        "\\widetilde",
        "\\overline",
        "\\underline",
        "\\binom",
        "\\begin{",
        "\\operatorname",
        "\\overset",
        "\\underset",
        "\\sqrt[",
        "\\text{",
        "\\textbf{",
        "\\textit{",
        "\\mathrm{",
        "\\mathbf{",
    ]
    .iter()
    .any(|kw| latex.contains(kw))
}

/// MathML XML metnini Word OOXML OMML (`<m:oMath>` veya `<m:oMathPara>`) çıktısına dönüştürür.
pub fn mathml_to_omml(mathml: &str, is_display: bool) -> AppResult<String> {
    let doc = roxmltree::Document::parse(mathml)
        .map_err(|e| AppError::Engine(format!("MathML ayrıştırılamadı: {}", e)))?;

    let root = doc.root_element();
    let display_attr = attr(&root, "display").unwrap_or_default();
    let use_para = is_display || display_attr.eq_ignore_ascii_case("block");

    let children: Vec<Node> = element_children(root);
    let inner = convert_node_sequence(&children);

    let omath = format!("<m:oMath xmlns:m=\"{}\">{}</m:oMath>", OMML_NS, inner);
    if use_para {
        Ok(format!(
            "<m:oMathPara xmlns:m=\"{}\">{}</m:oMathPara>",
            OMML_NS, omath
        ))
    } else {
        Ok(omath)
    }
}

fn element_children<'a, 'input>(node: Node<'a, 'input>) -> Vec<Node<'a, 'input>> {
    node.children().filter(|c| c.is_element()).collect()
}

fn attr<'a>(node: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

fn tag_name<'a>(node: &Node<'a, '_>) -> &'a str {
    node.tag_name().name()
}

fn collect_plain_text(node: Node) -> String {
    let mut out = String::new();
    for desc in node.descendants() {
        if desc.is_text() {
            if let Some(t) = desc.text() {
                out.push_str(t);
            }
        }
    }
    out
}

/// Bir düğüm grubunu (kardeş eleman listesi) sırayla OMML'e dönüştürür.
/// N-ary operatörler, kesir/parantez ayraçları ve birleşik run'lar burada ele alınır.
fn convert_node_sequence(nodes: &[Node]) -> String {
    if nodes.is_empty() {
        return String::new();
    }

    // Doğrusal kesir (<mrow><mrow>A</mrow><mo>/</mo><mrow>B</mrow></mrow>) kontrolü
    if nodes.len() == 3
        && tag_name(&nodes[1]) == "mo"
        && collect_plain_text(nodes[1]).trim() == "/"
    {
        return format!(
            "<m:f><m:fPr><m:type m:val=\"lin\"/></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f>",
            convert_single_node(nodes[0]),
            convert_single_node(nodes[2])
        );
    }

    let mut out = String::new();
    let mut i = 0usize;
    while i < nodes.len() {
        let node = nodes[i];
        let name = tag_name(&node);

        // N-ary operatörü içeren script düğümü mü?
        if matches!(
            name,
            "msub" | "msup" | "msubsup" | "munder" | "mover" | "munderover"
        ) {
            if let Some(nary_char) = extract_nary_operator(node) {
                let (omml_nary, consumed) = convert_nary_node(node, &nary_char, &nodes[i + 1..]);
                out.push_str(&omml_nary);
                i += 1 + consumed;
                continue;
            }
        }

        // Çıplak N-ary operatörü (<mo>∫</mo> veya <mo>∑</mo>) varsa: sadece tek <m:r> ya da m:nary
        // (alt/üst sınırı olmayan n-ary için MML2OMML'de veya Word'de doğrudan karakter/nary kullanılabilir;
        // burada tekil <mo> varsa normal run olarak veya nary olarak çıkarılır)

        // <mrow> içinde açılış/kapanış ayracı olan yapı mı? (örn: ( ... ) veya [ ... ] veya | ... |)
        // Not: Açılış ayracı stretchy ve karşılığında kapanış ayracı varsa <m:d> üretiriz
        if name == "mo" && is_stretchy_open(node) {
            if let Some((close_idx, open_ch, close_ch)) = find_matching_delimiter(nodes, i) {
                if close_idx > i {
                    let inner_nodes = &nodes[i + 1..close_idx];
                    let inner_omml = convert_node_sequence(inner_nodes);
                    out.push_str(&build_delim_omml(&open_ch, &close_ch, ",", &[inner_omml]));
                    i = close_idx + 1;
                    continue;
                }
            }
        }

        out.push_str(&convert_single_node(node));
        i += 1;
    }

    out
}

fn is_stretchy_open(node: Node) -> bool {
    let txt = collect_plain_text(node).trim().to_string();
    let stretchy = attr(&node, "stretchy").unwrap_or("true");
    if stretchy.eq_ignore_ascii_case("false") {
        return false;
    }
    matches!(txt.as_str(), "(" | "[" | "{" | "|" | "‖" | "⟨" | "⌊" | "⌈")
}

fn matching_close_delimiter(open: &str) -> Option<&'static str> {
    match open {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "|" => Some("|"),
        "‖" => Some("‖"),
        "⟨" => Some("⟩"),
        "⌊" => Some("⌋"),
        "⌈" => Some("⌉"),
        _ => None,
    }
}

fn find_matching_delimiter(nodes: &[Node], start_idx: usize) -> Option<(usize, String, String)> {
    let open_ch = collect_plain_text(nodes[start_idx]).trim().to_string();
    let expected_close = matching_close_delimiter(&open_ch)?;
    // İçeride yalnızca mtable veya yüksek yapı (mfrac/mroot/munder/mover) varsa ya da
    // açıkça stretchy delim ise <m:d> oluştur; basit (x+1) gibi küçük ifadelerde de <m:d> Word'de mükemmeldir.
    let mut depth = 0i32;
    for (idx, n) in nodes.iter().enumerate().skip(start_idx) {
        if tag_name(n) == "mo" {
            let t = collect_plain_text(*n);
            let trimmed = t.trim();
            if open_ch == expected_close {
                if idx == start_idx {
                    depth = 1;
                } else if trimmed == expected_close {
                    return Some((idx, open_ch, expected_close.to_string()));
                }
            } else if trimmed == open_ch {
                depth += 1;
            } else if trimmed == expected_close {
                depth -= 1;
                if depth == 0 {
                    return Some((idx, open_ch, expected_close.to_string()));
                }
            }
        }
    }
    None
}

fn build_delim_omml(open: &str, close: &str, sep: &str, elements: &[String]) -> String {
    let mut dpr = String::new();
    if open != "(" {
        dpr.push_str(&format!("<m:begChr m:val=\"{}\"/>", escape_xml(open)));
    }
    if sep != "|" && !sep.is_empty() {
        dpr.push_str(&format!("<m:sepChr m:val=\"{}\"/>", escape_xml(sep)));
    }
    if close != ")" {
        dpr.push_str(&format!("<m:endChr m:val=\"{}\"/>", escape_xml(close)));
    }
    let dpr_xml = if dpr.is_empty() {
        String::new()
    } else {
        format!("<m:dPr>{}</m:dPr>", dpr)
    };
    let mut bodies = String::new();
    if elements.is_empty() {
        bodies.push_str("<m:e/>");
    } else {
        for el in elements {
            bodies.push_str(&format!("<m:e>{}</m:e>", el));
        }
    }
    format!("<m:d>{}{}</m:d>", dpr_xml, bodies)
}

/// Düğümün birinci çocuğu N-ary operatörü mü kontrol eder.
fn extract_nary_operator(node: Node) -> Option<String> {
    let children = element_children(node);
    let first = *children.first()?;
    if first_is_accent_parent(node) {
        return None;
    }
    let op = extract_pure_mo_text(first)?;
    if is_nary_char(&op) {
        Some(op)
    } else {
        None
    }
}

fn first_is_accent_parent(node: Node) -> bool {
    let name = tag_name(&node);
    if name == "munder" {
        return attr(&node, "accentunder")
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
    }
    if name == "mover" {
        return attr(&node, "accent")
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
    }
    false
}

fn extract_pure_mo_text(node: Node) -> Option<String> {
    match tag_name(&node) {
        "mo" => {
            let t = collect_plain_text(node).trim().to_string();
            if t.is_empty() {
                None
            } else {
                Some(t)
            }
        }
        "mrow" | "mstyle" => {
            let children = element_children(node);
            if children.len() == 1 {
                extract_pure_mo_text(children[0])
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_nary_boundary_operator(node: Node) -> bool {
    if tag_name(&node) != "mo" {
        return false;
    }
    let txt = collect_plain_text(node);
    matches!(
        txt.trim(),
        "=" | "≠" | "<" | ">" | "≤" | "≥" | "≈" | "≡" | "∝" | "∈" | "∉" | "⊂" | "⊃"
            | "⇒" | "⇔" | "→" | "←" | "↔" | "+" | "-" | "−" | "±" | "∓" | "," | ";" | ")" | "]" | "}"
    )
}

/// N-ary düğümünü (`<m:nary>`) üretir ve sağındaki gövde (`<m:e>`) için kaç kardeş düğüm
/// tüketildiğini döndürür.
fn convert_nary_node(node: Node, chr: &str, following: &[Node]) -> (String, usize) {
    let name = tag_name(&node);
    let children = element_children(node);
    let lim_loc = match name {
        "munder" | "mover" | "munderover" => "undOvr",
        _ => "subSup",
    };

    let (sub_omml, sup_omml, sub_hide, sup_hide) = match name {
        "msub" | "munder" => {
            let s = children
                .get(1)
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            (s, String::new(), "off", "on")
        }
        "msup" | "mover" => {
            let p = children
                .get(1)
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            (String::new(), p, "on", "off")
        }
        "msubsup" | "munderover" => {
            let s = children
                .get(1)
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            let p = children
                .get(2)
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            (s, p, "off", "off")
        }
        _ => (String::new(), String::new(), "on", "on"),
    };

    let grow = if matches!(
        chr,
        "∫" | "∮" | "∯" | "∲" | "∳" | "∩" | "∪" | "∏" | "∑" | "⋀" | "⋁" | "⋂" | "⋃"
    ) {
        "1"
    } else {
        "0"
    };

    // Takip eden kardeş düğümleri analiz et:
    // Eğer ilk kardeş <mrow> veya <mstyle> ise MML2OMML.XSL gibi doğrudan onu tüket.
    // Aksi halde bir sınır operatörüne (=, +, -, vb.) kadar olan gövde terimlerini tüket.
    let (body_omml, consumed) = if following.is_empty() {
        (String::new(), 0)
    } else if matches!(tag_name(&following[0]), "mrow" | "mstyle") {
        (convert_single_node(following[0]), 1)
    } else {
        let mut take = 0usize;
        while take < following.len() {
            let sib = following[take];
            if is_nary_boundary_operator(sib) {
                break;
            }
            take += 1;
        }
        if take == 0 {
            (String::new(), 0)
        } else {
            (convert_node_sequence(&following[..take]), take)
        }
    };

    let xml = format!(
        "<m:nary>\
         <m:naryPr>\
         <m:chr m:val=\"{chr}\"/>\
         <m:limLoc m:val=\"{lim_loc}\"/>\
         <m:grow m:val=\"{grow}\"/>\
         <m:subHide m:val=\"{sub_hide}\"/>\
         <m:supHide m:val=\"{sup_hide}\"/>\
         </m:naryPr>\
         <m:sub>{sub_omml}</m:sub>\
         <m:sup>{sup_omml}</m:sup>\
         <m:e>{body_omml}</m:e>\
         </m:nary>",
        chr = escape_xml(chr),
        lim_loc = lim_loc,
        grow = grow,
        sub_hide = sub_hide,
        sup_hide = sup_hide,
        sub_omml = sub_omml,
        sup_omml = sup_omml,
        body_omml = body_omml,
    );

    (xml, consumed)
}

fn convert_single_node(node: Node) -> String {
    let name = tag_name(&node);
    let children = element_children(node);

    match name {
        "math" | "mrow" | "mstyle" | "mpadded" | "merror" | "maction" => {
            // Eğer mrow: <mrow><mi>a</mi> / <mi>b</mi></mrow> değil ve
            // başında açılış sonunda kapanış ayracı varsa (veya tek bir matris/kesir sarmalıyorsa)
            if name == "mrow" && children.len() >= 2 {
                let first_op = if tag_name(&children[0]) == "mo" {
                    Some(collect_plain_text(children[0]).trim().to_string())
                } else {
                    None
                };
                let last_op = if tag_name(&children[children.len() - 1]) == "mo" {
                    Some(collect_plain_text(children[children.len() - 1]).trim().to_string())
                } else {
                    None
                };
                if let (Some(open), Some(close)) = (first_op, last_op) {
                    if matching_close_delimiter(&open) == Some(close.as_str())
                        && is_stretchy_open(children[0])
                    {
                        let mid = convert_node_sequence(&children[1..children.len() - 1]);
                        return build_delim_omml(&open, &close, ",", &[mid]);
                    }
                }
            }
            convert_node_sequence(&children)
        }

        "mfrac" => {
            let num = children
                .first()
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            let den = children
                .get(1)
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            let thickness = attr(&node, "linethickness").unwrap_or("");
            let bevelled = attr(&node, "bevelled").unwrap_or("");
            let frac_type = if thickness == "0" || thickness == "0px" || thickness == "0pt" {
                "noBar"
            } else if bevelled.eq_ignore_ascii_case("true") {
                "skw"
            } else {
                "bar"
            };
            format!(
                "<m:f><m:fPr><m:type m:val=\"{}\"/></m:fPr><m:num>{}</m:num><m:den>{}</m:den></m:f>",
                frac_type, num, den
            )
        }

        "msqrt" => {
            let inner = convert_node_sequence(&children);
            format!(
                "<m:rad><m:radPr><m:degHide m:val=\"on\"/></m:radPr><m:deg/><m:e>{}</m:e></m:rad>",
                inner
            )
        }

        "mroot" => {
            let base = children
                .first()
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            let deg = children
                .get(1)
                .map(|n| convert_single_node(*n))
                .unwrap_or_default();
            format!(
                "<m:rad><m:radPr><m:degHide m:val=\"off\"/></m:radPr><m:deg>{}</m:deg><m:e>{}</m:e></m:rad>",
                deg, base
            )
        }

        "menclose" => {
            let notation = attr(&node, "notation").unwrap_or("box").to_ascii_lowercase();
            let inner = convert_node_sequence(&children);
            if notation == "radical" {
                format!(
                    "<m:rad><m:radPr><m:degHide m:val=\"on\"/></m:radPr><m:deg/><m:e>{}</m:e></m:rad>",
                    inner
                )
            } else {
                let mut pr = String::new();
                if notation.contains("horizontalstrike") {
                    pr.push_str("<m:strikeH m:val=\"on\"/>");
                }
                if notation.contains("verticalstrike") {
                    pr.push_str("<m:strikeV m:val=\"on\"/>");
                }
                if pr.is_empty() {
                    format!("<m:borderBox><m:e>{}</m:e></m:borderBox>", inner)
                } else {
                    format!(
                        "<m:borderBox><m:borderBoxPr>{}</m:borderBoxPr><m:e>{}</m:e></m:borderBox>",
                        pr, inner
                    )
                }
            }
        }

        "msub" => {
            if let Some(nary) = extract_nary_operator(node) {
                return convert_nary_node(node, &nary, &[]).0;
            }
            let base = children.first().map(|n| convert_single_node(*n)).unwrap_or_default();
            let sub = children.get(1).map(|n| convert_single_node(*n)).unwrap_or_default();
            format!("<m:sSub><m:e>{}</m:e><m:sub>{}</m:sub></m:sSub>", base, sub)
        }

        "msup" => {
            if let Some(nary) = extract_nary_operator(node) {
                return convert_nary_node(node, &nary, &[]).0;
            }
            let base = children.first().map(|n| convert_single_node(*n)).unwrap_or_default();
            let sup = children.get(1).map(|n| convert_single_node(*n)).unwrap_or_default();
            format!("<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>", base, sup)
        }

        "msubsup" => {
            if let Some(nary) = extract_nary_operator(node) {
                return convert_nary_node(node, &nary, &[]).0;
            }
            let base = children.first().map(|n| convert_single_node(*n)).unwrap_or_default();
            let sub = children.get(1).map(|n| convert_single_node(*n)).unwrap_or_default();
            let sup = children.get(2).map(|n| convert_single_node(*n)).unwrap_or_default();
            format!(
                "<m:sSubSup><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>",
                base, sub, sup
            )
        }

        "munder" => convert_munder(node, &children),
        "mover" => convert_mover(node, &children),
        "munderover" => {
            if let Some(nary) = extract_nary_operator(node) {
                return convert_nary_node(node, &nary, &[]).0;
            }
            let base = children.first().map(|n| convert_single_node(*n)).unwrap_or_default();
            let under = children.get(1).map(|n| convert_single_node(*n)).unwrap_or_default();
            let over = children.get(2).map(|n| convert_single_node(*n)).unwrap_or_default();
            format!(
                "<m:limUpp><m:e><m:limLow><m:e>{}</m:e><m:lim>{}</m:lim></m:limLow></m:e><m:lim>{}</m:lim></m:limUpp>",
                base, under, over
            )
        }

        "mfenced" => {
            let open = attr(&node, "open").unwrap_or("(");
            let close = attr(&node, "close").unwrap_or(")");
            let sep = attr(&node, "separators").unwrap_or(",");
            let first_sep = sep.chars().next().map(|c| c.to_string()).unwrap_or_else(|| ",".to_string());
            let elems: Vec<String> = children.iter().map(|c| convert_single_node(*c)).collect();
            build_delim_omml(open, close, &first_sep, &elems)
        }

        "mtable" => convert_mtable(node, &children),
        "mtr" | "mtd" => convert_node_sequence(&children),

        "mphantom" => {
            let inner = convert_node_sequence(&children);
            format!(
                "<m:phant><m:phantPr><m:show m:val=\"off\"/></m:phantPr><m:e>{}</m:e></m:phant>",
                inner
            )
        }

        "mspace" => "<m:r><m:t xml:space=\"preserve\"> </m:t></m:r>".to_string(),

        "mi" | "mn" | "mo" | "mtext" | "ms" => convert_token(node, name),

        "mmultiscripts" => convert_mmultiscripts(&children),

        _ => convert_node_sequence(&children),
    }
}

fn convert_munder(node: Node, children: &[Node]) -> String {
    if let Some(nary) = extract_nary_operator(node) {
        return convert_nary_node(node, &nary, &[]).0;
    }

    let first = children.first().copied();
    let second = children.get(1).copied();

    // 1) Alt çizgi (<m:bar pos="bot">)
    if let (Some(base), Some(op_node)) = (first, second) {
        if let Some(op) = extract_pure_mo_text(op_node) {
            if is_underbar_char(&op) {
                return format!(
                    "<m:bar><m:barPr><m:pos m:val=\"bot\"/></m:barPr><m:e>{}</m:e></m:bar>",
                    convert_single_node(base)
                );
            }
            // 2) Alt süslü parantez (underbrace) -> <m:groupChr>
            if is_group_brace_char(&op) {
                // İçinde bir munder(base, ⏟) yapısı olabilir: dışta etiket varsa limLow içinde sarılır
                return format!(
                    "<m:groupChr><m:groupChrPr><m:chr m:val=\"{}\"/><m:pos m:val=\"bot\"/><m:vertJc m:val=\"top\"/></m:groupChrPr><m:e>{}</m:e></m:groupChr>",
                    escape_xml(&op),
                    convert_single_node(base)
                );
            }
        }
        // Özel durum: <munder><munder><mrow>A</mrow><mo>⏟</mo></munder><mrow>lbl</mrow></munder>
        if tag_name(&base) == "munder" {
            let inner_children = element_children(base);
            if inner_children.len() == 2 {
                if let Some(op) = extract_pure_mo_text(inner_children[1]) {
                    if is_group_brace_char(&op) {
                        let group_xml = format!(
                            "<m:groupChr><m:groupChrPr><m:chr m:val=\"{}\"/><m:pos m:val=\"bot\"/><m:vertJc m:val=\"top\"/></m:groupChrPr><m:e>{}</m:e></m:groupChr>",
                            escape_xml(&op),
                            convert_single_node(inner_children[0])
                        );
                        return format!(
                            "<m:limLow><m:e>{}</m:e><m:lim>{}</m:lim></m:limLow>",
                            group_xml,
                            convert_single_node(op_node)
                        );
                    }
                }
            }
        }
    }

    let base_omml = first.map(convert_single_node).unwrap_or_default();
    let lim_omml = second.map(convert_single_node).unwrap_or_default();
    format!(
        "<m:limLow><m:e>{}</m:e><m:lim>{}</m:lim></m:limLow>",
        base_omml, lim_omml
    )
}

fn convert_mover(node: Node, children: &[Node]) -> String {
    if let Some(nary) = extract_nary_operator(node) {
        return convert_nary_node(node, &nary, &[]).0;
    }

    let first = children.first().copied();
    let second = children.get(1).copied();

    if let (Some(base), Some(op_node)) = (first, second) {
        let op_text = extract_pure_mo_text(op_node)
            .unwrap_or_else(|| collect_plain_text(op_node).trim().to_string());
        // 1) Üst çizgi (<m:bar pos="top">)
        if is_overbar_char(&op_text) {
            return format!(
                "<m:bar><m:barPr><m:pos m:val=\"top\"/></m:barPr><m:e>{}</m:e></m:bar>",
                convert_single_node(base)
            );
        }
        // 2) Aksan (<m:acc>) — \hat, \dot, \ddot, \tilde, \vec
        if let Some(comb) = to_combining_accent(&op_text) {
            return format!(
                "<m:acc><m:accPr><m:chr m:val=\"{}\"/></m:accPr><m:e>{}</m:e></m:acc>",
                escape_xml(comb),
                convert_single_node(base)
            );
        }
        // 3) Üst süslü parantez (overbrace) -> <m:groupChr>
        if is_group_brace_char(&op_text) {
            return format!(
                "<m:groupChr><m:groupChrPr><m:chr m:val=\"{}\"/><m:pos m:val=\"top\"/><m:vertJc m:val=\"bot\"/></m:groupChrPr><m:e>{}</m:e></m:groupChr>",
                escape_xml(&op_text),
                convert_single_node(base)
            );
        }
        // Dışta etiket sarmalayan overbrace: <mover><mover><mrow>A</mrow><mo>⏞</mo></mover><mrow>lbl</mrow></mover>
        if tag_name(&base) == "mover" {
            let inner_children = element_children(base);
            if inner_children.len() == 2 {
                if let Some(op) = extract_pure_mo_text(inner_children[1]) {
                    if is_group_brace_char(&op) {
                        let group_xml = format!(
                            "<m:groupChr><m:groupChrPr><m:chr m:val=\"{}\"/><m:pos m:val=\"top\"/><m:vertJc m:val=\"bot\"/></m:groupChrPr><m:e>{}</m:e></m:groupChr>",
                            escape_xml(&op),
                            convert_single_node(inner_children[0])
                        );
                        return format!(
                            "<m:limUpp><m:e>{}</m:e><m:lim>{}</m:lim></m:limUpp>",
                            group_xml,
                            convert_single_node(op_node)
                        );
                    }
                }
            }
        }
    }

    let base_omml = first.map(convert_single_node).unwrap_or_default();
    let lim_omml = second.map(convert_single_node).unwrap_or_default();
    format!(
        "<m:limUpp><m:e>{}</m:e><m:lim>{}</m:lim></m:limUpp>",
        base_omml, lim_omml
    )
}

fn convert_mtable(_node: Node, children: &[Node]) -> String {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut max_cols = 1usize;

    for row_node in children {
        let rname = tag_name(row_node);
        if rname == "mtr" || rname == "mlabeledtr" {
            let cells = element_children(*row_node);
            let skip = usize::from(rname == "mlabeledtr");
            let mut row_cells = Vec::new();
            for cell in cells.into_iter().skip(skip) {
                row_cells.push(convert_single_node(cell));
            }
            max_cols = max_cols.max(row_cells.len());
            rows.push(row_cells);
        } else {
            rows.push(vec![convert_single_node(*row_node)]);
        }
    }

    let mut out = format!(
        "<m:m><m:mPr><m:baseJc m:val=\"center\"/><m:plcHide m:val=\"on\"/><m:mcs><m:mc><m:mcPr><m:count m:val=\"{}\"/><m:mcJc m:val=\"center\"/></m:mcPr></m:mc></m:mcs></m:mPr>",
        max_cols
    );

    for row in rows {
        out.push_str("<m:mr>");
        for cell in &row {
            out.push_str(&format!("<m:e>{}</m:e>", cell));
        }
        for _ in row.len()..max_cols {
            out.push_str("<m:e/>");
        }
        out.push_str("</m:mr>");
    }

    out.push_str("</m:m>");
    out
}

fn convert_mmultiscripts(children: &[Node]) -> String {
    if children.is_empty() {
        return String::new();
    }
    let base = convert_single_node(children[0]);
    let prescript_pos = children
        .iter()
        .position(|c| tag_name(c) == "mprescripts");

    let post_end = prescript_pos.unwrap_or(children.len());
    let mut post_sub = String::new();
    let mut post_sup = String::new();
    let mut idx = 1usize;
    while idx < post_end {
        if tag_name(&children[idx]) != "none" {
            post_sub.push_str(&convert_single_node(children[idx]));
        }
        if idx + 1 < post_end && tag_name(&children[idx + 1]) != "none" {
            post_sup.push_str(&convert_single_node(children[idx + 1]));
        }
        idx += 2;
    }

    let post_omml = match (!post_sub.is_empty(), !post_sup.is_empty()) {
        (true, true) => format!(
            "<m:sSubSup><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>",
            base, post_sub, post_sup
        ),
        (true, false) => format!("<m:sSub><m:e>{}</m:e><m:sub>{}</m:sub></m:sSub>", base, post_sub),
        (false, true) => format!("<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>", base, post_sup),
        (false, false) => base,
    };

    if let Some(pos) = prescript_pos {
        let mut pre_sub = String::new();
        let mut pre_sup = String::new();
        let mut p = pos + 1;
        while p < children.len() {
            if tag_name(&children[p]) != "none" {
                pre_sub.push_str(&convert_single_node(children[p]));
            }
            if p + 1 < children.len() && tag_name(&children[p + 1]) != "none" {
                pre_sup.push_str(&convert_single_node(children[p + 1]));
            }
            p += 2;
        }
        if !pre_sub.is_empty() || !pre_sup.is_empty() {
            return format!(
                "<m:sPre><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sPre>",
                post_omml, pre_sub, pre_sup
            );
        }
    }

    post_omml
}

fn convert_token(node: Node, tag: &str) -> String {
    let mut text = collect_plain_text(node)
        .replace(['\u{2062}', '\u{200B}'], "") // görünmez çarpma ve sıfır genişlikli boşluk
        .replace('\u{00A0}', " ");

    if tag == "ms" {
        let lq = attr(&node, "lquote").unwrap_or("\"");
        let rq = attr(&node, "rquote").unwrap_or("\"");
        text = format!("{}{}{}", lq, text, rq);
    }

    if text.is_empty() {
        return String::new();
    }

    let mathvariant = attr(&node, "mathvariant").unwrap_or("");
    let is_plain_style = match tag {
        "mtext" | "ms" => true,
        "mn" | "mo" => true,
        "mi" => {
            mathvariant == "normal"
                || text.chars().count() > 1
                || is_known_function(&text)
        }
        _ => false,
    };

    let mut rpr = String::new();
    if tag == "mtext" || tag == "ms" {
        rpr.push_str("<m:nor/>");
    }
    match mathvariant {
        "bold" => rpr.push_str("<m:sty m:val=\"b\"/>"),
        "bold-italic" => rpr.push_str("<m:sty m:val=\"bi\"/>"),
        "script" => rpr.push_str("<m:scr m:val=\"script\"/>"),
        "double-struck" => rpr.push_str("<m:scr m:val=\"double-struck\"/><m:sty m:val=\"p\"/>"),
        "fraktur" => rpr.push_str("<m:scr m:val=\"fraktur\"/><m:sty m:val=\"p\"/>"),
        "sans-serif" => rpr.push_str("<m:scr m:val=\"sans-serif\"/><m:sty m:val=\"p\"/>"),
        "normal" if tag != "mtext" && tag != "ms" => rpr.push_str("<m:sty m:val=\"p\"/>"),
        _ => {
            if is_plain_style && tag != "mtext" && tag != "ms" {
                rpr.push_str("<m:sty m:val=\"p\"/>");
            }
        }
    }

    let rpr_xml = if rpr.is_empty() {
        String::new()
    } else {
        format!("<m:rPr>{}</m:rPr>", rpr)
    };

    let space_attr = if text.starts_with(' ') || text.ends_with(' ') {
        " xml:space=\"preserve\""
    } else {
        ""
    };

    format!(
        "<m:r>{}<m:t{}>{}</m:t></m:r>",
        rpr_xml,
        space_attr,
        escape_xml(&text)
    )
}

pub fn escape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

// ===========================================================================
// Yerleşik Genişletilmiş LaTeX -> Presentation MathML Parser (Fallback + Ek Makrolar)
// ===========================================================================

struct LatexParser<'a> {
    chars: Vec<char>,
    pos: usize,
    _marker: std::marker::PhantomData<&'a str>,
}

fn parse_latex_to_mathml_nodes(input: &str) -> String {
    let mut parser = LatexParser {
        chars: input.chars().collect(),
        pos: 0,
        _marker: std::marker::PhantomData,
    };
    parser.parse_sequence(None)
}

impl<'a> LatexParser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn starts_with_str(&self, target: &str) -> bool {
        let target_chars: Vec<char> = target.chars().collect();
        if self.pos + target_chars.len() > self.chars.len() {
            return false;
        }
        self.chars[self.pos..self.pos + target_chars.len()] == target_chars[..]
    }

    fn read_command_name(&mut self) -> String {
        let mut name = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphabetic() {
                name.push(c);
                self.pos += 1;
            } else {
                break;
            }
        }
        if name.is_empty() {
            if let Some(c) = self.next() {
                name.push(c);
            }
        }
        name
    }

    fn read_group_raw(&mut self) -> String {
        self.skip_whitespace();
        if self.peek() == Some('{') {
            self.pos += 1;
            let mut out = String::new();
            let mut depth = 1usize;
            while let Some(c) = self.next() {
                if c == '{' {
                    depth += 1;
                    out.push(c);
                } else if c == '}' {
                    depth -= 1;
                    if depth == 0 {
                        return out;
                    }
                    out.push(c);
                } else if c == '\\' {
                    out.push(c);
                    if let Some(esc) = self.next() {
                        out.push(esc);
                    }
                } else {
                    out.push(c);
                }
            }
            out
        } else if self.peek() == Some('\\') {
            self.pos += 1;
            format!("\\{}", self.read_command_name())
        } else {
            self.next().map(|c| c.to_string()).unwrap_or_default()
        }
    }

    fn read_optional_bracket_raw(&mut self) -> Option<String> {
        self.skip_whitespace();
        if self.peek() != Some('[') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        let mut depth = 0usize;
        while let Some(c) = self.next() {
            if c == '{' {
                depth += 1;
                out.push(c);
            } else if c == '}' {
                depth = depth.saturating_sub(1);
                out.push(c);
            } else if c == ']' && depth == 0 {
                return Some(out);
            } else {
                out.push(c);
            }
        }
        Some(out)
    }

    fn parse_group_as_mrow(&mut self) -> String {
        let raw = self.read_group_raw();
        let inner = parse_latex_to_mathml_nodes(&raw);
        if inner.is_empty() {
            "<mrow/>".to_string()
        } else {
            format!("<mrow>{}</mrow>", inner)
        }
    }

    fn parse_sequence(&mut self, stop_at: Option<&str>) -> String {
        let mut items: Vec<String> = Vec::new();
        loop {
            self.skip_whitespace();
            if let Some(stop) = stop_at {
                if self.starts_with_str(stop) {
                    break;
                }
            }
            let Some(ch) = self.peek() else {
                break;
            };
            if ch == '}' {
                if stop_at.is_none() {
                    self.pos += 1;
                }
                break;
            }
            if ch == '&' || self.starts_with_str("\\\\") {
                break;
            }
            if ch == '^' || ch == '_' {
                // Tek başına kalmış script -> boş baz ile birleştir
                let last_base = items.pop().unwrap_or_else(|| "<mrow/>".to_string());
                let combined = self.parse_scripts(last_base);
                items.push(combined);
                continue;
            }
            let atom = self.parse_atom();
            if !atom.is_empty() {
                let with_scripts = self.parse_scripts(atom);
                items.push(with_scripts);
            }
        }
        items.join("")
    }

    fn parse_scripts(&mut self, base: String) -> String {
        let mut sub: Option<String> = None;
        let mut sup: Option<String> = None;
        loop {
            self.skip_whitespace();
            match self.peek() {
                Some('_') => {
                    self.pos += 1;
                    sub = Some(self.parse_group_as_mrow());
                }
                Some('^') => {
                    self.pos += 1;
                    sup = Some(self.parse_group_as_mrow());
                }
                _ => break,
            }
        }

        let is_underover = base.contains(">∑<")
            || base.contains(">∏<")
            || base.contains(">lim<");

        match (sub, sup) {
            (Some(s), Some(p)) => {
                if is_underover {
                    format!("<munderover>{}{}{}</munderover>", base, s, p)
                } else {
                    format!("<msubsup>{}{}{}</msubsup>", base, s, p)
                }
            }
            (Some(s), None) => {
                if is_underover || base.contains("⏟") {
                    format!("<munder>{}{}</munder>", base, s)
                } else {
                    format!("<msub>{}{}</msub>", base, s)
                }
            }
            (None, Some(p)) => {
                if is_underover || base.contains("⏞") {
                    format!("<mover>{}{}</mover>", base, p)
                } else {
                    format!("<msup>{}{}</msup>", base, p)
                }
            }
            (None, None) => base,
        }
    }

    fn parse_atom(&mut self) -> String {
        self.skip_whitespace();
        let Some(ch) = self.peek() else {
            return String::new();
        };

        if ch == '{' {
            return self.parse_group_as_mrow();
        }

        if ch == '\\' {
            self.pos += 1;
            let cmd = self.read_command_name();
            return self.parse_command(&cmd);
        }

        if ch.is_ascii_digit() {
            let mut num = String::new();
            while let Some(d) = self.peek() {
                if d.is_ascii_digit() || d == '.' {
                    num.push(d);
                    self.pos += 1;
                } else {
                    break;
                }
            }
            return format!("<mn>{}</mn>", escape_xml(&num));
        }

        if ch.is_alphabetic() {
            self.pos += 1;
            return format!("<mi>{}</mi>", escape_xml(&ch.to_string()));
        }

        self.pos += 1;
        let mapped = match ch {
            '-' => "−".to_string(),
            '*' => "⋅".to_string(),
            other => other.to_string(),
        };
        format!("<mo>{}</mo>", escape_xml(&mapped))
    }

    fn parse_command(&mut self, cmd: &str) -> String {
        match cmd {
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = self.parse_group_as_mrow();
                let den = self.parse_group_as_mrow();
                format!("<mfrac>{}{}</mfrac>", num, den)
            }
            "binom" | "dbinom" | "tbinom" => {
                let num = self.parse_group_as_mrow();
                let den = self.parse_group_as_mrow();
                format!(
                    "<mfenced open=\"(\" close=\")\"><mfrac linethickness=\"0\">{}{}</mfrac></mfenced>",
                    num, den
                )
            }
            "sqrt" => {
                let opt = self.read_optional_bracket_raw();
                let body = self.parse_group_as_mrow();
                if let Some(deg) = opt {
                    let deg_mml = parse_latex_to_mathml_nodes(&deg);
                    format!("<mroot>{}<mrow>{}</mrow></mroot>", body, deg_mml)
                } else {
                    format!("<msqrt>{}</msqrt>", body)
                }
            }
            "dot" => format!("<mover accent=\"true\">{}<mo>\u{0307}</mo></mover>", self.parse_group_as_mrow()),
            "ddot" => format!("<mover accent=\"true\">{}<mo>\u{0308}</mo></mover>", self.parse_group_as_mrow()),
            "hat" | "widehat" => format!("<mover accent=\"true\">{}<mo>\u{0302}</mo></mover>", self.parse_group_as_mrow()),
            "tilde" | "widetilde" => format!("<mover accent=\"true\">{}<mo>\u{0303}</mo></mover>", self.parse_group_as_mrow()),
            "bar" | "overline" => format!("<mover accent=\"false\">{}<mo>\u{0305}</mo></mover>", self.parse_group_as_mrow()),
            "underline" => format!("<munder accentunder=\"false\">{}<mo>\u{0332}</mo></munder>", self.parse_group_as_mrow()),
            "vec" => format!("<mover accent=\"true\">{}<mo>\u{20D7}</mo></mover>", self.parse_group_as_mrow()),
            "underbrace" => {
                let body = self.parse_group_as_mrow();
                format!("<munder accentunder=\"false\">{}<mo>⏟</mo></munder>", body)
            }
            "overbrace" => {
                let body = self.parse_group_as_mrow();
                format!("<mover accent=\"false\">{}<mo>⏞</mo></mover>", body)
            }
            "underset" => {
                let under = self.parse_group_as_mrow();
                let base = self.parse_group_as_mrow();
                format!("<munder>{}{}</munder>", base, under)
            }
            "overset" => {
                let over = self.parse_group_as_mrow();
                let base = self.parse_group_as_mrow();
                format!("<mover>{}{}</mover>", base, over)
            }
            "text" | "textbf" | "textit" => {
                let txt = self.read_group_raw();
                format!("<mtext>{}</mtext>", escape_xml(&txt))
            }
            "mathrm" | "operatorname" => {
                let txt = self.read_group_raw();
                format!("<mi mathvariant=\"normal\">{}</mi>", escape_xml(&txt))
            }
            "mathbf" | "boldsymbol" => {
                let txt = self.read_group_raw();
                format!("<mi mathvariant=\"bold\">{}</mi>", escape_xml(&txt))
            }
            "mathbb" => {
                let txt = self.read_group_raw();
                format!("<mi mathvariant=\"double-struck\">{}</mi>", escape_xml(&txt))
            }
            "mathcal" => {
                let txt = self.read_group_raw();
                format!("<mi mathvariant=\"script\">{}</mi>", escape_xml(&txt))
            }
            "left" => self.parse_left_right(),
            "begin" => self.parse_environment(),
            "," | ";" | ":" | " " | "quad" | "qquad" => {
                "<mspace width=\"0.2em\"/>".to_string()
            }
            "!" => String::new(),
            "{" => "<mo>{</mo>".to_string(),
            "}" => "<mo>}</mo>".to_string(),
            "|" => "<mo>‖</mo>".to_string(),
            other => {
                if let Some(sym) = latex_symbol_to_mathml(other) {
                    sym
                } else if is_known_function(other) {
                    format!("<mi mathvariant=\"normal\">{}</mi>", escape_xml(other))
                } else {
                    format!("<mi>{}</mi>", escape_xml(other))
                }
            }
        }
    }

    fn read_delimiter(&mut self) -> String {
        self.skip_whitespace();
        let Some(c) = self.next() else {
            return String::new();
        };
        if c == '\\' {
            let cmd = self.read_command_name();
            return match cmd.as_str() {
                "{" => "{".to_string(),
                "}" => "}".to_string(),
                "|" => "‖".to_string(),
                "langle" => "⟨".to_string(),
                "rangle" => "⟩".to_string(),
                "lfloor" => "⌊".to_string(),
                "rfloor" => "⌋".to_string(),
                "lceil" => "⌈".to_string(),
                "rceil" => "⌉".to_string(),
                _ => String::new(),
            };
        }
        if c == '.' {
            String::new()
        } else {
            c.to_string()
        }
    }

    fn parse_left_right(&mut self) -> String {
        let open = self.read_delimiter();
        let body = self.parse_sequence(Some("\\right"));
        if self.starts_with_str("\\right") {
            self.pos += "\\right".chars().count();
        }
        let close = self.read_delimiter();
        format!(
            "<mfenced open=\"{}\" close=\"{}\"><mrow>{}</mrow></mfenced>",
            escape_xml(&open),
            escape_xml(&close),
            body
        )
    }

    fn parse_environment(&mut self) -> String {
        let env = self.read_group_raw();
        let end_marker = format!("\\end{{{}}}", env);

        let mut rows_xml = String::new();
        loop {
            let mut cells_xml = String::new();
            loop {
                let cell = self.parse_sequence(Some(&end_marker));
                cells_xml.push_str(&format!("<mtd>{}</mtd>", cell));
                self.skip_whitespace();
                if self.peek() == Some('&') {
                    self.pos += 1;
                    continue;
                }
                break;
            }
            rows_xml.push_str(&format!("<mtr>{}</mtr>", cells_xml));
            self.skip_whitespace();
            if self.starts_with_str("\\\\") {
                self.pos += 2;
                continue;
            }
            if self.starts_with_str(&end_marker) {
                self.pos += end_marker.chars().count();
                break;
            }
            if self.peek().is_none() {
                break;
            }
        }

        let table = format!("<mtable>{}</mtable>", rows_xml);
        match env.trim() {
            "pmatrix" => format!("<mfenced open=\"(\" close=\")\">{}</mfenced>", table),
            "bmatrix" => format!("<mfenced open=\"[\" close=\"]\">{}</mfenced>", table),
            "Bmatrix" => format!("<mfenced open=\"{{\" close=\"}}\">{}</mfenced>", table),
            "vmatrix" => format!("<mfenced open=\"|\" close=\"|\">{}</mfenced>", table),
            "Vmatrix" => format!("<mfenced open=\"‖\" close=\"‖\">{}</mfenced>", table),
            "cases" => format!("<mfenced open=\"{{\" close=\"\">{}</mfenced>", table),
            _ => table,
        }
    }
}

fn latex_symbol_to_mathml(cmd: &str) -> Option<String> {
    let (tag, ch) = match cmd {
        // Büyük işleçler (N-ary)
        "sum" => ("mo", "∑"),
        "prod" => ("mo", "∏"),
        "coprod" => ("mo", "∐"),
        "int" => ("mo", "∫"),
        "iint" => ("mo", "∬"),
        "iiint" => ("mo", "∭"),
        "oint" => ("mo", "∮"),
        "bigcup" => ("mo", "⋃"),
        "bigcap" => ("mo", "⋂"),
        "bigvee" => ("mo", "⋁"),
        "bigwedge" => ("mo", "⋀"),
        "bigoplus" => ("mo", "⨁"),
        "bigotimes" => ("mo", "⨂"),

        // Küçük Yunan harfleri
        "alpha" => ("mi", "α"),
        "beta" => ("mi", "β"),
        "gamma" => ("mi", "γ"),
        "delta" => ("mi", "δ"),
        "epsilon" => ("mi", "ϵ"),
        "varepsilon" => ("mi", "ε"),
        "zeta" => ("mi", "ζ"),
        "eta" => ("mi", "η"),
        "theta" => ("mi", "θ"),
        "vartheta" => ("mi", "ϑ"),
        "iota" => ("mi", "ι"),
        "kappa" => ("mi", "κ"),
        "lambda" => ("mi", "λ"),
        "mu" => ("mi", "μ"),
        "nu" => ("mi", "ν"),
        "xi" => ("mi", "ξ"),
        "pi" => ("mi", "π"),
        "varpi" => ("mi", "ϖ"),
        "rho" => ("mi", "ρ"),
        "varrho" => ("mi", "ϱ"),
        "sigma" => ("mi", "σ"),
        "varsigma" => ("mi", "ς"),
        "tau" => ("mi", "τ"),
        "upsilon" => ("mi", "υ"),
        "phi" => ("mi", "ϕ"),
        "varphi" => ("mi", "φ"),
        "chi" => ("mi", "χ"),
        "psi" => ("mi", "ψ"),
        "omega" => ("mi", "ω"),

        // Büyük Yunan harfleri
        "Gamma" => ("mi", "Γ"),
        "Delta" => ("mi", "Δ"),
        "Theta" => ("mi", "Θ"),
        "Lambda" => ("mi", "Λ"),
        "Xi" => ("mi", "Ξ"),
        "Pi" => ("mi", "Π"),
        "Sigma" => ("mi", "Σ"),
        "Upsilon" => ("mi", "Υ"),
        "Phi" => ("mi", "Φ"),
        "Psi" => ("mi", "Ψ"),
        "Omega" => ("mi", "Ω"),

        // Matematik sembolleri ve operatörler
        "infty" => ("mi", "∞"),
        "partial" => ("mi", "∂"),
        "nabla" => ("mo", "∇"),
        "hbar" => ("mi", "ℏ"),
        "ell" => ("mi", "ℓ"),
        "Re" => ("mi", "ℜ"),
        "Im" => ("mi", "ℑ"),
        "wp" => ("mi", "℘"),
        "aleph" => ("mi", "ℵ"),
        "emptyset" | "varnothing" => ("mi", "∅"),
        "forall" => ("mo", "∀"),
        "exists" => ("mo", "∃"),
        "nexists" => ("mo", "∄"),
        "in" => ("mo", "∈"),
        "notin" => ("mo", "∉"),
        "ni" => ("mo", "∋"),
        "subset" => ("mo", "⊂"),
        "supset" => ("mo", "⊃"),
        "subseteq" => ("mo", "⊆"),
        "supseteq" => ("mo", "⊇"),
        "cup" => ("mo", "∪"),
        "cap" => ("mo", "∩"),
        "setminus" => ("mo", "∖"),
        "cdot" => ("mo", "⋅"),
        "times" => ("mo", "×"),
        "div" => ("mo", "÷"),
        "pm" => ("mo", "±"),
        "mp" => ("mo", "∓"),
        "circ" => ("mo", "∘"),
        "bullet" => ("mo", "∙"),
        "oplus" => ("mo", "⊕"),
        "otimes" => ("mo", "⊗"),
        "le" | "leq" => ("mo", "≤"),
        "ge" | "geq" => ("mo", "≥"),
        "ne" | "neq" => ("mo", "≠"),
        "approx" => ("mo", "≈"),
        "equiv" => ("mo", "≡"),
        "sim" => ("mo", "∼"),
        "simeq" => ("mo", "≃"),
        "cong" => ("mo", "≅"),
        "propto" => ("mo", "∝"),
        "ll" => ("mo", "≪"),
        "gg" => ("mo", "≫"),
        "perp" => ("mo", "⊥"),
        "parallel" => ("mo", "∥"),
        "angle" => ("mo", "∠"),
        "rightarrow" | "to" => ("mo", "→"),
        "leftarrow" => ("mo", "←"),
        "leftrightarrow" => ("mo", "↔"),
        "Rightarrow" => ("mo", "⇒"),
        "Leftarrow" => ("mo", "⇐"),
        "Leftrightarrow" => ("mo", "⇔"),
        "mapsto" => ("mo", "↦"),
        "cdots" => ("mo", "⋯"),
        "dots" | "ldots" => ("mo", "…"),
        "vdots" => ("mo", "⋮"),
        "ddots" => ("mo", "⋱"),
        "prime" => ("mo", "′"),
        "langle" => ("mo", "⟨"),
        "rangle" => ("mo", "⟩"),
        "lceil" => ("mo", "⌈"),
        "rceil" => ("mo", "⌉"),
        "lfloor" => ("mo", "⌊"),
        "rfloor" => ("mo", "⌋"),
        _ => {
            if let Some((tag, ch)) = unimath_map().get(cmd) {
                return Some(format!("<{}>{}</{}>", tag, escape_xml(ch), tag));
            }
            return None;
        }
    };
    Some(format!("<{}>{}</{}>", tag, escape_xml(ch), tag))
}
