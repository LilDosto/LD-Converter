use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::services::progress::ProgressEmitter;

use crate::error::{AppError, AppResult};
use crate::models::{ConversionOptions, ProgressEvent};
use crate::services::engine_resolver::EngineResolver;
use crate::services::image_engine::ImageEngine;

static HARDWARE_H264_ENCODER: OnceLock<Option<&'static str>> = OnceLock::new();

fn detect_hardware_h264_encoder(ffmpeg_path: &Path) -> Option<&'static str> {
    *HARDWARE_H264_ENCODER.get_or_init(|| {
        for candidate in ["h264_nvenc", "h264_qsv", "h264_amf"] {
            let mut cmd = Command::new(ffmpeg_path);
            #[cfg(windows)]
            cmd.creation_flags(0x08000000);
            cmd.args([
                "-hide_banner",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=64x64:d=0.1",
                "-c:v",
                candidate,
                "-f",
                "null",
                "-",
            ]);
            cmd.stdin(Stdio::null());
            cmd.stdout(Stdio::null());
            cmd.stderr(Stdio::null());
            if let Ok(status) = cmd.status() {
                if status.success() {
                    return Some(candidate);
                }
            }
        }
        None
    })
}

pub struct MediaEngine;

impl MediaEngine {
        /// Video -> GIF on ayari: (fps, genislik).
    fn gif_preset(quality: Option<&str>) -> (u32, u32) {
        match quality.unwrap_or("medium") {
            "low" => (10, 360),
            "high" => (24, 720),
            _ => (15, 480),
        }
    }

