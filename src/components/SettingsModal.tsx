import React, { useEffect, useState } from "react";
import {
  X,
  Cpu,
  CheckCircle2,
  AlertTriangle,
  Moon,
  Sun,
  Monitor,
  HardDrive,
  RefreshCw,
  Sparkles,
  FolderOpen,
  Power,
} from "lucide-react";
import { open } from "@tauri-apps/plugin-dialog";
import { getVersion } from "@tauri-apps/api/app";
import { tauriApi } from "../lib/tauri";
import { useAppStore } from "../stores/useAppStore";
import type { OutputDirectoryMode, ThemeMode } from "../lib/types";

export const SettingsModal: React.FC = () => {
  const {
    activeModal,
    setActiveModal,
    preferences,
    savePreferences,
    engineStatus,
    loadEngineStatus,
    checkForUpdates,
    isCheckingUpdate,
    setToast,
  } = useAppStore();
  const [version, setVersion] = useState("3.11.0");

  useEffect(() => {
    if (activeModal === "settings") {
      loadEngineStatus();
    }
  }, [activeModal, loadEngineStatus]);

  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);

  if (activeModal !== "settings" || !preferences) return null;

  const pickCustomFolder = async () => {
    const selected = await open({ directory: true, multiple: false });
    if (typeof selected === "string") {
      savePreferences({
        ...preferences,
        output_directory_mode: "Custom",
        custom_output_directory: selected,
      });
    }
  };

  const pickEnginePath = async (key: "custom_ffmpeg_path" | "custom_pandoc_path" | "custom_seven_zip_path") => {
    const selected = await open({ multiple: false, directory: false });
    if (typeof selected === "string") {
      await savePreferences({ ...preferences, [key]: selected });
      loadEngineStatus();
    }
  };

  const engines: {
    key?: "ffmpeg_path" | "pandoc_path" | "seven_zip_path" | "math_engine_path";
    label: string;
    readyLabel: string;
    missingLabel: string;
    builtin?: boolean;
  }[] = [
    { key: "ffmpeg_path", label: "FFmpeg (Video/Ses)", readyLabel: "Hazır", missingLabel: "Eksik" },
    { key: "pandoc_path", label: "Pandoc (Belge/LaTeX)", readyLabel: "Hazır", missingLabel: "İsteğe Bağlı" },
    { key: "seven_zip_path", label: "7-Zip (7Z/RAR)", readyLabel: "Hazır", missingLabel: "Eksik" },
    { key: "math_engine_path", label: "PDF Motoru (PyMuPDF + pdf2docx)", readyLabel: "Hazır", missingLabel: "Eksik" },
  ];

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4 animate-in fade-in duration-200 select-none">
      <div className="glass-panel w-full max-w-lg rounded-2xl p-6 flex flex-col gap-5 shadow-2xl border border-white/10 max-h-[90vh] overflow-y-auto">
        {/* Header */}
        <div className="flex items-center justify-between pb-3 border-b border-white/10">
          <div className="flex items-center gap-2">
            <Cpu className="w-5 h-5 text-primary" />
            <h2 className="text-sm font-bold text-slate-100">Ayarlar ve Motor Durumu</h2>
            <span className="text-[10px] font-mono text-cyan-400/80 bg-cyan-950/40 px-1.5 py-0.5 rounded border border-cyan-800/40">
              v{version}
            </span>
          </div>
          <button
            onClick={() => setActiveModal("none")}
            className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-white/10 transition-colors"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Engine Status Card */}
        <div className="bg-slate-900/80 rounded-xl p-3.5 border border-white/5 flex flex-col gap-2 text-xs">
          <span className="font-semibold text-slate-300 mb-1 flex items-center justify-between">
            <span>Dönüştürme Motorları</span>
            <button onClick={loadEngineStatus} className="text-[11px] text-cyan-400 hover:underline">
              Yeniden Tara
            </button>
          </span>

          <div className="grid grid-cols-1 gap-1.5 text-[11px]">
            {engines.map((engine) => {
              const found = engine.key
                ? engineStatus?.[engine.key]
                : undefined;
              return (
                <div key={engine.label} className="flex items-center gap-1.5">
                  {found ? (
                    <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
                  ) : (
                    <AlertTriangle className="w-3.5 h-3.5 text-amber-400" />
                  )}
                  <span className="text-slate-300">{engine.label}:</span>
                  <span
                    className={found ? "text-emerald-400 font-mono truncate" : "text-amber-400"}
                    title={found || undefined}
                  >
                    {found ? engine.readyLabel : engine.missingLabel}
                  </span>
                </div>
              );
            })}
          </div>
        </div>

        {/* Startup Auto-Launch Toggle */}
        <div className="bg-slate-900/80 rounded-xl p-3.5 border border-white/5 flex items-center justify-between gap-3 text-xs">
          <div className="flex items-center gap-2.5 min-w-0">
            <div
              className={`w-8 h-8 rounded-lg flex items-center justify-center shrink-0 border ${
                preferences.start_with_windows
                  ? "bg-cyan-500/15 border-cyan-400/35 text-cyan-400"
                  : "bg-slate-800/80 border-white/10 text-slate-500"
              }`}
            >
              <Power className="w-4 h-4" />
            </div>
            <div className="flex flex-col min-w-0">
              <span className="font-semibold text-slate-200">Windows Başlangıcında Başlat</span>
              <span className="text-[11px] text-slate-400">
                Bilgisayar açıldığında tepside sessizce başlatılır
              </span>
            </div>
          </div>

          <div className="flex items-center gap-2.5 shrink-0">
            <span
              className={`text-[11px] font-semibold ${
                preferences.start_with_windows ? "text-cyan-300" : "text-slate-400"
              }`}
            >
              {preferences.start_with_windows ? "Açık" : "Kapalı"}
            </span>
            <button
              type="button"
              role="switch"
              aria-checked={preferences.start_with_windows}
              aria-label="Windows Başlangıcında Başlat"
              onClick={() => {
                const next = !preferences.start_with_windows;
                void savePreferences(
                  { ...preferences, start_with_windows: next },
                  next ? "Başlangıçta açılma açıldı." : "Başlangıçta açılma kapatıldı."
                );
              }}
              className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer items-center rounded-full border transition-colors ${
                preferences.start_with_windows
                  ? "bg-cyan-500 border-cyan-400"
                  : "bg-slate-800 border-white/15"
              }`}
            >
              <span
                className={`inline-block h-4 w-4 transform rounded-full bg-white shadow transition-transform ${
                  preferences.start_with_windows ? "translate-x-6" : "translate-x-1"
                }`}
              />
            </button>
          </div>
        </div>

        {/* Theme */}
        <div className="flex flex-col gap-1.5 text-xs">
          <label className="font-semibold text-slate-300">Arayüz Teması:</label>
          <div className="flex gap-2">
            {[
              { id: "Dark", label: "Koyu", icon: Moon },
              { id: "Light", label: "Açık", icon: Sun },
              { id: "System", label: "Sistem", icon: Monitor },
            ].map((t) => {
              const Icon = t.icon;
              return (
                <button
                  key={t.id}
                  onClick={() => savePreferences({ ...preferences, theme: t.id as ThemeMode })}
                  className={`flex-1 py-1.5 rounded-lg border text-xs font-semibold flex items-center justify-center gap-1.5 transition-all ${
                    preferences.theme === t.id
                      ? "bg-primary/20 border-primary text-primary"
                      : "bg-slate-900 border-white/10 text-slate-400 hover:border-white/20"
                  }`}
                >
                  <Icon className="w-3.5 h-3.5" />
                  <span>{t.label}</span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Output directory */}
        <div className="flex flex-col gap-1.5 text-xs">
          <label className="font-semibold text-slate-300 flex items-center gap-1.5">
            <HardDrive className="w-3.5 h-3.5 text-cyan-400" />
            Çıktı Kayıt Konumu:
          </label>
          <div className="flex gap-2">
            {[
              { id: "SameAsSource", label: "Kaynakla Aynı" },
              { id: "Desktop", label: "Masaüstü" },
              { id: "Custom", label: "Özel Klasör" },
            ].map((m) => (
              <button
                key={m.id}
                onClick={() =>
                  savePreferences({
                    ...preferences,
                    output_directory_mode: m.id as OutputDirectoryMode,
                  })
                }
                className={`flex-1 py-1.5 rounded-lg border text-xs font-semibold transition-all ${
                  preferences.output_directory_mode === m.id
                    ? "bg-cyan-500/20 border-cyan-400 text-cyan-300"
                    : "bg-slate-900 border-white/10 text-slate-400 hover:border-white/20"
                }`}
              >
                {m.label}
              </button>
            ))}
          </div>
          {preferences.output_directory_mode === "Custom" && (
            <div className="flex items-center gap-2 mt-1">
              <span className="flex-1 truncate font-mono text-[11px] text-slate-400 bg-slate-900 border border-white/10 rounded px-2 py-1">
                {preferences.custom_output_directory || "Klasör seçilmedi"}
              </span>
              <button
                onClick={pickCustomFolder}
                className="flex items-center gap-1 px-2 py-1 rounded border border-cyan-500/30 bg-cyan-500/10 text-cyan-300 text-[11px] font-semibold"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                <span>Seç</span>
              </button>
            </div>
          )}
        </div>

        {/* Default image quality */}
        <div className="flex flex-col gap-1.5 text-xs">
          <div className="flex justify-between">
            <label className="font-semibold text-slate-300">Varsayılan Görsel Kalitesi:</label>
            <span className="font-mono text-cyan-300">%{preferences.default_image_quality}</span>
          </div>
          <div className="flex items-center justify-between gap-4 mt-4">
            <div>
              <label className="font-semibold text-slate-300">PDF sayfa çözünürlüğü</label>
              <p className="text-[11px] text-slate-500">PDF → PNG/JPG dönüşümünde rasterleştirme DPI değeri.</p>
            </div>
            <select
              aria-label="PDF sayfa çözünürlüğü"
              className="bg-slate-800/70 border border-slate-700 rounded-lg px-2 py-1.5 text-xs text-slate-200"
              value={preferences.pdf_render_dpi ?? 300}
              onChange={(e) => savePreferences({ ...preferences, pdf_render_dpi: Number(e.target.value) })}
            >
              <option value={150}>150 DPI (hızlı)</option>
              <option value={300}>300 DPI (önerilen)</option>
              <option value={600}>600 DPI (yüksek kalite)</option>
            </select>
          </div>
          <div className="flex items-center justify-between gap-4 mt-4">
            <div>
              <label className="font-semibold text-slate-300">Video → GIF kalitesi</label>
              <p className="text-[11px] text-slate-500">GIF çıktısının kare hızı ve genişliği.</p>
            </div>
            <select
              aria-label="Video GIF kalitesi"
              className="bg-slate-800/70 border border-slate-700 rounded-lg px-2 py-1.5 text-xs text-slate-200"
              value={preferences.gif_quality ?? "medium"}
              onChange={(e) => savePreferences({ ...preferences, gif_quality: e.target.value })}
            >
              <option value="low">Düşük (10 fps / 360px)</option>
              <option value="medium">Orta (15 fps / 480px)</option>
              <option value="high">Yüksek (24 fps / 720px)</option>
            </select>
          </div>

          <input
            type="range"
            min="20"
            max="100"
            value={preferences.default_image_quality}
            onChange={(e) =>
              savePreferences({ ...preferences, default_image_quality: Number(e.target.value) })
            }
            className="w-full h-1.5 bg-slate-800 rounded-lg appearance-none cursor-pointer accent-primary"
          />
        </div>

        {/* Overwrite */}
        <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
          <input
            type="checkbox"
            checked={preferences.overwrite_existing}
            onChange={(e) => savePreferences({ ...preferences, overwrite_existing: e.target.checked })}
            className="rounded bg-slate-800 border-white/20 text-primary focus:ring-0"
          />
          <span>Mevcut dosyaların üzerine doğrudan yaz (aynı adla üretimde üzerine yaz)</span>
        </label>

        {/* Engine paths */}
        <div className="flex flex-col gap-2 text-xs">
          <label className="font-semibold text-slate-300">Harici Motor Yolları (isteğe bağlı):</label>
          {[
            { key: "custom_ffmpeg_path" as const, label: "ffmpeg.exe" },
            { key: "custom_pandoc_path" as const, label: "pandoc.exe" },
                    { key: "custom_seven_zip_path" as const, label: "7z.exe" },
          ].map((engine) => (
            <div key={engine.key} className="flex items-center gap-2">
              <span className="w-24 shrink-0 text-[11px] text-slate-400">{engine.label}</span>
              <input
                type="text"
                value={preferences[engine.key] || ""}
                onChange={(e) => savePreferences({ ...preferences, [engine.key]: e.target.value })}
                placeholder="Otomatik bulunur"
                className="flex-1 bg-slate-800 border border-white/10 rounded px-2 py-1 text-[11px] font-mono text-slate-200 outline-none focus:border-cyan-400"
              />
              <button
                onClick={() => pickEnginePath(engine.key)}
                className="p-1 rounded border border-white/10 text-slate-400 hover:text-cyan-300"
                title="Gözat"
              >
                <FolderOpen className="w-3.5 h-3.5" />
              </button>
            </div>
          ))}
        </div>

        {/* OTA Updater */}
        <div className="bg-slate-900/90 rounded-xl p-3.5 border border-cyan-500/20 flex flex-col gap-2.5 text-xs">
          <div className="flex items-center justify-between">
            <span className="font-semibold text-slate-200 flex items-center gap-1.5">
              <Sparkles className="w-3.5 h-3.5 text-cyan-400" />
              Otomatik Güncelleme (Self-Hosted OTA)
            </span>
            <span className="text-[10px] font-mono text-cyan-400 bg-cyan-950/60 px-2 py-0.5 rounded border border-cyan-500/30">
              v{version}
            </span>
          </div>

          <label className="flex items-center gap-2 text-xs text-slate-300 cursor-pointer">
            <input
              type="checkbox"
              checked={preferences.auto_update_on_startup}
              onChange={(e) =>
                savePreferences({ ...preferences, auto_update_on_startup: e.target.checked })
              }
              className="rounded bg-slate-800 border-white/20 text-cyan-500 focus:ring-0"
            />
            <span>Uygulama açılırken otomatik güncelle (Önerilen)</span>
          </label>

          <button
            onClick={() => checkForUpdates(false)}
            disabled={isCheckingUpdate}
            className="w-full mt-1 py-2 px-3 rounded-lg border border-cyan-500/30 bg-cyan-500/10 hover:bg-cyan-500/20 text-cyan-300 font-semibold text-xs flex items-center justify-center gap-2 transition active:scale-[0.98] disabled:opacity-50"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${isCheckingUpdate ? "animate-spin text-cyan-400" : ""}`} />
            <span>{isCheckingUpdate ? "Güncellemeler Denetleniyor..." : "Güncellemeleri Şimdi Kontrol Et"}</span>
          </button>
        </div>

        {/* Diagnostics */}
        <div className="flex items-center justify-between gap-2 text-xs">
          <span className="text-slate-400">Sorun bildirirken günlük dosyasını paylaşın.</span>
          <button
            onClick={async () => {
              try {
                const dir = await tauriApi.logDirectory();
                await tauriApi.openFolder(dir);
              } catch (e) {
                setToast({ type: "error", message: `Günlük klasörü açılamadı: ${e}` });
              }
            }}
            className="shrink-0 px-2.5 py-1 rounded-lg border border-white/10 bg-slate-900 text-slate-300 hover:border-cyan-400/40 hover:text-cyan-300 text-[11px] font-semibold"
          >
            Günlük Klasörünü Aç
          </button>
        </div>
      </div>
    </div>

  );
};
