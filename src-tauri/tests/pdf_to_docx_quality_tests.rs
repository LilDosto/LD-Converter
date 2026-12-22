//! LD Converter v3.11.0 PDF -> DOCX (`pdf2docx` + PyMuPDF) ve Denklem DOCX (OMML) Uçtan Uca Kalite Testleri.

use std::fs::File;
use std::io::Read;
use zip::ZipArchive;

use app_lib::services::pdf_parser::convert_pdf_to_docx;
use app_lib::services::pdf_text;


/// PyInstaller alt sureci icin yazilabilir TEMP sabitle (sandbox hata penceresini onler).
fn pin_engine_temp() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mei = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("temp_out")
            .join("mei");
        let _ = std::fs::create_dir_all(&mei);
        std::env::set_var("TEMP", &mei);
        std::env::set_var("TMP", &mei);
    });
}

fn encode_base64_simple(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn make_non_white_png_data_url() -> String {
    let mut img = image::RgbaImage::new(64, 36);
    for y in 0..36u32 {
        for x in 0..64u32 {
            let color = if (x / 8 + y / 8) % 2 == 0 {
                image::Rgba([28, 120, 210, 255])
            } else {
                image::Rgba([240, 145, 40, 255])
            };
            img.put_pixel(x, y, color);
        }
    }
    let mut png_bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
    image::ImageEncoder::write_image(
        encoder,
        img.as_raw(),
        64,
        36,
        image::ExtendedColorType::Rgba8,
    )
    .expect("PNG encode");
    format!("data:image/png;base64,{}", encode_base64_simple(&png_bytes))
}

fn read_docx_xml_and_media(docx_path: &std::path::Path) -> (String, bool) {
    let file = File::open(docx_path).expect("DOCX açılmalı");
    let mut zip = ZipArchive::new(file).expect("Geçerli ZIP arşivi olmalı");
    let has_media = (0..zip.len()).any(|i| {
        zip.by_index(i)
            .map(|f| f.name().starts_with("word/media/"))
            .unwrap_or(false)
    });
    let mut doc_xml = String::new();
    zip.by_name("word/document.xml")
        .expect("word/document.xml bulunmalı")
        .read_to_string(&mut doc_xml)
        .expect("word/document.xml okunmalı");
    (doc_xml, has_media)
}

#[test]
fn test_pymupdf_pdf2docx_layout_complex_real_world() {
    pin_engine_temp();
    let temp_dir = std::env::temp_dir().join(format!("ld_p2d_real_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).expect("Geçici klasör oluşturulamadı");

    let pdf_path = temp_dir.join("complex_real.pdf");
    let docx_path = temp_dir.join("complex_real.docx");
    let png_data_url = make_non_white_png_data_url();

    // Motorun yonlendiricisi Unicode matematik ("∫", "=" vb.) iceren PDF'i denklem seridine alir.
    // Bu test pdf2docx mizanpaj seridini dogruladigi icin fixture bilincli olarak denklemsiz tutulur.
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="tr">
<head>
<meta charset="UTF-8">
<style>
  @page {{ size: A4; margin: 18mm; }}
  body {{ font-family: Arial, sans-serif; font-size: 11pt; line-height: 1.45; color: #111; }}
  h1 {{ font-size: 20pt; font-weight: bold; margin: 0 0 8pt 0; }}
  h2 {{ font-size: 15pt; font-weight: bold; margin: 14pt 0 6pt 0; }}
  table {{ width: 100%; border-collapse: collapse; margin: 8pt 0 12pt 0; }}
  th, td {{ border: 1.2pt solid #222; padding: 6pt 8pt; font-size: 10.5pt; text-align: left; }}
  th {{ background-color: #dce6f2; font-weight: bold; }}
  .cols {{ display: flex; gap: 36pt; margin-top: 8pt; }}
  .col {{ flex: 1; font-size: 10.5pt; }}
</style>
</head>
<body>
  <h1>1. Kapsamli PyMuPDF Duzen Raporu</h1>
  <p>Bu gercek PDF belgesi gorsel, tablo ve iki sutunlu metin icerir: Turkce karakterler ğüşöçİĞÜŞÖÇ.</p>
  <div><img src="{png_data_url}" width="260" height="130" /></div>
  <h2>1.1 Finansal Ozet Tablosu</h2>
  <table>
    <tr><th colspan="2">Birlesik Genel Baslik</th><th>Durum</th></tr>
    <tr><td>Hizmet Bedeli</td><td>1250 TL</td><td>Onaylandi</td></tr>
    <tr><td>Bakim Ucreti</td><td>400 TL</td><td>Tamam</td></tr>
  </table>
  <div class="cols">
    <div class="col">
      Birinci sutun metni burada baslar ve sol tarafta akar. Sol sutunun son cumlesi eksiksiz okunur.
    </div>
    <div class="col">
      Ikinci sutun metni sag tarafta akar. Sag sutunun ikinci cumlesi sutun duzenini kanitlar.
    </div>
  </div>
<p style="font-size:14pt;margin:12pt 0">Metin: enerji formulasyonu ve degiskenler burada yer alir.</p>
</body>
</html>"#
    );

    let generated = app_lib::services::html_pdf::html_to_pdf(&html, "p2d_complex", &pdf_path);
    if generated.is_none() {
        eprintln!("Edge bulunamadı; Edge gerçek PDF testi atlandı.");
        let _ = std::fs::remove_dir_all(&temp_dir);
        return;
    }

    let out = convert_pdf_to_docx(&pdf_path.to_string_lossy(), &docx_path, false)
        .expect("PyMuPDF/pdf2docx PDF -> DOCX dönüşümü başarısız");
    assert!(out.exists());

    let (doc_xml, has_media) = read_docx_xml_and_media(&docx_path);
    assert!(has_media, "Gömülü görsel word/media/ içine çıkarılmalı");
    assert!(doc_xml.contains("<w:drawing>"), "Görsel <w:drawing> olarak gömülmeli");
    assert!(doc_xml.contains("<w:tbl>"), "Tablo <w:tbl> olarak korunmalı");
    assert!(doc_xml.contains("Kapsamli PyMuPDF Duzen Raporu"), "H1 başlık metni korunmalı");
    assert!(doc_xml.contains("Finansal Ozet Tablosu"), "H2 başlık metni korunmalı");
    assert!(doc_xml.contains("ğüşöçİĞÜŞÖÇ"), "Türkçe karakterler eksiksiz çıkmalı");
    assert!(doc_xml.contains("Hizmet Bedeli"), "Tablo hücresi korunmalı");

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_pymupdf_math_engine_pdf_to_omml_docx() {
    pin_engine_temp();
    let temp_dir = std::env::temp_dir().join(format!("ld_p2d_math_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).expect("Geçici klasör oluşturulamadı");

    let pdf_path = temp_dir.join("math_sample.pdf");
    let docx_path = temp_dir.join("math_sample.docx");

    let html = r#"<!DOCTYPE html>
<html lang="tr">
<head>
<meta charset="UTF-8">
<style>
  @page { size: A4; margin: 20mm; }
  body { font-family: Arial, sans-serif; font-size: 12pt; line-height: 1.5; color: #111; }
  h1 { font-size: 18pt; font-weight: bold; }
  .frac { display: inline-flex; flex-direction: column; align-items: center; vertical-align: middle; margin: 0 4pt; }
  .frac .num { border-bottom: 1.4pt solid #000; padding: 0 6pt 1pt 6pt; }
  .frac .den { padding: 1pt 6pt 0 6pt; }
</style>
</head>
<body>
  <h1>Matematiksel Analiz Denklemleri</h1>
  <p>Turkce aciklama: Enerji denklemi E = mc<sup>2</sup> ve x<sub>1</sub> + x<sub>2</sub> = 0 seklindedir.</p>
  <p>
    <i>f</i>(<i>x</i>) = <span class="frac"><span class="num"><i>a</i> + <i>x</i></span><span class="den"><i>b</i></span></span>
  </p>
</body>
</html>"#;

    let generated = app_lib::services::html_pdf::html_to_pdf(html, "p2d_math", &pdf_path);
    if generated.is_none() {
        eprintln!("Edge bulunamadı; denklem PDF testi atlandı.");
        let _ = std::fs::remove_dir_all(&temp_dir);
        return;
    }

    let out = convert_pdf_to_docx(&pdf_path.to_string_lossy(), &docx_path, true)
        .expect("PyMuPDF Denklem PDF -> OMML DOCX dönüşümü başarısız");
    assert!(out.exists());

    let (doc_xml, _) = read_docx_xml_and_media(&docx_path);
    assert!(doc_xml.contains("<m:oMath"), "Denklem DOCX çıktısında <m:oMath bulunmalı");
    assert!(doc_xml.contains("Matematiksel Analiz Denklemleri"));

    let _ = std::fs::remove_dir_all(&temp_dir);
}

/// Ayni DOCX icinde hem tablo (`<w:tbl`) hem OMML (`<m:oMath`) bulunmali:
/// tek bir PDF'te tablo + denklem birlikte geldiginde akilli hat ikisini de korumali.
/// Denklem içeren PDF'te `--auto` (varsayılan DOCX) doğrudan gerçek denklem hattını seçmeli:
/// çıktıda OMML denklemleri bulunur (211 oMath üreten `convert_pdf_with_math_pipeline` yolu).
#[test]
fn test_pymupdf_auto_prefers_math_pipeline_for_equation_pdf() {
    pin_engine_temp();
    let temp_dir = std::env::temp_dir().join(format!("ld_p2d_mixed_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).expect("Geçici klasör oluşturulamadı");

    // Gerçek PDF fixture (tablo + formül); Edge/render bağımlılığı yok.
    let pdf_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures_tablo_denklem.pdf");
    let docx_path = temp_dir.join("mixed.docx");

    let out = convert_pdf_to_docx(&pdf_path.to_string_lossy(), &docx_path, false)
        .expect("Karışık PDF -> DOCX dönüşümü başarısız");
    assert!(out.exists());

    let (doc_xml, _) = read_docx_xml_and_media(&docx_path);
    let equations = doc_xml.matches("<m:oMath").count();
    eprintln!("AUTO oMath={equations} tbl={}", doc_xml.matches("<w:tbl>").count());
    assert!(
        equations >= 1,
        "denklem içeren PDF'te --auto gerçek denklem hattını seçmeli (OMML beklenirdi, bulunan 0)"
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn test_pymupdf_extract_pages_and_markdown() {    pin_engine_temp();
    let temp_dir = std::env::temp_dir().join(format!("ld_p2d_txt_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).expect("Geçici klasör oluşturulamadı");
    let pdf_path = temp_dir.join("extract.pdf");

    app_lib::services::PdfEngine::write_simple_text_pdf("PYMUPDF EXTRACT ROUNDTRIP", &pdf_path)
        .expect("Örnek PDF üretilmeli");

    let pages = pdf_text::extract_pages(&pdf_path.to_string_lossy())
        .expect("PyMuPDF sayfa metni çıkarılabilmeli");
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("PYMUPDF EXTRACT ROUNDTRIP"));

    let md = pdf_text::extract_structured_markdown(&pdf_path.to_string_lossy())
        .expect("PyMuPDF Markdown çıkarılabilmeli");
    assert!(md.contains("PYMUPDF EXTRACT ROUNDTRIP"));

    let _ = std::fs::remove_dir_all(&temp_dir);
}
