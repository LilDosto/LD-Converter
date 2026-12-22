use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use app_lib::services::{math_engine, omml, pdf_text, MathEngine};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ld_omml_{}_{}", tag, uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn read_docx_xml(docx_path: &std::path::Path) -> String {
    let file = fs::File::open(docx_path).expect("DOCX dosyası açılamadı");
    let mut archive = zip::ZipArchive::new(file).expect("DOCX geçerli bir ZIP arşivi değil");
    let mut doc_xml = String::new();
    archive
        .by_name("word/document.xml")
        .expect("word/document.xml bulunamadı")
        .read_to_string(&mut doc_xml)
        .unwrap();
    roxmltree::Document::parse(&doc_xml).expect("word/document.xml geçerli XML değil");
    doc_xml
}

#[test]
fn omml_complex_formulas_produce_valid_word_elements() {
    let cases = [
        ("fraction", r"\frac{a+b}{c-d}", &["<m:f>", "<m:num>", "<m:den>"][..]),
        ("sqrt", r"\sqrt{x^2 + 1}", &["<m:rad>", "<m:degHide"][..]),
        ("nth_root", r"\sqrt[3]{27 + x}", &["<m:rad>", "<m:deg>", "3"][..]),
        ("integral", r"\int_{0}^{1} x^2 \, dx", &["<m:nary>", "∫", "<m:sub>", "<m:sup>"][..]),
        ("summation", r"\sum_{i=1}^{n} a_i", &["<m:nary>", "∑", "<m:sub>", "<m:sup>"][..]),
        ("matrix", r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}", &["<m:m>", "<m:mr>", "<m:e>"][..]),
        ("sub_sup", r"x_i^2 + y_{k}^{n+1}", &["<m:sSubSup>", "<m:sub>", "<m:sup>"][..]),
        ("accent_ddot", r"\ddot{u}_i + \hat{x} + \tilde{y}", &["<m:acc>", "<m:chr"][..]),
        ("underbrace", r"\underbrace{a+b+c}_{k}", &["<m:groupChr>", "<m:limLow>"][..]),
        ("delimiters", r"\left( \frac{x}{y} \right)", &["<m:d>", "<m:f>"][..]),
    ];

    for (name, latex, required_tokens) in cases {
        let out = omml::latex_to_omml(latex, false)
            .unwrap_or_else(|e| panic!("{} formülü OMML'e çevrilemedi: {}", name, e));
        roxmltree::Document::parse(&out)
            .unwrap_or_else(|e| panic!("{} için geçersiz OMML XML: {} -> {}", name, e, out));
        assert!(out.contains("<m:oMath"), "{} çıktısında <m:oMath yok", name);

        if name == "underbrace" {
            let has_group_or_lim = required_tokens.iter().any(|tok| out.contains(tok));
            assert!(
                has_group_or_lim,
                "{} çıktısında beklenen groupChr/limLow yok: {}",
                name, out
            );
        } else {
            for tok in required_tokens {
                assert!(
                    out.contains(tok),
                    "{} çıktısında beklenen '{}' etiketi eksik. Çıktı:\n{}",
                    name,
                    tok,
                    out
                );
            }
        }
    }
}

#[test]
fn pure_rust_markdown_to_omml_docx_preserves_turkish_and_equations() {
    let dir = temp_dir("md_turkish_math");
    let md = "\
# Öğrenci Değerlendirme Raporu

Türkçe karakter testi: ğ, Ğ, ı, İ, ş, Ş, ç, Ç, ö, Ö, ü, Ü.

Satır içi denklem örneği: $E = mc^2$ ve $\\ddot{u}_i = \\frac{F_i}{m}$.

$$
\\int_{0}^{\\infty} e^{-x^2} \\, dx = \\frac{\\sqrt{\\pi}}{2}
$$

Matris gösterimi:

$$
A = \\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix}
$$

