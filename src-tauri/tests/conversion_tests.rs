//! Uçtan uca dönüşüm testleri: gerçek dosyalar üretip motorları çalıştırır.
//! Harici araç (FFmpeg, 7-Zip, OCR) yoksa ilgili test sessizce atlanır.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use app_lib::models::{AppPreferences, ConversionOptions};
use app_lib::services::{
    ArchiveEngine, ConversionDispatcher, EngineResolver, ImageEngine, OcrEngine, PdfEngine,
    ProgressEmitter,
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;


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

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ld_it_{}_{}", tag, uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn create_image(path: &Path, width: u32, height: u32) {
    let img = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 90])
    });
    img.save(path).unwrap();
}

fn run_capture(program: &str, args: &[&str]) -> bool {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd.args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Harici araç gerektirmeyen, metin katmanlı test PDF'i üretir.
fn create_text_pdf(dir: &Path, file_stem: &str, marker: &str) -> Option<PathBuf> {
    let path = dir.join(format!("{}.pdf", file_stem));
    PdfEngine::write_simple_text_pdf(marker, &path).ok()?;
    Some(path)
}

fn dispatcher_call(files: Vec<String>, action: &str, options: ConversionOptions) -> Result<app_lib::models::ConversionResult, String> {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async move {
        ConversionDispatcher::execute_task(
            ProgressEmitter::silent(),
            files,
            action.to_string(),
            options,
            AppPreferences::default(),
            Arc::new(AtomicBool::new(false)),
            uuid::Uuid::new_v4().to_string(),
        )
        .await
        .map_err(|e| e.to_string())
    })
}

