use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, GenericImageView, ImageEncoder, ImageFormat};

use crate::error::{AppError, AppResult};
use crate::models::ConversionOptions;

/// SVG baytlarını saf Rust (`resvg` + `tiny-skia`) ile bellekte RGBA8 görsele rasterize eder.
/// Küçük vektör çizimlerin net çıkması için en uzun kenarı en az 1024 px ölçeğine büyütür.
pub fn render_svg(bytes: &[u8]) -> Result<DynamicImage, String> {
    ImageEngine::render_svg_with_options(bytes, None, None, None)
}

static SYSTEM_FONTS: std::sync::OnceLock<std::sync::Arc<resvg::usvg::fontdb::Database>> =
    std::sync::OnceLock::new();

fn get_cached_system_fonts() -> std::sync::Arc<resvg::usvg::fontdb::Database> {
    SYSTEM_FONTS
        .get_or_init(|| {
            let mut db = resvg::usvg::fontdb::Database::new();
            db.load_system_fonts();
            std::sync::Arc::new(db)
        })
        .clone()
}

pub struct ImageEngine;

/// Animasyonlu bir kaynagin hedefe nasil yazilacagi (saf karar; test edilebilir).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnimationPlan {
    /// GIF -> GIF: kareler `GifEncoder` ile korunur.
    KeepGif,
    /// GIF/WebP -> WebP: `image` crate animasyon kodlayamaz, FFmpeg'e devredilir.
    KeepWebpViaFfmpeg,
    /// Statik hedef (jpg/png/bmp/tiff/ico/avif/jxl) veya FFmpeg yok: ilk kare + WARN.
    StaticFirstFrame,
}

