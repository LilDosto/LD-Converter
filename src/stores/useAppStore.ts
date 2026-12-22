import { create } from "zustand";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { tauriApi } from "../lib/tauri";
import type {
  AppPreferences,
  ConversionOptions,
  EngineStatus,
  HistoryEntry,
  ProgressEventPayload,
  ToolChoice,
  UpdateInfo,
} from "../lib/types";

interface AppState {
  selectedFiles: string[];
  choices: ToolChoice[];
  selectedActionId: string | null;
  activeOptions: ConversionOptions;
  preferences: AppPreferences | null;
  history: HistoryEntry[];
  engineStatus: EngineStatus | null;
  isConverting: boolean;
  currentProgress: ProgressEventPayload | null;
  activeModal: "none" | "settings" | "history" | "qr_result" | "updater";
  qrDecodedText: string | null;
  toast: { type: "success" | "error" | "info"; message: string } | null;

  // OTA Updater state
  availableUpdate: UpdateInfo | null;
  updateBannerDismissed: boolean;
  isCheckingUpdate: boolean;
  isUpdating: boolean;
  updateProgress: { downloaded: number; total: number; percent: number } | null;

  // Actions
  setSelectedFiles: (files: string[]) => Promise<void>;
  addSelectedFiles: (files: string[]) => Promise<void>;
  removeSelectedFile: (path: string) => Promise<void>;
  clearSelectedFiles: () => Promise<void>;
  setSelectedActionId: (actionId: string | null) => void;
  updateOptions: (partial: Partial<ConversionOptions>) => void;
  loadPreferences: () => Promise<void>;
  savePreferences: (prefs: AppPreferences, customMessage?: string) => Promise<void>;
  loadHistory: () => Promise<void>;
  clearHistory: () => Promise<void>;
  loadEngineStatus: () => Promise<void>;
  setActiveModal: (modal: "none" | "settings" | "history" | "qr_result" | "updater") => void;
  setQrDecodedText: (text: string | null) => void;
  setToast: (toast: { type: "success" | "error" | "info"; message: string } | null) => void;
  startConversion: (actionId: string) => Promise<void>;
  cancelConversion: () => Promise<void>;

  // OTA Updater actions
  checkForUpdates: (silent?: boolean) => Promise<void>;
  installUpdate: () => Promise<void>;
  dismissUpdateBanner: () => void;
}

