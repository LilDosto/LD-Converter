import React from "react";
import { Sparkles, ArrowRight, X } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";

export const UpdateBanner: React.FC = () => {
  const {
    availableUpdate,
    updateBannerDismissed,
    activeModal,
    setActiveModal,
    dismissUpdateBanner,
  } = useAppStore();

  if (!availableUpdate || updateBannerDismissed || activeModal === "updater") {
    return null;
  }

  return (
    <div className="mx-6 mt-3 mb-1 p-3 rounded-xl bg-gradient-to-r from-cyan-950/80 via-slate-900/90 to-emerald-950/80 border border-cyan-500/40 shadow-lg shadow-cyan-950/30 flex items-center justify-between gap-4 animate-fade-in">
      <div className="flex items-center gap-3">
        <div className="p-2 rounded-lg bg-cyan-500/20 text-cyan-400">
          <Sparkles size={16} />
        </div>
        <div className="text-xs text-slate-200">
          <span className="font-bold text-white">Yeni Sürüm (v{availableUpdate.version})</span>
          {" "}yayınlandı! Sürüm notlarını inceleyip tek tıkla güncellemek için tıklayın.
        </div>
      </div>

      <div className="flex items-center gap-2">
        <button
          onClick={() => setActiveModal("updater")}
          className="flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-bold text-slate-950 bg-gradient-to-r from-cyan-400 to-emerald-400 hover:brightness-110 transition active:scale-95 shadow-md shadow-cyan-500/10"
        >
          İncele &amp; Güncelle
          <ArrowRight size={13} />
        </button>
        <button
          onClick={() => dismissUpdateBanner()}
          className="p-1.5 rounded-lg text-slate-400 hover:text-white hover:bg-slate-800 transition"
          title="Bildirimi Kapat"
        >
          <X size={15} />
        </button>
      </div>
    </div>
  );
};
