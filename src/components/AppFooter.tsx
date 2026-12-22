import React, { useEffect, useState } from "react";
import { Info } from "lucide-react";
import { getVersion } from "@tauri-apps/api/app";
import { useAppStore } from "../stores/useAppStore";

export const AppFooter: React.FC = () => {
  const { engineStatus, availableUpdate, isUpdating, updateProgress, activeModal } = useAppStore();
  const [version, setVersion] = useState("");

  useEffect(() => {
    getVersion().then(setVersion).catch(() => {});
  }, []);

  const engines = [
    ["FFmpeg", engineStatus?.ffmpeg_path],
    ["Pandoc", engineStatus?.pandoc_path],
    ["7-Zip", engineStatus?.seven_zip_path],
  ] as const;
  const missing = engines.filter(([, value]) => !value).map(([name]) => name);

  const updateText = isUpdating && updateProgress
    ? `Güncelleme indiriliyor: %${updateProgress.percent}`
    : availableUpdate
    ? `Yeni sürüm v${availableUpdate.version} hazır`
    : missing.length > 0
    ? `Motorlar denetleniyor / eksik: ${missing.join(", ")}`
    : "Tüm motorlar güncel · açılışta otomatik denetlenir";

  return (
    <footer className="h-7 shrink-0 flex items-center justify-between px-2.5 border-t border-white/[0.06] bg-[#080d16]/95 text-[10px] text-slate-500">
      <button
        onClick={() => useAppStore.getState().setActiveModal(activeModal === "settings" ? "none" : "settings")}
        className="flex items-center gap-1.5 hover:text-slate-300 transition-colors truncate"
        title="Motor durumunu aç"
      >
        <Info className="w-3.5 h-3.5" />
        <span className="truncate">{updateText}</span>
      </button>
      <span className="text-slate-500 font-mono whitespace-nowrap">LD Converter v{version || "3.11.0"}</span>
    </footer>
  );
};
