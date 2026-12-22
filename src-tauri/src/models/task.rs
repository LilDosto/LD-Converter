use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionOptions {
    pub destination_folder: Option<String>,
    pub overwrite_existing: bool,
    pub image_quality: u8,
    pub target_width: Option<u32>,
    pub target_height: Option<u32>,
    pub strip_metadata: bool,
    pub video_preset: Option<String>,
    pub video_crf: Option<u8>,
    pub audio_bitrate_kbps: Option<u16>,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub mute_audio: bool,
    pub pdf_page_range: Option<String>,
    pub pdf_rotate_degrees: Option<i32>,
    /// PDF -> DOCX profili: auto | math | layout. Yoksa auto.
    #[serde(default)]
    pub pdf_mode: Option<String>,
    /// PDF -> görsel rasterleştirme çözünürlüğü (150/300/600). Yoksa 300.
    #[serde(default)]
    pub pdf_render_dpi: Option<u16>,
    /// true ise video kodlama CPU'da (libx264) yapilir; GPU fallback icin kullanilir.
    #[serde(default)]
    pub force_cpu: bool,
    /// Video -> GIF kalite on ayari: low | medium | high (varsayilan medium).
    #[serde(default)]
    pub gif_quality: Option<String>,
    pub archive_password: Option<String>,
}

impl Default for ConversionOptions {
    fn default() -> Self {
        Self {
            destination_folder: None,
            overwrite_existing: false,
            image_quality: 100,
            target_width: None,
            target_height: None,
            strip_metadata: false,
            video_preset: Some("slow".to_string()),
            video_crf: Some(18),
            audio_bitrate_kbps: Some(320),
            start_time: None,
            end_time: None,
            mute_audio: false,
            pdf_page_range: None,
            pdf_rotate_degrees: None,
            pdf_mode: None,
            pdf_render_dpi: None,
            force_cpu: false,
            gif_quality: None,
            archive_password: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub task_id: String,
    pub percent: f64,
    pub message: String,
    pub current_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionResult {
    pub success: bool,
    pub output_files: Vec<String>,
    pub error_message: Option<String>,
    pub duration_ms: u64,
}
