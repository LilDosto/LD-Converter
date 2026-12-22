//! Görsel kalite testleri: alfa -> beyaz arka plan.

use std::path::PathBuf;

use image::GenericImageView;

use app_lib::models::ConversionOptions;
use app_lib::services::ImageEngine;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ld_img_{}_{}", name, uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn transparent_png_becomes_white_in_jpg() {
    let dir = temp_dir("alpha");
    let source = dir.join("seffaf.png");

    // Tamamen saydam (0,0,0,0) 32x32 PNG
    let rgba = image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 0, 0]));
    rgba.save(&source).unwrap();

    let output = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "jpg",
        &dir,
        &ConversionOptions::default(),
    )
    .expect("PNG -> JPG başarısız");

    let converted = image::open(&output).expect("JPG açılamadı").to_rgb8();
    let pixel = converted.get_pixel(5, 5);
    eprintln!("KOSE_PIKSEL={:?}", pixel.0);
    assert!(
        pixel.0.iter().all(|channel| *channel > 245),
        "saydam alan beyaz olmadı: {:?}",
        pixel.0
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn exif_orientation_6_rotates_dimensions() {
    let dir = temp_dir("exif");
    let source = dir.join("dikey.jpg");

    let image = image::RgbImage::from_pixel(10, 20, image::Rgb([200, 30, 30]));
    image.save(&source).unwrap();

    // SOI'den hemen sonra Orientation=6 (90° CW) APP1 segmenti ekle.
    let app1: [u8; 36] = [
        0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0x00, 0x00, b'I', b'I', 0x2A, 0x00,
        0x08, 0x00, 0x00, 0x00, 0x01, 0x00, 0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let original = std::fs::read(&source).unwrap();
    let mut with_exif = Vec::with_capacity(original.len() + app1.len());
    with_exif.extend_from_slice(&original[..2]);
    with_exif.extend_from_slice(&app1);
    with_exif.extend_from_slice(&original[2..]);
    std::fs::write(&source, &with_exif).unwrap();

    assert_eq!(
        app_lib::services::image_engine::read_exif_orientation(&with_exif),
        6,
        "EXIF orientation okunamadı"
    );

    let output = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "png",
        &dir,
        &ConversionOptions::default(),
    )
    .expect("EXIF yön düzeltmeli dönüşüm başarısız");

    let converted = image::open(&output).unwrap();
    eprintln!("EXIF_DIMS={:?}", converted.dimensions());
    assert_eq!(converted.dimensions(), (20, 10), "90° döndürme uygulanmadı");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn svg_rasterizes_in_memory_and_encodes_png_jpg_avif() {
    let dir = temp_dir("svg_in_mem");
    let source = dir.join("vektor.svg");
    let svg_markup = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48" viewBox="0 0 64 48">
  <rect x="16" y="12" width="32" height="24" fill="#d92626"/>
</svg>"##;
    std::fs::write(&source, svg_markup).unwrap();

    // 1) SVG -> PNG (ölçekli: target_width=128 -> 128x96)
    let scale_opts = ConversionOptions {
        target_width: Some(128),
        ..Default::default()
    };
    let png_out = ImageEngine::convert_single(&source.to_string_lossy(), "png", &dir, &scale_opts)
        .expect("SVG -> PNG bellek içi dönüşüm başarısız");
    let png_img = image::open(&png_out).expect("SVG'den üretilen PNG açılamadı");
    assert_eq!(png_img.dimensions(), (128, 96));
    let center = png_img.to_rgba8().get_pixel(64, 48).0;
    assert!(center[0] > 180 && center[1] < 60 && center[3] > 240, "merkez kırmızı değil: {:?}", center);

    // 2) SVG -> JPG (saydam köşeler beyaz arka plana oturmalı)
    let jpg_out = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "jpg",
        &dir,
        &ConversionOptions::default(),
    )
    .expect("SVG -> JPG başarısız");
    let jpg_img = image::open(&jpg_out).expect("SVG'den üretilen JPG açılamadı").to_rgb8();
    let corner = jpg_img.get_pixel(2, 2).0;
    assert!(corner.iter().all(|c| *c > 245), "SVG -> JPG köşe beyaz değil: {:?}", corner);

    // 3) SVG -> AVIF (FFmpeg olmadan tamamen saf Rust bellek içi)
    let avif_out = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "avif",
        &dir,
        &ConversionOptions::default(),
    )
    .expect("SVG -> AVIF saf Rust dönüşümü başarısız");
    let avif_bytes = std::fs::read(&avif_out).unwrap();
    assert!(avif_bytes.len() > 64, "AVIF çıktısı beklenmedik şekilde küçük");
    assert!(
        avif_bytes.windows(8).any(|w| w == b"ftypavif" || w == b"ftypavis"),
        "AVIF kutu imzası (ftypavif) bulunamadı"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn png_to_avif_runs_in_memory_without_ffmpeg() {
    let dir = temp_dir("png_avif_in_mem");
    let source = dir.join("girdi.png");

    let mut rgba = image::RgbaImage::new(32, 32);
    for (x, y, px) in rgba.enumerate_pixels_mut() {
        *px = image::Rgba([(x * 8) as u8, (y * 8) as u8, 120, 255]);
    }
    rgba.save(&source).unwrap();

    let avif_out = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "avif",
        &dir,
        &ConversionOptions::default(),
    )
    .expect("PNG -> AVIF saf Rust dönüşümü başarısız");
    let avif_bytes = std::fs::read(&avif_out).unwrap();
    assert!(avif_bytes.len() > 64);
    assert!(
        avif_bytes.windows(8).any(|w| w == b"ftypavif" || w == b"ftypavis"),
        "PNG -> AVIF geçersiz konteyner başlığı"
    );

    let _ = std::fs::remove_dir_all(dir);
}

/// WebP: `quality` gercekten uygulanmali (30 << 95 boyut farki).
#[test]
fn webp_quality_changes_output_size() {
    let dir = temp_dir("webp_q");
    let source = dir.join("gradyan.png");
    let mut img = image::RgbImage::new(640, 480);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = image::Rgb([
            ((x * 13 + y * 7) % 256) as u8,
            ((x * 3 + y * 11) % 256) as u8,
            ((x ^ y) % 256) as u8,
        ]);
    }
    image::DynamicImage::ImageRgb8(img)
        .save_with_format(&source, image::ImageFormat::Png)
        .unwrap();

    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir).unwrap();

    let low = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "webp",
        &out_dir,
        &ConversionOptions { image_quality: 30, overwrite_existing: true, ..Default::default() },
    )
    .expect("webp q30");
    let high = ImageEngine::convert_single(
        &source.to_string_lossy(),
        "webp",
        &out_dir,
        &ConversionOptions { image_quality: 95, overwrite_existing: false, ..Default::default() },
    )
    .expect("webp q95");

    let low_len = std::fs::metadata(&low).unwrap().len();
    let high_len = std::fs::metadata(&high).unwrap().len();
    assert!(low_len < high_len, "q30 ({low_len}) q95'ten ({high_len}) kucuk olmali");
    let _ = std::fs::remove_dir_all(dir);
}

