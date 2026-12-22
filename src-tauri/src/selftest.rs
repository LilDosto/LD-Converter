//! Kurulu uygulamanın kendi kendini sınaması: `LDConverter.exe --self-test`.
//! Arayüz (WebView2) olmadan dönüştürme motorlarını gerçek dosyalarla çalıştırır,
//! sonucu hem konsola hem rapor dosyasına yazar. Tanılama için tasarlanmıştır.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::models::{AppPreferences, ConversionOptions};
use crate::services::{
    ArchiveEngine, ConversionDispatcher, DocumentEngine, EngineResolver, OcrEngine, PdfEngine,
    PdfTools, ProgressEmitter,
};

struct Report {
    lines: String,
    passed: usize,
    failed: usize,
    skipped: usize,
}

impl Report {
    fn new() -> Self {
        Self {
            lines: String::new(),
            passed: 0,
            failed: 0,
            skipped: 0,
        }
    }

    fn line(&mut self, text: String) {
        println!("{}", text);
        self.lines.push_str(&text);
        self.lines.push_str("\r\n");
    }

    fn pass(&mut self, name: &str, detail: &str) {
        self.passed += 1;
        self.line(format!("[PASS] {} - {}", name, detail));
    }

    fn fail(&mut self, name: &str, detail: &str) {
        self.failed += 1;
        self.line(format!("[FAIL] {} - {}", name, detail));
    }

    fn skip(&mut self, name: &str, why: &str) {
        self.skipped += 1;
        self.line(format!("[SKIP] {} - {}", name, why));
    }

    fn check(&mut self, name: &str, result: Result<String, String>) {
        match result {
            Ok(detail) => self.pass(name, &detail),
            Err(err) => self.fail(name, &err),
        }
    }
}

fn temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ld_selftest_{}", uuid::Uuid::new_v4()));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn create_image(path: &Path, width: u32, height: u32) -> Result<(), String> {
    let img = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 255) as u8, (y % 255) as u8, 120])
    });
    img.save(path)
        .map_err(|e| format!("test görseli yazılamadı: {}", e))
}

