//! JPEG XL testleri: paketlenmiş cjxl/djxl ile PNG -> JXL -> PNG roundtrip.

use std::path::PathBuf;

use app_lib::models::ConversionOptions;
use app_lib::services::{EngineResolver, ImageEngine};

fn temp_dir(name: &str) -> PathBuf {
    // ponytail: ara dosyalar depo kökündeki temp_out altında tutulur; sandbox'lı ortamda
    // çalışma alanı içindeki cjxl/djxl yalnızca çalışma alanına yazabiliyor.
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("temp_out")
        .join(format!("ld_jxl_{}_{}", name, uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn png_to_jxl_to_png_roundtrip() {
    if !EngineResolver::jxl_available() {
        eprintln!("ATLANDI: cjxl/djxl bulunamadı ve FFmpeg'de libjxl yok");
        return;
    }

    let dir = temp_dir("roundtrip");
    let png_dir = dir.join("png");
    let jxl_dir = dir.join("jxl");
    let back_dir = dir.join("back");
    for d in [&png_dir, &jxl_dir, &back_dir] {
        std::fs::create_dir_all(d).unwrap();
    }

    // 64x48 renk geçişli kaynak görsel
    let source = png_dir.join("kaynak.png");
    let mut img = image::RgbImage::new(64, 48);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = image::Rgb([(x * 4) as u8, (y * 5) as u8, ((x + y) * 2) as u8]);
    }
    image::DynamicImage::ImageRgb8(img)
        .save_with_format(&source, image::ImageFormat::Png)
        .unwrap();

    let jxl = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "jxl",
        &jxl_dir,
        &ConversionOptions {
            image_quality: 90,
            ..Default::default()
        },
    )
    .expect("PNG -> JXL başarısız");

    let header = std::fs::read(&jxl).unwrap();
    assert_eq!(&header[..2], &[0xFF, 0x0A], "JXL imzası hatalı");
    assert!(std::fs::metadata(&jxl).unwrap().len() > 100, "JXL çıktısı boş");

    let back = ImageEngine::convert_single(
        &jxl.to_string_lossy(),
        "png",
        &back_dir,
        &ConversionOptions::default(),
    )
    .expect("JXL -> PNG başarısız");

    let decoded = image::open(&back).expect("dönen PNG açılamadı");
    assert_eq!(
        (decoded.width(), decoded.height()),
        (64, 48),
        "boyutlar korunmadı"
    );

    // Kayıpsız olmasa da renkler yakın kalmalı (beyaz/siyah kayması yok).
    let px = decoded.to_rgb8().get_pixel(32, 24).0;
    assert!(
        px.iter().all(|c| *c > 10 && *c < 245),
        "piksel beklenmedik: {:?}",
        px
    );

    let _ = std::fs::remove_dir_all(dir);
}
