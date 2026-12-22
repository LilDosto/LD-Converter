import React from "react";
import { Loader2, XCircle } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";

export const ConversionModal: React.FC = () => {
  const { isConverting, currentProgress, cancelConversion } = useAppStore();

  if (!isConverting) return null;

  const percent = currentProgress?.percent || 0;

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-md flex items-center justify-center p-4 animate-in fade-in duration-200">
      <div className="glass-panel w-full max-w-md rounded-2xl p-6 flex flex-col items-center text-center shadow-2xl border border-primary/30 relative overflow-hidden">
        {/* Glow ambient background */}
        <div className="absolute -top-12 -left-12 w-32 h-32 bg-primary/20 rounded-full blur-3xl pointer-events-none" />
        <div className="absolute -bottom-12 -right-12 w-32 h-32 bg-accent/20 rounded-full blur-3xl pointer-events-none" />

        <div className="w-14 h-14 rounded-2xl bg-primary/10 border border-primary/30 flex items-center justify-center mb-4 shadow-inner">
          <Loader2 className="w-7 h-7 text-primary animate-spin" />
        </div>

        <h3 className="text-base font-bold text-slate-100 mb-1">
          Dönüştürülüyor...
        </h3>

        <p className="text-xs text-slate-400 mb-5 max-w-xs truncate">
          {currentProgress?.message || "Lütfen bekleyin..."}
        </p>

        {/* Progress Bar */}
        <div className="w-full bg-slate-900 rounded-full h-2.5 overflow-hidden border border-white/10 mb-2">
          <div
            className="bg-gradient-to-r from-primary to-accent h-full transition-all duration-300 rounded-full"
            style={{ width: `${Math.max(percent, 5)}%` }}
          />
        </div>

        <div className="flex justify-between w-full text-[11px] font-mono text-slate-400 mb-5 px-1">
          <span>İlerleme:</span>
          <span className="text-cyan-300 font-bold">%{percent.toFixed(0)}</span>
        </div>

        {/* Cancel Button */}
        <button
          onClick={cancelConversion}
          className="flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-semibold text-rose-300 bg-rose-950/40 border border-rose-800/40 hover:bg-rose-900/60 transition-all hover:scale-105"
        >
          <XCircle className="w-4 h-4" />
          <span>İptal Et</span>
        </button>
      </div>
    </div>
  );
};