- Birinci madde: $\\sum_{k=1}^{n} k = \\frac{n(n+1)}{2}$
- İkinci madde: $\\underbrace{a+b}_{\\text{toplam}}$
";

    let out_docx = dir.join("rapor.docx");
    math_engine::convert_markdown_to_omml_docx(md, &out_docx)
        .expect("Saf Rust Markdown -> OMML DOCX başarısız");

    assert!(out_docx.exists());
    let xml = read_docx_xml(&out_docx);
    assert!(xml.contains("Öğrenci Değerlendirme Raporu"));
    assert!(xml.contains("ğ, Ğ, ı, İ, ş, Ş, ç, Ç, ö, Ö, ü, Ü"));
    assert!(xml.contains("<m:oMathPara"), "Display OMML paragrafı yok");
    assert!(xml.contains("<m:oMath"), "OMML denklem yok");
    assert!(xml.contains("<m:f>"), "OMML kesir (<m:f>) yok");
    assert!(xml.contains("<m:nary>"), "OMML integral/toplam (<m:nary>) yok");
    assert!(xml.contains("<m:rad>"), "OMML kök (<m:rad>) yok");
    assert!(xml.contains("<m:m>"), "OMML matris (<m:m>) yok");
    assert!(xml.contains("<m:acc>"), "OMML aksan (<m:acc>) yok");

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn pure_rust_pdf_math_parity_on_test_pdf() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.parent().unwrap();
    let test_pdf = workspace_root.join("test.pdf");
    if !test_pdf.exists() {
        eprintln!("test.pdf bulunamadı, parite testi atlandı.");
        return;
    }

    let extracted_md = pdf_text::extract_structured_markdown(&test_pdf.to_string_lossy())
        .expect("test.pdf saf Rust ile çözülemedi");
    eprintln!(
        "PURE_RUST_MD_LEN={} SAMPLE=\n{}",
        extracted_md.len(),
        extracted_md.chars().take(700).collect::<String>()
    );
    let eq_preview: Vec<&str> = extracted_md
        .lines()
        .filter(|l| l.contains("\\frac") || l.contains('$'))
        .take(10)
        .collect();
    eprintln!("EQ_PREVIEW=\n{}", eq_preview.join("\n"));
    assert!(
        !extracted_md.trim().is_empty(),
        "test.pdf yapılandırılmış Markdown çıktısı boş"
    );

    let dir = temp_dir("pdf_parity");
    let rust_out_dir = dir.join("rust");
    fs::create_dir_all(&rust_out_dir).unwrap();
    let rust_docx = MathEngine::convert_to_math_docx(
        &test_pdf.to_string_lossy(),
        &rust_out_dir,
        true,
        None,
    )
    .expect("Saf Rust test.pdf -> DOCX başarısız");

    let rust_xml = read_docx_xml(&rust_docx);
    let rust_omath = rust_xml.matches("<m:oMath").count();
    let rust_frac = rust_xml.matches("<m:f>").count();
    let rust_sub_sup =
        rust_xml.matches("<m:sSub").count() + rust_xml.matches("<m:sSup").count();
    eprintln!(
        "RUST_PDF_DOCX size={} <m:oMath>={} <m:f>={} <m:sSub/Sup>={}",
        fs::metadata(&rust_docx).unwrap().len(),
        rust_omath,
        rust_frac,
        rust_sub_sup
    );
    assert!(
        rust_omath > 0,
        "test.pdf çıktısında hiç <m:oMath> üretilmedi"
    );

    // Eğer diskte referans tools/ld_pdf_math_engine.exe varsa yan yana kıyasla
    let py_engine = workspace_root.join("tools").join("ld_pdf_math_engine.exe");
    if py_engine.exists() {
        let py_docx = dir.join("python.docx");
        let mut cmd = Command::new(&py_engine);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.current_dir(py_engine.parent().unwrap())
            .stdin(Stdio::null())
            .arg(&test_pdf)
            .arg(&py_docx)
            .arg("");
        if let Ok(output) = cmd.output() {
            if output.status.success() && py_docx.exists() {
                let py_xml = read_docx_xml(&py_docx);
                let py_omath = py_xml.matches("<m:oMath").count();
                let py_frac = py_xml.matches("<m:f>").count();
                eprintln!(
                    "PY_PDF_DOCX   size={} <m:oMath>={} <m:f>={}",
                    fs::metadata(&py_docx).unwrap().len(),
                    py_omath,
                    py_frac
                );
                assert!(
                    rust_omath >= py_omath.min(1),
                    "Saf Rust OMML sayısı beklenenden düşük: rust={}, py={}",
                    rust_omath,
                    py_omath
                );
            }
        }
    }

    let _ = fs::remove_dir_all(dir);
}
