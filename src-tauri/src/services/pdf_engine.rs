use std::path::{Path, PathBuf};

use lopdf::{dictionary, Document, Object, ObjectId, Stream};

use crate::error::{AppError, AppResult};
use crate::models::ConversionOptions;

/// Sayfa numarası + metin çiftleri.
pub type PageText = Vec<(u32, String)>;

/// (sayfalar, metin katmanı boş sayfa numaraları)
pub type ExtractedText = (PageText, Vec<u32>);

pub struct PdfEngine;

impl PdfEngine {
    fn load(path: &str) -> AppResult<Document> {
        let mut doc = Document::load(path).map_err(|e| {
            let msg = e.to_string();
            if msg.to_lowercase().contains("encrypt") || msg.to_lowercase().contains("password") {
                AppError::Pdf(format!(
                    "'{}' PDF dosyası şifre korumalı. Şifreli PDF'ler desteklenmiyor.",
                    Path::new(path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(path)
                ))
            } else {
                AppError::Pdf(format!("PDF yüklenemedi ({}): {}", path, msg))
            }
        })?;

        // lopdf `load` şifre çözmez: /Encrypt silinirse içerik sessizce bozulur.
        // Boş kullanıcı parolası (yalnız izin kısıtlaması) çözülebilir; gerçek
        // parola gerekiyorsa net hata ver, şifreyi asla sadece silme.
        if doc.is_encrypted() && doc.decrypt("").is_err() {
            return Err(AppError::Pdf(format!(
                "'{}' PDF dosyası şifre korumalı, önce 'PDF Şifre Aç' aracını kullanın",
                Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(path)
            )));
        }

        Ok(doc)
    }

    // ---------------------------------------------------------------- merge
    pub fn merge(
        input_paths: &[String],
        output_path: &Path,
        options: &ConversionOptions,
    ) -> AppResult<PathBuf> {
        if input_paths.is_empty() {
            return Err(AppError::Pdf("Birleştirilecek dosya listesi boş".to_string()));
        }

        let rotate_deg = Self::normalize_rotation(options.pdf_rotate_degrees.unwrap_or(0) as i64);
        let mut document = Document::with_version("1.5");
        let pages_id = document.new_object_id();
        let catalog_id = document.new_object_id();
        let mut page_ids: Vec<ObjectId> = Vec::new();
        let mut max_id: u32 = 1;

        for path in input_paths {
            if crate::catalog::FormatCatalog::is_image(path) {
                let page_id = Self::append_image_page(&mut document, pages_id, path, rotate_deg, options)?;
                page_ids.push(page_id);
            } else if crate::catalog::FormatCatalog::is_pdf(path) {
                let mut doc = Self::load(path)?;
                doc.renumber_objects_with(max_id);
                max_id = doc.max_id + 1;

                let total_pages = doc.get_pages().len();
                let selected = Self::parse_page_range(options.pdf_page_range.as_deref(), total_pages);
                let mut page_infos = Vec::new();

                {
                    let pages = doc.get_pages();
                    for (page_num, page_id) in &pages {
                        if !selected.contains(&(*page_num as usize)) {
                            continue;
                        }
                        if let Ok(Object::Dictionary(dict)) = doc.get_object(*page_id) {
                            let resources = dict
                                .get(b"Resources")
                                .ok()
                                .cloned()
                                .or_else(|| Self::inherited(&doc, dict, b"Resources"));
                            let media_box = dict
                                .get(b"MediaBox")
                                .ok()
                                .cloned()
                                .or_else(|| Self::inherited(&doc, dict, b"MediaBox"));
                            let current_rotate = dict
                                .get(b"Rotate")
                                .ok()
                                .and_then(|o| o.as_i64().ok())
                                .unwrap_or(0);
                            page_infos.push((*page_id, resources, media_box, current_rotate));
                        }
                    }
                }

                for (page_id, resources, media_box, current_rotate) in page_infos {
                    if let Ok(Object::Dictionary(dict)) = doc.get_object_mut(page_id) {
                        dict.set("Parent", Object::Reference(pages_id));
                        if let Some(res) = resources {
                            dict.set("Resources", res);
                        }
                        if let Some(mb) = media_box {
                            dict.set("MediaBox", mb);
                        }
                        let new_rotate = Self::normalize_rotation(current_rotate + rotate_deg);
                        if new_rotate != 0 {
                            dict.set("Rotate", Object::Integer(new_rotate));
                        }
                    }
                    page_ids.push(page_id);
                }

                for (obj_id, obj) in std::mem::take(&mut doc.objects) {
                    match obj.type_name().unwrap_or("") {
                        "Catalog" | "Pages" | "Outlines" | "Outline" => {}
                        _ => {
                            Self::put(&mut document, obj_id, obj);
                            max_id = max_id.max(obj_id.0);
                        }
                    }
                }
                document.max_id = document.max_id.max(max_id);
            } else {
                return Err(AppError::Pdf(format!(
                    "Desteklenmeyen birleştirme girdisi: {}",
                    Path::new(path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(path)
                )));
            }
        }

        if page_ids.is_empty() {
            return Err(AppError::Pdf(
                "Birleştirilecek geçerli bir PDF sayfası veya görsel bulunamadı.".to_string(),
            ));
        }

        let kids: Vec<Object> = page_ids.iter().map(|&id| Object::Reference(id)).collect();
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => Object::Array(kids),
                "Count" => page_ids.len() as i64,
            }),
        );
        document.objects.insert(
            catalog_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id),
            }),
        );
        document.trailer.set("Root", Object::Reference(catalog_id));

        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        document
            .save(output_path)
            .map_err(|e| AppError::Pdf(format!("Birleştirilmiş PDF kaydedilemedi: {}", e)))?;

        Ok(output_path.to_path_buf())
    }

    // ------------------------------------------------------------ image pages
    fn append_image_page(
        document: &mut Document,
        pages_id: ObjectId,
        image_path: &str,
        rotate_deg: i64,
        options: &ConversionOptions,
    ) -> AppResult<ObjectId> {
        let mut img = crate::services::image_engine::ImageEngine::open_any_image(
            Path::new(image_path),
            options,
        )?;
        let is_svg = Path::new(image_path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("svg"));
        if !is_svg {
            if let Some(w) = options.target_width {
                if w > 0 && img.width() != w {
                    let (cw, ch) = (img.width().max(1), img.height().max(1));
                    let h = ((ch as f64 / cw as f64) * w as f64).round().max(1.0) as u32;
                    img = img.resize(w, h.max(1), image::imageops::FilterType::Lanczos3);
                }
            }
        }

        let rgb = crate::services::image_engine::ImageEngine::flatten_on_white(&img);
        Self::append_image_object(
            document,
            pages_id,
            &rgb,
            rotate_deg,
            options.image_quality.clamp(10, 98),
        )
    }

    /// Bellekteki RGB görüntüyü tek sayfalık PDF sayfası olarak ekler.
    fn append_image_object(
        document: &mut Document,
        pages_id: ObjectId,
        rgb: &image::RgbImage,
        rotate_deg: i64,
        quality: u8,
    ) -> AppResult<ObjectId> {
        // JPEG olarak kodla (DCTDecode ile doğrudan gömülür, sayfa boyutu küçük kalır)
        let mut jpeg: Vec<u8> = Vec::new();
        {
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality);
            encoder
                .encode(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )
                .map_err(|e| AppError::Pdf(format!("Görsel JPEG olarak kodlanamadı: {}", e)))?;
        }

        let (img_w, img_h) = (rgb.width().max(1), rgb.height().max(1));
        let landscape = img_w > img_h;
        let page_w = if landscape { 842.0 } else { 595.0 };
        let page_h = page_w * img_h as f64 / img_w as f64;
        let page_h = page_h.max(100.0);

        let image_stream = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Image",
                "Width" => img_w as i64,
                "Height" => img_h as i64,
                "ColorSpace" => "DeviceRGB",
                "BitsPerComponent" => 8i64,
                "Filter" => "DCTDecode",
            },
            jpeg,
        );
        let image_id = document.add_object(Object::Stream(image_stream));

        let content = format!("q {} 0 0 {} 0 0 cm /Im0 Do Q", page_w, page_h);
        let content_id = document.add_object(Stream::new(
            lopdf::Dictionary::new(),
            content.into_bytes(),
        ));

        let mut xobjects = lopdf::Dictionary::new();
        xobjects.set("Im0", Object::Reference(image_id));
        let mut resources = lopdf::Dictionary::new();
        resources.set("XObject", Object::Dictionary(xobjects));

        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => Object::Reference(pages_id),
            "MediaBox" => Object::Array(vec![
                Object::Real(0.0),
                Object::Real(0.0),
                Object::Real(page_w as f32),
                Object::Real(page_h as f32),
            ]),
            "Resources" => Object::Dictionary(resources),
            "Contents" => Object::Reference(content_id),
        };
        if rotate_deg != 0 {
            page.set("Rotate", Object::Integer(rotate_deg));
        }

        Ok(document.add_object(Object::Dictionary(page)))
    }

    /// Bellekteki görüntülerden çok sayfalı PDF üretir (her görüntü bir sayfa).
    pub fn images_to_pdf(
        images: &[image::DynamicImage],
        output_path: &Path,
        quality: u8,
    ) -> AppResult<PathBuf> {
        if images.is_empty() {
            return Err(AppError::Pdf("PDF için görüntü listesi boş".to_string()));
        }

        let mut document = Document::with_version("1.5");
        let pages_id = document.new_object_id();
        let catalog_id = document.new_object_id();
        let mut page_ids = Vec::new();

        for img in images {
            let rgb = img.to_rgb8();
            page_ids.push(Self::append_image_object(
                &mut document,
                pages_id,
                &rgb,
                0,
                quality,
            )?);
        }

        let kids: Vec<Object> = page_ids.iter().map(|&id| Object::Reference(id)).collect();
        document.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => Object::Array(kids),
                "Count" => page_ids.len() as i64,
            }),
        );
        document.objects.insert(
            catalog_id,
            Object::Dictionary(dictionary! {
                "Type" => "Catalog",
                "Pages" => Object::Reference(pages_id),
            }),
        );
        document.trailer.set("Root", Object::Reference(catalog_id));

        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        document
            .save(output_path)
            .map_err(|e| AppError::Pdf(format!("PDF kaydedilemedi: {}", e)))?;
        Ok(output_path.to_path_buf())
    }

    // ---------------------------------------------------------------- rotate
    pub fn rotate_pdf(
        input_path: &str,
        output_path: &Path,
        degrees: i32,
    ) -> AppResult<PathBuf> {
        let mut doc = Self::load(input_path)?;
        let degrees = Self::normalize_rotation(degrees as i64);

        let pages: Vec<ObjectId> = doc.get_pages().values().cloned().collect();
        for page_id in pages {
            if let Ok(Object::Dictionary(dict)) = doc.get_object_mut(page_id) {
                let current = dict
                    .get(b"Rotate")
                    .ok()
                    .and_then(|o| o.as_i64().ok())
                    .unwrap_or(0);
                let new_rotate = Self::normalize_rotation(current + degrees);
                dict.set("Rotate", Object::Integer(new_rotate));
            }
        }

        doc.save(output_path)
            .map_err(|e| AppError::Pdf(format!("Döndürülmüş PDF kaydedilemedi: {}", e)))?;

        Ok(output_path.to_path_buf())
    }

    // ----------------------------------------------------------------- split
    pub fn split_pdf(
        input_path: &str,
        output_dir: &Path,
        options: &ConversionOptions,
    ) -> AppResult<Vec<PathBuf>> {
        let doc = Self::load(input_path)?;

        let pages = doc.get_pages();
        let total_pages = pages.len();
        let stem = Path::new(input_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document");
        let rotate_deg = Self::normalize_rotation(options.pdf_rotate_degrees.unwrap_or(0) as i64);

        let selected_pages = Self::parse_page_range(options.pdf_page_range.as_deref(), total_pages);
        let mut outputs = Vec::new();

        for page_num in selected_pages {
            if page_num == 0 || page_num > total_pages {
                continue;
            }
            let mut single_doc = doc.clone();
            let all_pages = single_doc.get_pages();
            let pages_to_delete: Vec<u32> = all_pages
                .keys()
                .filter(|&&p| p != page_num as u32)
                .cloned()
                .collect();

            single_doc.delete_pages(&pages_to_delete);

            if rotate_deg != 0 {
                let ids: Vec<ObjectId> = single_doc.get_pages().values().cloned().collect();
                for page_id in ids {
                    if let Ok(Object::Dictionary(dict)) = single_doc.get_object_mut(page_id) {
                        let current = dict
                            .get(b"Rotate")
                            .ok()
                            .and_then(|o| o.as_i64().ok())
                            .unwrap_or(0);
                        dict.set(
                            "Rotate",
                            Object::Integer(Self::normalize_rotation(current + rotate_deg)),
                        );
                    }
                }
            }

            let out_file = Self::unique_path(
                &output_dir.join(format!("{}_sayfa_{}.pdf", stem, page_num)),
            );
            single_doc
                .save(&out_file)
                .map_err(|e| AppError::Pdf(format!("Sayfa kaydedilemedi: {}", e)))?;
            outputs.push(out_file);
        }

        Ok(outputs)
    }

    // ----------------------------------------------------------- text / OCR
    /// Sayfa numarası + metin çiftleri ve metin katmanı boş olan (taranmış) sayfalar.
    pub fn extract_text(
        input_path: &str,
        options: &ConversionOptions,
    ) -> AppResult<ExtractedText> {
        let doc = Self::load(input_path)?;
        let total_pages = doc.get_pages().len();
        let selected = Self::parse_page_range(options.pdf_page_range.as_deref(), total_pages);

        let mut pages = Vec::new();
        let mut empty_pages = Vec::new();

        for page_num in selected {
            if page_num == 0 || page_num > total_pages {
                continue;
            }
            let page_text = doc
                .extract_text(&[page_num as u32])
                .map_err(|e| AppError::Pdf(format!("Sayfa {} metni okunamadı: {}", page_num, e)))?;
            let cleaned = page_text.trim().to_string();
            if cleaned.is_empty() {
                empty_pages.push(page_num as u32);
            }
            pages.push((page_num as u32, cleaned));
        }

        Ok((pages, empty_pages))
    }

    // --------------------------------------------------------- embedded images
    /// PDF sayfası içindeki gömülü bitmap'leri çözer (taranmış PDF'ler için hızlı yol).
    pub fn extract_page_images(input_path: &str, page_num: u32) -> AppResult<Vec<image::DynamicImage>> {
        let doc = Self::load(input_path)?;
        let pages = doc.get_pages();
        let page_id = *pages
            .get(&page_num)
            .ok_or_else(|| AppError::Pdf(format!("Sayfa {} bulunamadı", page_num)))?;

        let dict = match doc.get_object(page_id) {
            Ok(Object::Dictionary(d)) => d,
            _ => return Ok(Vec::new()),
        };

        let resources = match dict
            .get(b"Resources")
            .ok()
            .cloned()
            .or_else(|| Self::inherited(&doc, dict, b"Resources"))
        {
            Some(Object::Dictionary(d)) => d,
            _ => return Ok(Vec::new()),
        };

        let xobjects = match resources.get(b"XObject").ok().and_then(|o| o.as_dict().ok()) {
            Some(d) => d.clone(),
            None => return Ok(Vec::new()),
        };

        let mut images = Vec::new();
        for (_name, value) in xobjects.iter() {
            let obj_id = match value.as_reference() {
                Ok(id) => id,
                Err(_) => continue,
            };
            let stream = match doc.get_object(obj_id) {
                Ok(Object::Stream(s)) => s,
                _ => continue,
            };
            if let Ok(decoded) = Self::decode_image_stream(stream) {
                images.push(decoded);
            }
        }

        Ok(images)
    }

    fn decode_image_stream(stream: &Stream) -> AppResult<image::DynamicImage> {
        let filter = stream
            .dict
            .get(b"Filter")
            .ok()
            .map(|o| match o {
                Object::Name(n) => String::from_utf8_lossy(n).to_string(),
                Object::Array(a) => a
                    .iter()
                    .filter_map(|i| i.as_name().ok())
                    .map(|n| String::from_utf8_lossy(n).to_string())
                    .collect::<Vec<_>>()
                    .join(","),
                _ => String::new(),
            })
            .unwrap_or_default();

        if filter.contains("DCTDecode") {
            return image::load_from_memory(&stream.content)
                .map_err(|e| AppError::Pdf(format!("JPEG görsel çözülemedi: {}", e)));
        }
        if filter.contains("JPXDecode") || filter.contains("JBIG2Decode") {
            return Err(AppError::Pdf(
                "JPX/JBIG2 görselleri desteklenmiyor".to_string(),
            ));
        }

        let data = match stream.decompressed_content() {
            Ok(data) => data,
            // Sıkıştırılmamış görsellerde filtre yok; ham içerik geçerlidir.
            Err(_) => stream.content.clone(),
        };

        let width = stream
            .dict
            .get(b"Width")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0) as u32;
        let height = stream
            .dict
            .get(b"Height")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(0) as u32;
        if width == 0 || height == 0 {
            return Err(AppError::Pdf("Görsel boyutları eksik".to_string()));
        }

        let bits = stream
            .dict
            .get(b"BitsPerComponent")
            .ok()
            .and_then(|o| o.as_i64().ok())
            .unwrap_or(8);
        if bits != 8 {
            return Err(AppError::Pdf(
                "8-bit olmayan görseller desteklenmiyor".to_string(),
            ));
        }

        let color_space = stream
            .dict
            .get(b"ColorSpace")
            .ok()
            .map(|o| match o {
                Object::Name(n) => String::from_utf8_lossy(n).to_string(),
                _ => String::new(),
            })
            .unwrap_or_default();

        let expected = width as usize * height as usize;
        match color_space.as_str() {
            "DeviceRGB" | "RGB" => {
                if data.len() < expected * 3 {
                    return Err(AppError::Pdf("Görsel verisi eksik".to_string()));
                }
                let buf = image::RgbImage::from_raw(width, height, data[..expected * 3].to_vec())
                    .ok_or_else(|| AppError::Pdf("RGB görsel oluşturulamadı".to_string()))?;
                Ok(image::DynamicImage::ImageRgb8(buf))
            }
            "DeviceGray" | "G" => {
                if data.len() < expected {
                    return Err(AppError::Pdf("Görsel verisi eksik".to_string()));
                }
                let buf = image::GrayImage::from_raw(width, height, data[..expected].to_vec())
                    .ok_or_else(|| AppError::Pdf("Gri görsel oluşturulamadı".to_string()))?;
                Ok(image::DynamicImage::ImageLuma8(buf))
            }
            _ => Err(AppError::Pdf(format!(
                "Desteklenmeyen renk uzayı: {}",
                color_space
            ))),
        }
    }
    /// Basit, metin katmanlı bir PDF üretir (tanılama/test amaçlı; harici araç gerekmez).
    pub fn write_simple_text_pdf(text: &str, output: &Path) -> AppResult<PathBuf> {
        let escaped = text
            .replace('\\', "\\\\")
            .replace('(', "\\(")
            .replace(')', "\\)");
        let content = format!("BT /F1 24 Tf 72 720 Td ({}) Tj ET", escaped);

        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), content),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_string(),
        ];

        let mut document = String::from("%PDF-1.4\n");
        let mut offsets = Vec::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            offsets.push(document.len());
            document.push_str(&format!("{} 0 obj\n{}\nendobj\n", index + 1, object));
        }
        let xref_position = document.len();
        document.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1));
        for offset in offsets {
            document.push_str(&format!("{:010} 00000 n \n", offset));
        }
        document.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref_position
        ));

        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(output, document)?;
        Ok(output.to_path_buf())
    }

    /// PDF içindeki yüksek çözünürlüklü görüntü akışlarını yeniden ölçekleyip JPEG (quality ~75)
    /// olarak sıkıştırır, varsa boş parolalı yazdırma/kopyalama kısıtlamasını (`/Encrypt`) kaldırır
    /// ve kullanılmayan PDF nesnelerini temizler (`prune_objects` + `compress`).
    /// PDF meta verisini temizler: `Info` sozlugu ve XMP (`/Metadata`) akisi.
    pub fn strip_pdf_metadata(doc: &mut Document) {
        doc.trailer.remove(b"Info");
        let metadata_ids: Vec<ObjectId> = doc
            .objects
            .iter()
            .filter_map(|(id, obj)| match obj {
                Object::Stream(stream) => stream
                    .dict
                    .get(b"Type")
                    .ok()
                    .and_then(|o| o.as_name().ok())
                    .filter(|n| *n == b"Metadata")
                    .map(|_| *id),
                _ => None,
            })
            .collect();
        for id in metadata_ids {
            doc.objects.remove(&id);
        }
        if let Ok(root) = doc.catalog_mut() {
            root.remove(b"Metadata");
        }
    }

    /// Sıkıştırma kazancı var mı? (`before` bilinmiyorsa çıktı korunur.)
    pub fn compression_gained(before: u64, after: u64) -> bool {
        before == 0 || after < before
    }

    pub fn compress_pdf(
        input_path: &str,
        output_path: &Path,
        options: &ConversionOptions,
    ) -> AppResult<PathBuf> {
        let mut doc = Self::load(input_path)?;

        // Boş sahip şifreli yazdırma / kopyalama kısıtlaması varsa temizle.
        // (Gerçek şifreli PDF'ler Self::load içinde hata olarak döner; burada
        // yalnız şifre çözüldükten sonra kalan /Encrypt kalıntısı silinir.)
        doc.trailer.remove(b"Encrypt");

        // Kalite dogrudan kullanici ayarindan gelir (yapay tavan/taban yok).
        let quality = options.image_quality.clamp(1, 100);
        let candidate_ids: Vec<ObjectId> = doc
            .objects
            .iter()
            .filter_map(|(id, obj)| match obj {
                Object::Stream(stream) => {
                    let is_image = stream
                        .dict
                        .get(b"Subtype")
                        .ok()
                        .and_then(|o| o.as_name().ok())
                        .is_some_and(|n| n == b"Image");
                    if is_image && stream.content.len() > 4096 {
                        Some(*id)
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .collect();

        let mut skipped_images = 0usize;
        for obj_id in candidate_ids {
            let decoded = match doc.get_object(obj_id) {
                Ok(Object::Stream(stream)) => Self::decode_image_stream(stream).ok(),
                _ => None,
            };
            let Some(img) = decoded else {
                skipped_images += 1;
                continue;
            };

            // Seffaflik maskesi (SMask) olan gorSeller korunur: JPEG'e cevirmek
            // maskeyi dusurup seffaf alanlari siyah kutulara cevirirdi.
            let has_smask = doc
                .get_object(obj_id)
                .ok()
                .and_then(|obj| match obj {
                    Object::Stream(stream) => Some(stream.dict.has(b"SMask")),
                    _ => None,
                })
                .unwrap_or(false);
            if has_smask {
                skipped_images += 1;
                continue;
            }

            // Kullanici istemedikce cozunurluk dusurulmez (1600 px siniri kaldirildi).
            let rgb = crate::services::image_engine::ImageEngine::flatten_on_white(&img);
            let mut jpeg_bytes = Vec::new();
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_bytes, quality);
            if encoder
                .encode(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )
                .is_err()
            {
                continue;
            }

            if let Ok(Object::Stream(ref mut stream)) = doc.get_object_mut(obj_id) {
                if jpeg_bytes.len() + 128 < stream.content.len() {
                    let jpeg_len = jpeg_bytes.len();
                    stream.content = jpeg_bytes;
                    stream.allows_compression = false;
                    stream.dict.set("Filter", Object::Name(b"DCTDecode".to_vec()));
                    stream
                        .dict
                        .set("ColorSpace", Object::Name(b"DeviceRGB".to_vec()));
                    stream.dict.set("Width", Object::Integer(rgb.width() as i64));
                    stream
                        .dict
                        .set("Height", Object::Integer(rgb.height() as i64));
                    stream.dict.set("BitsPerComponent", Object::Integer(8));
                    stream.dict.set("Length", Object::Integer(jpeg_len as i64));
                    stream.dict.remove(b"DecodeParms");
                }
            }
        }

        doc.prune_objects();
        doc.delete_zero_length_streams();
        doc.compress();
        doc.save(output_path)
            .map_err(|e| AppError::Pdf(format!("Sıkıştırılmış PDF kaydedilemedi: {}", e)))?;

        let before = std::fs::metadata(input_path).map(|m| m.len()).unwrap_or(0);
        let after = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
        if before > 0 {
            let pct = (before as f64 - after as f64) / before as f64 * 100.0;
            crate::logging::info(&format!(
                "PDF sikistirma: {} -> {} bayt (%{:.1}), atlanan gorsel: {}",
                before, after, pct, skipped_images
            ));
        }

        // Büyümüş çıktı geçerli ama faydasız: orijinali hedef adla koru.
        if !Self::compression_gained(before, after) {
            crate::logging::warn(&format!(
                "[WARN] PDF sıkıştırma kazanç sağlamadı ({} -> {})",
                before, after
            ));
            let same_file = match (
                std::fs::canonicalize(input_path),
                std::fs::canonicalize(output_path),
            ) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            };
            if !same_file {
                let _ = std::fs::remove_file(output_path);
                std::fs::copy(input_path, output_path).map_err(|e| {
                    AppError::Pdf(format!("Orijinal PDF hedefe kopyalanamadı: {}", e))
                })?;
            }
        }

        Ok(output_path.to_path_buf())
    }

    pub fn parse_page_range(range_str: Option<&str>, total: usize) -> Vec<usize> {
        let all_pages: Vec<usize> = (1..=total).collect();
        let spec = match range_str {
            Some(s) if !s.trim().is_empty() => s.trim(),
            _ => return all_pages,
        };

        let lowered = spec.to_lowercase();
        if matches!(lowered.as_str(), "all" | "tümü" | "tumu" | "hepsi" | "*") {
            return all_pages;
        }

        let mut pages: Vec<usize> = Vec::new();
        for part in spec.split([',', ';']) {
            let token = part.trim();
            if token.is_empty() {
                continue;
            }
            if let Some((start, end)) = token.split_once('-') {
                if let (Ok(mut a), Ok(mut b)) =
                    (start.trim().parse::<usize>(), end.trim().parse::<usize>())
                {
                    if a > b {
                        std::mem::swap(&mut a, &mut b);
                    }
                    if a > total || b < 1 {
                        continue;
                    }
                    a = a.max(1);
                    b = b.min(total);
                    for page in a..=b {
                        if !pages.contains(&page) {
                            pages.push(page);
                        }
                    }
                }
            } else if let Ok(num) = token.parse::<usize>() {
                if num >= 1 && num <= total && !pages.contains(&num) {
                    pages.push(num);
                }
            }
        }

        if pages.is_empty() {
            all_pages
        } else {
            pages
        }
    }

    fn normalize_rotation(degrees: i64) -> i64 {
        degrees.rem_euclid(360)
    }

    fn put(doc: &mut Document, id: ObjectId, obj: Object) {
        doc.objects.insert(id, obj);
        if id.0 > doc.max_id {
            doc.max_id = id.0;
        }
    }

    fn inherited(doc: &Document, dict: &lopdf::Dictionary, key: &[u8]) -> Option<Object> {
        if let Ok(value) = dict.get(key) {
            return Some(value.clone());
        }
        let mut parent = dict.get(b"Parent").ok().and_then(|p| p.as_reference().ok());
        let mut guard = 0;
        while let Some(parent_id) = parent {
            if guard > 32 {
                break;
            }
            match doc.get_object(parent_id) {
                Ok(Object::Dictionary(parent_dict)) => {
                    if let Ok(value) = parent_dict.get(key) {
                        return Some(value.clone());
                    }
                    parent = parent_dict
                        .get(b"Parent")
                        .ok()
                        .and_then(|p| p.as_reference().ok());
                }
                _ => break,
            }
            guard += 1;
        }
        None
    }

    pub fn unique_path(path: &Path) -> PathBuf {
        crate::services::image_engine::ImageEngine::get_unique_path(path, false)
    }

    pub fn page_count(input_path: &str) -> AppResult<usize> {
        Ok(Self::load(input_path)?.get_pages().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compress_pdf_preserves_pages_and_removes_encrypt() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("ld_pdf_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;

        let img_path = dir.join("sample.png");
        let img = image::RgbImage::from_fn(400, 300, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, ((x + y) % 255) as u8])
        });
        img.save(&img_path)?;

        let merged_pdf = dir.join("merged.pdf");
        PdfEngine::merge(
            &[img_path.to_string_lossy().to_string()],
            &merged_pdf,
            &ConversionOptions::default(),
        )?;

        // Yapay /Encrypt belirteci ekle ve sıkıştırıcının temizlediğini doğrula.
        let mut doc = Document::load(&merged_pdf)?;
        doc.trailer.set("Encrypt", Object::Null);
        doc.save(&merged_pdf)?;

        let out_pdf = dir.join("compressed.pdf");
        let opts = ConversionOptions {
            image_quality: 70,
            ..Default::default()
        };
        PdfEngine::compress_pdf(&merged_pdf.to_string_lossy(), &out_pdf, &opts)?;

        assert_eq!(PdfEngine::page_count(&out_pdf.to_string_lossy())?, 1);
        let compressed_doc = Document::load(&out_pdf)?;
        assert!(compressed_doc.trailer.get(b"Encrypt").is_err());

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    /// `/Encrypt` sözlüğü gerçek bir Standard güvenlik işleyicisidir; boş parola
    /// ile açılamaz (O/U değerleri kasıtlı geçersiz). Amaç: şifre çözülmeden
    /// `/Encrypt` silinmesini engelleyen yolun hatasını doğrulamak.
    fn write_password_protected_pdf(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = Document::with_version("1.4");
        let content_id = doc.add_object(Stream::new(lopdf::Dictionary::new(), b"BT ET".to_vec()));
        let pages_id = doc.new_object_id();
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => Object::Reference(pages_id),
            "MediaBox" => Object::Array(vec![
                Object::Integer(0),
                Object::Integer(0),
                Object::Integer(595),
                Object::Integer(842),
            ]),
            "Contents" => Object::Reference(content_id),
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => Object::Array(vec![Object::Reference(page_id)]),
                "Count" => Object::Integer(1),
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => Object::Reference(pages_id),
        });
        doc.trailer.set("Root", Object::Reference(catalog_id));
        let encrypt_id = doc.add_object(dictionary! {
            "Filter" => "Standard",
            "V" => Object::Integer(1),
            "R" => Object::Integer(2),
            "Length" => Object::Integer(40),
            "P" => Object::Integer(-1),
            "O" => Object::String(vec![0u8; 32], lopdf::StringFormat::Literal),
            "U" => Object::String(vec![0u8; 32], lopdf::StringFormat::Literal),
        });
        doc.trailer.set("Encrypt", Object::Reference(encrypt_id));
        doc.trailer.set(
            "ID",
            Object::Array(vec![
                Object::String(b"0123456789abcdef".to_vec(), lopdf::StringFormat::Literal),
                Object::String(b"0123456789abcdef".to_vec(), lopdf::StringFormat::Literal),
            ]),
        );
        doc.save(path)?;
        Ok(())
    }

    #[test]
    fn compress_pdf_password_protected_fails_with_turkish_error(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("ld_pdf_locked_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;

        let input = dir.join("kilitli.pdf");
        write_password_protected_pdf(&input)?;
        assert!(Document::load(&input)?.is_encrypted(), "PDF şifreli olmalı");

        let out = dir.join("kilitli_compressed.pdf");
        let err = PdfEngine::compress_pdf(
            &input.to_string_lossy(),
            &out,
            &ConversionOptions::default(),
        )
        .expect_err("şifreli PDF net hata döndürmeli, panik yok");
        let msg = err.to_string();
        assert!(matches!(err, AppError::Pdf(_)), "Pdf hatası bekleniyordu: {msg}");
        assert!(msg.contains("şifre korumalı"), "mesaj: {msg}");
        assert!(msg.contains("PDF Şifre Aç"), "mesaj: {msg}");
        assert!(!out.exists(), "başarısız sıkıştırma çıktı bırakmamalı");

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn compression_gain_is_strict() {
        assert!(PdfEngine::compression_gained(0, 500));
        assert!(PdfEngine::compression_gained(1000, 999));
        assert!(!PdfEngine::compression_gained(1000, 1000));
        assert!(!PdfEngine::compression_gained(1000, 1001));
    }
}

#[cfg(test)]
mod metadata_tests {
    use super::*;

    #[test]
    fn strip_pdf_metadata_removes_info_and_xmp() {
        let mut doc = Document::new();
        let metadata_id = doc.add_object(lopdf::Stream::new(
            lopdf::Dictionary::from_iter(vec![
                ("Type", lopdf::Object::Name(b"Metadata".to_vec())),
                ("Subtype", lopdf::Object::Name(b"XML".to_vec())),
            ]),
            b"<x:xmpmeta/>".to_vec(),
        ));
        let mut info = lopdf::Dictionary::new();
        info.set("Title", lopdf::Object::string_literal("gizli baslik"));
        let info_id = doc.add_object(info);
        doc.trailer.set("Info", lopdf::Object::Reference(info_id));
        if let Ok(catalog) = doc.catalog_mut() {
            catalog.set("Metadata", lopdf::Object::Reference(metadata_id));
        }

        PdfEngine::strip_pdf_metadata(&mut doc);

        assert!(doc.trailer.get(b"Info").is_err(), "Info kalmamali");
        if let Ok(catalog) = doc.catalog() {
            assert!(
                catalog.get(b"Metadata").is_err(),
                "katalogda Metadata kalmamali"
            );
        }
        assert!(
            !doc.objects.keys().any(|id| *id == metadata_id),
            "XMP akisi silinmeli"
        );
    }
}
