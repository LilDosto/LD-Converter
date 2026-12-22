export interface ToolChoice {
  id: string;
  display_name: string;
  category: string;
  icon_name: string;
  description: string;
}

export type ThemeMode = "Dark" | "Light" | "System";
export type OutputDirectoryMode = "SameAsSource" | "Desktop" | "Custom";

export interface AppPreferences {
  output_directory_mode: OutputDirectoryMode;
  custom_output_directory: string;
  overwrite_existing: boolean;
  play_sound_effects: boolean;
  theme: ThemeMode;
  default_image_quality: number;
  pdf_render_dpi?: number;
  gif_quality?: string;
  custom_ffmpeg_path: string;
  custom_pandoc_path: string;
  custom_seven_zip_path: string;
  auto_update_on_startup: boolean;
  start_with_windows: boolean;
  settings_version?: number;
}

export interface UpdateInfo {
  version: string;
  currentVersion: string;
  notes?: string;
  date?: string;
}

export interface ConversionOptions {
  destination_folder?: string | null;
  overwrite_existing: boolean;
  image_quality: number;
  pdf_render_dpi?: number;
  gif_quality?: string;
  target_width?: number | null;
  target_height?: number | null;
  strip_metadata: boolean;
  video_preset?: string | null;
  video_crf?: number | null;
  audio_bitrate_kbps?: number | null;
  start_time?: string | null;
  end_time?: string | null;
  mute_audio: boolean;
  pdf_page_range?: string | null;
  pdf_rotate_degrees?: number | null;
  pdf_mode?: "auto" | "math" | "layout" | null;
  archive_password?: string | null;
}

export interface ProgressEventPayload {
  task_id: string;
  percent: number;
  message: string;
  current_file?: string | null;
}

export interface ConversionResult {
  success: boolean;
  output_files: string[];
  error_message?: string | null;
  duration_ms: number;
}

export interface HistoryEntry {
  id: string;
  title: string;
  format_summary: string;
  input_files: string[];
  output_files: string[];
  original_size_bytes: number;
  output_size_bytes: number;
  timestamp: string;
  success: boolean;
  error_message?: string | null;
}

export interface EngineStatus {
  ffmpeg_path?: string | null;
  pandoc_path?: string | null;
  seven_zip_path?: string | null;
  math_engine_path?: string | null;
}