    /// Kullanici preset'ini (slow/medium/fast) GPU kodlayici adlarina esler.
    fn gpu_preset(kind: &str, options: &ConversionOptions) -> &'static str {
        match (kind, options.video_preset.as_deref().unwrap_or("medium")) {
            ("nvenc", "slow") => "p7",
            ("nvenc", "fast") => "p3",
            ("nvenc", _) => "p5",
            ("amf", "slow") => "quality",
            ("amf", "fast") => "speed",
            ("amf", _) => "balanced",
            ("qsv", "slow") => "slow",
            ("qsv", "fast") => "fast",
            ("qsv", _) => "medium",
            _ => "medium",
        }
    }

    /// Ses hedefi mi? `-an` yalnizca ses OLMAYAN hedeflerde kullanilabilir; ses
    /// hedefinde `-an` + `-vn` cikti dosyasini stream'siz birakir.
    fn is_audio_target(target: &str) -> bool {
        matches!(
            target.trim_start_matches('.').to_ascii_lowercase().as_str(),
            "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "compress_audio"
        )
    }

    /// yuv420p kare kodlayici tek sayili genislik/yukseklik kabul etmez.
    const EVEN_DIM_FILTER: &'static str = "scale=trunc(iw/2)*2:trunc(ih/2)*2";

    /// `-vf` zaten varsa filtreyi onunla birlestirir; yoksa ekler (tek `-vf` kurali).
    fn push_filter(args: &mut Vec<String>, filter: &str) {
        if let Some(pos) = args.iter().position(|a| a == "-vf") {
            if let Some(existing) = args.get_mut(pos + 1) {
                existing.push(',');
                existing.push_str(filter);
                return;
            }
        }
        args.push("-vf".to_string());
        args.push(filter.to_string());
    }

    /// Video hedefi icin codec/kalite argumanlarini uretir (saf fonksiyon; test edilebilir).
    /// `hw=None` CPU (libx264 + yuv420p + cift boyut filtresi) demektir.
    fn build_video_args(target: &str, options: &ConversionOptions, hw: Option<&'static str>) -> Vec<String> {
        let mut args: Vec<String> = Vec::new();
        let crf = options.video_crf.unwrap_or(23);
        if target == "webm" {
            args.extend(["-c:v".to_string(), "libvpx-vp9".to_string()]);
            args.extend(["-crf".to_string(), options.video_crf.unwrap_or(30).to_string()]);
            args.extend(["-b:v".to_string(), "0".to_string()]);
            if !options.mute_audio {
                args.extend(["-c:a".to_string(), "libopus".to_string()]);
                args.extend([
                    "-b:a".to_string(),
                    format!("{}k", options.audio_bitrate_kbps.unwrap_or(160)),
                ]);
            }
            return args;
        }
        match hw {
            Some("h264_nvenc") => {
                args.extend(["-c:v".to_string(), "h264_nvenc".to_string()]);
                args.extend(["-preset".to_string(), Self::gpu_preset("nvenc", options).to_string()]);
                args.extend(["-cq".to_string(), crf.to_string()]);
            }
            Some("h264_qsv") => {
                args.extend(["-c:v".to_string(), "h264_qsv".to_string()]);
                args.extend(["-global_quality".to_string(), crf.to_string()]);
                args.extend(["-preset".to_string(), Self::gpu_preset("qsv", options).to_string()]);
            }
            Some("h264_amf") => {
                args.extend(["-c:v".to_string(), "h264_amf".to_string()]);
                args.extend(["-rc".to_string(), "cqp".to_string()]);
                args.extend(["-quality".to_string(), Self::gpu_preset("amf", options).to_string()]);
                args.extend(["-qp_i".to_string(), crf.to_string()]);
                args.extend(["-qp_p".to_string(), crf.to_string()]);
            }
            _ => {
                args.extend(["-c:v".to_string(), "libx264".to_string()]);
                args.extend(["-crf".to_string(), crf.to_string()]);
                args.extend([
                    "-preset".to_string(),
                    options.video_preset.clone().unwrap_or_else(|| "medium".to_string()),
                ]);
                // Her libx264 yolunda oynatilabilir cikti: 8-bit 4:2:0 + cift boyut.
                args.extend(["-pix_fmt".to_string(), "yuv420p".to_string()]);
                Self::push_filter(&mut args, Self::EVEN_DIM_FILTER);
            }
        }
        args
    }

    /// FFmpeg arguman listesinin tamamini uretir (saf fonksiyon; test edilebilir).
    /// `target` normalize edilmis hedef uzantidir (mp4/mp3/webm/...).
    fn build_media_args(
        target: &str,
        input_path: &str,
        output_path: &Path,
        options: &ConversionOptions,
        hw_encoder: Option<&'static str>,
    ) -> Vec<String> {
        let mut args: Vec<String> = vec!["-y".to_string()];

        if let Some(st) = options.start_time.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            args.push("-ss".to_string());
            args.push(st.to_string());
        }
        if let Some(et) = options.end_time.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            args.push("-to".to_string());
            args.push(et.to_string());
        }

        args.push("-i".to_string());
        args.push(input_path.to_string());

        // Mute YALNIZCA video hedeflerinde: ses hedefinde `-an` (+ `-vn`) stream'siz
        // dosya uretir ("Output file does not contain any stream").
        if options.mute_audio && !Self::is_audio_target(target) {
            args.push("-an".to_string());
        }
        if options.strip_metadata {
            args.push("-map_metadata".to_string());
            args.push("-1".to_string());
        }

        match target {
            "mp4" | "mkv" | "mov" | "compress_video" => {
                args.extend(["-map".to_string(), "0:v:0".to_string()]);
                if !options.mute_audio {
                    args.extend(["-map".to_string(), "0:a?".to_string()]);
                }
                args.extend(Self::build_video_args(target, options, hw_encoder));
                if matches!(target, "mp4" | "mov") {
                    args.extend(["-movflags".to_string(), "+faststart".to_string()]);
                }
            }
            "webm" => {
                args.extend(["-map".to_string(), "0:v:0".to_string()]);
                if !options.mute_audio {
                    args.extend(["-map".to_string(), "0:a?".to_string()]);
                }
                args.extend(Self::build_video_args("webm", options, None));
            }
            "mp3" | "compress_audio" => {
                args.extend(["-vn".to_string(), "-c:a".to_string(), "libmp3lame".to_string()]);
                let br = if target == "compress_audio" {
                    96
                } else {
                    options.audio_bitrate_kbps.unwrap_or(192)
                };
                args.extend(["-b:a".to_string(), format!("{}k", br)]);
            }
            "aac" => {
                args.extend(["-vn".to_string(), "-c:a".to_string(), "aac".to_string()]);
                let br = options.audio_bitrate_kbps.unwrap_or(192);
                args.extend(["-b:a".to_string(), format!("{}k", br)]);
            }
            "wav" => {
                args.extend(["-vn".to_string(), "-c:a".to_string(), "pcm_s16le".to_string()]);
            }
            "flac" => {
                args.extend(["-vn".to_string(), "-c:a".to_string(), "flac".to_string()]);
            }
            "ogg" => {
                args.extend(["-vn".to_string(), "-c:a".to_string(), "libvorbis".to_string()]);
            }
            "gif" => {
                let (fps, width) = Self::gif_preset(options.gif_quality.as_deref());
                Self::push_filter(
                    &mut args,
                    &format!(
                        "fps={fps},scale={width}:-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse"
                    ),
                );
            }
            _ => {}
        }

        args.push(output_path.to_string_lossy().to_string());
        args
    }

