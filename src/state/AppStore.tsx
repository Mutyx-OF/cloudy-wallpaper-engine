/**
 * Global application store: navigation, backend data, event wiring, toasts.
 *
 * Data flows one way: Rust pushes events, the store refreshes the affected
 * slice, pages read from the store. Pages never call `invoke` directly.
 */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type {
  AppInfo,
  Dashboard,
  EngineEvent,
  ImportResult,
  PlaybackAction,
  Playlist,
  Settings,
  StorageUsage,
  WallpaperEntry,
  PlaybackSnapshot,
  RotationStatus,
} from "../lib/types";
import * as api from "../lib/tauri";
import { getCurrentWebview } from "@tauri-apps/api/webview";

export type PageId =
  | "home"
  | "discover"
  | "library"
  | "playlists"
  | "monitors"
  | "settings"
  | "about";

export interface Toast {
  id: number;
  kind: "info" | "success" | "error";
  message: string;
}

interface AppStoreValue {
  /* navigation */
  page: PageId;
  navigate: (page: PageId) => void;

  /* header search (Ctrl+K) */
  search: string;
  setSearch: (value: string) => void;

  /* backend data */
  dashboard: Dashboard | null;
  dashboardLoading: boolean;
  refreshDashboard: () => Promise<void>;

  settings: Settings | null;
  persistSettings: (next: Settings) => Promise<void>;

  wallpapers: WallpaperEntry[];
  wallpapersLoading: boolean;
  refreshWallpapers: () => Promise<void>;

  playlists: Playlist[];
  refreshPlaylists: () => Promise<void>;

  playback: PlaybackSnapshot | null;
  refreshPlayback: () => Promise<void>;

  rotation: RotationStatus | null;
  refreshRotation: () => Promise<void>;
  startRotation: (playlistId: string, monitor?: string | null) => Promise<void>;
  stopRotation: () => Promise<void>;
  rotationNext: () => Promise<void>;

  storage: StorageUsage | null;
  refreshStorage: () => Promise<void>;

  info: AppInfo | null;

  /* actions shared across pages */
  importFromPicker: () => Promise<ImportResult | null>;
  applyWallpaper: (id: string, monitor?: string | null) => Promise<void>;
  setPlaybackAction: (action: PlaybackAction) => Promise<void>;
  setPlaybackSpeed: (rate: number) => Promise<void>;
  setVideoFps: (fps: number) => Promise<void>;

  /* toasts */
  toasts: Toast[];
  notify: (kind: Toast["kind"], message: string) => void;
  dismissToast: (id: number) => void;
}

const AppStoreContext = createContext<AppStoreValue | null>(null);

let toastSeq = 0;

