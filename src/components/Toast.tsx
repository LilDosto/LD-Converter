import React from "react";
import { CheckCircle2, AlertCircle, Info, X } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";

export const Toast: React.FC = () => {
  const { toast, setToast } = useAppStore();

  if (!toast) return null;

  return (
    <div className="fixed bottom-4 right-4 z-50 animate-in slide-in-from-bottom-3 duration-300">
      <div
        className={`flex items-center gap-2.5 px-4 py-2.5 rounded-xl border shadow-2xl backdrop-blur-md text-xs font-medium ${
          toast.type === "success"
            ? "bg-emerald-950/80 border-emerald-500/40 text-emerald-200"
            : toast.type === "error"
            ? "bg-rose-950/80 border-rose-500/40 text-rose-200"
            : "bg-slate-900/90 border-cyan-500/40 text-cyan-200"
        }`}
      >
        {toast.type === "success" && <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />}
        {toast.type === "error" && <AlertCircle className="w-4 h-4 text-rose-400 shrink-0" />}
        {toast.type === "info" && <Info className="w-4 h-4 text-cyan-400 shrink-0" />}

        <span className="max-w-xs">{toast.message}</span>

        <button
          onClick={() => setToast(null)}
          className="ml-2 text-white/50 hover:text-white transition-colors"
        >
          <X className="w-3.5 h-3.5" />
        </button>
      </div>
    </div>
  );
};