/// Dönüşüm sırasında kullanılan ara dosya; kapsam dışına çıkınca silinir.
struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(dir: &Path, stem: &str, ext: &str) -> Self {
        Self {
            path: dir.join(format!(".{}-{}.tmp.{}", stem, uuid::Uuid::new_v4(), ext)),
        }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl ImageEngine {
    /// Alfa kanalı olmayan formatlara (JPG/BMP) yazarken saydam pikselleri
    /// beyaz arka plan üzerine birleştirir (siyah zemin sorununu önler).
    pub(crate) fn flatten_on_white(img: &DynamicImage) -> image::RgbImage {
        let rgba = img.to_rgba8();
        let mut output = image::RgbImage::new(rgba.width(), rgba.height());
        for (x, y, pixel) in rgba.enumerate_pixels() {
            let alpha = pixel[3] as u32;
            let blend = |channel: u8| -> u8 {
                ((channel as u32 * alpha + 255 * (255 - alpha)) / 255) as u8
            };
            output.put_pixel(
                x,
                y,
                image::Rgb([blend(pixel[0]), blend(pixel[1]), blend(pixel[2])]),
            );
        }
        output
    }

    pub fn convert_single(
        input_path: &str,
        target_format: &str,
        output_dir: &Path,
        options: &ConversionOptions,
    ) -> AppResult<PathBuf> {
        let input_p = Path::new(input_path);
        if !input_p.exists() {
            return Err(AppError::NotFound(input_path.to_string()));
        }

        let base_name = input_p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("converted");

        let ext = target_format.to_lowercase().trim_start_matches('.').to_string();
        let target_ext = match ext.as_str() {
            "jpg" | "jpeg" => "jpg",
            "png" => "png",
            "webp" => "webp",
            "bmp" => "bmp",
            "tiff" | "tif" => "tiff",
            "ico" => "ico",
            "gif" => "gif",
            "jxl" => "jxl",
            "avif" => "avif",
            _ => &ext,
        };

        let mut output_path = output_dir.join(format!("{}.{}", base_name, target_ext));
        output_path = Self::get_unique_path(&output_path, options.overwrite_existing);

        let input_ext = input_p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();

        let is_input_svg = input_ext == "svg";

        // Animasyonlu GIF/WebP kaynagi: kareler korunur (hedef animasyonu destekliyorsa).
        if Self::try_preserve_animation(input_p, target_ext, &output_path)? {
            return Ok(output_path);
        }

        let mut img = Self::open_any_image(input_p, options)?;

        if !is_input_svg {
            img = Self::apply_resize(img, options);
        }

        Self::encode_image_to_path(
            &img,
            target_ext,
            &output_path,
            output_dir,
            base_name,
            options.image_quality.clamp(1, 100),
        )?;

        Ok(output_path)
    }

    /// Herhangi bir görseli (PNG/JPG/WebP/AVIF/SVG/JXL/HEIC/RAW) belleğe yükler.
    pub fn open_any_image(input_p: &Path, options: &ConversionOptions) -> AppResult<DynamicImage> {
        if !input_p.exists() {
            return Err(AppError::NotFound(input_p.to_string_lossy().to_string()));
        }

        let input_ext = input_p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_default();

        let is_input_svg = input_ext == "svg";
        let is_input_jxl = input_ext == "jxl" || input_ext == "jpegxl";
        let is_wic_preferred = matches!(
            input_ext.as_str(),
            "heic" | "heif" | "cr2" | "nef" | "arw" | "dng" | "raw"
        );

        let base_name = input_p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("decoded");
        let work_dir = input_p
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));

        let mut img = if is_input_svg {
            Self::decode_svg_in_memory(input_p, options)?
        } else if is_input_jxl {
            let tmp = TempFile::new(work_dir, base_name, "png");
            if Self::decode_jxl(input_p, &tmp.path).is_ok() {
                image::open(&tmp.path)?
            } else {
                Self::decode_with_wic(input_p).map_err(AppError::Engine)?
            }
        } else if is_wic_preferred {
            if let Ok(im) = Self::decode_with_wic(input_p) {
                im
            } else if let Ok(im) = image::open(input_p) {
                im
            } else {
                let tmp = TempFile::new(work_dir, base_name, "png");
                let decode_opts = ConversionOptions::default();
                Self::convert_via_ffmpeg(&input_p.to_string_lossy(), &tmp.path, "png", &decode_opts)?;
                image::open(&tmp.path)?
            }
        } else {
            match image::open(input_p) {
                Ok(im) => im,
                Err(_) if input_ext == "avif" => {
                    let tmp = TempFile::new(work_dir, base_name, "png");
                    let decode_opts = ConversionOptions::default();
                    if Self::convert_via_ffmpeg(
                        &input_p.to_string_lossy(),
                        &tmp.path,
                        "png",
                        &decode_opts,
                    )
                    .is_ok()
                    {
                        image::open(&tmp.path)?
                    } else {
                        Self::decode_with_wic(input_p).map_err(AppError::Engine)?
                    }
                }
                Err(_) => {
                    if let Ok(im) = Self::decode_with_wic(input_p) {
                        im
                    } else {
                        let tmp = TempFile::new(work_dir, base_name, "png");
                        let decode_opts = ConversionOptions::default();
                        Self::convert_via_ffmpeg(
                            &input_p.to_string_lossy(),
                            &tmp.path,
                            "png",
                            &decode_opts,
                        )?;
                        image::open(&tmp.path)?
                    }
                }
            }
        };

        if !is_input_svg {
            let orientation = std::fs::read(input_p)
                .map(|bytes| read_exif_orientation(&bytes))
                .unwrap_or(1);
            if orientation != 1 {
                img = apply_orientation(img, orientation);
            }
        }

        Ok(img)
    }

    /// Animasyon cozulebilen kaynak uzantisi mi (GIF / WebP)?
    fn is_animated_source(input: &Path) -> bool {
        matches!(
            input
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .as_deref(),
            Some("gif") | Some("webp")
        )
    }

    /// Kaynaktaki TUM kareleri (delay'leri korunarak) cozer.
    /// Tek kareli ya da cozulemeyen kaynakta bos doner (cagiran statik yola duser).
    fn decode_animation_frames(input: &Path) -> Vec<image::Frame> {
        let Ok(file) = File::open(input) else {
            return Vec::new();
        };
        let reader = BufReader::new(file);
        let ext = input
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let decoded = match ext.as_str() {
            "gif" => image::codecs::gif::GifDecoder::new(reader)
                .and_then(|d| d.into_frames().collect_frames()),
            "webp" => image::codecs::webp::WebPDecoder::new(reader)
                .and_then(|d| d.into_frames().collect_frames()),
            _ => return Vec::new(),
        };
        match decoded {
            Ok(frames) if frames.len() > 1 => frames,
            _ => Vec::new(),
        }
    }

    /// Animasyonlu kaynak + hedef icin izlenecek yol (saf fonksiyon; test edilebilir).
    fn animation_plan(frame_count: usize, target: &str, ffmpeg_available: bool) -> AnimationPlan {
        if frame_count < 2 {
            return AnimationPlan::StaticFirstFrame;
        }
        match target {
            "gif" => AnimationPlan::KeepGif,
            "webp" if ffmpeg_available => AnimationPlan::KeepWebpViaFfmpeg,
            _ => AnimationPlan::StaticFirstFrame,
        }
    }

    /// Animasyonun kayboldugunu kullanici günlügüne yazar (statik hedef / FFmpeg yok).
    fn warn_animation_lost(input: &Path, frame_count: usize, target: &str) {
        crate::logging::warn(&format!(
            "[WARN] animasyon kayboldu: {} ({} kare -> ilk kare, hedef {})",
            input.display(),
            frame_count,
            target
        ));
    }

    /// Kareleri (delay'leriyle) animasyonlu GIF olarak yazar.
    fn write_animated_gif(frames: &[image::Frame], output_path: &Path) -> AppResult<()> {
        let file = File::create(output_path)?;
        let mut encoder = image::codecs::gif::GifEncoder::new(BufWriter::new(file));
        encoder.set_repeat(image::codecs::gif::Repeat::Infinite)?;
        encoder.encode_frames(frames.iter().cloned())?;
        Ok(())
    }

    /// Animasyonlu WebP'yi FFmpeg ile yazar (`image` crate animasyon kodlayamaz).
    /// `ponytail:` kalite bayragi yok (varsayilan ~75); kayip kalite sikayeti gelirse
    /// `-quality`/`-q:v` eklenir, ama bilinmeyen bayrak FFmpeg'i tumden dusurebilir.
    fn encode_animation_webp(input: &str, output: &Path) -> AppResult<()> {
        let ffmpeg = crate::services::engine_resolver::EngineResolver::resolve_ffmpeg(None)
            .ok_or_else(|| {
                AppError::Engine("Animasyonlu WebP için FFmpeg gerekli.".to_string())
            })?;
        let mut cmd = std::process::Command::new(ffmpeg);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg("-y")
            .arg("-i")
            .arg(input)
            .arg("-loop")
            .arg("0")
            .arg(output);
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());
        let status = cmd.status()?;
        if status.success() && output.exists() {
            Ok(())
        } else {
            Err(AppError::Engine(
                "Animasyonlu WebP yazılamadı.".to_string(),
            ))
        }
    }

    /// Animasyonlu kaynaksa hedefe uygun yazar ve `true` doner (cagiran erken cikar).
    fn try_preserve_animation(
        input: &Path,
        target_ext: &str,
        output_path: &Path,
    ) -> AppResult<bool> {
        if !Self::is_animated_source(input) {
            return Ok(false);
        }
        let frames = Self::decode_animation_frames(input);
        if frames.is_empty() {
            return Ok(false);
        }
        let ffmpeg_available = target_ext == "webp"
            && crate::services::engine_resolver::EngineResolver::resolve_ffmpeg(None).is_some();
        match Self::animation_plan(frames.len(), target_ext, ffmpeg_available) {
            AnimationPlan::KeepGif => {
                Self::write_animated_gif(&frames, output_path)?;
                Ok(true)
            }
            AnimationPlan::KeepWebpViaFfmpeg => {
                if Self::encode_animation_webp(&input.to_string_lossy(), output_path).is_ok() {
                    Ok(true)
                } else {
                    Self::warn_animation_lost(input, frames.len(), target_ext);
                    Ok(false)
                }
            }
            AnimationPlan::StaticFirstFrame => {
                Self::warn_animation_lost(input, frames.len(), target_ext);
                Ok(false)
            }
        }
    }

    /// Kareyi en fazla `max` kenara sigdirir; delay korunur (GIF bellek siniri).
    fn fit_frame(frame: image::Frame, max: u32) -> image::Frame {
        let (w, h) = (frame.buffer().width(), frame.buffer().height());
        if w <= max && h <= max {
            return frame;
        }
        let delay = frame.delay();
        let resized = DynamicImage::ImageRgba8(frame.into_buffer()).resize(max, max, FilterType::Lanczos3);
        image::Frame::from_parts(resized.to_rgba8(), 0, 0, delay)
    }

    pub fn create_animated_gif(
        input_paths: &[String],
        output_path: &Path,
        fps: u32,
    ) -> AppResult<PathBuf> {
        if input_paths.is_empty() {
            return Err(AppError::Generic("Görsel listesi boş".to_string()));
        }

        let file = File::create(output_path)?;
        let writer = BufWriter::new(file);
        let mut encoder = image::codecs::gif::GifEncoder::new(writer);
        encoder.set_repeat(image::codecs::gif::Repeat::Infinite)?;

        let delay_ms = (1000.0 / fps.max(1) as f64).round() as u32;
        let delay = image::Delay::from_numer_denom_ms(delay_ms, 1);
        let default_opts = ConversionOptions::default();

        for path in input_paths {
            let p = Path::new(path);
            // Animasyonlu girdi: TUM kareleri korunur (dosya basina 1 kare degil).
            let frames = Self::decode_animation_frames(p);
            if frames.is_empty() {
                let img = Self::open_any_image(p, &default_opts)?;
                let frame = image::Frame::from_parts(img.to_rgba8(), 0, 0, delay);
                encoder.encode_frame(Self::fit_frame(frame, 960))?;
            } else {
                for frame in frames {
                    encoder.encode_frame(Self::fit_frame(frame, 960))?;
                }
            }
        }

        Ok(output_path.to_path_buf())
    }

    /// Tek/çoklu görseli tek PDF belgesine dönüştürür (A4 oranlı sayfalar, JPEG gömme).
    pub fn create_pdf(
        input_paths: &[String],
        output_path: &Path,
        options: &ConversionOptions,
    ) -> AppResult<PathBuf> {
        crate::services::pdf_engine::PdfEngine::merge(input_paths, output_path, options)
    }

    /// Görseli kalitesini optimize ederek veya PNG nicemlemesi (256 renk + Floyd-Steinberg)
    /// uygulayarak sıkıştırır (EXIF/GPS verisi atılır).
    pub fn compress_image(
        input_path: &str,
        output_dir: &Path,
        options: &ConversionOptions,
    ) -> AppResult<PathBuf> {
        let input_p = Path::new(input_path);
        if !input_p.exists() {
            return Err(AppError::NotFound(input_path.to_string()));
        }
        let ext = input_p
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_lowercase())
            .unwrap_or_else(|| "jpg".to_string());

        let base_name = input_p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("compressed");
        let output_path = Self::get_unique_path(
            &output_dir.join(format!("{}.{}", base_name, ext)),
            options.overwrite_existing,
        );

        if ext == "svg" {
            return Err(AppError::Engine(
                "SVG vektör dosyası doğrudan raster sıkıştırmasını desteklemez; PNG, WebP veya AVIF'e dönüştürün."
                    .to_string(),
            ));
        }

        let target_ext = match ext.as_str() {
            "jpeg" => "jpg",
            "jpegxl" => "jxl",
            other => other,
        };

        // Sikistirma da animasyonu sessizce oldurmesin (gif/webp -> ayni format).
        if Self::try_preserve_animation(input_p, target_ext, &output_path)? {
            return Ok(output_path);
        }

        let mut img = Self::open_any_image(input_p, options)?;
        img = Self::apply_resize(img, options);

        let quality = options.image_quality.clamp(10, 95);

        if target_ext == "png" {
            Self::compress_png_lossless(&img, &output_path)?;
        } else {
            Self::encode_image_to_path(&img, target_ext, &output_path, output_dir, base_name, quality)?;
        }

        Ok(output_path)
    }

    fn apply_resize(img: DynamicImage, options: &ConversionOptions) -> DynamicImage {
        if let (Some(w), Some(h)) = (options.target_width, options.target_height) {
            if w > 0 && h > 0 && img.dimensions() != (w, h) {
                return img.resize_exact(w, h, FilterType::Lanczos3);
            }
        } else if let Some(w) = options.target_width {
            if w > 0 && img.width() != w {
                let (cur_w, cur_h) = img.dimensions();
                if cur_w > 0 {
                    let h = ((cur_h as f64 / cur_w as f64) * w as f64).round() as u32;
                    return img.resize(w, h.max(1), FilterType::Lanczos3);
                }
            }
        }
        img
    }

    /// WebP'yi libwebp ile KAYIPLI kodlar; `quality` (1..100) gercekten uygulanir.
    fn encode_webp_lossy(img: &DynamicImage, output_path: &Path, quality: u8) -> AppResult<()> {
        let rgba = img.to_rgba8();
        let encoder = webp::Encoder::from_rgba(rgba.as_raw(), rgba.width(), rgba.height());
        let memory = encoder.encode(f32::from(quality.clamp(1, 100)));
        std::fs::write(output_path, &*memory)?;
        Ok(())
    }

    fn encode_image_to_path(
        img: &DynamicImage,
        target_ext: &str,
        output_path: &Path,
        output_dir: &Path,
        base_name: &str,
        quality: u8,
    ) -> AppResult<()> {
        match target_ext {
            "png" => {
                img.save_with_format(output_path, ImageFormat::Png)?;
            }
            "jpg" => {
                let rgb = Self::flatten_on_white(img);
                let file = File::create(output_path)?;
                let mut writer = BufWriter::new(file);
                let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                    &mut writer,
                    quality.clamp(1, 100),
                );
                encoder.encode(
                    rgb.as_raw(),
                    rgb.width(),
                    rgb.height(),
                    image::ExtendedColorType::Rgb8,
                )?;
            }
            "webp" => {
                if quality >= 100 {
                    img.save_with_format(output_path, ImageFormat::WebP)?;
                } else {
                    Self::encode_webp_lossy(img, output_path, quality)?;
                }
            }
            "avif" => {
                Self::encode_avif_in_memory(img, output_path, quality)?;
            }
            "bmp" => {
                Self::flatten_on_white(img).save_with_format(output_path, ImageFormat::Bmp)?;
            }
            "tiff" => {
                img.save_with_format(output_path, ImageFormat::Tiff)?;
            }
            "gif" => {
                img.save_with_format(output_path, ImageFormat::Gif)?;
            }
            "ico" => {
                Self::save_as_ico(img, output_path)?;
            }
            "jxl" => {
                // cjxl doğrudan DynamicImage alamaz: Geçici dosyaya hızlı sıkıştırmasız PNG yazıp kodluyoruz.
                let tmp = TempFile::new(output_dir, base_name, "png");
                Self::write_fast_png(&tmp.path, img)?;
                Self::encode_jxl(&tmp.path, output_path, quality)?;
            }
            _ => {
                img.save(output_path)?;
            }
        }
        Ok(())
    }

    /// SVG baytlarını `resvg` + `tiny-skia` ile bellekte RGBA8 görsele dönüştürür.
    /// İsteğe bağlı kaynak dizini ve hedef boyut alır; hedef boyut belirtilmezse
    /// küçük SVG'leri en az 1024 px kenar boyutuna ölçekler.
    pub fn render_svg_with_options(
        bytes: &[u8],
        resources_dir: Option<&Path>,
        target_width: Option<u32>,
        target_height: Option<u32>,
    ) -> Result<DynamicImage, String> {
        let mut opt = resvg::usvg::Options {
            fontdb: get_cached_system_fonts(),
            ..Default::default()
        };
        if let Some(dir) = resources_dir {
            opt.resources_dir = Some(dir.to_path_buf());
        }

        let tree = resvg::usvg::Tree::from_data(bytes, &opt)
            .map_err(|e| format!("SVG ayrıştırılamadı: {}", e))?;

        let orig_w = tree.size().width().max(1.0);
        let orig_h = tree.size().height().max(1.0);
        let (out_w, out_h) = match (target_width, target_height) {
            (Some(tw), Some(th)) if tw > 0 && th > 0 => (tw.clamp(1, 8192), th.clamp(1, 8192)),
            (Some(tw), _) if tw > 0 => {
                let th = ((orig_h as f64 / orig_w as f64) * tw as f64).round().max(1.0) as u32;
                (tw.clamp(1, 8192), th.clamp(1, 8192))
            }
            _ => {
                let max_edge = orig_w.max(orig_h);
                let scale = if max_edge < 1024.0 { 1024.0 / max_edge } else { 1.0 };
                let ow = ((orig_w * scale).round() as u32).clamp(1, 8192);
                let oh = ((orig_h * scale).round() as u32).clamp(1, 8192);
                (ow, oh)
            }
        };

        let mut pixmap = tiny_skia::Pixmap::new(out_w, out_h)
            .ok_or_else(|| format!("SVG tuval boyutu oluşturulamadı ({}x{})", out_w, out_h))?;

        let transform =
            tiny_skia::Transform::from_scale(out_w as f32 / orig_w, out_h as f32 / orig_h);
        resvg::render(&tree, transform, &mut pixmap.as_mut());

        let mut rgba_bytes = Vec::with_capacity((out_w as usize) * (out_h as usize) * 4);
        for pixel in pixmap.pixels() {
            let color = pixel.demultiply();
            rgba_bytes.push(color.red());
            rgba_bytes.push(color.green());
            rgba_bytes.push(color.blue());
            rgba_bytes.push(color.alpha());
        }

        let rgba = image::RgbaImage::from_raw(out_w, out_h, rgba_bytes)
            .ok_or_else(|| "SVG piksel tamponu geçersiz.".to_string())?;
        Ok(DynamicImage::ImageRgba8(rgba))
    }

    /// SVG dosyasını harici bir süreç başlatmadan `resvg` ile bellekte rasterize eder.
    fn decode_svg_in_memory(input: &Path, options: &ConversionOptions) -> AppResult<DynamicImage> {
        let bytes = std::fs::read(input)?;
        Self::render_svg_with_options(
            &bytes,
            input.parent(),
            options.target_width,
            options.target_height,
        )
        .map_err(AppError::Engine)
    }

    /// Windows Imaging Component (WIC) COM API ile HEIC/HEIF/JXL/RAW vb. görselleri
    /// sıfır dış bağımlılıkla RGBA8 olarak belleğe çözer.
    #[cfg(windows)]
    pub fn decode_with_wic(path: &Path) -> Result<DynamicImage, String> {
        use windows::Win32::Foundation::GENERIC_READ;
        use windows::Win32::Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapSource,
            IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom,
            WICDecodeMetadataCacheOnDemand,
        };
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
        };
        use windows_core::{Interface, HSTRING};

        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("WIC factory başlatılamadı: {}", e))?;
            let wide_path = HSTRING::from(path.as_os_str());
            let decoder = factory
                .CreateDecoderFromFilename(
                    &wide_path,
                    None,
                    GENERIC_READ,
                    WICDecodeMetadataCacheOnDemand,
                )
                .map_err(|e| format!("WIC dosyayı açamadı: {}", e))?;
            let frame = decoder
                .GetFrame(0)
                .map_err(|e| format!("WIC kare okunamadı: {}", e))?;
            let converter = factory
                .CreateFormatConverter()
                .map_err(|e| format!("WIC renk dönüştürücü oluşturulamadı: {}", e))?;
            let source: IWICBitmapSource = frame
                .cast()
                .map_err(|e| format!("WIC kaynak arayüzü alınamadı: {}", e))?;
            converter
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None::<&IWICPalette>,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|e| format!("WIC RGBA dönüşümü başarısız: {}", e))?;

            let mut width = 0u32;
            let mut height = 0u32;
            converter
                .GetSize(&mut width, &mut height)
                .map_err(|e| format!("WIC boyut alınamadı: {}", e))?;
            if width == 0 || height == 0 {
                return Err("WIC görsel boyutları sıfır döndü.".to_string());
            }

            let stride = width
                .checked_mul(4)
                .ok_or_else(|| "WIC satır genişliği taştı.".to_string())?;
            let total_bytes = (stride as usize)
                .checked_mul(height as usize)
                .ok_or_else(|| "WIC piksel tampon boyutu taştı.".to_string())?;
            let mut buffer = vec![0u8; total_bytes];
            converter
                .CopyPixels(std::ptr::null(), stride, &mut buffer)
                .map_err(|e| format!("WIC piksel kopyalanamadı: {}", e))?;

            let rgba = image::RgbaImage::from_raw(width, height, buffer)
                .ok_or_else(|| "WIC piksel tamponu geçersiz.".to_string())?;
            Ok(DynamicImage::ImageRgba8(rgba))
        }
    }

    #[cfg(not(windows))]
    pub fn decode_with_wic(_path: &Path) -> Result<DynamicImage, String> {
        Err("Windows WIC yalnız Windows üzerinde desteklenir.".to_string())
    }

    /// 256 renk Median-Cut palet + Floyd-Steinberg hata yayılımı (dithering) + uyarlamalı
    /// satır filtresi ile 8-bit dizinli PNG üretir ve kayıpsız sıkıştırma ile karşılaştırıp küçük olanı yazar.
    /// PNG sikistir: KAYIPSIZ, en iyi sikistirma (Adaptive + Best).
    /// Renk nicemlemesi (256 renk) sessizce uygulanmaz; goruntu birebir korunur.
    fn compress_png_lossless(img: &DynamicImage, output_path: &Path) -> AppResult<()> {
        use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
        let rgba = img.to_rgba8();
        let mut bytes = Vec::new();
        let encoder =
            PngEncoder::new_with_quality(&mut bytes, CompressionType::Best, PngFilter::Adaptive);
        encoder.write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        std::fs::write(output_path, bytes)?;
        Ok(())
    }

    /// Ara işlemler için en düşük CPU yüküyle hızlı ve sıkıştırmasız PNG yazar.
    fn write_fast_png(path: &Path, img: &DynamicImage) -> AppResult<()> {
        use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
        let file = File::create(path)?;
        let writer = BufWriter::new(file);
        let encoder =
            PngEncoder::new_with_quality(writer, CompressionType::Fast, PngFilter::NoFilter);
        let rgba = img.to_rgba8();
        encoder.write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(())
    }

    /// Görseli FFmpeg başlatmadan `image` crate'inin dahili `ravif` kodlayıcısıyla AVIF'e yazar.
    fn encode_avif_in_memory(
        img: &DynamicImage,
        output_path: &Path,
        quality: u8,
    ) -> AppResult<()> {
        let rgba = img.to_rgba8();
        let file = File::create(output_path)?;
        let writer = BufWriter::new(file);
        let encoder =
            image::codecs::avif::AvifEncoder::new_with_speed_quality(writer, 8, quality.clamp(1, 100));
        encoder.write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        Ok(())
    }

    /// Görseli kare tuvale, orani koruyarak ve seffaf zeminle ortalar.
    fn fit_to_square_canvas(img: &DynamicImage, size: u32) -> image::RgbaImage {
        let resized = img.resize(size, size, FilterType::Lanczos3);
        let mut canvas = image::RgbaImage::new(size, size); // sifir = seffaf
        let offset_x = (size.saturating_sub(resized.width())) / 2;
        let offset_y = (size.saturating_sub(resized.height())) / 2;
        image::imageops::overlay(
            &mut canvas,
            &resized.to_rgba8(),
            offset_x as i64,
            offset_y as i64,
        );
        canvas
    }

    /// ICO'yu 16/32/48/256 px katmanlariyla yazar (tek 256x256 yerine).
    fn save_as_ico(img: &DynamicImage, output_path: &Path) -> AppResult<()> {
        use image::codecs::ico::{IcoEncoder, IcoFrame};
        const SIZES: [u32; 4] = [16, 32, 48, 256];
        let frames = SIZES
            .iter()
            .map(|&size| {
                let canvas = Self::fit_to_square_canvas(img, size);
                IcoFrame::as_png(
                    canvas.as_raw(),
                    size,
                    size,
                    image::ExtendedColorType::Rgba8,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let file = File::create(output_path)?;
        IcoEncoder::new(BufWriter::new(file)).encode_images(&frames)?;
        Ok(())
    }

    fn convert_via_ffmpeg(
        input_path: &str,
        output_path: &Path,
        target_ext: &str,
        options: &ConversionOptions,
    ) -> AppResult<PathBuf> {
        let ffmpeg = crate::services::engine_resolver::EngineResolver::resolve_ffmpeg(None)
            .ok_or_else(|| {
                AppError::Engine(format!(
                    "{} formatına dönüştürmek için sistemde FFmpeg kurulu olmalıdır.",
                    target_ext.to_uppercase()
                ))
            })?;

        let mut cmd = std::process::Command::new(ffmpeg);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.arg("-y").arg("-i").arg(input_path);

        if let (Some(w), Some(h)) = (options.target_width, options.target_height) {
            if w > 0 && h > 0 {
                cmd.arg("-vf").arg(format!("scale={}:{}", w, h));
            }
        } else if let Some(w) = options.target_width {
            if w > 0 {
                cmd.arg("-vf").arg(format!("scale={}:-1", w));
            }
        }

        if target_ext == "jpg" || target_ext == "jpeg" {
            let q = ((100 - options.image_quality.clamp(1, 100)) as f32 * 0.31).round() as u32;
            cmd.arg("-q:v").arg(q.clamp(1, 31).to_string());
        }

        cmd.arg(output_path);

        let status = cmd.status()?;
        if status.success() && output_path.exists() {
            Ok(output_path.to_path_buf())
        } else {
            Err(AppError::Engine(format!(
                "FFmpeg {} dönüşümü başarısız oldu.",
                target_ext.to_uppercase()
            )))
        }
    }

    /// Harici bir aracı çalıştırır; başarısızsa stderr'in son satırlarını hataya katar.
    fn run_tool(exe: &str, args: &[&str], fail_msg: &str) -> AppResult<()> {
        let mut cmd = std::process::Command::new(exe);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let output = cmd.args(args).output()?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
        let tail = lines[lines.len().saturating_sub(2)..].join(" ");
        Err(AppError::Engine(format!(
            "{}: {}",
            fail_msg,
            if tail.is_empty() { "bilinmeyen hata" } else { &tail }
        )))
    }

    /// JXL dosyasını PNG'ye çözer: önce paketlenmiş djxl.exe, yoksa libjxl'li FFmpeg.
    fn decode_jxl(input: &Path, png_out: &Path) -> AppResult<()> {
        let input_s = input.to_string_lossy().to_string();
        let png_s = png_out.to_string_lossy().to_string();

        if let Some(djxl) = crate::services::EngineResolver::resolve_jxl_decoder() {
            return Self::run_tool(
                &djxl,
                &[input_s.as_str(), png_s.as_str()],
                "JPEG XL çözülemedi",
            );
        }
        if crate::services::EngineResolver::ffmpeg_supports_jxl() {
            if let Some(ffmpeg) = crate::services::EngineResolver::resolve_ffmpeg(None) {
                return Self::run_tool(
                    &ffmpeg,
                    &["-y", "-i", input_s.as_str(), png_s.as_str()],
                    "JPEG XL çözülemedi (FFmpeg)",
                );
            }
        }
        Err(AppError::Engine(
            "JPEG XL desteği bulunamadı: tools/djxl.exe pakette yok ve FFmpeg'de libjxl yok."
                .to_string(),
        ))
    }

    /// PNG'yi JPEG XL'e kodlar: önce paketlenmiş cjxl.exe, yoksa libjxl'li FFmpeg.
    fn encode_jxl(png: &Path, output: &Path, quality: u8) -> AppResult<()> {
        let png_s = png.to_string_lossy().to_string();
        let out_s = output.to_string_lossy().to_string();

        if let Some(cjxl) = crate::services::EngineResolver::resolve_jxl_encoder() {
            let q = quality.clamp(1, 100).to_string();
            return Self::run_tool(
                &cjxl,
                &[png_s.as_str(), out_s.as_str(), "-q", q.as_str()],
                "JPEG XL kodlanamadı",
            );
        }
        if crate::services::EngineResolver::ffmpeg_supports_jxl() {
            if let Some(ffmpeg) = crate::services::EngineResolver::resolve_ffmpeg(None) {
                return Self::run_tool(
                    &ffmpeg,
                    &["-y", "-i", png_s.as_str(), out_s.as_str()],
                    "JPEG XL kodlanamadı (FFmpeg)",
                );
            }
        }
        Err(AppError::Engine(
            "JPEG XL desteği bulunamadı: tools/cjxl.exe pakette yok ve FFmpeg'de libjxl yok."
                .to_string(),
        ))
    }

    pub fn get_unique_path(path: &Path, overwrite: bool) -> PathBuf {
        if overwrite || !path.exists() {
            return path.to_path_buf();
        }

        let dir = path.parent().unwrap_or_else(|| Path::new(""));
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("output");
        let lower = file_name.to_ascii_lowercase();

        // Bileşik uzantılar (arsiv.tar.gz -> "arsiv (1).tar.gz") doğru numaralansın.
        let compound = ["tar.gz", "tar.bz2", "tar.xz"]
            .iter()
            .find(|suffix| lower.ends_with(&format!(".{}", suffix)))
            .copied();

        let (stem, ext) = match compound {
            Some(suffix) => (
                &file_name[..file_name.len() - suffix.len() - 1],
                suffix,
            ),
            None => (
                path.file_stem().and_then(|s| s.to_str()).unwrap_or("output"),
                path.extension().and_then(|e| e.to_str()).unwrap_or(""),
            ),
        };

        let mut counter = 1;
        loop {
            let candidate_name = if ext.is_empty() {
                format!("{} ({})", stem, counter)
            } else {
                format!("{} ({}).{}", stem, counter, ext)
            };
            let candidate = dir.join(candidate_name);
            if !candidate.exists() {
                return candidate;
            }
            counter += 1;
        }
    }
}

/// JPEG APP1 (`Exif\0\0`) veya TIFF başlığından EXIF Orientation (0x0112) okur.
pub fn read_exif_orientation(bytes: &[u8]) -> u8 {
    let parse_tiff = |tiff: &[u8]| -> Option<u8> {
        if tiff.len() < 8 {
            return None;
        }
        let le = match &tiff[0..2] {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let u16_at = |o: usize| -> Option<u16> {
            let s = tiff.get(o..o + 2)?;
            Some(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
        };
        let u32_at = |o: usize| -> Option<u32> {
            let s = tiff.get(o..o + 4)?;
            Some(if le {
                u32::from_le_bytes([s[0], s[1], s[2], s[3]])
            } else {
                u32::from_be_bytes([s[0], s[1], s[2], s[3]])
            })
        };
        if u16_at(2)? != 42 {
            return None;
        }
        let ifd_off = u32_at(4)? as usize;
        let count = u16_at(ifd_off)? as usize;
        for i in 0..count.min(64) {
            let entry = ifd_off + 2 + i * 12;
            if u16_at(entry)? == 0x0112 {
                return u16_at(entry + 8).map(|v| v as u8);
            }
        }
        None
    };

    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return parse_tiff(bytes).unwrap_or(1);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2;
        while i + 4 <= bytes.len() && bytes[i] == 0xFF {
            let marker = bytes[i + 1];
            if marker == 0xDA || marker == 0xD9 {
                break;
            }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if len < 2 || i + 2 + len > bytes.len() {
                break;
            }
            if marker == 0xE1 && len >= 14 && &bytes[i + 4..i + 10] == b"Exif\0\0" {
                if let Some(orientation) = parse_tiff(&bytes[i + 10..i + 2 + len]) {
                    return orientation;
                }
            }
            i += 2 + len;
        }
    }
    1
}

/// EXIF yönüne göre döndürme/aynalama uygular.
pub fn apply_orientation(img: image::DynamicImage, orientation: u8) -> image::DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_svg_scales_small_svg_to_at_least_1024px() -> Result<(), Box<dyn std::error::Error>> {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32" viewBox="0 0 64 32"><rect width="64" height="32" fill="#2563eb"/></svg>"##;
        let rendered = render_svg(svg)?;
        assert_eq!(rendered.width(), 1024);
        assert_eq!(rendered.height(), 512);
        Ok(())
    }

    #[test]
fn compress_png_lossless_preserves_pixels() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("ld_img_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir)?;
        let src = dir.join("dense.png");
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir)?;

        let rgba = image::RgbaImage::from_fn(256, 256, |x, y| {
            image::Rgba([
                ((x.wrapping_mul(3).wrapping_add(y)) % 256) as u8,
                ((x.wrapping_add(y.wrapping_mul(5))) % 256) as u8,
                ((x ^ y) % 256) as u8,
                ((x * 2) % 256) as u8,
            ])
        });
        rgba.save(&src)?;

        let opts = ConversionOptions {
            overwrite_existing: true,
            ..Default::default()
        };
        let out_path = ImageEngine::compress_image(&src.to_string_lossy(), &out_dir, &opts)?;
        let reloaded = image::open(&out_path)?.to_rgba8();
        assert_eq!(reloaded.dimensions(), (256, 256));
        // Kayipsiz: piksel piksel ayni olmali (nicemleme yok)
        assert_eq!(reloaded.as_raw(), rgba.as_raw(), "PNG sikistirma pikselleri degistirmemeli");
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ld_{}_{}", tag, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("gecici dizin olusturulamadi");
        dir
    }

    /// Kareleri farkli renklerde, 100 ms gecikmeli test GIF'i yazar.
    fn write_test_gif(
        path: &Path,
        frame_count: usize,
        size: u32,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let mut encoder =
            image::codecs::gif::GifEncoder::new(BufWriter::new(File::create(path)?));
        encoder.set_repeat(image::codecs::gif::Repeat::Infinite)?;
        for i in 0..frame_count {
            let shade = 30u8.wrapping_add((i as u8).wrapping_mul(60));
            let img = image::RgbaImage::from_pixel(
                size,
                size,
                image::Rgba([shade, 90, 200u8.wrapping_sub(shade), 255]),
            );
            encoder.encode_frame(image::Frame::from_parts(
                img,
                0,
                0,
                image::Delay::from_numer_denom_ms(100, 1),
            ))?;
        }
        Ok(())
    }

    fn count_gif_frames(path: &Path) -> Result<usize, Box<dyn std::error::Error>> {
        let decoder =
            image::codecs::gif::GifDecoder::new(BufReader::new(File::open(path)?))?;
        Ok(decoder.into_frames().collect_frames()?.len())
    }

    #[test]
    fn gif_to_gif_preserves_all_frames() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("gif2gif");
        let src = dir.join("anim.gif");
        write_test_gif(&src, 3, 32)?;
        assert_eq!(count_gif_frames(&src)?, 3, "kaynak 3 kare olmali");

        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir)?;
        let opts = ConversionOptions {
            overwrite_existing: true,
            ..Default::default()
        };
        let out = ImageEngine::convert_single(&src.to_string_lossy(), "gif", &out_dir, &opts)?;
        assert_eq!(out.extension().and_then(|e| e.to_str()), Some("gif"));
        assert_eq!(count_gif_frames(&out)?, 3, "GIF->GIF animasyonu korunmali");
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn animation_plan_matrix() {
        use AnimationPlan::*;
        assert_eq!(ImageEngine::animation_plan(3, "gif", true), KeepGif);
        assert_eq!(ImageEngine::animation_plan(3, "gif", false), KeepGif);
        assert_eq!(ImageEngine::animation_plan(3, "webp", true), KeepWebpViaFfmpeg);
        assert_eq!(ImageEngine::animation_plan(3, "webp", false), StaticFirstFrame);
        for static_target in ["png", "jpg", "bmp", "tiff", "ico", "avif", "jxl"] {
            assert_eq!(
                ImageEngine::animation_plan(3, static_target, true),
                StaticFirstFrame,
                "{static_target} animasyonu kaybeder (WARN yolu)"
            );
        }
        assert_eq!(ImageEngine::animation_plan(1, "gif", true), StaticFirstFrame);
    }

    #[test]
    fn gif_to_static_target_keeps_first_frame() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("gif2png");
        let src = dir.join("anim.gif");
        write_test_gif(&src, 3, 32)?;
        let out_dir = dir.join("out");
        std::fs::create_dir_all(&out_dir)?;
        let opts = ConversionOptions {
            overwrite_existing: true,
            ..Default::default()
        };
        let out = ImageEngine::convert_single(&src.to_string_lossy(), "png", &out_dir, &opts)?;
        let reloaded = image::open(&out)?;
        assert_eq!(reloaded.dimensions(), (32, 32));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn warn_animation_lost_is_written_to_log() {
        let Some(log_path) = crate::logging::log_path() else {
            return;
        };
        let probe = std::env::temp_dir().join(format!("anim-{}.gif", uuid::Uuid::new_v4()));
        ImageEngine::warn_animation_lost(&probe, 3, "png");
        let content = std::fs::read_to_string(&log_path).unwrap_or_default();
        assert!(
            content.contains("[WARN] animasyon kayboldu:")
                && content.contains(&probe.display().to_string()),
            "gunlukte animasyon kaybi uyarisi yok"
        );
    }

    #[test]
    fn create_animated_gif_expands_animated_inputs() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("gifexpand");
        let src = dir.join("anim.gif");
        write_test_gif(&src, 3, 24)?;
        let out = dir.join("birlesik.gif");
        ImageEngine::create_animated_gif(&[src.to_string_lossy().to_string()], &out, 10)?;
        assert_eq!(
            count_gif_frames(&out)?,
            3,
            "animasyonlu girdi dosya basina 1 kareye dusmemeli"
        );
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn ico_has_4_layers_16_32_48_256() -> Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("ico");
        let out = dir.join("icon.ico");
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(300, 200, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        }));
        ImageEngine::save_as_ico(&img, &out)?;

        let bytes = std::fs::read(&out)?;
        assert!(bytes.len() > 22, "ICO cok kucuk");
        assert_eq!(u16::from_le_bytes([bytes[2], bytes[3]]), 1, "ICO image type");
        let count = u16::from_le_bytes([bytes[4], bytes[5]]);
        assert_eq!(count, 4, "ICO katman sayisi");

        let mut sizes = Vec::new();
        for entry in (0..count as usize).map(|i| 6 + i * 16) {
            let w = if bytes[entry] == 0 { 256 } else { bytes[entry] as u32 };
            let h = if bytes[entry + 1] == 0 { 256 } else { bytes[entry + 1] as u32 };
            sizes.push((w, h));
        }
        assert_eq!(sizes, vec![(16, 16), (32, 32), (48, 48), (256, 256)]);

        let decoded = image::open(&out)?;
        assert!(decoded.width() >= 16 && decoded.height() >= 16);
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
