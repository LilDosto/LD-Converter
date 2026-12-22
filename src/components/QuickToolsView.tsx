import React, { useEffect } from "react";
import { RefreshCw, CheckCircle2, AlertTriangle, FolderOpen, Sliders } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { tauriApi } from "../lib/tauri";

export const QuickToolsView: React.FC = () => {
  const {
    engineStatus,
    loadEngineStatus,
    activeOptions,
    updateOptions,
    setToast,
  } = useAppStore();

  useEffect(() => {
    loadEngineStatus();
  }, [loadEngineStatus]);

  const engines = [
    { label: "FFmpeg (Video/Ses)", value: engineStatus?.ffmpeg_path },
    { label: "Pandoc (Belge/LaTeX)", value: engineStatus?.pandoc_path },
    { label: "7-Zip (7Z/RAR)", value: engineStatus?.seven_zip_path },
    { label: "PDF Motoru (PyMuPDF + pdf2docx)", value: engineStatus?.math_engine_path },
  ];

  return (
    <div className="flex-1 overflow-y-auto p-4">
      <div className="w-full max-w-3xl mx-auto grid grid-cols-1 md:grid-cols-2 gap-4">
        <section className="md:col-span-2 rounded-2xl border border-white/[0.07] bg-[#0a1018]/70 backdrop-blur-xl p-5 shadow-2xl flex flex-col gap-2.5">
          <div className="flex items-center justify-between">
            <span className="text-sm font-bold text-slate-100">Motor Durumu</span>
            <button onClick={loadEngineStatus} className="text-[11px] text-cyan-400 hover:underline flex items-center gap-1">
              <RefreshCw className="w-3 h-3" />
              Yenile
            </button>
          </div>
          {engines.map((engine) => (
            <div key={engine.label} className="flex items-center gap-2 text-[11px]">
              {engine.value ? (
                <CheckCircle2 className="w-3.5 h-3.5 text-emerald-400" />
              ) : (
                <AlertTriangle className="w-3.5 h-3.5 text-amber-400" />
              )}
              <span className="text-slate-300">{engine.label}</span>
              <span className={engine.value ? "text-emerald-400 font-mono truncate" : "text-amber-400"}>
                {engine.value ? "Hazır" : "Eksik / isteğe bağlı"}
              </span>
            </div>
          ))}
          <button
            onClick={async () => {
              try {
                const dir = await tauriApi.logDirectory();
                await tauriApi.openFolder(dir);
              } catch (e) {
                setToast({ type: "error", message: `Günlük klasörü açılamadı: ${e}` });
              }
            }}
            className="self-start mt-1 flex items-center gap-1.5 text-[11px] text-slate-400 hover:text-cyan-300"
          >
            <FolderOpen className="w-3.5 h-3.5" />
            Günlük Klasörünü Aç
          </button>
        </section>

        <section className="md:col-span-2 rounded-2xl border border-white/[0.07] bg-[#0a1018]/70 backdrop-blur-xl p-5 shadow-2xl flex flex-col gap-3">
          <span className="flex items-center gap-2 text-sm font-bold text-slate-100">
            <Sliders className="w-4 h-4 text-primary" />
            Hızlı Dönüşüm Ayarları
          </span>

          <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
            <div className="flex flex-col gap-1.5">
              <div className="flex justify-between text-[11px] text-slate-400">
                <span>Görsel kalitesi</span>
                <span className="font-mono text-cyan-300">%{activeOptions.image_quality}</span>
              </div>
              <input
                type="range"
                min="30"
                max="100"
                value={activeOptions.image_quality}
                onChange={(event) => updateOptions({ image_quality: Number(event.target.value) })}
                className="w-full h-1.5 bg-slate-800 rounded-lg appearance-none cursor-pointer accent-primary"
              />
              <label className="flex items-center gap-2 text-[11px] text-slate-300 mt-1">
                <input
                  type="checkbox"
                  checked={activeOptions.strip_metadata}
                  onChange={(event) => updateOptions({ strip_metadata: event.target.checked })}
                  className="rounded bg-slate-800 border-white/20 text-primary focus:ring-0"
                />
                EXIF / konum temizle
              </label>
            </div>

            <div className="flex flex-col gap-1.5">
              <span className="text-[11px] text-slate-400">Video kalitesi (CRF)</span>
              <select
                value={String(activeOptions.video_crf ?? 23)}
                onChange={(event) => updateOptions({ video_crf: Number(event.target.value) })}
                className="bg-slate-900 border border-white/10 rounded px-2 py-1 text-xs text-slate-200 outline-none"
              >
                {[18, 23, 28, 32].map((crf) => (
                  <option key={crf} className="bg-slate-900" value={crf}>
                    {crf}
                  </option>
                ))}
              </select>
              <label className="flex items-center gap-2 text-[11px] text-slate-300 mt-1">
                <input
                  type="checkbox"
                  checked={activeOptions.mute_audio}
                  onChange={(event) => updateOptions({ mute_audio: event.target.checked })}
                  className="rounded bg-slate-800 border-white/20 text-primary focus:ring-0"
                />
                Sesi kaldır
              </label>
            </div>

            <div className="flex flex-col gap-1.5">
              <span className="text-[11px] text-slate-400">Ses bitrate</span>
              <select
                value={String(activeOptions.audio_bitrate_kbps ?? 192)}
                onChange={(event) => updateOptions({ audio_bitrate_kbps: Number(event.target.value) })}
                className="bg-slate-900 border border-white/10 rounded px-2 py-1 text-xs text-slate-200 outline-none"
              >
                {[96, 128, 192, 256, 320].map((rate) => (
                  <option key={rate} className="bg-slate-900" value={rate}>
                    {rate} kbps
                  </option>
                ))}
              </select>
              <label className="flex items-center gap-2 text-[11px] text-slate-300 mt-1">
                <input
                  type="checkbox"
                  checked={activeOptions.overwrite_existing}
                  onChange={(event) => updateOptions({ overwrite_existing: event.target.checked })}
                  className="rounded bg-slate-800 border-white/20 text-primary focus:ring-0"
                />
                Üzerine yaz
              </label>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-1.5 pt-1 border-t border-white/[0.06]">
            <span className="text-[11px] text-slate-400 mr-1">PDF → DOCX profili:</span>
            {([
              ["auto", "Otomatik"],
              ["math", "Akademik / Denklem"],
              ["layout", "Mizanpaj / Ofis"],
            ] as const).map(([value, label]) => (
              <button
                key={value}
                onClick={() => updateOptions({ pdf_mode: value })}
                className={`px-2.5 py-1 rounded-full text-[11px] font-semibold border transition-all ${
                  (activeOptions.pdf_mode ?? "auto") === value
                    ? "bg-primary text-slate-950 border-primary shadow-lg shadow-cyan-500/25"
                    : "bg-slate-900/80 text-slate-300 border-white/10 hover:border-primary/40 hover:text-slate-100"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </section>
      </div>
    </div>
  );
};