pub fn convert_media(
        emitter: &ProgressEmitter,
        input_path: &str,
        target_format: &str,
        output_dir: &Path,
        options: &ConversionOptions,
        task_id: &str,
        cancel_flag: &Arc<AtomicBool>,
    ) -> AppResult<PathBuf> {
        let ffmpeg = EngineResolver::resolve_ffmpeg(None).ok_or_else(|| {
            AppError::Engine(
                "Video/Ses dönüşümü için FFmpeg bulunamadı. Lütfen Ayarlar'dan FFmpeg yolunu belirtin."
                    .to_string(),
            )
        })?;

        let input_p = Path::new(input_path);
        let base_name = input_p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("media");

        let ext = target_format.to_lowercase().trim_start_matches('.').to_string();
        let target_ext = match ext.as_str() {
            "mp4" => "mp4",
            "mkv" => "mkv",
            "webm" => "webm",
            "mov" => "mov",
            "mp3" => "mp3",
            "wav" => "wav",
            "aac" => "m4a",
            "flac" => "flac",
            "ogg" => "ogg",
            "gif" => "gif",
            "compress_video" => "mp4",
            "compress_audio" => "mp3",
            _ => &ext,
        };

        let mut output_path = output_dir.join(format!("{}.{}", base_name, target_ext));
        output_path = ImageEngine::get_unique_path(&output_path, options.overwrite_existing);

        let hw = if options.force_cpu {
            None
        } else if matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "compress_video") {
            detect_hardware_h264_encoder(Path::new(&ffmpeg))
        } else {
            None
        };

        let args = Self::build_media_args(&ext, input_path, &output_path, options, hw);

        let mut cmd = Command::new(&ffmpeg);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        cmd.args(&args);
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|e| {
            AppError::Engine(format!("FFmpeg başlatılamadı: {}", e))
        })?;

        let mut total_duration_secs: Option<f64> = None;

        if let Some(stderr) = child.stderr.take() {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                // Check cancellation inside loop
                if cancel_flag.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(&output_path);
                    return Err(AppError::Cancelled);
                }

                // Parse total duration: Duration: 00:01:23.45
                if total_duration_secs.is_none() && line.contains("Duration:") {
                    if let Some(dur_str) = line.split("Duration:").nth(1) {
                        if let Some(dur_val) = dur_str.split(',').next() {
                            total_duration_secs = Self::parse_time_str(dur_val.trim());
                        }
                    }
                }

                // Parse current progress: time=00:00:15.20
                if let Some(total) = total_duration_secs {
                    if line.contains("time=") {
                        if let Some(time_part) = line.split("time=").nth(1) {
                            if let Some(t_str) = time_part.split_whitespace().next() {
                                if let Some(cur_secs) = Self::parse_time_str(t_str) {
                                    let percent = (cur_secs / total * 100.0).clamp(1.0, 99.0);
                                    emitter.emit(ProgressEvent {
                                        task_id: task_id.to_string(),
                                        percent,
                                        message: format!("FFmpeg işleniyor (%{:.0})", percent),
                                        current_file: Some(base_name.to_string()),
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&output_path);
            return Err(AppError::Cancelled);
        }

        let status = child.wait()?;
        if status.success() && output_path.exists() {
            Ok(output_path)
        } else {
            let _ = child.kill();
            let _ = std::fs::remove_file(&output_path);
            // GPU encoder gercek girdide patladiysa isi CPU'da (libx264 + yuv420p)
            // bir kez yeniden dene; yoksa CPU'da calisacak is bosa gider.
            if !options.force_cpu && matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "compress_video") {
                let mut cpu_options = options.clone();
                cpu_options.force_cpu = true;
                return Self::convert_media(
                    emitter,
                    input_path,
                    target_format,
                    output_dir,
                    &cpu_options,
                    task_id,
                    cancel_flag,
                );
            }

            Err(AppError::Engine(format!(
                "FFmpeg dönüşümü başarısız oldu: {}",
                input_p.file_name().and_then(|n| n.to_str()).unwrap_or("")
            )))
        }
    }

    fn parse_time_str(t: &str) -> Option<f64> {
        let parts: Vec<&str> = t.split(':').collect();
        if parts.len() == 3 {
            let hours = parts[0].parse::<f64>().ok()?;
            let mins = parts[1].parse::<f64>().ok()?;
            let secs = parts[2].parse::<f64>().ok()?;
            Some(hours * 3600.0 + mins * 60.0 + secs)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod video_args_tests {
    use super::*;

    fn opts() -> ConversionOptions {
        ConversionOptions {
            video_crf: Some(20),
            audio_bitrate_kbps: Some(256),
            ..Default::default()
        }
    }

    #[test]
    fn gif_preset_mapping() {
        assert_eq!(MediaEngine::gif_preset(None), (15, 480));
        assert_eq!(MediaEngine::gif_preset(Some("low")), (10, 360));
        assert_eq!(MediaEngine::gif_preset(Some("high")), (24, 720));
        assert_eq!(MediaEngine::gif_preset(Some("bilinmeyen")), (15, 480));
    }

    #[test]
    fn gpu_preset_mapping() {
        let mut o = opts();
        o.video_preset = Some("slow".into());
        assert_eq!(MediaEngine::gpu_preset("nvenc", &o), "p7");
        assert_eq!(MediaEngine::gpu_preset("qsv", &o), "slow");
        assert_eq!(MediaEngine::gpu_preset("amf", &o), "quality");
        o.video_preset = Some("fast".into());
        assert_eq!(MediaEngine::gpu_preset("nvenc", &o), "p3");
        assert_eq!(MediaEngine::gpu_preset("amf", &o), "speed");
        o.video_preset = Some("medium".into());
        assert_eq!(MediaEngine::gpu_preset("nvenc", &o), "p5");
        assert_eq!(MediaEngine::gpu_preset("qsv", &o), "medium");
    }

    #[test]
    fn cpu_args_use_libx264_and_keep_user_crf() {
        let args = MediaEngine::build_video_args("mp4", &opts(), None);
        assert!(args.windows(2).any(|w| w[0] == "-c:v" && w[1] == "libx264"));
        assert!(args.windows(2).any(|w| w[0] == "-pix_fmt" && w[1] == "yuv420p"));
        assert!(args.windows(2).any(|w| w[0] == "-crf" && w[1] == "20"));
        assert!(args.windows(2).any(|w| w[0] == "-preset" && w[1] == "slow"));
    }

    #[test]
    fn webm_args_carry_crf_and_audio_bitrate() {
        let args = MediaEngine::build_video_args("webm", &opts(), None);
        assert!(args.windows(2).any(|w| w[0] == "-crf" && w[1] == "20"));
        assert!(args.windows(2).any(|w| w[0] == "-b:a" && w[1] == "256k"));
        assert!(args.windows(2).any(|w| w[0] == "-c:v" && w[1] == "libvpx-vp9"));
    }

    #[test]
    fn audio_targets_are_classified() {
        for t in ["mp3", "wav", "flac", "ogg", "m4a", "aac", "opus", "compress_audio", ".MP3"] {
            assert!(MediaEngine::is_audio_target(t), "{t} ses hedefi olmali");
        }
        for t in ["mp4", "mkv", "webm", "mov", "avi", "flv", "wmv", "gif", "compress_video"] {
            assert!(!MediaEngine::is_audio_target(t), "{t} ses hedefi olmamali");
        }
    }

    #[test]
    fn mute_never_reaches_audio_targets() {
        let mut o = opts();
        o.mute_audio = true;

        let mp3 = MediaEngine::build_media_args("mp3", "in.mp4", Path::new("out.mp3"), &o, None);
        assert!(!mp3.iter().any(|a| a == "-an"), "ses hedefinde -an olmamali: {mp3:?}");
        assert!(mp3.windows(2).any(|w| w[0] == "-c:a" && w[1] == "libmp3lame"));
        assert!(mp3.iter().any(|a| a == "-vn"));

        let mp4 = MediaEngine::build_media_args("mp4", "in.mkv", Path::new("out.mp4"), &o, None);
        assert!(mp4.iter().any(|a| a == "-an"), "video hedefinde -an olmali: {mp4:?}");
    }

    #[test]
    fn mp4_args_are_playable_everywhere() {
        let args = MediaEngine::build_media_args("mp4", "in.mkv", Path::new("out.mp4"), &opts(), None);
        assert!(args.windows(2).any(|w| w[0] == "-pix_fmt" && w[1] == "yuv420p"));
        assert!(args.windows(2).any(|w| w[0] == "-movflags" && w[1] == "+faststart"));
        assert!(args.windows(2).any(|w| w[0] == "-c:v" && w[1] == "libx264"));
        let vf_count = args.iter().filter(|a| *a == "-vf").count();
        assert_eq!(vf_count, 1, "tek -vf kurali: {args:?}");
        let vf = args.iter().position(|a| a == "-vf").map(|i| args[i + 1].as_str()).unwrap();
        assert!(vf.contains("scale=trunc(iw/2)*2:trunc(ih/2)*2"), "vf: {vf}");

        // mov de ayni oynatilabilirlik kurallarini alir.
        let mov = MediaEngine::build_media_args("mov", "in.mkv", Path::new("out.mov"), &opts(), None);
        assert!(mov.windows(2).any(|w| w[0] == "-pix_fmt" && w[1] == "yuv420p"));
        assert!(mov.windows(2).any(|w| w[0] == "-movflags" && w[1] == "+faststart"));
    }

    #[test]
    fn gif_filter_keeps_single_vf_and_palette_chain() {
        let args = MediaEngine::build_media_args("gif", "in.mp4", Path::new("out.gif"), &opts(), None);
        assert_eq!(args.iter().filter(|a| *a == "-vf").count(), 1);
        let vf = args.iter().position(|a| a == "-vf").map(|i| args[i + 1].as_str()).unwrap();
        assert!(vf.contains("palettegen"));
    }
}
