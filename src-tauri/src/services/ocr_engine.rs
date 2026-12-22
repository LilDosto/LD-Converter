use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::error::{AppError, AppResult};
use crate::services::engine_resolver::EngineResolver;

/// Çevrimdışı OCR: önce Tesseract CLI, yoksa Windows 10/11 yerleşik WinRT OCR motoru.
pub struct OcrEngine;

impl OcrEngine {
    pub fn recognize_image(image_path: &str) -> AppResult<String> {
        if !Path::new(image_path).exists() {
            return Err(AppError::NotFound(image_path.to_string()));
        }

        let prepared = Self::prepare_image(image_path)?;

        if let Some(text) = Self::run_tesseract(&prepared) {
            let _ = std::fs::remove_file(&prepared);
            return Ok(text);
        }

        #[cfg(windows)]
        {
            let outcome = match Self::run_windows_ocr(&prepared) {
                Ok(text) => Ok(text),
                Err(reason) => Err(AppError::Engine(format!(
                    "OCR motoru çalıştırılamadı (Tesseract yok, Windows OCR başarısız: {}). \
                     Windows Ayarlar > Zaman ve Dil > Dil'den OCR dil paketini ekleyin.",
                    reason
                ))),
            };
            let _ = std::fs::remove_file(&prepared);
            outcome
        }

        #[cfg(not(windows))]
        {
            let _ = std::fs::remove_file(&prepared);
            Err(AppError::Engine(
                "OCR motoru bulunamadı. Lütfen Tesseract kurun.".to_string(),
            ))
        }
    }

    /// OCR doğruluğu için görseli opak beyaz zeminli PNG'ye hazırlar, küçük görselleri büyütür.
    fn prepare_image(image_path: &str) -> AppResult<String> {
        let img = image::open(image_path)?;
        let mut rgba = img.to_rgba8();
        for px in rgba.pixels_mut() {
            let a = px[3] as u32;
            if a < 255 {
                for c in 0..3 {
                    px[c] = ((px[c] as u32 * a + 255 * (255 - a)) / 255) as u8;
                }
                px[3] = 255;
            }
        }
        let mut prepared = image::DynamicImage::ImageRgba8(rgba);

        let (w, h) = (prepared.width(), prepared.height());
        if w < 600 && h < 600 {
            prepared = prepared.resize_exact(w * 2, h * 2, image::imageops::FilterType::Lanczos3);
        }

        let path = std::env::temp_dir().join(format!("ld_ocr_{}.png", uuid::Uuid::new_v4()));
        prepared.save_with_format(&path, image::ImageFormat::Png)?;
        Ok(path.to_string_lossy().to_string())
    }

    fn run_tesseract(png_path: &str) -> Option<String> {
        let tess = EngineResolver::resolve_tesseract()?;

        for lang in [Some("tur+eng"), None] {
            let mut cmd = Command::new(&tess);
            #[cfg(windows)]
            cmd.creation_flags(0x08000000);
            cmd.arg(png_path).arg("stdout");
            if let Some(l) = lang {
                cmd.arg("-l").arg(l);
            }
            cmd.arg("--oem").arg("1");
            if let Ok(out) = cmd.output() {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !text.is_empty() {
                        return Some(text);
                    }
                }
            }
        }
        None
    }

    #[cfg(windows)]
    fn run_windows_ocr(png_path: &str) -> Result<String, String> {
        let escaped = png_path.replace('\'', "''");
        let script = format!(
            r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Storage.StorageFile, Windows.Storage, ContentType = WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Globalization.Language, Windows.Foundation, ContentType = WindowsRuntime]

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {{ $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' }})[0]
function Await($WinRtTask, $ResultType) {{
    $asTask = $asTaskGeneric.MakeGenericMethod($ResultType)
    $netTask = $asTask.Invoke($null, @($WinRtTask))
    $netTask.Wait(-1) | Out-Null
    $netTask.Result
}}

$file = Await ([Windows.Storage.StorageFile]::GetFileFromPathAsync('{path}')) ([Windows.Storage.StorageFile])
$stream = Await ($file.OpenAsync([Windows.Storage.FileAccessMode]::Read)) ([Windows.Storage.Streams.IRandomAccessStream])
$decoder = Await ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
$bitmap = Await ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])

$engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
if ($null -eq $engine) {{
    $lang = New-Object Windows.Globalization.Language('tr-TR')
    if ([Windows.Media.Ocr.OcrEngine]::IsLanguageSupported($lang)) {{ $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($lang) }}
}}
if ($null -eq $engine) {{
    $langEn = New-Object Windows.Globalization.Language('en-US')
    $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($langEn)
}}
if ($null -ne $engine) {{
    $result = Await ($engine.RecognizeAsync($bitmap)) ([Windows.Media.Ocr.OcrResult])
    foreach ($line in $result.Lines) {{ Write-Output $line.Text }}
}}
$stream.Dispose()
"#,
            path = escaped
        );

        let ps = std::env::var("SystemRoot")
            .map(|r| format!("{}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", r))
            .unwrap_or_else(|_| "powershell.exe".to_string());
        if !Path::new(&ps).exists() {
            return Err("powershell.exe bulunamadı".to_string());
        }

        let encoded = base64_utf16le(&script);
        let mut cmd = Command::new(&ps);
        cmd.creation_flags(0x08000000);
        cmd.arg("-NoProfile")
            .arg("-NonInteractive")
            .arg("-ExecutionPolicy")
            .arg("Bypass")
            .arg("-EncodedCommand")
            .arg(encoded);

        let out = cmd
            .output()
            .map_err(|e| format!("PowerShell çalıştırılamadı: {}", e))?;

        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr)
                .replace("_x000D_", " ")
                .replace(['\r', '\n'], " ");
            let detail: String = stderr.chars().take(400).collect();
            return Err(format!(
                "PowerShell çıkış kodu {}: {}",
                out.status.code().unwrap_or(-1),
                detail.trim()
            ));
        }

        if stdout.is_empty() {
            Err("OCR metin üretmedi (dil paketi eksik olabilir)".to_string())
        } else {
            Ok(stdout)
        }
    }
}

#[cfg(windows)]
fn base64_utf16le(text: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}