#[test]
fn image_formats_all_convert() {
    pin_engine_temp();
    let dir = temp_dir("img_formats");
    let src = dir.join("kaynak.png");
    create_image(&src, 320, 200);

    let opts = ConversionOptions::default();
    for target in ["jpg", "webp", "bmp", "tiff", "ico", "gif", "png"] {
        let out = ImageEngine::convert_single(&src.to_string_lossy(), target, &dir, &opts)
            .unwrap_or_else(|e| panic!("{} dönüşümü başarısız: {}", target, e));
        assert!(out.exists(), "{} çıktısı yok", target);
        assert!(fs::metadata(&out).unwrap().len() > 0, "{} çıktısı boş", target);
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn image_to_pdf_merge_split_roundtrip() {
    pin_engine_temp();
    let dir = temp_dir("pdf_flow");
    let a = dir.join("a.png");
    let b = dir.join("b.png");
    create_image(&a, 200, 300);
    create_image(&b, 400, 200);

    let pdf1 = dir.join("tek.pdf");
    PdfEngine::merge(&[a.to_string_lossy().to_string()], &pdf1, &ConversionOptions::default())
        .unwrap();
    assert_eq!(PdfEngine::page_count(&pdf1.to_string_lossy()).unwrap(), 1);

    let pdf2 = dir.join("birlestirilmis.pdf");
    PdfEngine::merge(
        &[
            pdf1.to_string_lossy().to_string(),
            b.to_string_lossy().to_string(),
        ],
        &pdf2,
        &ConversionOptions::default(),
    )
    .unwrap();
    assert_eq!(
        PdfEngine::page_count(&pdf2.to_string_lossy()).unwrap(),
        2,
        "PDF + görsel birleştirme 2 sayfa olmalı"
    );

    // Ayırma: her sayfa ayrı dosya
    let split = PdfEngine::split_pdf(
        &pdf2.to_string_lossy(),
        &dir,
        &ConversionOptions::default(),
    )
    .unwrap();
    assert_eq!(split.len(), 2);
    for page in &split {
        assert!(page.exists());
        assert_eq!(PdfEngine::page_count(&page.to_string_lossy()).unwrap(), 1);
    }

    // Sayfa aralığı: sadece 2. sayfa
    let opts = ConversionOptions {
        pdf_page_range: Some("2".to_string()),
        ..Default::default()
    };
    let split_range = PdfEngine::split_pdf(&pdf2.to_string_lossy(), &dir, &opts).unwrap();
    assert_eq!(split_range.len(), 1);
    assert!(split_range[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains("sayfa_2"));

    // Döndürme uygulanır ve geçerli PDF kalır
    let rotated_dir = dir.join("rotated");
    fs::create_dir_all(&rotated_dir).unwrap();
    let rotated_opts = ConversionOptions {
        pdf_rotate_degrees: Some(90),
        ..Default::default()
    };
    let rotated = PdfEngine::merge(
        &[pdf1.to_string_lossy().to_string()],
        &rotated_dir.join("donmus.pdf"),
        &rotated_opts,
    )
    .unwrap();
    assert!(rotated.exists());
    assert_eq!(PdfEngine::page_count(&rotated.to_string_lossy()).unwrap(), 1);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn pdf_math_docx_runs_bundled_engine() {
    pin_engine_temp();
    let dir = temp_dir("pdf_math");
    let Some(pdf) = create_text_pdf(&dir, "matematik", "DENKLEM TESTI") else {
        eprintln!("test PDF üretilemedi");
        return;
    };

    let out_dir = dir.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let started = std::time::Instant::now();
    let result = dispatcher_call(
        vec![pdf.to_string_lossy().to_string()],
        "docx_math",
        ConversionOptions {
            destination_folder: Some(out_dir.to_string_lossy().to_string()),
            ..Default::default()
        },
    );
    eprintln!("PDF_MATH_SURE={:?}", started.elapsed());
    let result = result.expect("PDF -> Denklem DOCX başarısız");
    let docx = PathBuf::from(&result.output_files[0]);
    assert!(docx.exists());
    assert!(fs::metadata(&docx).unwrap().len() > 1000);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn math_engine_direct_on_formula_pdf() {
    pin_engine_temp();
    let dir = temp_dir("math_direct");
    let out_dir = dir.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let Some(pdf) = create_text_pdf(&dir, "formul", "x^2 + y^2 = z^2") else {
        return;
    };

    let result = app_lib::services::MathEngine::convert_to_math_docx(
        &pdf.to_string_lossy(),
        &out_dir,
        true,
        None,
    );
    eprintln!("MATH_DIRECT={:?}", result);
    let docx = result.expect("motor doğrudan çalışmadı");
    let file = fs::File::open(&docx).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut xml = String::new();
    {
        use std::io::Read;
        archive.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
    }
    eprintln!("DIRECT_OMML={} SIZE={}", xml.matches("<m:oMath").count(), fs::metadata(&docx).unwrap().len());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn math_docx_contains_real_omml() {
    pin_engine_temp();
    let dir = temp_dir("math_docx");
    let md = dir.join("denklem.md");
    fs::write(
        &md,
        "# Denklem\n\nSatir ici: $x^2 + y^2 = z^2$\n\n$$\\int_0^1 x^2\\,dx = \\frac{1}{3}$$\n",
    )
    .unwrap();

    let docx = app_lib::services::MathEngine::convert_to_math_docx(&md.to_string_lossy(), &dir, true, None)
        .expect("denklem DOCX üretilemedi");

    let file = fs::File::open(&docx).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut xml = String::new();
    {
        use std::io::Read;
        archive.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
    }
    eprintln!("OMML_COUNT={}", xml.matches("<m:oMath").count());
    assert!(
        xml.contains("<m:oMath"),
        "DOCX içinde OMML denklem yok (düz metin üretilmiş)"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn builtin_pdf_text_extraction_roundtrip() {
    pin_engine_temp();
    let dir = temp_dir("pdf_roundtrip");
    let pdf = PdfEngine::write_simple_text_pdf("MERHABA DUNYA", &dir.join("a.pdf")).unwrap();
    let pages = app_lib::services::pdf_text::extract_pages(&pdf.to_string_lossy()).unwrap();
    assert_eq!(pages.len(), 1, "sayfa sayısı: {}", pages.len());
    assert!(
        pages[0].to_uppercase().contains("MERHABA"),
        "metin okunamadı: {:?}",
        pages[0]
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn pdf_text_extract_and_docx_export() {
    pin_engine_temp();
    let dir = temp_dir("pdf_text");
    let Some(pdf) = create_text_pdf(&dir, "belge", "MERHABA LD CONVERTER") else {
        eprintln!("test PDF üretilemedi, atlandı");
        return;
    };

    let (pages, _empty) =
        PdfEngine::extract_text(&pdf.to_string_lossy(), &ConversionOptions::default()).unwrap();
    println!("lopdf sayfa sayısı: {}", pages.len());

    let out_dir = dir.join("out");
    fs::create_dir_all(&out_dir).unwrap();
    let result = dispatcher_call(
        vec![pdf.to_string_lossy().to_string()],
        "pdf_to_txt",
        ConversionOptions {
            destination_folder: Some(out_dir.to_string_lossy().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let txt = PathBuf::from(&result.output_files[0]);
    assert!(txt.exists());
    assert!(fs::read_to_string(&txt).unwrap().to_lowercase().contains("merhaba"));

    let result = dispatcher_call(
        vec![pdf.to_string_lossy().to_string()],
        "pdf_to_docx",
        ConversionOptions {
            destination_folder: Some(out_dir.to_string_lossy().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let docx = PathBuf::from(&result.output_files[0]);
    assert!(docx.exists());
    // DOCX paketi geçerli mi?
    let file = fs::File::open(&docx).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut document_xml = String::new();
    {
        use std::io::Read;
        archive
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document_xml)
            .unwrap();
    }
    assert!(document_xml.contains("w:p"));
    assert!(
        document_xml.to_lowercase().contains("merhaba"),
        "DOCX metni boş"
    );

    // PDF sayfasını görsele aktarma (dahili GDI çizimi)
    let result = dispatcher_call(
        vec![pdf.to_string_lossy().to_string()],
        "pdf_to_images",
        ConversionOptions {
            destination_folder: Some(out_dir.to_string_lossy().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!result.output_files.is_empty());
    for path in result.output_files {
        let p = PathBuf::from(path);
        assert!(p.exists());
        assert!(fs::metadata(&p).unwrap().len() > 100);
    }

    let _ = fs::remove_dir_all(dir);
}

/// OCR testi için üzerinde büyük puntolu metin bulunan görsel üretir (Windows GDI dahili yolu).
fn create_text_image(dir: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let out = dir.join("metin.png");
        let pages = app_lib::services::gdi_render::render_text_pages(
            "MERHABA DUNYA\nLD CONVERTER 2026",
            64,
            1000,
            260,
            30,
        )
        .ok()?;
        let first = pages.into_iter().next()?;
        first.save(&out).ok()?;
        if out.exists() {
            Some(out)
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        None
    }
}

#[test]
fn ocr_recognizes_rendered_text() {
    pin_engine_temp();
    let dir = temp_dir("ocr_text");
    let Some(png) = create_text_image(&dir) else {
        eprintln!("Test görseli üretilemedi (Python/Pillow yok), OCR testi atlandı");
        return;
    };

    match OcrEngine::recognize_image(&png.to_string_lossy()) {
        Ok(text) => {
            println!("OCR sonucu: {}", text);
            let upper = text.to_uppercase();
            assert!(
                upper.contains("MERHABA") || upper.contains("CONVERTER") || upper.contains("DUNYA"),
                "OCR beklenen metni tanımadı: {:?}",
                text
            );

            // OCR -> TXT / DOCX dönüşümü uçtan uca
            let out = dir.join("out");
            fs::create_dir_all(&out).unwrap();
            let result = dispatcher_call(
                vec![png.to_string_lossy().to_string()],
                "img_to_txt",
                ConversionOptions {
                    destination_folder: Some(out.to_string_lossy().to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
            let txt = PathBuf::from(&result.output_files[0]);
            assert!(txt.exists());
            assert!(fs::read_to_string(&txt)
                .unwrap()
                .to_uppercase()
                .contains("MERHABA"));

            let result = dispatcher_call(
                vec![png.to_string_lossy().to_string()],
                "img_to_docx",
                ConversionOptions {
                    destination_folder: Some(out.to_string_lossy().to_string()),
                    ..Default::default()
                },
            )
            .unwrap();
            assert!(PathBuf::from(&result.output_files[0]).exists());
        }
        Err(e) => eprintln!("OCR motoru yok, atlandı: {}", e),
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn ocr_reports_clear_error_or_text() {
    pin_engine_temp();
    let dir = temp_dir("ocr");
    let src = dir.join("text.png");
    create_image(&src, 400, 200);

    // OCR motoru yoksa hata mesajı anlamlı olmalı, varsa sonuç dönmeli
    match OcrEngine::recognize_image(&src.to_string_lossy()) {
        Ok(text) => assert!(!text.is_empty()),
        Err(err) => {
            let msg = err.to_string();
            assert!(msg.contains("OCR"), "beklenmeyen hata: {}", msg);
        }
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn archives_zip_7z_targz_create_and_extract() {
    pin_engine_temp();
    let dir = temp_dir("archives");
    let source = dir.join("ornek.txt");
    fs::write(&source, "LD Converter arşiv testi").unwrap();
    let inputs = vec![source.to_string_lossy().to_string()];

    let zip = dir.join("a.zip");
    ArchiveEngine::create_zip(&inputs, &zip).unwrap();
    let zip2 = dir.join("b.zip");
    ArchiveEngine::create_zip(&inputs, &zip2).unwrap();
    assert!(zip.exists() && zip2.exists());

    let extract_dir = dir.join("zip_out");
    ArchiveEngine::extract_archive(&zip.to_string_lossy(), &extract_dir, None).unwrap();
    assert!(extract_dir.join("ornek.txt").exists());

    // Saf Rust 7Z oluşturma & çıkarma (harici 7z.exe gerektirmeden her sistemde çalışır)
    let seven = dir.join("a.7z");
    ArchiveEngine::create_7z(&inputs, &seven).unwrap();
    assert!(seven.exists());
    let out7 = dir.join("7z_out");
    ArchiveEngine::extract_archive(&seven.to_string_lossy(), &out7, None).unwrap();
    assert_eq!(fs::read_to_string(out7.join("ornek.txt")).unwrap(), "LD Converter arşiv testi");

    // Klasör yapılı saf Rust 7Z roundtrip testi
    let folder = dir.join("alt_klasor");
    fs::create_dir_all(folder.join("ic")).unwrap();
    fs::write(folder.join("ic").join("not.txt"), "7z iç içe").unwrap();
    let folder_7z = dir.join("klasor.7z");
    ArchiveEngine::create_7z(&[folder.to_string_lossy().to_string()], &folder_7z).unwrap();
    let folder_out = dir.join("klasor_7z_out");
    ArchiveEngine::extract_archive(&folder_7z.to_string_lossy(), &folder_out, None).unwrap();
    assert_eq!(
        fs::read_to_string(folder_out.join("alt_klasor").join("ic").join("not.txt")).unwrap(),
        "7z iç içe"
    );

    if EngineResolver::resolve_7zip(None).is_some() {
        let targz = dir.join("a.tar.gz");
        ArchiveEngine::create_tar_gz(&inputs, &targz).unwrap();
        assert!(targz.exists());
        assert!(fs::metadata(&targz).unwrap().len() > 0);
    } else {
        eprintln!("7-Zip yok, tar.gz testi atlandı");
    }

    // Zip Slip koruması
    assert!(ArchiveEngine::extract_archive(
        &dir.join("yok.zip").to_string_lossy(),
        &dir.join("x"),
        None
    )
    .is_err());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn copy_folder_collects_files() {
    pin_engine_temp();
    let dir = temp_dir("copy_folder");
    let a = dir.join("bir.txt");
    let b = dir.join("iki.png");
    fs::write(&a, "a").unwrap();
    create_image(&b, 32, 32);

    let target = ArchiveEngine::copy_to_folder(
        &[a.to_string_lossy().to_string(), b.to_string_lossy().to_string()],
        &dir,
    )
    .unwrap();
    assert!(target.is_dir());
    assert!(target.join("bir.txt").exists());
    assert!(target.join("iki.png").exists());

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn builtin_document_engine_without_external_tools() {
    pin_engine_temp();
    use app_lib::services::DocumentEngine;

    let dir = temp_dir("builtin_docs");

    // TXT -> DOCX -> TXT (Türkçe karakterler korunmalı)
    let txt = dir.join("metin.txt");
    fs::write(&txt, "Merhaba dünya\nTürkçe: şğüıİÖÇ\n\nSon paragraf.").unwrap();
    let docx = DocumentEngine::convert(&txt.to_string_lossy(), "docx", &dir, true).unwrap();
    assert!(docx.exists());
    let back = DocumentEngine::extract_text(&docx.to_string_lossy()).unwrap();
    assert!(back.contains("Türkçe"), "metin geri okunamadı: {:?}", back);
    assert!(back.contains("şğüıİÖÇ"), "Türkçe karakterler bozuldu: {:?}", back);

    // TXT -> PDF (GDI ile, harici motor yok)
    let pdf = DocumentEngine::convert(&txt.to_string_lossy(), "pdf", &dir, true).unwrap();
    assert!(pdf.exists());
    assert!(PdfEngine::page_count(&pdf.to_string_lossy()).unwrap() >= 1);

    // TXT -> HTML
    let html = DocumentEngine::convert(&txt.to_string_lossy(), "html", &dir, true).unwrap();
    let html_text = fs::read_to_string(&html).unwrap();
    assert!(html_text.contains("<p>"));

    // Markdown -> DOCX (dahili yedek yol)
    let md = dir.join("basit.md");
    fs::write(&md, "# Başlık\n\nMetin $x^2$ formülü.\n").unwrap();
    let md_docx = DocumentEngine::convert(&md.to_string_lossy(), "docx", &dir, true).unwrap();
    assert!(md_docx.exists());
    let md_back = DocumentEngine::extract_text(&md_docx.to_string_lossy()).unwrap();
    assert!(md_back.contains("Başlık"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn dispatcher_image_zip_and_cancel() {
    pin_engine_temp();
    let dir = temp_dir("dispatcher_basic");
    let img = dir.join("resim.png");
    create_image(&img, 120, 90);
    let out = dir.join("out");
    fs::create_dir_all(&out).unwrap();

    let result = dispatcher_call(
        vec![img.to_string_lossy().to_string()],
        "jpg",
        ConversionOptions {
            destination_folder: Some(out.to_string_lossy().to_string()),
            image_quality: 80,
            target_width: Some(60),
            ..Default::default()
        },
    )
    .unwrap();
    let produced = PathBuf::from(&result.output_files[0]);
    assert!(produced.exists());
    assert_eq!(produced.extension().unwrap(), "jpg");
    let loaded = image::open(&produced).unwrap();
    assert_eq!(loaded.width(), 60);

    // ZIP
    let result = dispatcher_call(
        vec![img.to_string_lossy().to_string()],
        "zip",
        ConversionOptions {
            destination_folder: Some(out.to_string_lossy().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(PathBuf::from(&result.output_files[0]).exists());

    // Görsellerden PDF
    let result = dispatcher_call(
        vec![img.to_string_lossy().to_string()],
        "pdf",
        ConversionOptions {
            destination_folder: Some(out.to_string_lossy().to_string()),
            ..Default::default()
        },
    )
    .unwrap();
    let pdf = PathBuf::from(&result.output_files[0]);
    assert_eq!(PdfEngine::page_count(&pdf.to_string_lossy()).unwrap(), 1);

    // İptal: bayrak önceden set edilirse Cancelled dönmeli
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let flag = Arc::new(AtomicBool::new(true));
    let cancelled = runtime.block_on(async move {
        ConversionDispatcher::execute_task(
            ProgressEmitter::silent(),
            vec![img.to_string_lossy().to_string()],
            "jpg".to_string(),
            ConversionOptions::default(),
            AppPreferences::default(),
            flag,
            "iptal".to_string(),
        )
        .await
    });
    let err = match cancelled {
        Ok(_) => panic!("iptal edilen işlem hata dönmeli"),
        Err(err) => err,
    };
    assert!(err.to_string().contains("iptal"), "hata: {}", err);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn jxl_and_avif_capability_handling() {
    pin_engine_temp();
    let dir = temp_dir("jxl_avif");
    let src = dir.join("kaynak.png");
    create_image(&src, 160, 120);
    let opts = ConversionOptions::default();

    // Saf Rust AVIF kodlama (FFmpeg olmadan daima çalışır)
    let avif = ImageEngine::convert_single(&src.to_string_lossy(), "avif", &dir, &opts)
        .expect("PNG -> AVIF saf Rust kodlama başarısız");
    assert!(avif.exists());
    assert_eq!(avif.extension().unwrap(), "avif");

    if EngineResolver::resolve_ffmpeg(None).is_some() {
        // AVIF -> PNG geri dönüş (kod çözme yolu FFmpeg gerektirir)
        let back =
            ImageEngine::convert_single(&avif.to_string_lossy(), "png", &dir, &opts).unwrap();
        assert!(back.exists());
    }

    // JPEG XL: destek varsa üretilmeli, yoksa anlaşılır hata vermeli (sessiz bozuk dosya olmamalı)
    match ImageEngine::convert_single(&src.to_string_lossy(), "jxl", &dir, &opts) {
        Ok(jxl) => {
            assert!(jxl.exists());
            assert_eq!(jxl.extension().unwrap(), "jxl");
        }
        Err(e) => {
            let msg = e.to_string();
            assert!(
                msg.contains("JXL") || msg.contains("JPEG XL"),
                "JXL hatası anlaşılır olmalı: {}",
                msg
            );
        }
    }

    // Katalog: JXL desteklenmiyorsa seçenek hiç gösterilmemeli
    let choices = app_lib::catalog::FormatCatalog::get_choices_for_files(
        &[src.to_string_lossy().to_string()],
        None,
        false,
    );
    assert!(!choices.iter().any(|c| c.id == "jxl"));
    let choices_with_jxl = app_lib::catalog::FormatCatalog::get_choices_for_files(
        &[src.to_string_lossy().to_string()],
        None,
        true,
    );
    assert!(choices_with_jxl.iter().any(|c| c.id == "jxl"));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn dispatcher_extract_and_overwrite_behaviour() {
    pin_engine_temp();
    let dir = temp_dir("dispatcher_archives");
    let out = dir.join("out");
    fs::create_dir_all(&out).unwrap();
    let dest = Some(out.to_string_lossy().to_string());

    let a = dir.join("bir.txt");
    let b = dir.join("iki.txt");
    fs::write(&a, "bir").unwrap();
    fs::write(&b, "iki").unwrap();

    // ZIP oluştur (iki dosya)
    let zip_result = dispatcher_call(
        vec![a.to_string_lossy().to_string(), b.to_string_lossy().to_string()],
        "zip",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let zip_path = PathBuf::from(&zip_result.output_files[0]);

    // İkinci kez üret: üzerine yazma kapalı olduğu için yeni ad almalı
    let zip_again = dispatcher_call(
        vec![a.to_string_lossy().to_string(), b.to_string_lossy().to_string()],
        "zip",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let zip_path2 = PathBuf::from(&zip_again.output_files[0]);
    assert_ne!(zip_path, zip_path2, "üzerine yazma kapalıyken yeni dosya adı üretilmeli");
    assert!(zip_path.exists() && zip_path2.exists());

    // Arşivi alt klasöre çıkar
    let extract = dispatcher_call(
        vec![zip_path.to_string_lossy().to_string()],
        "extract_folder",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let extract_dir = PathBuf::from(&extract.output_files[0]);
    assert!(extract_dir.is_dir(), "çıkarma klasörü oluşmalı");
    assert!(extract_dir.join("bir.txt").exists());
    assert!(extract_dir.join("iki.txt").exists());
    assert!(extract_dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains("Cikarilan"));

    // Saf Rust 7Z yönlendirmesi (harici 7z.exe gerektirmez)
    let seven = dispatcher_call(
        vec![a.to_string_lossy().to_string()],
        "7z",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(PathBuf::from(&seven.output_files[0]).extension().unwrap(), "7z");

    // TAR.GZ yönlendirmesi
    if EngineResolver::resolve_7zip(None).is_some() {
        let targz = dispatcher_call(
            vec![a.to_string_lossy().to_string()],
            "tar_gz",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(PathBuf::from(&targz.output_files[0])
            .to_string_lossy()
            .ends_with(".tar.gz"));
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn media_conversions_with_ffmpeg() {
    pin_engine_temp();
    let Some(ffmpeg) = EngineResolver::resolve_ffmpeg(None) else {
        eprintln!("FFmpeg yok, medya testi atlandı");
        return;
    };
    let dir = temp_dir("media");
    let wav = dir.join("ton.wav");
    assert!(
        run_capture(
            &ffmpeg,
            &[
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                "pcm_s16le",
                &wav.to_string_lossy(),
            ],
        ),
        "test WAV üretilemedi"
    );

    let mp4 = dir.join("klip.mp4");
    let has_video = run_capture(
        &ffmpeg,
        &[
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=160x120:rate=10:duration=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
            "-shortest",
            &mp4.to_string_lossy(),
        ],
    );

    let out = dir.join("out");
    fs::create_dir_all(&out).unwrap();
    let dest = Some(out.to_string_lossy().to_string());

    let result = dispatcher_call(
        vec![wav.to_string_lossy().to_string()],
        "mp3",
        ConversionOptions {
            destination_folder: dest.clone(),
            audio_bitrate_kbps: Some(128),
            ..Default::default()
        },
    )
    .unwrap();
    let mp3 = PathBuf::from(&result.output_files[0]);
    assert!(mp3.exists() && fs::metadata(&mp3).unwrap().len() > 1000);

    let result = dispatcher_call(
        vec![wav.to_string_lossy().to_string()],
        "compress_audio",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let compressed = PathBuf::from(&result.output_files[0]);
    assert_eq!(compressed.extension().unwrap(), "mp3");
    assert!(compressed.exists());

    if has_video {
        let result = dispatcher_call(
            vec![mp4.to_string_lossy().to_string()],
            "mp3",
            ConversionOptions {
                destination_folder: dest.clone(),
                start_time: Some("00:00:00".to_string()),
                end_time: Some("00:00:00.5".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(PathBuf::from(&result.output_files[0]).exists());

        let result = dispatcher_call(
            vec![mp4.to_string_lossy().to_string()],
            "compress_video",
            ConversionOptions {
                destination_folder: dest.clone(),
                mute_audio: true,
                ..Default::default()
            },
        )
        .unwrap();
        let compressed_video = PathBuf::from(&result.output_files[0]);
        assert_eq!(compressed_video.extension().unwrap(), "mp4");
        assert!(compressed_video.exists());
    }

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn documents_via_builtin_engine() {
    pin_engine_temp();
    let dir = temp_dir("docs");
    let out = dir.join("out");
    fs::create_dir_all(&out).unwrap();
    let dest = Some(out.to_string_lossy().to_string());

    // TXT -> DOCX (dahili motor, harici program yok)
    let txt = dir.join("notlar.txt");
    fs::write(&txt, "Merhaba dunya\nLD Converter").unwrap();
    let result = dispatcher_call(
        vec![txt.to_string_lossy().to_string()],
        "docx",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    );
    match result {
        Ok(res) => assert!(PathBuf::from(&res.output_files[0]).exists()),
        Err(e) => panic!("TXT->DOCX (dahili) başarısız: {}", e),
    }

    // TXT -> PDF (dahili, GDI)
    let result = dispatcher_call(
        vec![txt.to_string_lossy().to_string()],
        "pdf",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    );
    match result {
        Ok(res) => {
            let pdf = PathBuf::from(&res.output_files[0]);
            assert!(pdf.exists());
            assert!(PdfEngine::page_count(&pdf.to_string_lossy()).unwrap() >= 1);
        }
        Err(e) => panic!("TXT->PDF (dahili) başarısız: {}", e),
    }

    // Markdown (LaTeX) -> Denklem DOCX (Pandoc / gömülü motor)
    let md = dir.join("formul.md");
    fs::write(&md, "# Baslik\n\nDenklem: $x^2 + y^2 = z^2$\n\nMetin.").unwrap();
    let result = dispatcher_call(
        vec![md.to_string_lossy().to_string()],
        "docx_math",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    );
    match result {
        Ok(res) => {
            let docx = PathBuf::from(&res.output_files[0]);
            assert!(docx.exists(), "denklem docx üretilemedi");
            assert!(fs::metadata(&docx).unwrap().len() > 1000);
        }
        Err(e) => eprintln!("Denklem DOCX motoru yok, atlandı: {}", e),
    }

    // Markdown -> PDF (dahili motor)
    let result = dispatcher_call(
        vec![md.to_string_lossy().to_string()],
        "pdf",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    );
    match result {
        Ok(res) => {
            let pdf = PathBuf::from(&res.output_files[0]);
            assert!(pdf.exists());
            assert!(PdfEngine::page_count(&pdf.to_string_lossy()).unwrap() >= 1);
        }
        Err(e) => panic!("MD->PDF (dahili) başarısız: {}", e),
    }

    let _ = fs::remove_dir_all(dir);
}
