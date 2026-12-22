use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use rayon::prelude::*;

use crate::catalog::FormatCatalog;
use crate::error::{AppError, AppResult};
use crate::models::{
    AppPreferences, ConversionOptions, ConversionResult, OutputDirectoryMode, ProgressEvent,
};
use crate::services::archive_engine::ArchiveEngine;
use crate::services::docx_writer::DocxWriter;
use crate::services::image_engine::ImageEngine;
use crate::services::math_engine::MathEngine;
use crate::services::media_engine::MediaEngine;
use crate::services::ocr_engine::OcrEngine;
use crate::services::pdf_engine::PdfEngine;
use crate::services::pdf_tools::PdfTools;
use crate::services::progress::ProgressEmitter;
use crate::services::qr_engine::QrEngine;

pub struct ConversionDispatcher;

impl ConversionDispatcher {
    pub async fn execute_task(
        emitter: ProgressEmitter,
        input_files: Vec<String>,
        target_action_id: String,
        options: ConversionOptions,
        preferences: AppPreferences,
        cancel_flag: Arc<AtomicBool>,
        task_id: String,
    ) -> AppResult<ConversionResult> {
        let start_time = Instant::now();

        if input_files.is_empty() {
            return Err(AppError::Generic("Dönüştürülecek dosya seçilmedi.".to_string()));
        }
        for file in &input_files {
            if !Path::new(file).exists() {
                return Err(AppError::NotFound(file.clone()));
            }
        }

        let destination_dir = Self::resolve_destination(&input_files, &options, &preferences)?;
        std::fs::create_dir_all(&destination_dir)?;

        let target = target_action_id
            .to_lowercase()
            .trim_start_matches('.')
            .to_string();
        let files = input_files.clone();
        let total_count = files.len();
        let overwrite = options.overwrite_existing;

        let emit = |percent: f64, message: &str, current_file: Option<String>| {
            emitter.emit(ProgressEvent {
                task_id: task_id.clone(),
                percent,
                message: message.to_string(),
                current_file,
            });
        };

        emit(3.0, "İşlem başlatılıyor...", None);
        Self::ensure_not_cancelled(&cancel_flag)?;

        let all_images = files.iter().all(|f| FormatCatalog::is_image(f));
        let any_media = files
            .iter()
            .any(|f| FormatCatalog::is_video(f) || FormatCatalog::is_audio(f));

        let image_targets = [
            "png", "jpg", "jpeg", "webp", "avif", "jxl", "jpegxl", "bmp", "tiff", "tif", "ico",
            "gif", "pdf", "compress_image",
        ];
        let media_targets = [
            "mp4",
            "mkv",
            "webm",
            "mp3",
            "wav",
            "aac",
            "flac",
            "ogg",
            "compress_video",
            "compress_audio",
        ];

        let mut output_paths: Vec<PathBuf> = Vec::new();

        // 1) QR okuma (görsel ve PDF)
        if target == "qr_read" {
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                emit(
                    Self::step_percent(idx, total_count),
                    "QR kod okunuyor...",
                    Some(file.clone()),
                );
                let text = Self::read_qr_any(file)?;
                let stem = Path::new(file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("qr");
                let out_txt = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}_QR.txt", stem)),
                    overwrite,
                );
                std::fs::write(&out_txt, text)?;
                output_paths.push(out_txt);
            }
        }
        // 2) Arşivden klasöre çıkarma
        else if target == "extract_folder" {
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                emit(
                    Self::step_percent(idx, total_count),
                    "Arşiv çıkarılıyor...",
                    Some(file.clone()),
                );
                let f_clone = file.clone();
                // Her arşiv kendi alt klasörüne çıkarılır: kaynak klasörü kirletmez.
                let stem = Path::new(file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("arsiv");
                let extract_dir = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}_Cikarilan", stem)),
                    false,
                );
                let password = options.archive_password.clone();
                let extracted = tokio::task::spawn_blocking(move || {
                    ArchiveEngine::extract_archive(&f_clone, &extract_dir, password.as_deref())
                })
                .await
                .map_err(|e| AppError::Generic(format!("Arşiv iş parçacığı hatası: {}", e)))??;
                output_paths.push(extracted);
            }
        }
        // 3) Arşiv oluşturma (ZIP / 7Z / TAR.GZ)
        else if matches!(target.as_str(), "zip" | "7z" | "tar_gz") {
            emit(20.0, "Arşiv oluşturuluyor...", None);
            let (file_name, kind) = match target.as_str() {
                "7z" => ("arsiv.7z", "7z"),
                "tar_gz" => ("arsiv.tar.gz", "tar_gz"),
                _ => ("arsiv.zip", "zip"),
            };
            let out_path = ImageEngine::get_unique_path(&destination_dir.join(file_name), overwrite);
            let files_clone = files.clone();
            let created = tokio::task::spawn_blocking(move || match kind {
                "7z" => ArchiveEngine::create_7z(&files_clone, &out_path),
                "tar_gz" => ArchiveEngine::create_tar_gz(&files_clone, &out_path),
                _ => ArchiveEngine::create_zip(&files_clone, &out_path),
            })
            .await
            .map_err(|e| AppError::Generic(format!("Arşiv iş parçacığı hatası: {}", e)))??;
            output_paths.push(created);
        }
        // 4) Yeni klasöre toplama
        else if target == "copy_folder" {
            emit(20.0, "Dosyalar yeni klasöre kopyalanıyor...", None);
            let files_clone = files.clone();
            let dest_clone = destination_dir.clone();
            let created =
                tokio::task::spawn_blocking(move || ArchiveEngine::copy_to_folder(&files_clone, &dest_clone))
                    .await
                    .map_err(|e| AppError::Generic(format!("Kopyalama iş parçacığı hatası: {}", e)))??;
            output_paths.push(created);
        }
        // 5) PDF birleştirme (görsel + PDF karışık)
        else if target == "pdf_merge" {
            emit(20.0, "Belgeler birleştiriliyor...", None);
            let out_path = ImageEngine::get_unique_path(
                &destination_dir.join("Birlestirilmis_Belge.pdf"),
                overwrite,
            );
            let files_clone = files.clone();
            let opts = options.clone();
            let merged = tokio::task::spawn_blocking(move || {
                PdfEngine::merge(&files_clone, &out_path, &opts)
            })
            .await
            .map_err(|e| AppError::Generic(format!("PDF iş parçacığı hatası: {}", e)))??;
            output_paths.push(merged);
        }
        // 6) PDF ayırma / sıkıştırma
        else if target == "pdf_split" {
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                if !FormatCatalog::is_pdf(file) {
                    return Err(AppError::UnsupportedFormat(format!(
                        "{} PDF değil; sayfalara ayırmak için PDF seçin.",
                        file
                    )));
                }
                emit(
                    Self::step_percent(idx, total_count),
                    "PDF sayfaları ayrılıyor...",
                    Some(file.clone()),
                );
                let f_clone = file.clone();
                let dest_clone = destination_dir.clone();
                let opts = options.clone();
                let splits = tokio::task::spawn_blocking(move || {
                    PdfEngine::split_pdf(&f_clone, &dest_clone, &opts)
                })
                .await
                .map_err(|e| AppError::Generic(format!("PDF iş parçacığı hatası: {}", e)))??;
                output_paths.extend(splits);
            }
        }
        // 6b) PDF sıkıştırma ve kısıtlama kaldırma
        else if target == "pdf_compress" {
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                if !FormatCatalog::is_pdf(file) {
                    return Err(AppError::UnsupportedFormat(format!(
                        "{} PDF değil; sıkıştırmak için PDF seçin.",
                        file
                    )));
                }
                emit(
                    Self::step_percent(idx, total_count),
                    "PDF sıkıştırılıyor...",
                    Some(file.clone()),
                );
                let f_clone = file.clone();
                let stem = Path::new(file)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("belge")
                    .to_string();
                let out_path = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}_compressed.pdf", stem)),
                    overwrite,
                );
                let opts = options.clone();
                let compressed = tokio::task::spawn_blocking(move || {
                    PdfEngine::compress_pdf(&f_clone, &out_path, &opts)
                })
                .await
                .map_err(|e| AppError::Generic(format!("PDF iş parçacığı hatası: {}", e)))??;
                output_paths.push(compressed);
            }
        }
        // 7) PDF -> TXT (taranmış sayfalarda OCR)
        else if target == "pdf_to_txt" {
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                emit(
                    Self::step_percent(idx, total_count),
                    "PDF metni çıkarılıyor...",
                    Some(file.clone()),
                );
                let f_clone = file.clone();
                let opts = options.clone();
                let out_dir = destination_dir.clone();
                let txt_path = tokio::task::spawn_blocking(move || {
                    Self::pdf_to_txt(&f_clone, &out_dir, &opts)
                })
                .await
                .map_err(|e| AppError::Generic(format!("PDF iş parçacığı hatası: {}", e)))??;
                output_paths.push(txt_path);
            }
        }
        // 8) PDF -> DOCX (düz metin) ve Denklem DOCX
        else if target == "pdf_to_docx" || target == "pdf_to_math_docx" {
            // Eski "Denklem DOCX" kimligi artik ayni akilli DOCX hattina duser.
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                emit(
                    Self::step_percent(idx, total_count),
                    "Word belgesi oluşturuluyor...",
                    Some(file.clone()),
                );
                if !FormatCatalog::is_pdf(file) {
                    return Err(AppError::UnsupportedFormat(format!(
                        "{} PDF değil.",
                        file
                    )));
                }
                let f_clone = file.clone();
                let dest_clone = destination_dir.clone();
                let opts = options.clone();
                let preserve_equations = target == "pdf_to_math_docx";
                let cancel_clone = cancel_flag.clone();
                let docx = tokio::task::spawn_blocking(move || {
                    Self::pdf_to_docx(&f_clone, &dest_clone, &opts, preserve_equations, Some(&cancel_clone))
                })
                .await
                .map_err(|e| AppError::Generic(format!("PDF iş parçacığı hatası: {}", e)))??;
                output_paths.push(docx);
            }
        }
        // 9) Markdown -> Denklem DOCX
        else if target == "docx_math" {
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                emit(
                    Self::step_percent(idx, total_count),
                    "Denklem DOCX dönüştürülüyor...",
                    Some(file.clone()),
                );
                let f_clone = file.clone();
                let dest_clone = destination_dir.clone();
                let is_pdf = FormatCatalog::is_pdf(file);
                let cancel_clone = cancel_flag.clone();
                let out_docx = tokio::task::spawn_blocking(move || {
                    if is_pdf {
                        let opts = ConversionOptions::default();
                        Self::pdf_to_docx(&f_clone, &dest_clone, &opts, true, Some(&cancel_clone))
                    } else {
                        MathEngine::convert_to_math_docx(&f_clone, &dest_clone, overwrite, Some(&cancel_clone)).or_else(
                            |_| {
                                // Harici denklem motoru yoksa: LaTeX kaynağı korunarak düz DOCX
                                crate::services::DocumentEngine::convert(
                                    &f_clone,
                                    "docx",
                                    &dest_clone,
                                    overwrite,
                                )
                            },
                        )
                    }
                })
                .await
                .map_err(|e| AppError::Generic(format!("Denklem motoru hatası: {}", e)))??;
                output_paths.push(out_docx);
            }
        }
        // 10) PDF sayfalarını görsele aktarma
        else if matches!(target.as_str(), "pdf_to_images" | "pdf_to_jpg" | "pdf_to_jxl") {
            let img_format = match target.as_str() {
                "pdf_to_jpg" => "jpg",
                "pdf_to_jxl" => "jxl",
                _ => "png",
            };
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                if !FormatCatalog::is_pdf(file) {
                    return Err(AppError::UnsupportedFormat(format!(
                        "{} PDF değil.",
                        file
                    )));
                }
                emit(
                    Self::step_percent(idx, total_count),
                    "PDF sayfaları görsele çevriliyor...",
                    Some(file.clone()),
                );
                let f_clone = file.clone();
                let dest_clone = destination_dir.clone();
                let opts = options.clone();
                let images = tokio::task::spawn_blocking(move || {
                    Self::pdf_pages_to_images(&f_clone, &dest_clone, &opts, img_format)
                })
                .await
                .map_err(|e| AppError::Generic(format!("PDF iş parçacığı hatası: {}", e)))??;
                output_paths.extend(images);
            }
        }
        // 11) Görsel -> TXT / DOCX (OCR)
        else if target == "img_to_txt" || target == "img_to_docx" {
            let mut pages: Vec<String> = Vec::new();
            for (idx, file) in files.iter().enumerate() {
                Self::ensure_not_cancelled(&cancel_flag)?;
                emit(
                    Self::step_percent(idx, total_count),
                    "OCR metni tanınıyor...",
                    Some(file.clone()),
                );
                let f_clone = file.clone();
                let text = tokio::task::spawn_blocking(move || OcrEngine::recognize_image(&f_clone))
                    .await
                    .map_err(|e| AppError::Generic(format!("OCR iş parçacığı hatası: {}", e)))??;
                if !text.trim().is_empty() {
                    pages.push(text);
                }
            }
            if pages.is_empty() {
                return Err(AppError::Engine(
                    "Seçilen görselde okunabilir bir metin (OCR) bulunamadı.".to_string(),
                ));
            }
            output_paths.push(Self::write_ocr_output(
                &files,
                &destination_dir,
                &pages,
                target == "img_to_docx",
                overwrite,
            )?);
        }
        // 12) Görsel dönüşümleri (PNG/JPG/WebP/JXL/AVIF/BMP/TIFF/ICO/GIF/PDF/Sıkıştır)
        else if all_images && image_targets.contains(&target.as_str()) {
            if target == "pdf" || target == "gif" {
                if target == "pdf" {
                    emit(25.0, "Görsellerden PDF oluşturuluyor...", None);
                    let out_path = ImageEngine::get_unique_path(
                        &destination_dir.join(if files.len() == 1 {
                            format!(
                                "{}.pdf",
                                Path::new(&files[0])
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("belge")
                            )
                        } else {
                            "Birlestirilmis_Gorseller.pdf".to_string()
                        }),
                        overwrite,
                    );
                    let files_clone = files.clone();
                    let opts = options.clone();
                    let created = tokio::task::spawn_blocking(move || {
                        ImageEngine::create_pdf(&files_clone, &out_path, &opts)
                    })
                    .await
                    .map_err(|e| AppError::Generic(format!("Görsel iş parçacığı hatası: {}", e)))??;
                    output_paths.push(created);
                } else {
                    // Çoklu görsel -> animasyonlu GIF
                    emit(25.0, "Animasyonlu GIF oluşturuluyor...", None);
                    let out_path = ImageEngine::get_unique_path(
                        &destination_dir.join("animasyon.gif"),
                        overwrite,
                    );
                    let files_clone = files.clone();
                    let created = tokio::task::spawn_blocking(move || {
                        ImageEngine::create_animated_gif(&files_clone, &out_path, 10)
                    })
                    .await
                    .map_err(|e| AppError::Generic(format!("Görsel iş parçacığı hatası: {}", e)))??;
                    output_paths.push(created);
                }
            } else if files.len() > 1 {
                let files_clone = files.clone();
                let target_clone = target.clone();
                let dest_clone = destination_dir.clone();
                let mut opts_clone = options.clone();
                if target_clone == "compress_image" {
                    opts_clone.image_quality = opts_clone.image_quality.min(80);
                }
                let emitter_clone = emitter.clone();
                let task_clone = task_id.clone();
                let cancel_clone = cancel_flag.clone();
                let completed = Arc::new(AtomicUsize::new(0));

                let mut indexed_outputs = tokio::task::spawn_blocking(move || {
                    files_clone
                        .par_iter()
                        .enumerate()
                        .map(|(idx, file)| {
                            Self::ensure_not_cancelled(&cancel_clone)?;
                            let res = if target_clone == "compress_image" {
                                ImageEngine::compress_image(file, &dest_clone, &opts_clone)
                            } else {
                                ImageEngine::convert_single(
                                    file,
                                    &target_clone,
                                    &dest_clone,
                                    &opts_clone,
                                )
                            }?;
                            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                            emitter_clone.emit(ProgressEvent {
                                task_id: task_clone.clone(),
                                percent: Self::step_percent(done, total_count),
                                message: "Görseller paralel işleniyor...".to_string(),
                                current_file: Some(file.clone()),
                            });
                            Ok::<(usize, PathBuf), AppError>((idx, res))
                        })
                        .collect::<AppResult<Vec<(usize, PathBuf)>>>()
                })
                .await
                .map_err(|e| AppError::Generic(format!("Görsel iş parçacığı hatası: {}", e)))??;

                indexed_outputs.sort_by_key(|(idx, _)| *idx);
                output_paths.extend(indexed_outputs.into_iter().map(|(_, p)| p));
            } else {
                for (idx, file) in files.iter().enumerate() {
                    Self::ensure_not_cancelled(&cancel_flag)?;
                    emit(
                        Self::step_percent(idx, total_count),
                        "Görsel işleniyor...",
                        Some(file.clone()),
                    );
                    let f_clone = file.clone();
                    let act_clone = target.clone();
                    let dest_clone = destination_dir.clone();
                    let mut opts_clone = options.clone();
                    if act_clone == "compress_image" {
                        // "Sıkıştır" küçültme demektir: tam kalite (%100) varsayılanı
                        // etkisiz kalmasın diye üst sınır uygulanır.
                        opts_clone.image_quality = opts_clone.image_quality.min(80);
                    }
                    let converted = tokio::task::spawn_blocking(move || {
                        if act_clone == "compress_image" {
                            ImageEngine::compress_image(&f_clone, &dest_clone, &opts_clone)
                        } else {
                            ImageEngine::convert_single(&f_clone, &act_clone, &dest_clone, &opts_clone)
                        }
                    })
                    .await
                    .map_err(|e| AppError::Generic(format!("Görsel iş parçacığı hatası: {}", e)))??;
                    output_paths.push(converted);
                }
            }
        }
        // 13) Video ve ses dönüşümleri
        else if any_media || media_targets.contains(&target.as_str()) {
            let is_audio_target = matches!(
                target.as_str(),
                "mp3" | "wav" | "aac" | "flac" | "ogg" | "compress_audio"
            );
            if files.len() > 1 && is_audio_target {
                let files_clone = files.clone();
                let target_clone = target.clone();
                let dest_clone = destination_dir.clone();
                let emitter_clone = emitter.clone();
                let task_clone = task_id.clone();
                let cancel_clone = cancel_flag.clone();
                let mut opts_clone = options.clone();
                if target_clone == "compress_audio" {
                    let bitrate = opts_clone.audio_bitrate_kbps.unwrap_or(192);
                    opts_clone.audio_bitrate_kbps = Some(bitrate);
                }
                let completed = Arc::new(AtomicUsize::new(0));

                let mut indexed_outputs = tokio::task::spawn_blocking(move || {
                    files_clone
                        .par_iter()
                        .enumerate()
                        .map(|(idx, file)| {
                            Self::ensure_not_cancelled(&cancel_clone)?;
                            let res = MediaEngine::convert_media(
                                &emitter_clone,
                                file,
                                &target_clone,
                                &dest_clone,
                                &opts_clone,
                                &task_clone,
                                &cancel_clone,
                            )?;
                            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                            emitter_clone.emit(ProgressEvent {
                                task_id: task_clone.clone(),
                                percent: Self::step_percent(done, total_count),
                                message: "Ses dosyaları paralel dönüştürülüyor...".to_string(),
                                current_file: Some(file.clone()),
                            });
                            Ok::<(usize, PathBuf), AppError>((idx, res))
                        })
                        .collect::<AppResult<Vec<(usize, PathBuf)>>>()
                })
                .await
                .map_err(|e| AppError::Generic(format!("Ses iş parçacığı hatası: {}", e)))??;

                indexed_outputs.sort_by_key(|(idx, _)| *idx);
                output_paths.extend(indexed_outputs.into_iter().map(|(_, p)| p));
            } else {
                for (idx, file) in files.iter().enumerate() {
                    Self::ensure_not_cancelled(&cancel_flag)?;
                    emit(
                        Self::step_percent(idx, total_count),
                        "Medya dönüştürülüyor...",
                        Some(file.clone()),
                    );
                    let emitter_clone = emitter.clone();
                    let f_clone = file.clone();
                    let act_clone = target.clone();
                    let dest_clone = destination_dir.clone();
                    let mut opts_clone = options.clone();
                    if act_clone == "compress_video" {
                        // Sıkıştırma, tam kalite (CRF 18) varsayılanında boyut küçültmez.
                        let crf = opts_clone.video_crf.unwrap_or(23);
                        opts_clone.video_crf = Some(crf);
                    } else if act_clone == "compress_audio" {
                        let bitrate = opts_clone.audio_bitrate_kbps.unwrap_or(192);
                        opts_clone.audio_bitrate_kbps = Some(bitrate);
                    }
                    let task_clone = task_id.clone();
                    let cancel_clone = cancel_flag.clone();
                    let converted = tokio::task::spawn_blocking(move || {
                        MediaEngine::convert_media(
                            &emitter_clone,
                            &f_clone,
                            &act_clone,
                            &dest_clone,
                            &opts_clone,
                            &task_clone,
                            &cancel_clone,
                        )
                    })
                    .await
                    .map_err(|e| AppError::Generic(format!("Medya iş parçacığı hatası: {}", e)))??;
                    output_paths.push(converted);
                }
            }
        }
        // 14) Ofis / belge dönüşümleri
        else if target == "pdf"
            || target == "docx"
            || target == "txt"
            || target == "html"
            || files.iter().all(|f| FormatCatalog::is_document(f))
        {
            if files.len() > 1 && files.iter().all(|f| !FormatCatalog::is_pdf(f)) {
                let files_clone = files.clone();
                let target_clone = target.clone();
                let dest_clone = destination_dir.clone();
                let emitter_clone = emitter.clone();
                let task_clone = task_id.clone();
                let cancel_clone = cancel_flag.clone();
                let completed = Arc::new(AtomicUsize::new(0));

                let mut indexed_outputs = tokio::task::spawn_blocking(move || {
                    files_clone
                        .par_iter()
                        .enumerate()
                        .map(|(idx, file)| {
                            Self::ensure_not_cancelled(&cancel_clone)?;
                            let res = Self::convert_single_document(
                                file,
                                &target_clone,
                                &dest_clone,
                                overwrite,
                            )?;
                            let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                            emitter_clone.emit(ProgressEvent {
                                task_id: task_clone.clone(),
                                percent: Self::step_percent(done, total_count),
                                message: "Belgeler paralel dönüştürülüyor...".to_string(),
                                current_file: Some(file.clone()),
                            });
                            Ok::<(usize, PathBuf), AppError>((idx, res))
                        })
                        .collect::<AppResult<Vec<(usize, PathBuf)>>>()
                })
                .await
                .map_err(|e| AppError::Generic(format!("Belge iş parçacığı hatası: {}", e)))??;

                indexed_outputs.sort_by_key(|(idx, _)| *idx);
                output_paths.extend(indexed_outputs.into_iter().map(|(_, p)| p));
            } else {
                for (idx, file) in files.iter().enumerate() {
                    Self::ensure_not_cancelled(&cancel_flag)?;
                    if FormatCatalog::is_pdf(file) && target == "docx" {
                        emit(
                            Self::step_percent(idx, total_count),
                            "Word belgesi oluşturuluyor...",
                            Some(file.clone()),
                        );
                        let f_clone = file.clone();
                        let dest_clone = destination_dir.clone();
                        let opts = options.clone();
                        let cancel_clone = cancel_flag.clone();
                        let docx = tokio::task::spawn_blocking(move || {
                            Self::pdf_to_docx(&f_clone, &dest_clone, &opts, false, Some(&cancel_clone))
                        })
                        .await
                        .map_err(|e| AppError::Generic(format!("PDF iş parçacığı hatası: {}", e)))??;
                        output_paths.push(docx);
                        continue;
                    }

                    emit(
                        Self::step_percent(idx, total_count),
                        "Belge dönüştürülüyor...",
                        Some(file.clone()),
                    );
                    let f_clone = file.clone();
                    let act_clone = target.clone();
                    let dest_clone = destination_dir.clone();
                    let converted = tokio::task::spawn_blocking(move || {
                        Self::convert_single_document(&f_clone, &act_clone, &dest_clone, overwrite)
                    })
                    .await
                    .map_err(|e| AppError::Generic(format!("Belge motoru hatası: {}", e)))??;
                    output_paths.push(converted);
                }
            }
        }
        // 15) Eşleşmeyen çift: sessiz ZIP üretme, net hata ver.
        else {
            for file in &files {
                Self::ensure_supported_pair(&FormatCatalog::normalize_extension(file), &target)?;
            }
            return Err(AppError::UnsupportedFormat(format!(
                "'{}' işlemi bu dosya türü için desteklenmiyor",
                target
            )));
        }

        if output_paths.is_empty() {
            return Err(AppError::Generic(
                "Dönüştürme tamamlandı ancak çıktı dosyası üretilemedi.".to_string(),
            ));
        }

        emit(100.0, "Tamamlandı!", None);

        let output_strings: Vec<String> = output_paths
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();

        Ok(ConversionResult {
            success: true,
            output_files: output_strings,
            error_message: None,
            duration_ms: start_time.elapsed().as_millis() as u64,
        })
    }

    // ------------------------------------------------------------- helpers
    /// Kaynak uzantısı -> hedef eşleşmesi destekleniyor mu?
    /// Eşleşmeyen çiftlerde çağıran taraf net hata döndürür (sessiz ZIP yok).
    pub fn ensure_supported_pair(source_ext: &str, target: &str) -> AppResult<()> {
        let ext = FormatCatalog::normalize_extension(&format!(
            "x.{}",
            source_ext.trim().trim_start_matches('.')
        ));
        let normalized_target = target.trim().to_lowercase();
        let target = normalized_target.trim_start_matches('.');

        let is_image = FormatCatalog::image_extensions().contains(&ext.as_str());
        let is_document = FormatCatalog::document_extensions().contains(&ext.as_str());
        let is_video = FormatCatalog::video_extensions().contains(&ext.as_str());
        let is_audio = FormatCatalog::audio_extensions().contains(&ext.as_str());

        let supported = match target {
            "zip" | "7z" | "tar_gz" => true,
            "pdf" => is_image || is_document,
            "docx" | "txt" | "html" => is_document,
            "png" | "jpg" | "jpeg" | "webp" | "avif" | "jxl" | "jpegxl" | "bmp" | "tiff" | "tif"
            | "ico" | "gif" | "compress_image" => is_image,
            "mp4" | "mkv" | "webm" | "mp3" | "wav" | "aac" | "flac" | "ogg" | "compress_video"
            | "compress_audio" => is_video || is_audio,
            _ => false,
        };

        if supported {
            Ok(())
        } else {
            Err(AppError::UnsupportedFormat(format!(
                "'{}' -> '{}' dönüşümü desteklenmiyor",
                ext, target
            )))
        }
    }

    fn convert_single_document(
        file: &str,
        target: &str,
        destination_dir: &Path,
        overwrite: bool,
    ) -> AppResult<PathBuf> {
        let is_markdown = FormatCatalog::is_markdown(file);
        if is_markdown && target == "docx" {
            if let Ok(path) = MathEngine::convert_to_math_docx(file, destination_dir, overwrite, None) {
                return Ok(path);
            }
        }

        let ext = FormatCatalog::normalize_extension(file);
        if ext == "json" {
            return Self::convert_json_document(file, target, destination_dir, overwrite);
        }
        if matches!(
            ext.as_str(),
            "docx" | "odt" | "xlsx" | "xls" | "pptx" | "rtf" | "html"
        ) {
            if let Ok(path) = crate::services::OfficeEngine::convert(file, target, destination_dir)
            {
                return Ok(path);
            }
        }

        crate::services::DocumentEngine::convert(file, target, destination_dir, overwrite)
    }

    /// JSON düz metin olarak ele alınır (veri dosyası; belge motoru okumaz).
    fn convert_json_document(
        file: &str,
        target: &str,
        destination_dir: &Path,
        overwrite: bool,
    ) -> AppResult<PathBuf> {
        let raw = std::fs::read_to_string(file)
            .map_err(|e| AppError::Generic(format!("JSON dosyası okunamadı ({}): {}", file, e)))?;
        let stem = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("belge");

        match target {
            "txt" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.txt", stem)),
                    overwrite,
                );
                std::fs::write(&out, &raw)?;
                Ok(out)
            }
            "html" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.html", stem)),
                    overwrite,
                );
                let escaped = raw
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                std::fs::write(
                    &out,
                    format!(
                        "<!doctype html><html lang=\"tr\"><head><meta charset=\"utf-8\"></head><body><pre>{}</pre></body></html>",
                        escaped
                    ),
                )?;
                Ok(out)
            }
            "docx" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.docx", stem)),
                    overwrite,
                );
                DocxWriter::create_from_pages(&out, std::slice::from_ref(&raw))?;
                Ok(out)
            }
            "pdf" => {
                let out = ImageEngine::get_unique_path(
                    &destination_dir.join(format!("{}.pdf", stem)),
                    overwrite,
                );
                crate::services::DocumentEngine::text_to_pdf(&raw, &out)?;
                Ok(out)
            }
            other => Err(AppError::UnsupportedFormat(format!(
                "JSON -> '{}' dönüşümü desteklenmiyor",
                other
            ))),
        }
    }

    fn ensure_not_cancelled(cancel_flag: &Arc<AtomicBool>) -> AppResult<()> {
        if cancel_flag.load(Ordering::Relaxed) {
            Err(AppError::Cancelled)
        } else {
            Ok(())
        }
    }

    fn step_percent(idx: usize, total: usize) -> f64 {
        if total == 0 {
            10.0
        } else {
            (idx as f64 / total as f64) * 85.0 + 10.0
        }
    }

    pub fn read_qr_any(file: &str) -> AppResult<String> {
        if FormatCatalog::is_pdf(file) {
            // 1) WinRT (Windows.Data.Pdf) ile sayfaları rasterleştirip QR ara
            if PdfTools::available() {
                let temp_dir =
                    std::env::temp_dir().join(format!("ld_qr_pages_{}", uuid::Uuid::new_v4()));
                let rendered = PdfTools::render_pages(file, None, &temp_dir, 200, "png");
                if let Ok(paths) = rendered {
                    for path in paths {
                        let decoded = QrEngine::read_qr_from_image(&path.to_string_lossy());
                        if let Ok(text) = decoded {
                            let _ = std::fs::remove_dir_all(&temp_dir);
                            return Ok(text);
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&temp_dir);
            }
            // 2) Gömülü bitmap'lerde QR ara
            let page_count = PdfEngine::page_count(file)?;
            for page in 1..=page_count as u32 {
                if let Ok(images) = PdfEngine::extract_page_images(file, page) {
                    for img in images {
                        if let Ok(text) = QrEngine::read_qr_from_dynamic_image(&img) {
                            return Ok(text);
                        }
                    }
                }
            }
            Err(AppError::Generic(
                "PDF içinde QR kod bulunamadı.".to_string(),
            ))
        } else {
            QrEngine::read_qr_from_image(file)
        }
    }

    fn write_ocr_output(
        files: &[String],
        destination_dir: &Path,
        pages: &[String],
        as_docx: bool,
        overwrite: bool,
    ) -> AppResult<PathBuf> {
        let base_name = if files.len() == 1 {
            format!(
                "{}_OCR",
                Path::new(&files[0])
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("belge")
            )
        } else {
            "Birlestirilmis_OCR".to_string()
        };

        if as_docx {
            let path = ImageEngine::get_unique_path(
                &destination_dir.join(format!("{}.docx", base_name)),
                overwrite,
            );
            DocxWriter::create_from_pages(&path, pages)?;
            Ok(path)
        } else {
            let path = ImageEngine::get_unique_path(
                &destination_dir.join(format!("{}.txt", base_name)),
                overwrite,
            );
            std::fs::write(&path, pages.join("\n\n---\n\n"))?;
            Ok(path)
        }
    }

    fn pdf_to_txt(
        input: &str,
        destination_dir: &Path,
        options: &ConversionOptions,
    ) -> AppResult<PathBuf> {
        let mut pages: Vec<(u32, String, Option<String>)> = Vec::new();

        // 1) Dahili saf Rust PDF metin çözücü
        if let Ok(extracted) = crate::services::pdf_text::extract_pages(input) {
            for (index, page) in extracted.iter().enumerate() {
                pages.push(((index + 1) as u32, page.trim().to_string(), None));
            }
        }

        // 2) Yedek: lopdf metin çıkarma
        if pages.is_empty() {
            let (extracted, _) = PdfEngine::extract_text(input, options)?;
            for (page_num, content) in extracted {
                pages.push((page_num, content, None));
            }
        }

        // 3) Metin katmanı boş sayfalarda OCR: sonuç kendi sayfa bölümüne yazılır.
        let empty_pages: Vec<u32> = pages
            .iter()
            .filter(|(_, text, _)| text.is_empty())
            .map(|(page_num, _, _)| *page_num)
            .collect();
        let mut failed_pages = 0usize;
        for page in empty_pages {
            match Self::ocr_pdf_page(input, page) {
                Ok(ocr) if !ocr.trim().is_empty() => {
                    if let Some(slot) = pages.iter_mut().find(|(n, _, _)| *n == page) {
                        slot.2 = Some(ocr);
                    }
                }
                Ok(_) => failed_pages += 1,
                Err(_) => failed_pages += 1,
            }
        }

        if failed_pages > 0 {
            crate::logging::warn(&format!(
                "PDF -> TXT: {} sayfa okunamadi (metin katmani yok ve OCR basarisiz).",
                failed_pages
            ));
        }

        let found_text = pages.iter().any(|(_, text, ocr)| {
            !text.trim().is_empty() || ocr.as_deref().is_some_and(|t| !t.trim().is_empty())
        });
        if !found_text {
            return Err(AppError::Pdf(
                "PDF içinde okunabilir metin bulunamadı (taranmış sayfalar için OCR gerekli)."
                    .to_string(),
            ));
        }

        let text = Self::assemble_page_text(&pages);
        let stem = Path::new(input)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("belge");
        let out = ImageEngine::get_unique_path(
            &destination_dir.join(format!("{}.txt", stem)),
            options.overwrite_existing,
        );
        std::fs::write(&out, text)?;
        Ok(out)
    }

    /// Sayfa bölümlerini numara sırasıyla üretir; OCR metni ilgili sayfanın
    /// bölümüne yazılır (dosya sonuna ayrı yığılmaz).
    pub fn assemble_page_text(pages: &[(u32, String, Option<String>)]) -> String {
        let mut out = String::new();
        for (page_num, text, ocr) in pages {
            let body = if !text.trim().is_empty() {
                text.as_str()
            } else {
                ocr.as_deref().unwrap_or("")
            };
            out.push_str(&format!("--- Sayfa {} ---\n{}\n\n", page_num, body.trim()));
        }
        out
    }

    fn ocr_pdf_page(input: &str, page: u32) -> AppResult<String> {
        // 1) WinRT (Windows.Data.Pdf) ile yüksek çözünürlüklü sayfa görüntüsü
        if PdfTools::available() {
            let temp_dir =
                std::env::temp_dir().join(format!("ld_pdf_ocr_render_{}", uuid::Uuid::new_v4()));
            let page_arg = page.to_string();
            if let Ok(paths) =
                PdfTools::render_pages(input, Some(&page_arg), &temp_dir, 300, "png")
            {
                for path in paths {
                    let result = OcrEngine::recognize_image(&path.to_string_lossy());
                    if let Ok(text) = result {
                        if !text.trim().is_empty() {
                            let _ = std::fs::remove_dir_all(&temp_dir);
                            return Ok(text);
                        }
                    }
                }
            }
            let _ = std::fs::remove_dir_all(&temp_dir);
        }

        if let Ok(images) = PdfEngine::extract_page_images(input, page) {
            for img in images {
                let temp = std::env::temp_dir().join(format!(
                    "ld_pdf_ocr_{}.png",
                    uuid::Uuid::new_v4()
                ));
                if img.save_with_format(&temp, image::ImageFormat::Png).is_ok() {
                    let result = OcrEngine::recognize_image(&temp.to_string_lossy());
                    let _ = std::fs::remove_file(&temp);
                    if let Ok(text) = result {
                        if !text.trim().is_empty() {
                            return Ok(text);
                        }
                    }
                }
            }
        }

        // Geriye yalnizca kaliteli yol kalir: metin katmani ya da gomulu goruntu.
        Err(AppError::Engine(
            "Bu PDF sayfasi metin icermiyor ve gomulu goruntu bulunamadi; OCR uygulanamadi."
                .to_string(),
        ))
    }

    fn pdf_to_docx(
        input: &str,
        destination_dir: &Path,
        options: &ConversionOptions,
        preserve_equations: bool,
        cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
    ) -> AppResult<PathBuf> {
        let stem = Path::new(input)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("belge");
        let out = ImageEngine::get_unique_path(
            &destination_dir.join(format!("{}.docx", stem)),
            options.overwrite_existing,
        );

        // 1) Geri yüklenen kanıtlanmış Python / PyMuPDF / pdf2docx motoru (birincil yol)
        let primary = if preserve_equations {
            MathEngine::convert_pdf_math_to_docx(input, &out, cancel)
        } else {
            MathEngine::convert_pdf_layout_to_docx(input, &out, options.pdf_mode.as_deref(), cancel)
        };
        // PDF -> DOCX yalnizca kanitlanmis PyMuPDF/pdf2docx motoruyla yapilir.
        // Motor hata verirse duz metin DOCX'e DUSULMEZ (sessiz kalite kaybi yok).
        match primary {
            Ok(res) if res.exists() => Ok(res),
            Ok(_) => Err(AppError::Engine(
                "PDF motoru cikti uretmedi (Word belgesi olusturulamadi).".to_string(),
            )),
            Err(err) => Err(err),
        }
    }

    fn pdf_pages_to_images(
        input: &str,
        destination_dir: &Path,
        options: &ConversionOptions,
        img_format: &str,
    ) -> AppResult<Vec<PathBuf>> {
        let page_count = PdfEngine::page_count(input)?;
        let stem = Path::new(input)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("belge");
        let selected = PdfEngine::parse_page_range(options.pdf_page_range.as_deref(), page_count);

        // 1) WinRT (Windows.Data.Pdf) ile sayfaları gerçek görüntü olarak rasterleştir
        if PdfTools::available() {
            let temp_dir =
                std::env::temp_dir().join(format!("ld_pdf_render_{}", uuid::Uuid::new_v4()));
            let dpi = options
                .pdf_render_dpi
                .map(u32::from)
                .unwrap_or(300)
                .clamp(72, 600);
            let rendered = PdfTools::render_pages(
                input,
                options.pdf_page_range.as_deref(),
                &temp_dir,
                dpi,
                "png",
            );
            if let Ok(paths) = rendered {
                let mut outputs = Vec::new();
                for (index, png) in paths.iter().enumerate() {
                    let page = Self::page_from_render_name(png).unwrap_or(index as u32 + 1);
                    let out = ImageEngine::get_unique_path(
                        &destination_dir.join(format!(
                            "{}_sayfa_{}.{}",
                            stem,
                            page,
                            Self::image_ext(img_format)
                        )),
                        false,
                    );
                    if img_format == "png" {
                        if std::fs::rename(png, &out).is_err() {
                            std::fs::copy(png, &out)?;
                        }
                    } else {
                        let converted = ImageEngine::convert_single(
                            &png.to_string_lossy(),
                            img_format,
                            destination_dir,
                            options,
                        )?;
                        if converted != out {
                            std::fs::rename(&converted, &out)?;
                        }
                    }
                    outputs.push(out);
                }
                let _ = std::fs::remove_dir_all(&temp_dir);
                if !outputs.is_empty() {
                    return Ok(outputs);
                }
            } else {
                let _ = std::fs::remove_dir_all(&temp_dir);
            }
        }

        // 2) Yedek: gömülü bitmap'ler / metin tabanlı GDI çizimi
        let (_, empty_pages) =
            PdfEngine::extract_text(input, &ConversionOptions::default()).unwrap_or_default();
        let mut outputs = Vec::new();

        for page in selected {
            let scanned = empty_pages.contains(&(page as u32));

            if scanned {
                // Taranmış sayfa: gömülü bitmap'i doğrudan dışa aktar
                let embedded = PdfEngine::extract_page_images(input, page as u32).unwrap_or_default();
                if !embedded.is_empty() {
                    for (index, img) in embedded.into_iter().enumerate() {
                        let out = ImageEngine::get_unique_path(
                            &destination_dir.join(format!(
                                "{}_Sayfa_{:02}_Gorsel{:02}.{}",
                                stem,
                                page,
                                index + 1,
                                Self::image_ext(img_format)
                            )),
                            false,
                        );
                        Self::save_dynamic_image(img, &out, img_format, options)?;
                        outputs.push(out);
                    }
                    continue;
                }
            }

            // Vektorel sayfa icin gercek rasterlestirici yoksa kalitesiz GDI cizimi YAPILMAZ.
            return Err(AppError::Engine(format!(
                "PDF sayfasi {} gorsele cevrilemedi: sayfa vektorel ve gomulu goruntu yok \
                 (rasterlestirici kullanilamiyor).",
                page
            )));
        }

        Ok(outputs)
    }

    fn page_from_render_name(path: &Path) -> Option<u32> {
        path.file_stem()
            .and_then(|s| s.to_str())
            .and_then(|stem| stem.rsplit('_').next())
            .and_then(|num| num.parse::<u32>().ok())
    }

    fn image_ext(format: &str) -> &'static str {
        match format {
            "jpg" | "jpeg" => "jpg",
            "jxl" => "jxl",
            _ => "png",
        }
    }

    fn save_dynamic_image(
        img: image::DynamicImage,
        output_path: &Path,
        format: &str,
        options: &ConversionOptions,
    ) -> AppResult<()> {
        match format {
            "jpg" | "jpeg" => {
                let rgb = img.to_rgb8();
                let file = std::fs::File::create(output_path)?;
                let mut writer = std::io::BufWriter::new(file);
                let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut writer,
                    options.image_quality.clamp(10, 98),
                );
                encoder.encode(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )?;
                Ok(())
            }
            _ => {
                img.save_with_format(output_path, image::ImageFormat::Png)?;
                Ok(())
            }
        }
    }

    fn resolve_destination(
        files: &[String],
        options: &ConversionOptions,
        preferences: &AppPreferences,
    ) -> AppResult<PathBuf> {
        if let Some(ref dest) = options.destination_folder {
            if !dest.trim().is_empty() {
                let path = PathBuf::from(dest);
                std::fs::create_dir_all(&path)?;
                return Ok(path);
            }
        }

        match preferences.output_directory_mode {
            OutputDirectoryMode::Desktop => dirs::desktop_dir().ok_or_else(|| {
                AppError::NotFound("Masaüstü dizini tespit edilemedi.".to_string())
            }),
            OutputDirectoryMode::Custom => {
                if !preferences.custom_output_directory.trim().is_empty() {
                    let path = PathBuf::from(&preferences.custom_output_directory);
                    std::fs::create_dir_all(&path)?;
                    Ok(path)
                } else {
                    Self::fallback_source_dir(files)
                }
            }
            OutputDirectoryMode::SameAsSource => Self::fallback_source_dir(files),
        }
    }

    fn fallback_source_dir(files: &[String]) -> AppResult<PathBuf> {
        if let Some(first) = files.first() {
            let p = Path::new(first);
            if p.is_dir() {
                return Ok(p.parent().unwrap_or(p).to_path_buf());
            }
            if let Some(parent) = p.parent() {
                return Ok(parent.to_path_buf());
            }
        }
        dirs::desktop_dir().ok_or_else(|| AppError::NotFound("Hedef klasör belirlenemedi.".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmatched_pair_returns_clear_error_not_zip() {
        let err = ConversionDispatcher::ensure_supported_pair("csv", "png").unwrap_err();
        assert!(matches!(err, AppError::UnsupportedFormat(_)), "{err}");
        assert!(
            err.to_string().contains("'csv' -> 'png' dönüşümü desteklenmiyor"),
            "mesaj: {err}"
        );

        let err = ConversionDispatcher::ensure_supported_pair("json", "mp4").unwrap_err();
        assert!(matches!(err, AppError::UnsupportedFormat(_)), "{err}");
        assert!(err.to_string().contains("'json' -> 'mp4'"), "mesaj: {err}");
    }

    #[test]
    fn supported_pairs_are_accepted() {
        for (ext, target) in [
            ("csv", "txt"),
            ("csv", "pdf"),
            ("json", "docx"),
            ("json", "html"),
            ("docx", "zip"),
            ("png", "jpg"),
        ] {
            assert!(
                ConversionDispatcher::ensure_supported_pair(ext, target).is_ok(),
                "{ext} -> {target} desteklenmeliydi"
            );
        }
    }

    #[test]
    fn ocr_text_is_embedded_in_its_page_section() {
        let pages = vec![
            (1u32, "Birinci sayfa".to_string(), None),
            (2u32, String::new(), Some("Taranmis ikinci sayfa".to_string())),
            (3u32, "Ucuncu sayfa".to_string(), None),
        ];
        let text = ConversionDispatcher::assemble_page_text(&pages);

        let p1 = text.find("--- Sayfa 1 ---").expect("sayfa 1 bölümü");
        let p2 = text.find("--- Sayfa 2 ---").expect("sayfa 2 bölümü");
        let p3 = text.find("--- Sayfa 3 ---").expect("sayfa 3 bölümü");
        assert!(p1 < p2 && p2 < p3, "sayfa sırası korunmalı: {text}");

        let page2_section = &text[p2..p3];
        assert!(
            page2_section.contains("Taranmis ikinci sayfa"),
            "OCR metni Sayfa 2 bölümünde olmalı: {text}"
        );
        assert_eq!(
            text.matches("Taranmis ikinci sayfa").count(),
            1,
            "OCR metni sonda ayrıca yığılmamalı: {text}"
        );
        assert!(
            !text[p3..].contains("Taranmis ikinci sayfa"),
            "OCR metni dosya sonunda olmamalı: {text}"
        );
    }
}
