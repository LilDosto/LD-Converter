use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum OutputDirectoryMode {
    #[default]
    SameAsSource,
    Desktop,
    Custom,
}

fn default_pdf_dpi() -> u16 {
    300
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppPreferences {
    pub output_directory_mode: OutputDirectoryMode,
    pub custom_output_directory: String,
    pub overwrite_existing: bool,
    pub play_sound_effects: bool,
    pub theme: ThemeMode,
    pub default_image_quality: u8,
    pub custom_ffmpeg_path: String,
    pub custom_pandoc_path: String,
    pub custom_seven_zip_path: String,
    #[serde(default = "default_true")]
    pub auto_update_on_startup: bool,
    #[serde(default = "default_true")]
    pub start_with_windows: bool,
    /// Ayar şeması sürümü; eski dosyalarda kalite varsayılanlarını yükseltmek için kullanılır.
    #[serde(default)]
    pub settings_version: u32,
    /// Video -> GIF kalite on ayari: low | medium | high.
    #[serde(default)]
    pub gif_quality: Option<String>,
    /// PDF -> görsel rasterleştirme çözünürlüğü (150/300/600 dpi).
    #[serde(default = "default_pdf_dpi")]
    pub pdf_render_dpi: u16,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            output_directory_mode: OutputDirectoryMode::SameAsSource,
            custom_output_directory: String::new(),
            overwrite_existing: false,
            play_sound_effects: true,
            theme: ThemeMode::Dark,
            default_image_quality: 90,
            custom_ffmpeg_path: String::new(),
            custom_pandoc_path: String::new(),
            custom_seven_zip_path: String::new(),
            auto_update_on_startup: true,
            start_with_windows: true,
            settings_version: 3,
            gif_quality: None,
            pdf_render_dpi: 300,
        }
    }
}
