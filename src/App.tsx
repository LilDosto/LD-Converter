import React, { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { AppHeader, type TabId } from "./components/AppHeader";
import { AppFooter } from "./components/AppFooter";
import { ConvertView } from "./components/ConvertView";
import { LibraryView } from "./components/LibraryView";
import { QuickToolsView } from "./components/QuickToolsView";
import { SettingsModal } from "./components/SettingsModal";
import { QrResultModal } from "./components/QrResultModal";
import { UpdateModal } from "./components/UpdateModal";
import { UpdateBanner } from "./components/UpdateBanner";
import { ConversionModal } from "./components/ConversionModal";
import { Toast } from "./components/Toast";
import { useAppStore } from "./stores/useAppStore";
import { tauriApi } from "./lib/tauri";

export const App: React.FC = () => {
  const {
    setActiveModal,
    loadPreferences,
    loadHistory,
    loadEngineStatus,
    setSelectedFiles,
    addSelectedFiles,
    checkForUpdates,
    preferences,
  } = useAppStore();
  const [tab, setTab] = useState<TabId>("convert");

  useEffect(() => {
    loadPreferences().then(() => {
      checkForUpdates(true).catch(() => {});
    });
    loadHistory();
    loadEngineStatus();
    setSelectedFiles([]);

    let unlistenProgress: (() => void) | null = null;
    let unlistenWindowDrop: (() => void) | null = null;
    const unlisteners: Array<() => void> = [];
    let isMounted = true;

    tauriApi
      .onConversionProgress((payload) => {
        const state = useAppStore.getState();
        if (!state.isConverting) return;
        if (state.currentProgress?.task_id && payload.task_id !== state.currentProgress.task_id) return;
        useAppStore.setState({ currentProgress: payload });
      })
      .then((unlisten) => {
        if (!isMounted) unlisten();
        else unlistenProgress = unlisten;
      });

    // Ana pencereye sürükle-bırak
    getCurrentWindow()
      .onDragDropEvent((event) => {
        if (event.payload.type === "drop" && event.payload.paths.length > 0) {
          void addSelectedFiles(event.payload.paths);
          setTab("convert");
        }
      })
      .then((unlisten) => {
        if (!isMounted) unlisten();
        else unlistenWindowDrop = unlisten;
      })
      .catch(() => {});

    listen("history-changed", () => {
      void loadHistory();
    }).then((un) => (isMounted ? unlisteners.push(un) : un()));

    listen<{ engine: string; status: string; message: string }>("engine-update", (event) => {
      const { status, message } = event.payload;
      if (status === "error") {
        useAppStore.getState().setToast({ type: "error", message: `Motor güncellenemedi: ${message}` });
      } else if (status === "installing" || status === "updating") {
        useAppStore.getState().setToast({ type: "info", message });
      } else {
        void loadEngineStatus();
      }
    }).then((un) => (isMounted ? unlisteners.push(un) : un()));

    listen("engines-ready", () => {
      void loadEngineStatus();
    }).then((un) => (isMounted ? unlisteners.push(un) : un()));

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setActiveModal("none");
      } else if (event.ctrlKey && event.key === ",") {
        event.preventDefault();
        const current = useAppStore.getState().activeModal;
        setActiveModal(current === "settings" ? "none" : "settings");
      }
    };
    window.addEventListener("keydown", handleKeyDown);

    return () => {
      isMounted = false;
      unlistenProgress?.();
      unlistenWindowDrop?.();
      unlisteners.forEach((un) => un());
      window.removeEventListener("keydown", handleKeyDown);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const theme = preferences?.theme ?? "Dark";
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const apply = () => {
      const light = theme === "Light" || (theme === "System" && media.matches);
      document.documentElement.dataset.theme = light ? "light" : "dark";
    };
    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [preferences?.theme]);

  return (
    <div className="h-screen w-screen flex flex-col bg-[#05080f] text-slate-100 overflow-hidden select-none">
      <AppHeader active={tab} onChange={setTab} />
      <UpdateBanner />

      {tab === "convert" && <ConvertView />}
      {tab === "library" && <LibraryView />}
      {tab === "tools" && <QuickToolsView />}

      <AppFooter />

      <ConversionModal />
      <SettingsModal />
      <QrResultModal />
      <UpdateModal />
      <Toast />
    </div>
  );
};

export default App;