fn create_dense_rgba_png(path: &Path, width: u32, height: u32) -> Result<(), String> {
    let img = image::RgbaImage::from_fn(width, height, |x, y| {
        let r = ((x.wrapping_mul(3).wrapping_add(y)) % 256) as u8;
        let g = ((x.wrapping_add(y.wrapping_mul(5))) % 256) as u8;
        let b = ((x ^ y) % 256) as u8;
        image::Rgba([r, g, b, 255])
    });
    img.save(path)
        .map_err(|e| format!("yoğun RGBA PNG yazılamadı: {}", e))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn docx_contains_omath(docx_path: &Path) -> Result<bool, String> {
    let file = fs::File::open(docx_path).map_err(|e| format!("DOCX açılamadı: {}", e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("DOCX ZIP okunamadı: {}", e))?;
    let mut entry = archive
        .by_name("word/document.xml")
        .map_err(|e| format!("word/document.xml bulunamadı: {}", e))?;
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut entry, &mut xml)
        .map_err(|e| format!("document.xml okunamadı: {}", e))?;
    Ok(xml.contains("<m:oMath"))
}

fn inspect_vector_pdf(pdf_path: &Path) -> Result<String, String> {
    let doc = lopdf::Document::load(pdf_path).map_err(|e| format!("PDF yüklenemedi: {}", e))?;
    let mut image_count = 0usize;
    let mut link_count = 0usize;
    for obj in doc.objects.values() {
        let dict_opt = obj
            .as_dict()
            .ok()
            .or_else(|| obj.as_stream().ok().map(|s| &s.dict));
        if let Some(dict) = dict_opt {
            if let Ok(subtype) = dict.get(b"Subtype").and_then(|v| v.as_name()) {
                if subtype == b"Image" {
                    image_count += 1;
                } else if subtype == b"Link" {
                    link_count += 1;
                }
            }
        }
    }
    let has_outlines = doc
        .trailer
        .get(b"Root")
        .ok()
        .and_then(|o| o.as_reference().ok())
        .and_then(|id| doc.get_dictionary(id).ok())
        .map(|cat| cat.has(b"Outlines"))
        .unwrap_or(false);

    if image_count == 0 {
        return Err("Vektör PDF içinde gömülü görsel XObject bulunamadı".to_string());
    }
    if !has_outlines {
        return Err("Vektör PDF Katalog içinde /Outlines yer imi bulunamadı".to_string());
    }
    if link_count == 0 {
        return Err("Vektör PDF içinde /Subtype /Link bağlantısı bulunamadı".to_string());
    }

    Ok(format!(
        "{} (IMAGES={}, OUTLINES=true, LINKS={})",
        pdf_path.display(),
        image_count,
        link_count
    ))
}

fn run_action(
    files: Vec<String>,
    action: &str,
    options: ConversionOptions,
) -> Result<crate::models::ConversionResult, String> {
    let runtime = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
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

fn expect_file(result: Result<crate::models::ConversionResult, String>) -> Result<String, String> {
    let result = result?;
    let first = result
        .output_files
        .first()
        .ok_or_else(|| "çıktı dosyası döndürülmedi".to_string())?;
    let path = PathBuf::from(first);
    if !path.exists() {
        return Err(format!("çıktı yok: {}", first));
    }
    Ok(format!("{} ({} bayt)", path.display(), fs::metadata(&path).map(|m| m.len()).unwrap_or(0)))
}

pub fn run() -> i32 {
    let mut report = Report::new();
    let started = std::time::Instant::now();
    let dir = temp_dir();

    report.line("=== LD Converter Kendi Kendini Sınama Raporu ===".to_string());
    report.line(format!("Sürüm: {}", env!("CARGO_PKG_VERSION")));
    report.line(format!("Yürütülebilir dosya: {}", std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()));
    report.line(format!("Test klasörü: {}", dir.display()));
    report.line(String::new());

    // --- Motorlar
    report.line("--- Motorlar ---".to_string());
    report.line(format!("FFmpeg: {:?}", EngineResolver::resolve_ffmpeg(None)));
    report.line(format!("Pandoc: {:?}", EngineResolver::resolve_pandoc(None)));
    report.line(format!("7-Zip: {:?}", EngineResolver::resolve_7zip(None)));
    report.line(format!("Tesseract: {:?}", EngineResolver::resolve_tesseract()));
    report.line("Denklem & Ofis Motoru (Dahili Rust): hazır".to_string());
    report.line(format!("PDF sayfa render (WinRT) hazır: {}", PdfTools::available()));
    report.line(format!(
        "JPEG XL desteği: {} (cjxl: {:?}, djxl: {:?})",
        EngineResolver::jxl_available(),
        EngineResolver::resolve_jxl_encoder(),
        EngineResolver::resolve_jxl_decoder()
    ));
    report.line(String::new());

    // --- Görseller
    let img_a = dir.join("a.png");
    let img_b = dir.join("b.png");
    if let Err(err) = create_image(&img_a, 320, 220) {
        report.fail("test görseli üretimi", &err);
        return 1;
    }
    if let Err(err) = create_image(&img_b, 240, 360) {
        report.fail("test görseli üretimi", &err);
        return 1;
    }
    let img_a_s = img_a.to_string_lossy().to_string();
    let img_b_s = img_b.to_string_lossy().to_string();
    let out_dir = dir.join("out");
    let _ = fs::create_dir_all(&out_dir);
    let dest = Some(out_dir.to_string_lossy().to_string());

    for format in ["jpg", "webp", "bmp", "tiff", "ico", "gif"] {
        let opts = ConversionOptions {
            destination_folder: dest.clone(),
            image_quality: 82,
            ..Default::default()
        };
        let result = run_action(vec![img_a_s.clone()], format, opts).and_then(|res| {
            let path = res.output_files.first().cloned().unwrap_or_default();
            if path.to_lowercase().ends_with(&format!(".{}", format)) {
                Ok(res)
            } else {
                Err(format!("beklenen uzantı .{}, üretilen: {}", format, path))
            }
        });
        report.check(&format!("görsel -> {}", format.to_uppercase()), expect_file(result));
    }

    let resize = run_action(
        vec![img_a_s.clone()],
        "jpg",
        ConversionOptions {
            destination_folder: dest.clone(),
            target_width: Some(100),
            ..Default::default()
        },
    )
    .and_then(|res| {
        let path = res.output_files.first().cloned().unwrap_or_default();
        let loaded = image::open(&path).map_err(|e| e.to_string())?;
        if loaded.width() == 100 {
            Ok(format!("genişlik={}", loaded.width()))
        } else {
            Err(format!("genişlik 100 olmalı, bulunan: {}", loaded.width()))
        }
    });
    report.check("yeniden boyutlandırma (100px)", resize);

    report.check(
        "görsel sıkıştırma",
        expect_file(run_action(
            vec![img_a_s.clone()],
            "compress_image",
            ConversionOptions {
                destination_folder: dest.clone(),
                image_quality: 70,
                ..Default::default()
            },
        )),
    );

    let dense_png = dir.join("dense.png");
    if let Err(err) = create_dense_rgba_png(&dense_png, 512, 512) {
        report.fail("yoğun RGBA PNG üretimi", &err);
    } else {
        let orig_len = fs::metadata(&dense_png).map(|m| m.len()).unwrap_or(0);
        let dense_s = dense_png.to_string_lossy().to_string();
        report.check(
            "PNG sıkıştırma (nicemleme)",
            run_action(
                vec![dense_s],
                "compress_image",
                ConversionOptions {
                    destination_folder: dest.clone(),
                    image_quality: 75,
                    ..Default::default()
                },
            )
            .and_then(|res| {
                let path = res
                    .output_files
                    .first()
                    .ok_or_else(|| "çıktı dosyası üretilmedi".to_string())?;
                let out_len = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                if out_len == 0 || orig_len == 0 {
                    return Err("PNG dosya boyutu 0".to_string());
                }
                let reduction = 100.0 - (out_len as f64 / orig_len as f64) * 100.0;
                if out_len * 100 <= orig_len * 60 {
                    Ok(format!(
                        "{} -> {} bayt ({:.1}% küçüldü)",
                        orig_len, out_len, reduction
                    ))
                } else {
                    Err(format!(
                        "PNG yeterince sıkışmadı: {} -> {} bayt ({:.1}%)",
                        orig_len, out_len, reduction
                    ))
                }
            }),
        );
    }

    let svg_file = dir.join("test.svg");
    let _ = fs::write(
        &svg_file,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50" viewBox="0 0 100 50"><rect width="100" height="50" fill="#1e88e5"/><circle cx="50" cy="25" r="18" fill="#ffffff"/></svg>"##,
    );
    let svg_s = svg_file.to_string_lossy().to_string();
    report.check(
        "SVG -> PNG (1024px+)",
        run_action(
            vec![svg_s.clone()],
            "png",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )
        .and_then(|res| {
            let path = res
                .output_files
                .first()
                .ok_or_else(|| "SVG->PNG çıktısı yok".to_string())?;
            let loaded = image::open(path).map_err(|e| format!("SVG->PNG açılamadı: {}", e))?;
            if loaded.width() >= 1024 || loaded.height() >= 1024 {
                Ok(format!("{}x{}", loaded.width(), loaded.height()))
            } else {
                Err(format!(
                    "küçük SVG en az 1024px ölçeklenmeliydi, bulunan: {}x{}",
                    loaded.width(),
                    loaded.height()
                ))
            }
        }),
    );

    report.check(
        "SVG -> PDF",
        expect_file(run_action(
            vec![svg_s],
            "pdf",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        ))
        .and_then(|detail| {
            let pdf = detail.split(" (").next().unwrap_or("").to_string();
            match PdfEngine::page_count(&pdf) {
                Ok(1) => Ok(detail),
                Ok(other) => Err(format!("sayfa sayısı 1 olmalı, bulunan: {}", other)),
                Err(e) => Err(e.to_string()),
            }
        }),
    );

    // --- PDF
    report.check(
        "görseller -> PDF",
        expect_file(run_action(
            vec![img_a_s.clone(), img_b_s.clone()],
            "pdf",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        ))
        .and_then(|detail| {
            let pdf = detail.split(" (").next().unwrap_or("").to_string();
            match PdfEngine::page_count(&pdf) {
                Ok(2) => Ok(detail),
                Ok(other) => Err(format!("sayfa sayısı 2 olmalı, bulunan: {}", other)),
                Err(e) => Err(e.to_string()),
            }
        }),
    );

    let single_pdf = out_dir.join("tek.pdf");
    let _ = PdfEngine::merge(std::slice::from_ref(&img_a_s), &single_pdf, &ConversionOptions::default());

    report.check(
        "PDF birleştirme (PDF + görsel)",
        expect_file(run_action(
            vec![
                single_pdf.to_string_lossy().to_string(),
                img_b_s.clone(),
            ],
            "pdf_merge",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )),
    );

    report.check(
        "PDF sayfalarını ayırma",
        run_action(
            vec![single_pdf.to_string_lossy().to_string()],
            "pdf_split",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )
        .and_then(|res| {
            if res.output_files.is_empty() {
                Err("çıktı yok".to_string())
            } else {
                Ok(format!("{} sayfa dosyası", res.output_files.len()))
            }
        }),
    );

    report.check(
        "PDF döndürme + sayfa aralığı",
        expect_file(run_action(
            vec![single_pdf.to_string_lossy().to_string()],
            "pdf_split",
            ConversionOptions {
                destination_folder: dest.clone(),
                pdf_rotate_degrees: Some(90),
                pdf_page_range: Some("1".to_string()),
                ..Default::default()
            },
        )),
    );

    // Metin katmanlı PDF üret (harici araç gerekmez: dahili minimal PDF yazıcı)
    let mut text_pdf: Option<PathBuf> = None;
    let fixture_pdf = dir.join("metin.pdf");
    match PdfEngine::write_simple_text_pdf(
        "MERHABA LD CONVERTER\nDenklem: $x^2 + y^2 = z^2$",
        &fixture_pdf,
    ) {
        Ok(path) => text_pdf = Some(path),
        Err(err) => report.fail("test PDF üretimi", &err.to_string()),
    }

    match &text_pdf {
        Some(pdf) => {
            let pdf_s = pdf.to_string_lossy().to_string();
            report.check(
                "PDF -> TXT (metin çıkarma)",
                expect_file(run_action(
                    vec![pdf_s.clone()],
                    "pdf_to_txt",
                    ConversionOptions {
                        destination_folder: dest.clone(),
                        ..Default::default()
                    },
                ))
                .and_then(|detail| {
                    let path = detail.split(" (").next().unwrap_or("").to_string();
                    let content = fs::read_to_string(&path).unwrap_or_default().to_lowercase();
                    if content.contains("merhaba") {
                        Ok(detail)
                    } else {
                        Err(format!("metin bulunamadı; içerik: {:?}", content.chars().take(80).collect::<String>()))
                    }
                }),
            );

            report.check(
                "PDF -> DOCX",
                expect_file(run_action(
                    vec![pdf_s.clone()],
                    "pdf_to_docx",
                    ConversionOptions {
                        destination_folder: dest.clone(),
                        ..Default::default()
                    },
                )),
            );

            report.check(
                "PDF -> Denklem DOCX (<m:oMath>)",
                run_action(
                    vec![pdf_s.clone()],
                    "pdf_to_math_docx",
                    ConversionOptions {
                        destination_folder: dest.clone(),
                        ..Default::default()
                    },
                )
                .and_then(|res| {
                    let path = res
                        .output_files
                        .first()
                        .ok_or_else(|| "DOCX çıktısı yok".to_string())?;
                    if docx_contains_omath(Path::new(path))? {
                        Ok(format!("{} (<m:oMath> doğrulandı)", path))
                    } else {
                        Err("word/document.xml içinde <m:oMath bulunamadı".to_string())
                    }
                }),
            );

            report.check(
                "PDF -> PNG (WinRT/sayfa rasterleştirme)",
                run_action(
                    vec![pdf_s.clone()],
                    "pdf_to_images",
                    ConversionOptions {
                        destination_folder: dest.clone(),
                        ..Default::default()
                    },
                )
                .and_then(|res| {
                    let path = res
                        .output_files
                        .first()
                        .ok_or_else(|| "PDF->PNG çıktısı yok".to_string())?;
                    let loaded =
                        image::open(path).map_err(|e| format!("PNG açılamadı: {}", e))?;
                    if loaded.width() > 0 && loaded.height() > 0 {
                        Ok(format!("{} ({}x{})", path, loaded.width(), loaded.height()))
                    } else {
                        Err("geçersiz PNG boyutu".to_string())
                    }
                }),
            );
        }
        None => {
            report.skip("PDF -> TXT", "test PDF üretilemedi");
            report.skip("PDF -> DOCX", "test PDF üretilemedi");
            report.skip("PDF -> Denklem DOCX (<m:oMath>)", "test PDF üretilemedi");
            report.skip("PDF -> PNG", "test PDF üretilemedi");
        }
    }

    report.check(
        "PDF sıkıştırma (pdf_compress)",
        run_action(
            vec![single_pdf.to_string_lossy().to_string()],
            "pdf_compress",
            ConversionOptions {
                destination_folder: dest.clone(),
                image_quality: 65,
                ..Default::default()
            },
        )
        .and_then(|res| {
            let path = res
                .output_files
                .first()
                .ok_or_else(|| "sıkıştırılmış PDF yok".to_string())?;
            let pages = PdfEngine::page_count(path).map_err(|e| e.to_string())?;
            let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if pages == 0 || bytes == 0 {
                Err("sıkıştırılmış PDF geçersiz".to_string())
            } else {
                Ok(format!("{} ({} sayfa, {} bayt)", path, pages, bytes))
            }
        }),
    );

    // --- OCR
    let ocr_image = dir.join("ocr.png");
    let ocr_ready = create_text_image(&ocr_image);
    if ocr_ready {
        let ocr_result = OcrEngine::recognize_image(&ocr_image.to_string_lossy());
        match ocr_result {
            Ok(text) => report.pass("OCR metin tanıma", &format!("tanınan: {:?}", text.lines().next().unwrap_or(""))),
            Err(err) => report.fail("OCR metin tanıma", &err.to_string()),
        }
        report.check(
            "görsel -> TXT (OCR)",
            expect_file(run_action(
                vec![ocr_image.to_string_lossy().to_string()],
                "img_to_txt",
                ConversionOptions {
                    destination_folder: dest.clone(),
                    ..Default::default()
                },
            )),
        );
        report.check(
            "görsel -> DOCX (OCR)",
            expect_file(run_action(
                vec![ocr_image.to_string_lossy().to_string()],
                "img_to_docx",
                ConversionOptions {
                    destination_folder: dest.clone(),
                    ..Default::default()
                },
            )),
        );
    } else {
        report.skip("OCR metin tanıma", "test görseli üretilemedi");
        report.skip("görsel -> TXT (OCR)", "test görseli üretilemedi");
        report.skip("görsel -> DOCX (OCR)", "test görseli üretilemedi");
    }

    // --- Arşivler
    let zip_path = out_dir.join("arsiv_self.zip");
    match ArchiveEngine::create_zip(std::slice::from_ref(&img_a_s), &zip_path) {
        Ok(_) => report.pass("ZIP oluşturma", &zip_path.display().to_string()),
        Err(e) => report.fail("ZIP oluşturma", &e.to_string()),
    }
    report.check(
        "ZIP çıkarma",
        run_action(
            vec![zip_path.to_string_lossy().to_string()],
            "extract_folder",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )
        .and_then(|res| {
            let dir = res.output_files.first().cloned().ok_or("çıktı yok")?;
            if Path::new(&dir).is_dir() {
                Ok(dir)
            } else {
                Err("çıkarma klasörü oluşmadı".to_string())
            }
        }),
    );

    let sevenz_res = run_action(
        vec![img_a_s.clone()],
        "7z",
        ConversionOptions {
            destination_folder: dest.clone(),
            ..Default::default()
        },
    );
    match &sevenz_res {
        Ok(res) => {
            if let Some(archive_file) = res.output_files.first() {
                let sz = fs::metadata(archive_file).map(|m| m.len()).unwrap_or(0);
                report.pass(
                    "7Z oluşturma (saf Rust)",
                    &format!("{} ({} bayt)", archive_file, sz),
                );
                report.check(
                    "7Z çıkarma (saf Rust)",
                    run_action(
                        vec![archive_file.clone()],
                        "extract_folder",
                        ConversionOptions {
                            destination_folder: dest.clone(),
                            ..Default::default()
                        },
                    )
                    .and_then(|ext| {
                        let out_dir_p = ext
                            .output_files
                            .first()
                            .ok_or_else(|| "çıkarma klasörü döndürülmedi".to_string())?;
                        let has_files = fs::read_dir(out_dir_p)
                            .map(|mut rd| rd.next().is_some())
                            .unwrap_or(false);
                        if Path::new(out_dir_p).is_dir() && has_files {
                            Ok(out_dir_p.clone())
                        } else {
                            Err("7Z çıkarma klasörü boş".to_string())
                        }
                    }),
                );
            } else {
                report.fail("7Z oluşturma (saf Rust)", "çıktı dosyası yok");
                report.skip("7Z çıkarma (saf Rust)", "7Z üretilemedi");
            }
        }
        Err(e) => {
            report.fail("7Z oluşturma (saf Rust)", e);
            report.skip("7Z çıkarma (saf Rust)", "7Z üretilemedi");
        }
    }

    report.check(
        "TAR.GZ oluşturma (saf Rust)",
        expect_file(run_action(
            vec![img_a_s.clone()],
            "tar_gz",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )),
    );

    report.check(
        "klasöre toplama",
        run_action(
            vec![img_a_s.clone(), img_b_s.clone()],
            "copy_folder",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )
        .and_then(|res| {
            let dir = res.output_files.first().cloned().ok_or("çıktı yok")?;
            if Path::new(&dir).is_dir() {
                Ok(dir)
            } else {
                Err("klasör oluşmadı".to_string())
            }
        }),
    );

    // --- Medya
    if let Some(ffmpeg) = EngineResolver::resolve_ffmpeg(None) {
        let wav = dir.join("ton.wav");
        let mut cmd = std::process::Command::new(&ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let ok = cmd
            .arg("-y")
            .arg("-f")
            .arg("lavfi")
            .arg("-i")
            .arg("sine=frequency=440:duration=1")
            .arg("-c:a")
            .arg("pcm_s16le")
            .arg(&wav)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && wav.exists() {
            report.check(
                "WAV -> MP3",
                expect_file(run_action(
                    vec![wav.to_string_lossy().to_string()],
                    "mp3",
                    ConversionOptions {
                        destination_folder: dest.clone(),
                        ..Default::default()
                    },
                )),
            );
            report.check(
                "ses sıkıştırma",
                expect_file(run_action(
                    vec![wav.to_string_lossy().to_string()],
                    "compress_audio",
                    ConversionOptions {
                        destination_folder: dest.clone(),
                        ..Default::default()
                    },
                )),
            );
        } else {
            report.skip("WAV -> MP3", "test WAV üretilemedi");
            report.skip("ses sıkıştırma", "test WAV üretilemedi");
        }
    } else {
        report.skip("WAV -> MP3", "FFmpeg yok");
        report.skip("ses sıkıştırma", "FFmpeg yok");
    }

    // --- Belgeler (tamamı dahili motor; harici program gerekmez)
    let doc_txt = dir.join("belge.txt");
    let _ = fs::write(&doc_txt, "Merhaba dunya\nLD Converter self test");
    report.check(
        "TXT -> DOCX",
        expect_file(run_action(
            vec![doc_txt.to_string_lossy().to_string()],
            "docx",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )),
    );

    let md = dir.join("formul.md");
    let _ = fs::write(&md, "# Baslik\n\nDenklem: $x^2 + y^2 = z^2$\n");
    report.check(
        "MD -> Denklem DOCX (<m:oMath>)",
        run_action(
            vec![md.to_string_lossy().to_string()],
            "docx_math",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )
        .and_then(|res| {
            let path = res
                .output_files
                .first()
                .ok_or_else(|| "MD->DOCX çıktısı yok".to_string())?;
            if docx_contains_omath(Path::new(path))? {
                Ok(format!("{} (<m:oMath> doğrulandı)", path))
            } else {
                Err("word/document.xml içinde <m:oMath bulunamadı".to_string())
            }
        }),
    );

    report.check(
        "MD -> PDF (dahili)",
        expect_file(run_action(
            vec![md.to_string_lossy().to_string()],
            "pdf",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )),
    );

    let html_file = dir.join("rapor.html");
    let img_bytes = fs::read(&img_a).unwrap_or_default();
    let img_b64 = encode_base64(&img_bytes);
    let html_body = format!(
        "<!DOCTYPE html><html><body>\
        <h1>Kurumsal Özet &amp; Test</h1>\
        <p>Bağlantı: <a href=\"https://github.com/LilDosto/LD-Converter\">LD Web</a></p>\
        <table><tr><th>Alan</th><th>Durum</th></tr><tr><td>Vektör</td><td>Hazır</td></tr></table>\
        <p><img src=\"data:image/png;base64,{}\" alt=\"logo\"/></p>\
        </body></html>",
        img_b64
    );
    let _ = fs::write(&html_file, html_body);
    report.check(
        "HTML -> Vektör PDF (IMAGES >= 1)",
        run_action(
            vec![html_file.to_string_lossy().to_string()],
            "pdf",
            ConversionOptions {
                destination_folder: dest.clone(),
                ..Default::default()
            },
        )
        .and_then(|res| {
            let path = res
                .output_files
                .first()
                .ok_or_else(|| "HTML->PDF çıktısı yok".to_string())?;
            inspect_vector_pdf(Path::new(path))
        }),
    );

    // --- Dahili motor (harici program kurmadan çalışan yollar)
    report.line(String::new());
    report.line("--- Dahili (kurulum gerektirmeyen) motor ---".to_string());

    let builtin_txt = dir.join("dahili_kaynak.txt");
    let _ = fs::write(
        &builtin_txt,
        "LD Converter dahili motor testi\nTürkçe karakterler: şğüıİÖÇ\n\nÜçüncü paragraf.",
    );
    let builtin_txt_s = builtin_txt.to_string_lossy().to_string();

    report.check(
        "TXT -> PDF (dahili, GDI)",
        DocumentEngine::convert(&builtin_txt_s, "pdf", &dir, true)
            .map_err(|e| e.to_string())
            .and_then(|path| {
                let pages = PdfEngine::page_count(&path.to_string_lossy())
                    .map_err(|e| e.to_string())?;
                if pages == 0 {
                    Err("PDF sayfası üretilmedi".to_string())
                } else {
                    Ok(format!("{} ({} sayfa)", path.display(), pages))
                }
            }),
    );

    let builtin_docx = DocumentEngine::convert(&builtin_txt_s, "docx", &dir, true);
    report.check(
        "TXT -> DOCX (dahili)",
        builtin_docx
            .map_err(|e| e.to_string())
            .and_then(|path| {
                let text = DocumentEngine::extract_text(&path.to_string_lossy())
                    .map_err(|e| e.to_string())?;
                if text.contains("Türkçe") && text.contains("dahili motor") {
                    Ok(path.display().to_string())
                } else {
                    Err(format!("metin geri okunamadı: {:?}", text.chars().take(60).collect::<String>()))
                }
            }),
    );

    report.check(
        "TXT -> HTML (dahili)",
        DocumentEngine::convert(&builtin_txt_s, "html", &dir, true)
            .map(|path| path.display().to_string())
            .map_err(|e| e.to_string()),
    );

    match &text_pdf {
        Some(pdf) => {
            let pdf_s = pdf.to_string_lossy().to_string();
            report.check(
                "PDF -> TXT (dahili çözücü)",
                crate::services::pdf_text::extract_pages(&pdf_s)
                    .map_err(|e| e.to_string())
                    .and_then(|pages| {
                        let text = pages.join("\n");
                        if text.to_lowercase().contains("merhaba") {
                            Ok(format!("{} sayfa, metin okundu", pages.len()))
                        } else {
                            Err(format!(
                                "metin bulunamadı: {:?}",
                                text.chars().take(60).collect::<String>()
                            ))
                        }
                    }),
            );
        }
        None => report.skip("PDF -> TXT (dahili çözücü)", "test PDF üretilemedi"),
    }

    #[cfg(windows)]
    report.check(
        "Metin -> görüntü (GDI)",
        crate::services::gdi_render::render_text_pages("LD Converter GDI testi", 26, 800, 600, 40)
            .map(|pages| format!("{} sayfa çizildi", pages.len()))
            .map_err(|e| e.to_string()),
    );

    // --- Özet
    report.line(String::new());
    let mut summary = String::new();
    let _ = write!(
        summary,
        "ÖZET: {} başarılı, {} başarısız, {} atlandı ({} ms)",
        report.passed,
        report.failed,
        report.skipped,
        started.elapsed().as_millis()
    );
    report.line(summary);

    let report_path = std::env::var("LD_SELFTEST_REPORT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("ld_selftest_report.txt"));
    let _ = fs::write(&report_path, &report.lines);
    println!("Rapor dosyası: {}", report_path.display());

    let _ = fs::remove_dir_all(&dir);

    if report.failed > 0 {
        1
    } else {
        0
    }
}

/// OCR testi için metin görseli üretir (Windows GDI dahili yolu).
fn create_text_image(output: &Path) -> bool {
    #[cfg(windows)]
    {
        if let Ok(pages) = crate::services::gdi_render::render_text_pages(
            "MERHABA DUNYA\nLD CONVERTER 2026",
            64,
            1000,
            260,
            30,
        ) {
            if let Some(first) = pages.first() {
                if first.save(output).is_ok() && output.exists() {
                    return true;
                }
            }
        }
    }

    #[cfg(not(windows))]
    let _ = output;
    false
}
