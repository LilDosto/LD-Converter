import React from "react";
import { ArrowUpCircle, CheckCircle2, Download, RefreshCw, X } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";

export const UpdateModal: React.FC = () => {
  const {
    activeModal,
    setActiveModal,
    availableUpdate,
    isUpdating,
    updateProgress,
    installUpdate,
  } = useAppStore();

  if (activeModal !== "updater" || !availableUpdate) return null;

  const formatBytes = (bytes: number) => {
    if (bytes <= 0) return "0 MB";
    const mb = bytes / (1024 * 1024);
    return `${mb.toFixed(1)} MB`;
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/75 backdrop-blur-md animate-fade-in">
      <div className="relative w-full max-w-lg rounded-2xl bg-slate-900/95 border border-cyan-500/30 p-6 shadow-2xl shadow-cyan-950/50 flex flex-col gap-5">
        {/* Close Button */}
        {!isUpdating && (
          <button
            onClick={() => setActiveModal("none")}
            className="absolute top-4 right-4 p-2 rounded-xl text-slate-400 hover:text-white hover:bg-slate-800 transition"
          >
            <X size={18} />
          </button>
        )}

        {/* Header */}
        <div className="flex items-center gap-4">
          <div className="w-12 h-12 rounded-xl bg-gradient-to-br from-cyan-500/20 to-emerald-500/20 border border-cyan-500/40 flex items-center justify-center text-cyan-400 shadow-lg shadow-cyan-500/10">
            <ArrowUpCircle size={26} />
          </div>
          <div>
            <h2 className="text-lg font-bold text-white tracking-wide">
              Yeni Güncelleme Mevcut
            </h2>
            <div className="flex items-center gap-2 mt-1 font-mono text-xs text-slate-400">
              <span>v{availableUpdate.currentVersion}</span>
              <span className="text-cyan-400">➔</span>
              <span className="text-emerald-400 font-semibold">
                v{availableUpdate.version}
              </span>
            </div>
          </div>
        </div>

        {/* Release Notes */}
        <div className="flex flex-col gap-1.5">
          <span className="text-xs font-semibold text-slate-300 uppercase tracking-wider font-mono">
            Sürüm Notları
          </span>
          <div className="max-h-48 overflow-y-auto rounded-xl bg-slate-950/70 border border-slate-800 p-3.5 text-xs text-slate-300 leading-relaxed font-sans whitespace-pre-wrap">
            {availableUpdate.notes || "Bu sürüm için performans iyileştirmeleri ve hata düzeltmeleri yapıldı."}
          </div>
        </div>

        {/* Live Progress Bar (if updating) */}
        {isUpdating && updateProgress && (
          <div className="flex flex-col gap-2 p-3.5 rounded-xl bg-slate-950/80 border border-cyan-500/30">
            <div className="flex items-center justify-between text-xs font-mono">
              <span className="text-cyan-400 flex items-center gap-1.5 font-semibold">
                <RefreshCw size={12} className="animate-spin text-cyan-400" />
                İndiriliyor &amp; Kuruluyor...
              </span>
              <span className="text-emerald-400 font-bold">
                %{updateProgress.percent}
              </span>
            </div>

            <div className="w-full h-2.5 bg-slate-800 rounded-full overflow-hidden">
              <div
                className="h-full bg-gradient-to-r from-cyan-500 via-teal-400 to-emerald-400 transition-all duration-200"
                style={{ width: `${updateProgress.percent}%` }}
              />
            </div>

            <div className="flex justify-between text-[11px] font-mono text-slate-400">
              <span>{formatBytes(updateProgress.downloaded)}</span>
              <span>{formatBytes(updateProgress.total)}</span>
            </div>
          </div>
        )}

        {/* Action Buttons */}
        <div className="flex items-center justify-end gap-3 pt-2 border-t border-slate-800/80">
          {!isUpdating ? (
            <>
              <button
                onClick={() => setActiveModal("none")}
                className="px-4 py-2 rounded-xl text-xs font-medium text-slate-300 hover:text-white hover:bg-slate-800 transition"
              >
                Daha Sonra
              </button>
              <button
                onClick={() => installUpdate()}
                className="flex items-center gap-2 px-5 py-2.5 rounded-xl text-xs font-bold text-slate-950 bg-gradient-to-r from-cyan-400 via-teal-400 to-emerald-400 hover:brightness-110 shadow-lg shadow-cyan-500/20 transition active:scale-95"
              >
                <Download size={14} />
                Şimdi Güncelle
              </button>
            </>
          ) : (
            <div className="flex items-center gap-2 text-xs font-mono text-slate-400">
              <CheckCircle2 size={14} className="text-emerald-400" />
              Kurulum tamamlandığında uygulama kendiliğinden açılacaktır
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