export const useAppStore = create<AppState>((set, get) => ({
  selectedFiles: [],
  choices: [],
  selectedActionId: null,
  activeOptions: {
    destination_folder: null,
    overwrite_existing: false,
    image_quality: 90,
    target_width: null,
    target_height: null,
    strip_metadata: false,
    video_preset: "medium",
    video_crf: 18,
    audio_bitrate_kbps: 320,
    start_time: null,
    end_time: null,
    mute_audio: false,
    pdf_page_range: null,
    pdf_rotate_degrees: null,
    pdf_mode: "auto",
    archive_password: null,
  },
  preferences: null,
  history: [],
  engineStatus: null,
  isConverting: false,
  currentProgress: null,
  activeModal: "none",
  qrDecodedText: null,
  toast: null,

  availableUpdate: null,
  updateBannerDismissed: false,
  isCheckingUpdate: false,
  isUpdating: false,
  updateProgress: null,

  async setSelectedFiles(files: string[]) {
    set({ selectedFiles: files, selectedActionId: null });
    if (files.length === 0) {
      const choices = await tauriApi.getDefaultChoices();
      set({ choices });
    } else {
      const choices = await tauriApi.getChoicesForFiles(files);
      set({ choices });
    }
  },

  async addSelectedFiles(newFiles: string[]) {
    const current = get().selectedFiles;
    const combined = Array.from(new Set([...current, ...newFiles]));
    await get().setSelectedFiles(combined);
  },

  async removeSelectedFile(path: string) {
    const filtered = get().selectedFiles.filter((f) => f !== path);
    await get().setSelectedFiles(filtered);
  },

  async clearSelectedFiles() {
    await get().setSelectedFiles([]);
  },

  setSelectedActionId(actionId: string | null) {
    set({ selectedActionId: actionId });
  },

  updateOptions(partial: Partial<ConversionOptions>) {
    set((state) => ({
      activeOptions: { ...state.activeOptions, ...partial },
    }));
  },

  async loadPreferences() {
    try {
      const prefs = await tauriApi.getPreferences();
      const patch: Partial<AppState> = { preferences: prefs };
      if (prefs.default_image_quality >= 10 && prefs.default_image_quality <= 100) {
        patch.activeOptions = {
          ...get().activeOptions,
          image_quality: prefs.default_image_quality,
        pdf_render_dpi: prefs.pdf_render_dpi ?? 300,
        gif_quality: prefs.gif_quality ?? "medium",
          overwrite_existing: prefs.overwrite_existing,
        };
      } else {
        patch.activeOptions = {
          ...get().activeOptions,
          overwrite_existing: prefs.overwrite_existing,
        };
      }
      set(patch);
    } catch (e) {
      console.error("Preferences load error:", e);
    }
  },

  async savePreferences(prefs: AppPreferences, customMessage?: string) {
    try {
      await tauriApi.savePreferences(prefs);
      set({
        preferences: prefs,
        activeOptions: {
          ...get().activeOptions,
          overwrite_existing: prefs.overwrite_existing,
        },
      });
      get().setToast({
        type: "success",
        message: customMessage ?? "Ayarlar başarıyla kaydedildi.",
      });
    } catch (e) {
      get().setToast({ type: "error", message: `Ayarlar kaydedilemedi: ${e}` });
    }
  },

  async loadHistory() {
    try {
      const hist = await tauriApi.getHistory();
      set({ history: hist });
    } catch (e) {
      console.error("History load error:", e);
    }
  },

  async clearHistory() {
    try {
      await tauriApi.clearHistory();
      set({ history: [] });
      get().setToast({ type: "info", message: "İşlem geçmişi temizlendi." });
    } catch (e) {
      get().setToast({ type: "error", message: `Geçmiş silinemedi: ${e}` });
    }
  },

  async loadEngineStatus() {
    try {
      const status = await tauriApi.resolveToolsStatus();
      set({ engineStatus: status });
    } catch (e) {
      console.error("Engine status error:", e);
    }
  },

  setActiveModal(modal) {
    set({ activeModal: modal });
  },

  setQrDecodedText(text) {
    set({ qrDecodedText: text });
  },

  setToast(toast) {
    set({ toast });
    if (toast) {
      setTimeout(() => {
        if (get().toast?.message === toast.message) {
          set({ toast: null });
        }
      }, 4500);
    }
  },

  async startConversion(actionId: string) {
    if (get().isConverting) {
      return;
    }

    const files = get().selectedFiles;
    if (files.length === 0) {
      get().setToast({ type: "info", message: "Lütfen önce dönüştürülecek dosya seçin." });
      return;
    }

    if (actionId === "qr_read") {
      try {
        const text = await tauriApi.readQr(files[0]);
        get().setQrDecodedText(text);
        get().setActiveModal("qr_result");
        return;
      } catch (e) {
        get().setToast({ type: "error", message: `QR okunamadı: ${e}` });
        return;
      }
    }

    const taskId = crypto.randomUUID();
    set({
      isConverting: true,
      currentProgress: { task_id: taskId, percent: 0, message: "Başlatılıyor..." },
    });

    try {
      const result = await tauriApi.executeConversion(
        files,
        actionId,
        get().activeOptions,
        taskId
      );
      if (result.success) {
        get().setToast({
          type: "success",
          message: `Dönüşüm tamamlandı! (${result.output_files.length} dosya üretildi)`,
        });
        await get().loadHistory();
      } else {
        get().setToast({
          type: "error",
          message: result.error_message || "Dönüşüm başarısız oldu.",
        });
      }
    } catch (e) {
      get().setToast({ type: "error", message: `Dönüştürme hatası: ${e}` });
    } finally {
      set({ isConverting: false, currentProgress: null });
    }
  },

  async cancelConversion() {
    const currentTask = get().currentProgress?.task_id;
    if (currentTask) {
      try {
        await tauriApi.cancelConversion(currentTask);
      } catch (e) {
        console.error("Cancel conversion error:", e);
      }
    }
    // Arka uç iptali işleyene kadar arayüzü meşgul tut; sonuç döndüğünde sıfırlanır.
    get().setToast({ type: "info", message: "İptal isteği gönderildi." });
  },

  async checkForUpdates(silent = false) {
    if (get().isCheckingUpdate || get().isUpdating) return;
    set({ isCheckingUpdate: true });

    try {
      const update = await check();
      if (update?.available) {
        const updateInfo: UpdateInfo = {
          version: update.version,
          currentVersion: update.currentVersion,
          notes: update.body,
          date: update.date,
        };
        set({ availableUpdate: updateInfo, updateBannerDismissed: false });

        const autoUpdate = get().preferences?.auto_update_on_startup ?? true;
        if (autoUpdate) {
          set({ activeModal: "updater" });
          await get().installUpdate();
        } else {
          if (!silent) {
            set({ activeModal: "updater" });
          }
        }
      } else {
        if (!silent) {
          get().setToast({
            type: "info",
            message: "LD Converter en güncel sürümde.",
          });
        }
      }
    } catch (e) {
      if (!silent) {
        get().setToast({
          type: "error",
          message: `Güncelleme kontrolü başarısız: ${e}`,
        });
      }
    } finally {
      set({ isCheckingUpdate: false });
    }
  },

  async installUpdate() {
    if (get().isUpdating) return;
    set({ isUpdating: true, updateProgress: { downloaded: 0, total: 0, percent: 0 } });

    try {
      const update = await check();
      if (!update?.available) {
        set({ isUpdating: false, updateProgress: null });
        return;
      }

      let downloaded = 0;
      let contentLength = 0;

      await update.downloadAndInstall((event) => {
        switch (event.event) {
          case "Started":
            contentLength = event.data.contentLength || 0;
            set({
              updateProgress: {
                downloaded: 0,
                total: contentLength,
                percent: 0,
              },
            });
            break;
          case "Progress":
            downloaded += event.data.chunkLength;
            const percent = contentLength > 0 ? Math.round((downloaded / contentLength) * 100) : 0;
            set({
              updateProgress: {
                downloaded,
                total: contentLength,
                percent,
              },
            });
            break;
          case "Finished":
            set({
              updateProgress: {
                downloaded: contentLength,
                total: contentLength,
                percent: 100,
              },
            });
            break;
        }
      });

      get().setToast({
        type: "success",
        message: "Güncelleme kuruldu, uygulama yeniden başlatılıyor...",
      });

      setTimeout(async () => {
        try {
          await relaunch();
        } catch (e) {
          console.error("Relaunch error:", e);
        }
      }, 1000);
    } catch (e) {
      set({ isUpdating: false, updateProgress: null });
      get().setToast({
        type: "error",
        message: `Güncelleme yüklenirken hata oluştu: ${e}`,
      });
    }
  },

  dismissUpdateBanner() {
    set({ updateBannerDismissed: true });
  },
}));
