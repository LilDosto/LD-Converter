import React, { useEffect } from "react";
import { FolderOpen, Trash2, Clock, CheckCircle2, AlertCircle } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { tauriApi } from "../lib/tauri";

export const LibraryView: React.FC = () => {
  const { history, loadHistory, clearHistory } = useAppStore();

  useEffect(() => {
    loadHistory();
  }, [loadHistory]);

  return (
    <div className="flex-1 overflow-y-auto p-4">
      <div className="w-full max-w-3xl mx-auto rounded-2xl border border-white/[0.07] bg-[#0a1018]/70 backdrop-blur-xl p-5 shadow-2xl flex flex-col gap-4">
        <div className="flex items-center justify-between pb-2 border-b border-white/10">
          <div className="flex items-center gap-2">
            <Clock className="w-4 h-4 text-indigo-400" />
            <span className="text-sm font-bold text-slate-100">Dönüşüm Geçmişi</span>
            <span className="text-[10px] font-mono bg-white/10 px-2 py-0.5 rounded-full text-slate-300">
              {history.length}
            </span>
          </div>
          {history.length > 0 && (
            <button
              onClick={clearHistory}
              className="flex items-center gap-1.5 text-[11px] text-slate-400 hover:text-rose-300 transition-colors"
            >
              <Trash2 className="w-3.5 h-3.5" />
              <span>Temizle</span>
            </button>
          )}
        </div>

        {history.length === 0 ? (
          <div className="flex flex-col items-center justify-center py-16 text-slate-500 text-xs gap-2">
            <Clock className="w-8 h-8 opacity-40" />
            <span>Henüz yapılmış bir dönüşüm yok.</span>
          </div>
        ) : (
          <div className="flex flex-col gap-2">
            {history.map((item) => (
              <div
                key={item.id}
                className="flex items-center gap-3 px-3 py-2.5 rounded-xl bg-slate-900/70 border border-white/5 text-xs"
              >
                {item.success ? (
                  <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
                ) : (
                  <AlertCircle className="w-4 h-4 text-rose-400 shrink-0" />
                )}
                <div className="flex-1 min-w-0">
                  <div className="truncate text-slate-200 font-semibold" title={item.title}>
                    {item.title}
                  </div>
                  <div className="text-[10px] text-slate-500 truncate">
                    {item.output_files.length} dosya · {item.format_summary}
                    {item.error_message ? ` · ${item.error_message}` : ""}
                  </div>
                </div>
                {item.output_files.length > 0 && (
                  <button
                    onClick={() => tauriApi.openFolder(item.output_files[0])}
                    className="flex items-center gap-1 text-[11px] text-cyan-400 hover:text-cyan-300 shrink-0"
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                    <span>Klasör</span>
                  </button>
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
};
