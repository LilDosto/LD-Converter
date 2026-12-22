//! Komut satırından dönüştürme (Explorer sağ tık menüsü için).
//!
//! Kullanım: `ld-converter.exe --convert <eylem> <dosya...>`
//! Arayüz açılmaz; sonuç bir mesaj penceresiyle bildirilir.

use std::path::Path;

use crate::error::AppError;
use crate::logging;
use crate::models::{AppPreferences, ConversionOptions};
use crate::services::{ConversionDispatcher, ProgressEmitter};
use crate::utils::message_box;

fn parse(args: &[String]) -> Option<(String, Vec<String>)> {
    let index = args.iter().position(|arg| arg == "--convert")?;
    let action = args.get(index + 1)?.clone();
    let files: Vec<String> = args[index + 2..]
        .iter()
        .filter(|arg| !arg.starts_with("--"))
        .cloned()
        .collect();
    if files.is_empty() {
        return None;
    }
    Some((action, files))
}

/// `--convert` işaretini işler. Komut satırı bu moddaysa süreç burada biter.
pub fn run(args: &[String]) -> i32 {
    let silent = args.iter().any(|arg| arg == "--silent");
    let notify = |title: &str, message: &str, is_error: bool| {
        if !silent {
            message_box(title, message, is_error);
        }
    };

    let Some((action, files)) = parse(args) else {
        notify(
            "LD Converter",
            "Kullanım: ld-converter.exe --convert <eylem> <dosya...>",
            true,
        );
        return 2;
    };

    let existing: Vec<String> = files
        .into_iter()
        .filter(|file| Path::new(file).exists())
        .collect();
    if existing.is_empty() {
        notify("LD Converter", "Seçilen dosya bulunamadı.", true);
        return 2;
    }

    logging::info(&format!(
        "Komut satırı dönüşümü: eylem={}, dosya={}",
        action,
        existing.len()
    ));

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            notify("LD Converter", &format!("Motor başlatılamadı: {}", err), true);
            return 1;
        }
    };

    let result = runtime.block_on(async {
        ConversionDispatcher::execute_task(
            ProgressEmitter::silent(),
            existing.clone(),
            action.clone(),
            ConversionOptions::default(),
            AppPreferences::default(),
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            uuid::Uuid::new_v4().to_string(),
        )
        .await
    });

    match result {
        Ok(conversion) => {
            logging::info(&format!(
                "Komut satırı dönüşümü tamamlandı: {} çıktı",
                conversion.output_files.len()
            ));
            let first = conversion
                .output_files
                .first()
                .cloned()
                .unwrap_or_default();
            let folder = Path::new(&first)
                .parent()
                .map(|path| path.display().to_string())
                .unwrap_or(first);
            notify(
                "LD Converter",
                &format!(
                    "Dönüştürme tamamlandı.\n\n{} dosya oluşturuldu.\n\nKlasör:\n{}",
                    conversion.output_files.len(),
                    folder
                ),
                false,
            );
            0
        }
        Err(err) => {
            let text = match &err {
                AppError::UnsupportedFormat(message) => message.clone(),
                other => other.to_string(),
            };
            logging::error(&format!("Komut satırı dönüşümü başarısız: {}", text));
            notify("LD Converter - Dönüştürme Hatası", &text, true);
            1
        }
    }
}
