import React, { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { FileText, FolderOpen, Image as ImageIcon, Music, Plus, Trash2, Video, Archive, Play, X } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";

function formatBytes(bytes: number): string {
  if (!bytes) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  const index = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const value = bytes / Math.pow(1024, index);
  return `${value.toFixed(index === 0 ? 0 : 1)} ${units[index]}`;
}

function iconFor(path: string) {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  if (["png", "jpg", "jpeg", "webp", "avif", "jxl", "bmp", "tiff", "gif", "ico", "svg", "heic", "heif", "cr2", "nef", "arw"].includes(ext)) {
    return <ImageIcon className="w-4 h-4 text-cyan-400" />;
  }
  if (["mp4", "mkv", "avi", "mov", "webm"].includes(ext)) return <Video className="w-4 h-4 text-purple-400" />;
  if (["mp3", "wav", "aac", "flac", "ogg", "m4a"].includes(ext)) return <Music className="w-4 h-4 text-pink-400" />;
  if (["zip", "7z", "tar", "gz", "rar"].includes(ext)) return <Archive className="w-4 h-4 text-amber-400" />;
  return <FileText className="w-4 h-4 text-indigo-400" />;
}

export const ConvertView: React.FC = () => {
  const {
    selectedFiles,
    addSelectedFiles,
    removeSelectedFile,
    clearSelectedFiles,
    choices,
    selectedActionId,
    setSelectedActionId,
    activeOptions,
    updateOptions,
    startConversion,
    isConverting,
    setToast,
  } = useAppStore();

  const [sizes, setSizes] = useState<number[]>([]);

  useEffect(() => {
    if (selectedFiles.length === 0) {
      setSizes([]);
      return;
    }
    invoke<number[]>("file_sizes", { paths: selectedFiles })
      .then(setSizes)
      .catch(() => setSizes([]));
  }, [selectedFiles]);

  const totalSize = useMemo(() => sizes.reduce((sum, value) => sum + value, 0), [sizes]);
  const isPdfGroup = selectedFiles.some((file) => /\.pdf$/i.test(file));
  const isArchiveGroup = selectedFiles.some((file) => /\.(zip|7z|rar|tar|gz)$/i.test(file));
  const selectedChoice = choices.find((choice) => choice.id === selectedActionId);

  const pickFiles = async () => {
    try {
      const selected = await open({ multiple: true, directory: false });
      if (selected) await addSelectedFiles(Array.isArray(selected) ? selected : [selected]);
    } catch (e) {
      setToast({ type: "error", message: `Dosya seçilemedi: ${e}` });
    }
  };

  const pickFolder = async () => {
    try {
      const selected = await open({ multiple: true, directory: true });
      if (selected) await addSelectedFiles(Array.isArray(selected) ? selected : [selected]);
    } catch (e) {
      setToast({ type: "error", message: `Klasör seçilemedi: ${e}` });
    }
  };

  const begin = () => {
    if (!selectedActionId) {
      setToast({ type: "info", message: "Önce bir hedef format seçin." });
      return;
    }
    void startConversion(selectedActionId);
  };

  if (selectedFiles.length === 0) {
    return (
      <div className="flex-1 flex items-center justify-center p-4">
        <div className="w-full max-w-2xl rounded-2xl border border-white/[0.07] bg-[#0a1018]/70 backdrop-blur-xl px-6 py-8 flex flex-col items-center text-center shadow-2xl">
          <img src="/logo.png" alt="LD Converter" className="w-20 h-20 rounded-3xl shadow-2xl shadow-cyan-500/20 mb-5" />
          <h1 className="text-base font-bold text-slate-100">Dosyaları veya klasörleri buraya sürükleyip bırakın</h1>
          <p className="text-xs text-slate-400 mt-2">veya bilgisayarınızdan seçmek için aşağıdaki butonları kullanın</p>

          <div className="flex items-center gap-3 mt-5">
            <button
              onClick={pickFiles}
              className="px-5 py-2 rounded-xl bg-primary text-slate-950 text-sm font-bold shadow-lg shadow-cyan-500/20 hover:brightness-110 active:scale-[0.98] transition"
            >
              Dosya Seçin...
            </button>
            <button
              onClick={pickFolder}
              className="px-5 py-2 rounded-xl bg-slate-800/80 border border-white/10 text-sm font-semibold text-slate-200 hover:bg-slate-700/80 active:scale-[0.98] transition"
            >
              Klasör Seçin...
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="flex-1 overflow-y-auto p-4">
      <div className="w-full max-w-3xl mx-auto rounded-2xl border border-white/[0.07] bg-[#0a1018]/70 backdrop-blur-xl p-5 shadow-2xl flex flex-col gap-3.5">
        <div className="text-center">
          <h2 className="text-base font-bold text-slate-100 truncate">
            {selectedFiles.length === 1 ? selectedFiles[0].split(/[/\\]/).pop() : `${selectedFiles.length} öğe seçildi`}
          </h2>
          <p className="text-[11px] text-slate-500 mt-1">Toplam Boyut: {formatBytes(totalSize)}</p>
        </div>

        <div className="flex flex-col gap-1.5 max-h-40 overflow-y-auto pr-1">
          {selectedFiles.map((file, index) => (
            <div
              key={file}
              className="flex items-center gap-2.5 px-3 py-2 rounded-xl bg-slate-900/70 border border-white/10 text-xs text-slate-200"
            >
              {iconFor(file)}
              <span className="truncate flex-1" title={file}>
                {file.split(/[/\\]/).pop()}
              </span>
              <span className="text-[10px] font-mono text-slate-500">{formatBytes(sizes[index] ?? 0)}</span>
              <button
                onClick={() => removeSelectedFile(file)}
                className="text-rose-400/80 hover:text-rose-300 transition-colors"
                title="Kaldır"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          ))}
        </div>

        <div className="flex flex-col items-center gap-3">
          <span className="text-xs font-semibold text-slate-300">Hedef İşlemi / Formatı Seç:</span>
          <div className="flex flex-wrap justify-center gap-2">
            {choices.map((choice) => (
              <button
                key={choice.id}
                onClick={() => setSelectedActionId(choice.id)}
                className={`px-3 py-1 rounded-full text-[11px] font-semibold border transition-all ${
                  selectedActionId === choice.id
                    ? "bg-primary text-slate-950 border-primary shadow-lg shadow-cyan-500/25"
                    : "bg-slate-900/80 text-slate-300 border-white/10 hover:border-primary/40 hover:text-slate-100"
                }`}
              >
                {choice.display_name}
              </button>
            ))}
          </div>
          <p className="text-[11px] text-cyan-400/90 min-h-[16px] text-center max-w-xl">
            {selectedChoice?.description ?? "Bir format seçtiğinizde açıklaması burada görünür."}
          </p>
        </div>

        {(isPdfGroup || isArchiveGroup) && (
          <div className="flex flex-wrap items-center justify-center gap-2.5">
            {isPdfGroup && (
              <>
                <label className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-slate-900/70 border border-white/10 text-[11px] text-slate-300">
                  <span className="text-slate-500">Sayfa Aralığı:</span>
                  <input
                    value={activeOptions.pdf_page_range ?? ""}
                    onChange={(event) => updateOptions({ pdf_page_range: event.target.value })}
                    placeholder="1-3, 5"
                    className="w-28 bg-transparent outline-none font-mono text-slate-100 placeholder:text-slate-600"
                  />
                </label>
                <label className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-slate-900/70 border border-white/10 text-[11px] text-slate-300">
                  <span className="text-slate-500">Döndür:</span>
                  <select
                    value={String(activeOptions.pdf_rotate_degrees ?? 0)}
                    onChange={(event) => {
                      const value = Number(event.target.value);
                      updateOptions({ pdf_rotate_degrees: value === 0 ? null : value });
                    }}
                    className="bg-transparent outline-none text-slate-100"
                  >
                    <option className="bg-slate-900" value="0">Yok (0°)</option>
                    <option className="bg-slate-900" value="90">90° Sağa</option>
                    <option className="bg-slate-900" value="180">180°</option>
                    <option className="bg-slate-900" value="270">270° Sola</option>
                  </select>
                </label>
                {selectedActionId === "pdf_to_docx" && (
                  <div className="flex items-center gap-1 px-1.5 py-1 rounded-lg bg-slate-900/70 border border-white/10">
                    <span className="text-[11px] text-slate-500 px-1">Profil:</span>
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
                )}
              </>
            )}
            {isArchiveGroup && (
              <label className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-slate-900/70 border border-white/10 text-[11px] text-slate-300">
                <span className="text-slate-500">Arşiv Şifresi:</span>
                <input
                  type="password"
                  value={activeOptions.archive_password ?? ""}
                  onChange={(event) => updateOptions({ archive_password: event.target.value })}
                  placeholder="varsa"
                  className="w-28 bg-transparent outline-none text-slate-100 placeholder:text-slate-600"
                />
              </label>
            )}
          </div>
        )}

        <div className="flex items-center justify-center gap-3">
          <button
            onClick={begin}
            disabled={isConverting || !selectedActionId}
            className="flex items-center gap-2 px-5 py-2 rounded-xl bg-primary text-slate-950 text-sm font-bold shadow-lg shadow-cyan-500/25 hover:brightness-110 active:scale-[0.98] transition disabled:opacity-50 disabled:pointer-events-none"
          >
            <Play className="w-4 h-4" />
            <span>Dönüştürmeyi Başlat</span>
          </button>
          <button
            onClick={pickFiles}
            className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-slate-800/80 border border-white/10 text-sm font-semibold text-slate-200 hover:bg-slate-700/80 transition"
          >
            <Plus className="w-4 h-4" />
            <span>Dosya Ekle</span>
          </button>
          <button
            onClick={clearSelectedFiles}
            className="flex items-center gap-1.5 px-3.5 py-2 rounded-xl bg-slate-800/80 border border-white/10 text-sm font-semibold text-slate-300 hover:bg-slate-700/80 hover:text-rose-300 transition"
          >
            <Trash2 className="w-4 h-4" />
            <span>Temizle</span>
          </button>
        </div>

        <button
          onClick={pickFolder}
          className="self-center flex items-center gap-1.5 text-[11px] text-slate-400 hover:text-cyan-300 transition-colors"
        >
          <FolderOpen className="w-3.5 h-3.5" />
          <span>Klasör ekle</span>
        </button>
      </div>
    </div>
  );
};
