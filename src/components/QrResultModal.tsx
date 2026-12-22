import React from "react";
import { QrCode, X, Copy, Check } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";

export const QrResultModal: React.FC = () => {
  const { activeModal, setActiveModal, qrDecodedText, setToast } = useAppStore();
  const [copied, setCopied] = React.useState(false);

  if (activeModal !== "qr_result" || !qrDecodedText) return null;

  const handleCopy = () => {
    navigator.clipboard.writeText(qrDecodedText);
    setCopied(true);
    setToast({ type: "success", message: "QR metni panoya kopyalandı!" });
    setTimeout(() => setCopied(false), 2000);
  };

  return (
    <div className="fixed inset-0 z-50 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4 select-none">
      <div className="glass-panel w-full max-w-md rounded-2xl p-5 flex flex-col gap-4 shadow-2xl border border-white/10">
        <div className="flex items-center justify-between pb-2 border-b border-white/10">
          <div className="flex items-center gap-2">
            <QrCode className="w-5 h-5 text-emerald-400" />
            <h2 className="text-sm font-bold text-slate-100">QR Kod Çözümlendi</h2>
          </div>
          <button
            onClick={() => setActiveModal("none")}
            className="p-1 rounded-lg text-slate-400 hover:text-white hover:bg-white/10"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="bg-slate-900/90 rounded-xl p-3 border border-white/5 max-h-60 overflow-y-auto">
          <p className="text-xs font-mono text-slate-200 select-text whitespace-pre-wrap break-all">
            {qrDecodedText}
          </p>
        </div>

        <div className="flex justify-end gap-2">
          <button
            onClick={handleCopy}
            className="flex items-center gap-1.5 px-4 py-2 rounded-xl text-xs font-semibold bg-primary text-slate-950 hover:bg-primary/90 transition-all"
          >
            {copied ? <Check className="w-4 h-4" /> : <Copy className="w-4 h-4" />}
            <span>{copied ? "Kopyalandı!" : "Metni Kopyala"}</span>
          </button>
        </div>
      </div>
    </div>
  );
};
