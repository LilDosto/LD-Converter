use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

/// Yerleşik Windows (`Windows.Data.Pdf`) WinRT PDF sayfa rasterleştirme motoru.
pub struct PdfTools;

impl PdfTools {
    pub fn available() -> bool {
        cfg!(windows)
    }

    /// PDF sayfalarını belirtilen DPI ile görüntüye çevirir (`Windows.Data.Pdf` WinRT API).
    pub fn render_pages(
        pdf_path: &str,
        page_range: Option<&str>,
        out_dir: &Path,
        dpi: u32,
        format: &str,
    ) -> AppResult<Vec<PathBuf>> {
        #[cfg(windows)]
        {
            let paths = Self::render_pages_winrt(pdf_path, page_range, out_dir, dpi, format)?;
            if paths.is_empty() {
                return Err(AppError::Pdf(
                    "PDF sayfası görseli üretilemedi.".to_string(),
                ));
            }
            Ok(paths)
        }
        #[cfg(not(windows))]
        {
            let _ = (pdf_path, page_range, out_dir, dpi, format);
            Err(AppError::Engine(
                "WinRT PDF görüntüleme yalnızca Windows üzerinde desteklenir.".to_string(),
            ))
        }
    }

    #[cfg(windows)]
    fn render_pages_winrt(
        pdf_path: &str,
        page_range: Option<&str>,
        out_dir: &Path,
        dpi: u32,
        format: &str,
    ) -> AppResult<Vec<PathBuf>> {
        use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
        use windows::Storage::StorageFile;
        use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        use windows_core::HSTRING;

        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };

        let abs = std::fs::canonicalize(pdf_path)?;
        let abs_str = abs.to_string_lossy();
        let clean_path = abs_str.strip_prefix(r"\\?\").unwrap_or(&abs_str);
        let hpath = HSTRING::from(clean_path);

        let file = StorageFile::GetFileFromPathAsync(&hpath)
            .and_then(|op| op.join())
            .map_err(|e| AppError::Pdf(format!("WinRT PDF dosyayı açamadı: {}", e)))?;
        let pdf_doc = PdfDocument::LoadFromFileAsync(&file)
            .and_then(|op| op.join())
            .map_err(|e| AppError::Pdf(format!("WinRT PDF yüklenemedi: {}", e)))?;

        let total_pages = pdf_doc
            .PageCount()
            .map_err(|e| AppError::Pdf(format!("WinRT sayfa sayısı alınamadı: {}", e)))?
            as usize;
        if total_pages == 0 {
            return Err(AppError::Pdf("PDF belgesinde sayfa bulunamadı.".to_string()));
        }

        std::fs::create_dir_all(out_dir)?;
        let stem = Path::new(pdf_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("sayfa");
        let selected =
            crate::services::pdf_engine::PdfEngine::parse_page_range(page_range, total_pages);
        let scale = (dpi.max(72) as f64) / 96.0;
        let fmt_lower = format.to_ascii_lowercase();
        let mut out_paths = Vec::with_capacity(selected.len());

        for page_num in selected {
            let page = pdf_doc
                .GetPage((page_num as u32).saturating_sub(1))
                .map_err(|e| AppError::Pdf(format!("Sayfa {} açılamadı: {}", page_num, e)))?;
            let size = page
                .Size()
                .map_err(|e| AppError::Pdf(format!("Sayfa {} boyutu okunamadı: {}", page_num, e)))?;

            let dest_w = ((size.Width as f64 * scale).round() as u32).clamp(1, 8192);
            let dest_h = ((size.Height as f64 * scale).round() as u32).clamp(1, 8192);

            let opts = PdfPageRenderOptions::new()
                .map_err(|e| AppError::Pdf(format!("WinRT render seçenekleri hatası: {}", e)))?;
            let _ = opts.SetDestinationWidth(dest_w);
            let _ = opts.SetDestinationHeight(dest_h);

            let stream = InMemoryRandomAccessStream::new()
                .map_err(|e| AppError::Pdf(format!("WinRT bellek akışı hatası: {}", e)))?;
            page.RenderWithOptionsToStreamAsync(&stream, &opts)
                .and_then(|act| act.join())
                .map_err(|e| AppError::Pdf(format!("Sayfa {} rasterleştirilemedi: {}", page_num, e)))?;

            let stream_size = stream
                .Size()
                .map_err(|e| AppError::Pdf(format!("Akış boyutu alınamadı: {}", e)))?;
            let byte_len = u32::try_from(stream_size)
                .map_err(|_| AppError::Pdf("Sayfa görsel akışı çok büyük.".to_string()))?;
            let _ = stream.Seek(0);
            let input_stream = stream
                .GetInputStreamAt(0)
                .map_err(|e| AppError::Pdf(format!("Akış okuyucu açılamadı: {}", e)))?;
            let reader = DataReader::CreateDataReader(&input_stream)
                .map_err(|e| AppError::Pdf(format!("DataReader oluşturulamadı: {}", e)))?;
            reader
                .LoadAsync(byte_len)
                .and_then(|op| op.join())
                .map_err(|e| AppError::Pdf(format!("Görsel verisi yüklenemedi: {}", e)))?;

            let mut png_bytes = vec![0u8; byte_len as usize];
            reader
                .ReadBytes(&mut png_bytes)
                .map_err(|e| AppError::Pdf(format!("Görsel baytları okunamadı: {}", e)))?;

            let _ = reader.Close();
            let _ = input_stream.Close();
            let _ = stream.Close();
            let _ = page.Close();

            let target_path = out_dir.join(format!("{}_page_{:03}.{}", stem, page_num, fmt_lower));
            if fmt_lower == "png" {
                std::fs::write(&target_path, &png_bytes)?;
                out_paths.push(target_path);
            } else {
                let img = image::load_from_memory(&png_bytes).map_err(|e| {
                    AppError::Pdf(format!("WinRT PNG tamponu çözülemedi: {}", e))
                })?;
                if fmt_lower == "jpg" || fmt_lower == "jpeg" {
                    let rgb = crate::services::image_engine::ImageEngine::flatten_on_white(&img);
                    rgb.save_with_format(&target_path, image::ImageFormat::Jpeg)?;
                } else if fmt_lower == "jxl" {
                    let tmp_png = out_dir.join(format!(".tmp_winrt_{}.png", page_num));
                    std::fs::write(&tmp_png, &png_bytes)?;
                    let converted = crate::services::image_engine::ImageEngine::convert_single(
                        &tmp_png.to_string_lossy(),
                        "jxl",
                        out_dir,
                        &crate::models::ConversionOptions::default(),
                    )?;
                    let _ = std::fs::remove_file(&tmp_png);
                    if converted != target_path {
                        let _ = std::fs::rename(&converted, &target_path);
                    }
                } else {
                    img.save(&target_path)?;
                }
                out_paths.push(target_path);
            }
        }

        drop(pdf_doc);
        drop(file);
        Ok(out_paths)
    }
}
