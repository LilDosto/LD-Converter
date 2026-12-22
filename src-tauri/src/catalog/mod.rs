use std::collections::HashSet;
use std::path::Path;

use crate::models::ToolChoice;

pub struct FormatCatalog;

impl FormatCatalog {
    pub fn image_extensions() -> &'static [&'static str] {
        &[
            "jpg", "jpeg", "png", "webp", "avif", "jxl", "jpegxl", "bmp", "tiff", "tif", "gif",
            "ico", "svg", "heic", "heif", "cr2", "nef", "arw",
        ]
    }

    pub fn video_extensions() -> &'static [&'static str] {
        &["mp4", "mkv", "avi", "mov", "webm", "flv", "wmv", "m4v"]
    }

    pub fn audio_extensions() -> &'static [&'static str] {
        &["mp3", "wav", "aac", "m4a", "flac", "ogg", "opus", "wma"]
    }

    pub fn document_extensions() -> &'static [&'static str] {
        &[
            "docx", "doc", "pptx", "ppt", "xlsx", "xls", "odt", "rtf", "txt", "md", "markdown",
            "html", "htm", "epub", "pdf", "csv", "json",
        ]
    }

    pub fn archive_extensions() -> &'static [&'static str] {
        &["zip", "7z", "tar", "gz", "tgz", "rar"]
    }

    pub fn normalize_extension(file_path: &str) -> String {
        let p = Path::new(file_path);
        if p.is_dir() {
            return "folder".to_string();
        }
        match p.extension().and_then(|e| e.to_str()).map(|s| s.to_lowercase()) {
            Some(ext) => match ext.as_str() {
                "jpeg" | "jpe" => "jpg".to_string(),
                "jpegxl" => "jxl".to_string(),
                "heif" => "heic".to_string(),
                "markdown" => "md".to_string(),
                "tgz" => "gz".to_string(),
                "htm" => "html".to_string(),
                "tif" => "tiff".to_string(),
                _ => ext,
            },
            None => String::new(),
        }
    }

    pub fn is_image(file_path: &str) -> bool {
        let ext = Self::normalize_extension(file_path);
        Self::image_extensions().contains(&ext.as_str())
    }

    pub fn is_video(file_path: &str) -> bool {
        let ext = Self::normalize_extension(file_path);
        Self::video_extensions().contains(&ext.as_str())
    }

    pub fn is_audio(file_path: &str) -> bool {
        let ext = Self::normalize_extension(file_path);
        Self::audio_extensions().contains(&ext.as_str())
    }

    pub fn is_pdf(file_path: &str) -> bool {
        Self::normalize_extension(file_path) == "pdf"
    }

    pub fn is_markdown(file_path: &str) -> bool {
        Self::normalize_extension(file_path) == "md"
    }

    pub fn is_document(file_path: &str) -> bool {
        let ext = Self::normalize_extension(file_path);
        Self::document_extensions().contains(&ext.as_str())
    }

    pub fn is_archive(file_path: &str) -> bool {
        let ext = Self::normalize_extension(file_path);
        Self::archive_extensions().contains(&ext.as_str())
    }

    pub fn get_choices_for_files(
        files: &[String],
        hidden_format_ids: Option<&[String]>,
        jxl_supported: bool,
    ) -> Vec<ToolChoice> {
        let mut raw = Self::build_choices_core(files);

        // JPEG XL desteği olmayan sistemlerde seçenek hiç sunulmaz
        if !jxl_supported {
            raw.retain(|c| c.id != "jxl" && c.id != "pdf_to_jxl");
        }

        if let Some(hidden) = hidden_format_ids {
            if !hidden.is_empty() {
                let hidden_set: HashSet<&str> = hidden.iter().map(|s| s.as_str()).collect();
                let filtered: Vec<ToolChoice> = raw
                    .iter()
                    .filter(|c| !hidden_set.contains(c.id.as_str()))
                    .cloned()
                    .collect();
                if filtered.len() >= 2 {
                    return filtered;
                }
            }
        }
        raw
    }

    fn build_choices_core(files: &[String]) -> Vec<ToolChoice> {
        if files.is_empty() {
            return Self::get_default_choices();
        }

        let any_dirs = files.iter().any(|f| Path::new(f).is_dir());
        if any_dirs {
            return vec![
                ToolChoice::new("zip", "ZIP Arşivi", "Arşiv", "Archive", "Seçili klasör ve dosyaları ZIP yap"),
                ToolChoice::new("7z", "7Z Arşivi", "Arşiv", "Archive", "Ultra sıkıştırma ile 7Z arşivi oluştur"),
                ToolChoice::new("tar_gz", "TAR.GZ Yap", "Arşiv", "Archive", "Linux uyumlu .tar.gz paketi oluştur"),
                ToolChoice::new("copy_folder", "Yeni Klasöre Topla", "Dosya", "Folder", "İçeriği yeni bir klasörde topla"),
            ];
        }

        let all_images = files.iter().all(|f| Self::is_image(f));
        let all_videos = files.iter().all(|f| Self::is_video(f));
        let all_audios = files.iter().all(|f| Self::is_audio(f));
        let all_pdfs = files.iter().all(|f| Self::is_pdf(f));
        let all_docs = files.iter().all(|f| Self::is_document(f));
        let all_archives = files.iter().all(|f| Self::is_archive(f));

        if all_images {
            let mut list = vec![
                ToolChoice::new("png", "PNG", "Görsel", "Image", "Kayıpsız PNG formatına dönüştür"),
                ToolChoice::new("jpg", "JPG", "Görsel", "Image", "Yüksek uyumlu JPG formatına dönüştür"),
                ToolChoice::new("webp", "WebP", "Görsel", "Globe", "Modern, hafif WebP formatına dönüştür"),
                ToolChoice::new("jxl", "JPEG XL (JXL)", "Görsel", "Sparkles", "Yeni nesil ultra verimli JPEG XL"),
                ToolChoice::new("avif", "AVIF", "Görsel", "Sparkles", "Yeni nesil sıkıştırılmış AVIF formatı"),
                ToolChoice::new("bmp", "BMP", "Görsel", "Image", "Sıkıştırmasız Bitmap formatı"),
                ToolChoice::new("tiff", "TIFF", "Görsel", "Image", "Baskı ve arşiv için TIFF formatı"),
                ToolChoice::new("ico", "ICO (İkon)", "Görsel", "Folder", "Windows uygulama simgesi (.ico) yap"),
                ToolChoice::new("pdf", "PDF", "Belge", "FileText", "Görsellerden tek PDF belgesi oluştur"),
                ToolChoice::new("img_to_txt", "Metin Çıkar (OCR)", "Belge", "FileText", "Görseldeki yazıları OCR ile metne (.txt) çevir"),
                ToolChoice::new("img_to_docx", "Word Yap (OCR)", "Belge", "FileText", "Görseldeki yazıları OCR ile Word (.docx) belgesine çevir"),
            ];

            if files.len() == 1 {
                list.push(ToolChoice::new("qr_read", "QR Kod Oku", "Araç", "QrCode", "Görseldeki QR kodu tara ve çöz"));
                list.push(ToolChoice::new("compress_image", "Sıkıştır", "Optimizasyon", "Minimize2", "Kalite kaybı olmadan boyutu küçült"));
            } else {
                list.push(ToolChoice::new("gif", "Animasyonlu GIF", "Görsel", "Sparkles", "Görsellerden hareketli GIF oluştur"));
                list.push(ToolChoice::new("zip", "ZIP Arşivi", "Arşiv", "Archive", "Tüm görselleri tek ZIP dosyası yap"));
                list.push(ToolChoice::new("compress_image", "Hepsini Sıkıştır", "Optimizasyon", "Minimize2", "Tüm görselleri optimize et"));
            }
            return list;
        }

        if all_pdfs {
            let mut list = vec![
                ToolChoice::new("pdf_to_docx", "DOCX", "Belge", "FileText", "PDF belgesini standart Word belgesine dönüştür"),
                ToolChoice::new("pdf_to_images", "Sayfaları PNG Yap", "Görsel", "Image", "PDF sayfalarını yüksek çözünürlüklü PNG'ye aktar"),
                ToolChoice::new("pdf_to_jpg", "Sayfaları JPG Yap", "Görsel", "Image", "PDF sayfalarını JPG resimleri olarak kaydet"),
                ToolChoice::new("pdf_to_jxl", "Sayfaları JXL Yap", "Görsel", "Sparkles", "PDF sayfalarını JPEG XL formatında kaydet"),
                ToolChoice::new("pdf_to_txt", "Metin Çıkar (TXT)", "Belge", "FileText", "PDF içindeki tüm metinleri TXT olarak kaydet"),
                ToolChoice::new("qr_read", "QR Oku", "Araç", "QrCode", "PDF sayfalarındaki QR kodları tara"),
            ];

            if files.len() > 1 {
                list.insert(0, ToolChoice::new("pdf_merge", "PDF'leri Birleştir", "Belge", "Layers", "Tüm PDF'leri tek bir dosyada birleştir"));
            } else {
                list.push(ToolChoice::new("pdf_split", "Sayfaları Ayır", "Belge", "Scissors", "Her sayfayı ayrı PDF yap veya sayfa aralığı seç"));
            }
            list.push(ToolChoice::new(
                "pdf_compress",
                "PDF Sıkıştır",
                "Optimizasyon",
                "Minimize2",
                "Görselleri optimize ederek PDF boyutunu küçült ve kısıtlamaları kaldır",
            ));
            list.push(ToolChoice::new("zip", "ZIP Arşivi", "Arşiv", "Archive", "PDF'leri ZIP olarak arşivle"));
            return list;
        }

        if all_docs {
            let any_markdown = files.iter().any(|f| Self::is_markdown(f));
            let mut list = vec![
                ToolChoice::new("pdf", "PDF Yap", "Belge", "FileText", "Belgeyi PDF formatına dönüştür"),
                ToolChoice::new("docx", "DOCX Yap", "Belge", "FileText", "Modern Word belgesine çevir"),
            ];

            if any_markdown {
                list.push(ToolChoice::new(
                    "docx_math",
                    "Denklem DOCX",
                    "Belge",
                    "FunctionSquare",
                    "Markdown LaTeX ($...$, $$...$$) formüllerini düzenlenebilir Word denklemine (OMML) dönüştür",
                ));
            }

            list.push(ToolChoice::new("txt", "Düz Metin (TXT)", "Belge", "FileText", "Yalnızca metin içeriğini kaydet"));
            list.push(ToolChoice::new("html", "HTML Web", "Belge", "Globe", "Web formatında HTML çıktısı al"));
            list.push(ToolChoice::new("zip", "ZIP Paketle", "Arşiv", "Archive", "Belgeleri sıkıştırılmış ZIP yap"));
            return list;
        }

        if all_videos {
            return vec![
                ToolChoice::new("mp4", "MP4 Yap", "Video", "Video", "Evrensel MP4 (H.264 / AAC) dönüştür"),
                ToolChoice::new("mp3", "Sesi MP3 Yap", "Ses", "Music", "Videodan sesi ayırıp MP3 olarak kaydet"),
                ToolChoice::new("gif", "Animasyonlu GIF", "Görsel", "Sparkles", "Videoyu hafif ve canlı GIF yap"),
                ToolChoice::new("webm", "WebM Yap", "Video", "Globe", "Web uyumlu VP9/WebM formatına dönüştür"),
                ToolChoice::new("mkv", "MKV Yap", "Video", "Video", "Yüksek kaliteli MKV konteyneri"),
                ToolChoice::new("compress_video", "Video Sıkıştır", "Optimizasyon", "Minimize2", "Kaliteyi koruyarak dosya boyutunu düşür"),
            ];
        }

        if all_audios {
            return vec![
                ToolChoice::new("mp3", "MP3 Yap", "Ses", "Music", "Yüksek uyumlu 192kbps MP3"),
                ToolChoice::new("wav", "WAV Yap", "Ses", "Music", "Kayıpsız stüdyo WAV formatı"),
                ToolChoice::new("aac", "AAC / M4A", "Ses", "Music", "Modern yüksek kaliteli AAC"),
                ToolChoice::new("flac", "FLAC Yap", "Ses", "Music", "Kayıpsız FLAC sıkıştırması"),
                ToolChoice::new("ogg", "OGG Vorbis", "Ses", "Music", "Açık kaynak OGG formatı"),
                ToolChoice::new("compress_audio", "Sesi Sıkıştır", "Optimizasyon", "Minimize2", "Ses boyutunu küçült"),
            ];
        }

        if all_archives {
            return vec![
                ToolChoice::new("extract_folder", "Klasöre Çıkar", "Arşiv", "FolderOpen", "Arşiv içeriğini klasöre çıkar"),
                ToolChoice::new("zip", "ZIP Formatına Çevir", "Arşiv", "Archive", "Arşivi standart ZIP yap"),
                ToolChoice::new("7z", "7Z Formatına Çevir", "Arşiv", "Archive", "Ultra sıkıştırmalı 7-Zip yap"),
                ToolChoice::new("tar_gz", "TAR.GZ Yap", "Arşiv", "Archive", "Linux uyumlu .tar.gz yap"),
            ];
        }

        vec![
            ToolChoice::new("zip", "ZIP Arşivi Oluştur", "Arşiv", "Archive", "Tüm seçili dosyaları ZIP dosyasına topla"),
            ToolChoice::new("7z", "7Z Arşivi Oluştur", "Arşiv", "Archive", "Ultra sıkıştırma ile 7Z arşivi oluştur"),
            ToolChoice::new("tar_gz", "TAR.GZ Oluştur", "Arşiv", "Archive", "Dosyaları .tar.gz olarak arşivle"),
            ToolChoice::new("pdf_merge", "Görsel & PDF Birleştir", "Belge", "Layers", "Desteklenen belgeleri tek PDF yap"),
            ToolChoice::new("copy_folder", "Yeni Klasöre Topla", "Dosya", "Folder", "Dosyaları yeni bir klasörde topla"),
        ]
    }

    pub fn get_default_choices() -> Vec<ToolChoice> {
        vec![
            ToolChoice::new("png", "PNG", "Görsel", "Image", "PNG dönüştür"),
            ToolChoice::new("jpg", "JPG", "Görsel", "Image", "JPG dönüştür"),
            ToolChoice::new("webp", "WebP", "Görsel", "Globe", "WebP dönüştür"),
            ToolChoice::new("pdf", "PDF", "Belge", "FileText", "PDF oluştur"),
            ToolChoice::new("mp3", "MP3", "Ses", "Music", "MP3 ses çıkar"),
            ToolChoice::new("zip", "ZIP Arşivi", "Arşiv", "Archive", "Dosyaları ZIP arşivine sıkıştır"),
        ]
    }
}