export function AppStoreProvider({ children }: { children: ReactNode }) {
  const [page, setPage] = useState<PageId>("home");
  const [search, setSearch] = useState("");

  const [dashboard, setDashboard] = useState<Dashboard | null>(null);
  const [dashboardLoading, setDashboardLoading] = useState(true);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [wallpapers, setWallpapers] = useState<WallpaperEntry[]>([]);
  const [wallpapersLoading, setWallpapersLoading] = useState(true);
  const [playlists, setPlaylists] = useState<Playlist[]>([]);
  const [playback, setPlayback] = useState<PlaybackSnapshot | null>(null);
  const [rotation, setRotation] = useState<RotationStatus | null>(null);
  const [storage, setStorage] = useState<StorageUsage | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);

  const notify = useCallback((kind: Toast["kind"], message: string) => {
    const id = ++toastSeq;
    setToasts((prev) => [...prev, { id, kind, message }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, kind === "error" ? 7000 : 4000);
  }, []);

  const dismissToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const navigate = useCallback((next: PageId) => {
    setPage(next);
  }, []);

  /* ------------------------------------------------------------ refresh */

  const refreshDashboard = useCallback(async () => {
    try {
      setDashboard(await api.getDashboard());
    } catch (err) {
      notify("error", `Could not load dashboard: ${(err as Error).message}`);
    } finally {
      setDashboardLoading(false);
    }
  }, [notify]);

  const refreshWallpapers = useCallback(async () => {
    try {
      setWallpapers(await api.listWallpapers());
    } catch (err) {
      notify("error", `Could not load wallpapers: ${(err as Error).message}`);
    } finally {
      setWallpapersLoading(false);
    }
  }, [notify]);

  const refreshPlaylists = useCallback(async () => {
    try {
      setPlaylists(await api.listPlaylists());
    } catch (err) {
      notify("error", `Could not load playlists: ${(err as Error).message}`);
    }
  }, [notify]);

  const refreshPlayback = useCallback(async () => {
    try {
      setPlayback(await api.getPlayback());
    } catch {
      /* engine not ready yet; snapshot stays null */
    }
  }, []);

  const refreshRotation = useCallback(async () => {
    try {
      setRotation(await api.getRotation());
    } catch {
      /* rotation is optional; snapshot stays null */
    }
  }, []);

  const refreshStorage = useCallback(async () => {
    try {
      setStorage(await api.getStorageUsage());
    } catch {
      /* storage info is non-critical */
    }
  }, []);

  const persistSettings = useCallback(
    async (next: Settings) => {
      const saved = await api.saveSettings(next);
      setSettings(saved);
      notify("success", "Settings saved");
    },
    [notify],
  );

  const importFromPicker = useCallback(async (): Promise<ImportResult | null> => {
    try {
      const result = await api.pickWallpapers();
      if (result.imported.length > 0) {
        notify("success", `Imported ${result.imported.length} wallpaper(s)`);
      }
      if (result.failed.length > 0) {
        notify(
          "error",
          `${result.failed.length} file(s) could not be imported: ${result.failed[0]?.error ?? ""}`,
        );
      }
      if (result.imported.length > 0) {
        await Promise.all([refreshWallpapers(), refreshDashboard()]);
      }
      return result;
    } catch (err) {
      notify("error", (err as Error).message);
      return null;
    }
  }, [notify, refreshWallpapers, refreshDashboard]);

  const applyWallpaper = useCallback(
    async (id: string, monitor?: string | null) => {
      try {
        await api.applyWallpaper(id, monitor ?? null);
        notify("success", "Wallpaper applied");
        await Promise.all([refreshDashboard(), refreshPlayback()]);
      } catch (err) {
        notify("error", (err as Error).message);
      }
    },
    [notify, refreshDashboard, refreshPlayback],
  );

  const setPlaybackAction = useCallback(
    async (action: PlaybackAction) => {
      try {
        setPlayback(await api.setPlayback(action));
      } catch (err) {
        notify("error", (err as Error).message);
      }
    },
    [notify],
  );

  const setPlaybackSpeed = useCallback(
    async (rate: number) => {
      try {
        setPlayback(await api.setPlaybackRate(rate));
      } catch (err) {
        notify("error", (err as Error).message);
      }
    },
    [notify],
  );

  const setVideoFps = useCallback(
    async (fps: number) => {
      try {
        setPlayback(await api.setVideoFps(fps));
      } catch (err) {
        notify("error", (err as Error).message);
      }
    },
    [notify],
  );

  const startRotation = useCallback(
    async (playlistId: string, monitor?: string | null) => {
      try {
        setRotation(await api.startRotation(playlistId, monitor ?? null));
        notify("success", "Playlist rotation started");
      } catch (err) {
        notify("error", (err as Error).message);
      }
    },
    [notify],
  );

  const stopRotation = useCallback(async () => {
    try {
      setRotation(await api.stopRotation());
      notify("info", "Rotation stopped");
    } catch (err) {
      notify("error", (err as Error).message);
    }
  }, [notify]);

  const rotationNext = useCallback(async () => {
    try {
      setRotation(await api.rotationNext());
    } catch (err) {
      notify("error", (err as Error).message);
    }
  }, [notify]);

  /* ------------------------------------------------------------- events */

  useEffect(() => {
    let disposed = false;
    const unlisteners: Array<() => void> = [];

    const attach = async () => {
      const subs = await Promise.all([
        api.onEngineEvent((event: EngineEvent) => {
          if (disposed) return;
          if (event.type === "error") {
            notify("error", event.payload.message);
          }
          if (
            event.type === "status_changed" ||
            event.type === "wallpaper_applied" ||
            event.type === "wallpaper_cleared" ||
            event.type === "playback_changed"
          ) {
            void refreshDashboard();
            void refreshPlayback();
          }
          if (event.type === "monitors_changed") {
            void refreshDashboard();
          }
        }),
        api.onLibraryChanged(() => {
          if (disposed) return;
          void refreshWallpapers();
          void refreshDashboard();
        }),
        api.onPlaylistsChanged(() => {
          if (disposed) return;
          void refreshPlaylists();
        }),
        api.onSettingsChanged(() => {
          if (disposed) return;
          void api.getSettings().then(setSettings).catch(() => undefined);
        }),
        api.onNavigate((target) => {
          if (disposed) return;
          if (
            target === "home" ||
            target === "discover" ||
            target === "library" ||
            target === "playlists" ||
            target === "monitors" ||
            target === "settings" ||
            target === "about"
          ) {
            setPage(target);
          }
        }),
        api.onRotationChanged((status) => {
          if (disposed) return;
          setRotation(status);
        }),
        api.onVideoConverting(() => {
          if (disposed) return;
          notify(
            "info",
            "Converting this HEVC video to H.264. This happens once; later launches play it right away.",
          );
        }),
      ]);
      unlisteners.push(...subs.map((fn) => () => fn()));

      // Dropping wallpaper files onto the window imports them and refreshes
      // the library and dashboard at once.
      try {
        const unDrag = await getCurrentWebview().onDragDropEvent((event) => {
          if (disposed) return;
          if (event.payload.type !== "drop" || event.payload.paths.length === 0) return;
          void api
            .importWallpapers(event.payload.paths)
            .then(async (result) => {
              if (result.imported.length > 0) {
                notify("success", `Imported ${result.imported.length} wallpaper(s)`);
              }
              if (result.failed.length > 0) {
                notify(
                  "error",
                  `${result.failed.length} file(s) could not be imported: ${result.failed[0]?.error ?? ""}`,
                );
              }
              await Promise.all([refreshWallpapers(), refreshDashboard()]);
              return result;
            })
            .catch((err) => notify("error", (err as Error).message));
        });
        unlisteners.push(unDrag);
      } catch {
        // Drag and drop is optional; ignore when the webview cannot register it.
      }
    };
    void attach();

    return () => {
      disposed = true;
      for (const off of unlisteners) off();
    };
  }, [notify, refreshDashboard, refreshPlayback, refreshWallpapers, refreshPlaylists]);

  /* --------------------------------------------------------- initial load */

  const loadedRef = useRef(false);
  useEffect(() => {
    if (loadedRef.current) return;
    loadedRef.current = true;
    void refreshDashboard();
    void refreshWallpapers();
    void refreshPlaylists();
    void refreshPlayback();
    void refreshRotation();
    void refreshStorage();
    void api
      .getSettings()
      .then(setSettings)
      .catch((err) => notify("error", (err as Error).message));
  }, [
    refreshDashboard,
    refreshWallpapers,
    refreshPlaylists,
    refreshPlayback,
    refreshRotation,
    refreshStorage,
    notify,
  ]);

  const value = useMemo<AppStoreValue>(
    () => ({
      page,
      navigate,
      search,
      setSearch,
      dashboard,
      dashboardLoading,
      refreshDashboard,
      settings,
      persistSettings,
      wallpapers,
      wallpapersLoading,
      refreshWallpapers,
      playlists,
      refreshPlaylists,
      playback,
      refreshPlayback,
      rotation,
      refreshRotation,
      startRotation,
      stopRotation,
      rotationNext,
      storage,
      refreshStorage,
      info: dashboard?.info ?? null,
      importFromPicker,
      applyWallpaper,
      setPlaybackAction,
      setPlaybackSpeed,
      setVideoFps,
      toasts,
      notify,
      dismissToast,
    }),
    [
      page,
      navigate,
      search,
      dashboard,
      dashboardLoading,
      refreshDashboard,
      settings,
      persistSettings,
      wallpapers,
      wallpapersLoading,
      refreshWallpapers,
      playlists,
      refreshPlaylists,
      playback,
      refreshPlayback,
      rotation,
      refreshRotation,
      startRotation,
      stopRotation,
      rotationNext,
      storage,
      refreshStorage,
      importFromPicker,
      applyWallpaper,
      setPlaybackAction,
      setPlaybackSpeed,
      setVideoFps,
      toasts,
      notify,
      dismissToast,
    ],
  );

  return <AppStoreContext.Provider value={value}>{children}</AppStoreContext.Provider>;
}

export function useAppStore(): AppStoreValue {
  const ctx = useContext(AppStoreContext);
  if (!ctx) throw new Error("useAppStore must be used inside <AppStoreProvider>");
  return ctx;
}
