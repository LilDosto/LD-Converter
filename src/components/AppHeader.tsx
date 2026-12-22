import React, { useEffect, useState } from "react";
import { Minus, Square, X, Settings, Sparkles } from "lucide-react";
import { getVersion } from "@tauri-apps/api/app";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useAppStore } from "../stores/useAppStore";

export type TabId = "convert" | "library" | "tools";

const TABS: { id: TabId; label: string }[] = [
  { id: "convert", label: "Dönüştür" },
  { id: "library", label: "Kitaplık" },
  { id: "tools", label: "Hızlı Araçlar" },
];

export const AppHeader: React.FC<{ active: TabId; onChange: (tab: TabId) => void }> = ({
  active,
  onChange,
}) => {
  const { checkForUpdates, isCheckingUpdate } = useAppStore();
  const [version, setVersion] = useState("");

  useEffect(() => {
    getVersion().then(setVersion).catch(() => {});
  }, []);

  const appWindow = getCurrentWindow();

  return (
    <header
      data-tauri-drag-region
      className="h-12 shrink-0 flex items-center gap-2.5 px-2.5 border-b border-white/[0.06] bg-[#080d16]/95"
    >
      <div className="flex items-center gap-2.5" data-tauri-drag-region>
        <img src="/logo.png" alt="LD Converter" className="w-8 h-8 rounded-xl shadow-lg shadow-cyan-500/10" />
        <div className="leading-tight" data-tauri-drag-region>
          <div className="text-[13px] font-bold text-slate-100">LD Converter</div>
          <div className="text-[10px] text-slate-500">Hızlı Medya &amp; Belge Aracı</div>
        </div>
      </div>

      <nav className="flex items-center gap-1 ml-2">
        {TABS.map((tab) => (
          <button
            key={tab.id}
            onClick={() => onChange(tab.id)}
            className={`px-3 py-1 rounded-lg text-[11px] font-semibold transition-colors ${
              active === tab.id
                ? "bg-slate-800/90 text-slate-100 border border-white/10"
                : "text-slate-400 hover:text-slate-200 hover:bg-white/5 border border-transparent"
            }`}
          >
            {tab.label}
          </button>
        ))}
      </nav>

      <div className="flex-1" data-tauri-drag-region />

      <button
        onClick={() => checkForUpdates(false)}
        disabled={isCheckingUpdate}
        className="flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[10px] font-semibold text-violet-200 bg-violet-500/15 border border-violet-400/40 hover:bg-violet-500/25 transition-colors disabled:opacity-60"
        title="Sürüm notları ve güncelleme"
      >
        <Sparkles className="w-3.5 h-3.5" />
        <span>v{version || "3.11.0"} Yenilikler</span>
      </button>

      <button
        onClick={() => useAppStore.getState().setActiveModal("settings")}
        className="flex items-center gap-1.5 px-2 py-1 rounded-lg text-[11px] text-slate-300 hover:text-white hover:bg-white/10 transition-colors"
        title="Ayarlar"
      >
        <Settings className="w-4 h-4" />
        <span>Ayarlar</span>
      </button>

      <div className="flex items-center -mr-3 ml-1 h-full">
        <button
          onClick={() => appWindow.minimize()}
          className="h-full px-3 flex items-center justify-center text-slate-400 hover:text-white hover:bg-white/10 transition-colors"
          title="Küçült"
        >
          <Minus className="w-3.5 h-3.5" />
        </button>
        <button
          onClick={() => appWindow.toggleMaximize()}
          className="h-full px-3 flex items-center justify-center text-slate-400 hover:text-white hover:bg-white/10 transition-colors"
          title="Büyüt / Geri Yükle"
        >
          <Square className="w-3 h-3" />
        </button>
        <button
          onClick={() => appWindow.close()}
          className="h-full px-3 flex items-center justify-center text-slate-400 hover:text-white hover:bg-red-600 transition-colors"
          title="Kapat (tepside çalışmaya devam eder)"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </header>
  );
};
