import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppPreferences,
  ConversionOptions,
  ConversionResult,
  EngineStatus,
  HistoryEntry,
  ProgressEventPayload,
  ToolChoice,
} from "./types";

export const tauriApi = {
  // Catalog
  async getChoicesForFiles(files: string[]): Promise<ToolChoice[]> {
    return invoke<ToolChoice[]>("get_choices_for_files", { files });
  },

  async getDefaultChoices(): Promise<ToolChoice[]> {
    return invoke<ToolChoice[]>("get_default_choices");
  },

  // Conversion
  async executeConversion(
    inputFiles: string[],
    targetActionId: string,
    options?: ConversionOptions,
    taskId?: string
  ): Promise<ConversionResult> {
    return invoke<ConversionResult>("execute_conversion", {
      inputFiles,
      targetActionId,
      options: options ?? null,
      taskId: taskId ?? null,
    });
  },

  async cancelConversion(taskId: string): Promise<boolean> {
    return invoke<boolean>("cancel_conversion", { taskId });
  },

  // Preferences
  async getPreferences(): Promise<AppPreferences> {
    return invoke<AppPreferences>("get_preferences");
  },

  async savePreferences(preferences: AppPreferences): Promise<void> {
    return invoke<void>("save_preferences", { preferences });
  },

  // History
  async getHistory(): Promise<HistoryEntry[]> {
    return invoke<HistoryEntry[]>("get_history");
  },

  async clearHistory(): Promise<void> {
    return invoke<void>("clear_history");
  },

  // System & Engines
  async resolveToolsStatus(): Promise<EngineStatus> {
    return invoke<EngineStatus>("resolve_tools_status");
  },

  async openFolder(path: string): Promise<void> {
    return invoke<void>("open_folder", { path });
  },

  async readQr(imagePath: string): Promise<string> {
    return invoke<string>("read_qr", { imagePath });
  },

  async logDirectory(): Promise<string> {
    return invoke<string>("log_directory");
  },

  // Window Controls
  async minimizeWindow(): Promise<void> {
    return invoke<void>("minimize_window");
  },

  async maximizeWindow(): Promise<void> {
    return invoke<void>("maximize_window");
  },

  async closeWindow(): Promise<void> {
    return invoke<void>("close_window");
  },

  // Event Listeners
  onConversionProgress(callback: (payload: ProgressEventPayload) => void): Promise<UnlistenFn> {
    return listen<ProgressEventPayload>("conversion-progress", (event) => {
      callback(event.payload);
    });
  },
};
