use std::path::Path;

use rqrr::PreparedImage;

use crate::error::{AppError, AppResult};

pub struct QrEngine;

impl QrEngine {
    pub fn read_qr_from_image(image_path: &str) -> AppResult<String> {
        let p = Path::new(image_path);
        if !p.exists() {
            return Err(AppError::NotFound(image_path.to_string()));
        }

        let img = image::open(p)?;
        Self::read_qr_from_dynamic_image(&img)
    }

    pub fn read_qr_from_dynamic_image(img: &image::DynamicImage) -> AppResult<String> {
        let gray = img.to_luma8();
        let mut prepared = PreparedImage::prepare(gray);
        let grids = prepared.detect_grids();

        if grids.is_empty() {
            return Err(AppError::Generic(
                "Görsel içerisinde geçerli bir QR kod tespit edilemedi.".to_string(),
            ));
        }

        let mut contents = Vec::new();
        for grid in grids {
            let mut bytes = Vec::new();
            if grid.decode_to(&mut bytes).is_ok() {
                let content = String::from_utf8_lossy(&bytes).to_string();
                if !content.is_empty() {
                    contents.push(content);
                }
            }
        }

        if contents.is_empty() {
            Err(AppError::Generic(
                "QR kod bulundu ancak içeriği çözümlenemedi.".to_string(),
            ))
        } else {
            Ok(contents.join("\n\n"))
        }
    }
}