/// JPEG'e EXIF Orientation=6 (90 derece) ekleyip sikistirinca boyutlar donmeli.
#[test]
fn compress_image_applies_exif_orientation() {
    let dir = temp_dir("exif_compress");
    let source = dir.join("dikey.jpg");

    let mut img = image::RgbImage::new(120, 240);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = image::Rgb([(x % 256) as u8, (y % 256) as u8, 128]);
    }
    image::DynamicImage::ImageRgb8(img)
        .save_with_format(&source, image::ImageFormat::Jpeg)
        .unwrap();

    // EXIF APP1: II, 42, 1 giris (0x0112 = 6)
    let tiff: Vec<u8> = vec![
        b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&tiff);
    let seg_len = (payload.len() + 2) as u16;
    let mut with_exif = vec![0xFFu8, 0xD8, 0xFF, 0xE1];
    with_exif.extend_from_slice(&seg_len.to_be_bytes());
    with_exif.extend_from_slice(&payload);
    let jpeg = std::fs::read(&source).unwrap();
    with_exif.extend_from_slice(&jpeg[2..]);
    std::fs::write(&source, &with_exif).unwrap();

    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    let out = ImageEngine::compress_image(
        &source.to_string_lossy(),
        &out_dir,
        &ConversionOptions { overwrite_existing: true, ..Default::default() },
    )
    .expect("compress");

    let dims = image::open(&out).unwrap().dimensions();
    assert_eq!(dims, (240, 120), "EXIF yonu uygulanmali (120x240 -> 240x120)");
    let _ = std::fs::remove_dir_all(dir);
}
