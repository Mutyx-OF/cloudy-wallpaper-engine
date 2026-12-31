/**
 * Typed wrappers around Tauri `invoke`. Every call the UI makes goes through
 * here so command names and payload shapes stay in one place.
 */
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Dashboard,
  EngineEvent,
  ImportResult,
  MonitorDto,
  PlaybackAction,
  PlaybackSnapshot,
  Playlist,
  Settings,
  StorageUsage,
  SortKey,
  WallpaperEntry,
  WallpaperKind,
  WallpapersQuery,
  RepeatMode,
  RotationStatus,
  DiscoverCatalog,
  DiscoverItem,
  DiscoverDownloadOption,
  DiscoverDownloadProgress,
} from "./types";

/** Rust `CommandError` arrives as `{ message }`. */
function messageOf(err: unknown): string {
  if (err && typeof err === "object" && "message" in err) {
    const m = (err as { message: unknown }).message;
    if (typeof m === "string") return m;
  }
  if (typeof err === "string") return err;
  return String(err);
}

/** Invoke and rethrow errors as `Error` with a readable message. */
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    throw new Error(messageOf(err));
  }
}

/* ------------------------------------------------------------------ app */

export const getAppInfo = () => call<Dashboard["info"]>("get_app_info");
export const getDashboard = () => call<Dashboard>("get_dashboard");

/* -------------------------------------------------------------- settings */

export const getSettings = () => call<Settings>("get_settings");
export const saveSettings = (settings: Settings) =>
  call<Settings>("save_settings", { settings });

/* -------------------------------------------------------------- library */

export const listWallpapers = (query?: WallpapersQuery) =>
  call<WallpaperEntry[]>("list_wallpapers", { query: query ?? null });

export const importWallpapers = (paths: string[]) =>
  call<ImportResult>("import_wallpapers", { paths });

/** Opens the native file picker; resolves to an empty result on cancel. */
export const pickWallpapers = () => call<ImportResult>("pick_wallpapers");

export const deleteWallpaper = (id: string, deleteFile: boolean) =>
  call<void>("delete_wallpaper", { id, deleteFile });

export const toggleFavorite = (id: string) => call<boolean>("toggle_favorite", { id });

export const renameWallpaper = (id: string, title: string) =>
  call<void>("rename_wallpaper", { id, title });

/** JPEG data URL for previews; `null` when no preview can be produced. */
export const getWallpaperPreview = (id: string) =>
  call<string | null>("get_wallpaper_preview", { id });

export const revealInExplorer = (id: string) => call<void>("reveal_in_explorer", { id });

export const pruneMissing = () => call<number>("prune_missing");

export const refreshThumbnails = () => call<number>("refresh_thumbnails");

export const getStorageUsage = () => call<StorageUsage>("get_storage_usage");

/** Deletes cached thumbnails; returns bytes freed. */
export const clearThumbnailCache = () => call<number>("clear_thumbnail_cache");

/* -------------------------------------------------------------- monitors */

export const listMonitors = () => call<MonitorDto[]>("list_monitors");

/* --------------------------------------------------------------- engine */

export const applyWallpaper = (id: string, monitor?: string | null) =>
  call<void>("apply_wallpaper", { id, monitor: monitor ?? null });

export const clearWallpapers = () => call<void>("clear_wallpapers");

export const getPlayback = () => call<PlaybackSnapshot>("get_playback");

export const setPlayback = (action: PlaybackAction) =>
  call<PlaybackSnapshot>("set_playback", { action });

export const setVolume = (volume: number) =>
  call<PlaybackSnapshot>("set_volume", { volume });

export const setMuted = (muted: boolean) => call<PlaybackSnapshot>("set_muted", { muted });

/** Video playback speed multiplier (0.25..=4.0). */
export const setPlaybackRate = (rate: number) =>
  call<PlaybackSnapshot>("set_playback_rate", { rate });

/** Video smoothness: max frames per second shown; 0 = every source frame. */
export const setVideoFps = (fps: number) => call<PlaybackSnapshot>("set_video_fps", { fps });

/* ------------------------------------------------------------ playlists */

export const listPlaylists = () => call<Playlist[]>("list_playlists");

export const createPlaylist = (name: string) =>
  call<Playlist>("create_playlist", { name });

export const renamePlaylist = (id: string, name: string) =>
  call<void>("rename_playlist", { id, name });

export const deletePlaylist = (id: string) => call<void>("delete_playlist", { id });

export const playlistAddWallpaper = (
  playlistId: string,
  wallpaperId: string,
  index?: number,
) =>
  call<Playlist>("playlist_add_wallpaper", {
    playlistId,
    wallpaperId,
    index: index ?? null,
  });

export const playlistRemoveWallpaper = (playlistId: string, wallpaperId: string) =>
  call<Playlist>("playlist_remove_wallpaper", { playlistId, wallpaperId });

export const playlistReorder = (playlistId: string, from: number, to: number) =>
  call<Playlist>("playlist_reorder", { playlistId, from, to });

export const updatePlaylist = (
  id: string,
  update: {
    name?: string;
    interval_secs?: number;
    shuffle?: boolean;
    repeat?: RepeatMode;
  },
) => call<Playlist>("update_playlist", { id, update });

/* ------------------------------------------------------------- rotation */

export const startRotation = (playlistId: string, monitor?: string | null) =>
  call<RotationStatus>("start_rotation", { playlistId, monitor: monitor ?? null });

export const stopRotation = () => call<RotationStatus>("stop_rotation");

export const getRotation = () => call<RotationStatus>("get_rotation");

export const rotationNext = () => call<RotationStatus>("rotation_next");

/* ------------------------------------------------------------- discover */

/** Full livewallpapers4free.com live wallpaper catalog (cached; pass refresh to refetch). */
export const discoverCatalog = (refresh = false) =>
  call<DiscoverCatalog>("discover_catalog", { refresh });

/** Searches the site's catalog (titles, text and tags), like the site search. */
export const discoverSearch = (query: string) =>
  call<DiscoverItem[]>("discover_search", { query });

/** Lists the download qualities (Full HD, 2K QHD, 4K UHD, ...) of one wallpaper. */
export const discoverDownloadOptions = (pageUrl: string) =>
  call<DiscoverDownloadOption[]>("discover_download_options", { pageUrl });

/** Downloads one wallpaper quality into the user's videos folder and imports it. */
export const discoverDownload = (downloadUrl: string, title: string, quality: string) =>
  call<WallpaperEntry>("discover_download", { downloadUrl, title, quality });

export const onDiscoverDownloadProgress = (
  cb: (progress: DiscoverDownloadProgress) => void,
): Promise<UnlistenFn> =>
  listen<DiscoverDownloadProgress>("discover-download-progress", (e) => cb(e.payload));

/** Fires when a background catalog refresh has written a fresh cache. */
export const onDiscoverCatalogUpdated = (cb: () => void): Promise<UnlistenFn> =>
  listen("discover-catalog-updated", () => cb());

/* --------------------------------------------------------------- events */

export const onEngineEvent = (cb: (event: EngineEvent) => void): Promise<UnlistenFn> =>
  listen<EngineEvent>("engine-event", (e) => cb(e.payload));

export const onLibraryChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen("library-changed", () => cb());

export const onPlaylistsChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen("playlists-changed", () => cb());

export const onSettingsChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen("settings-changed", () => cb());

export const onRotationChanged = (cb: (status: RotationStatus) => void): Promise<UnlistenFn> =>
  listen<RotationStatus>("rotation-changed", (e) => cb(e.payload));

export const onNavigate = (cb: (page: string) => void): Promise<UnlistenFn> =>
  listen<string>("navigate", (e) => cb(e.payload));

/** Fires when an HEVC video is being converted to H.264 before playback. */
export const onVideoConverting = (cb: () => void): Promise<UnlistenFn> =>
  listen("video-converting", () => cb());

export const onMonitorsChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen("engine-event", (e) => {
    const payload = e.payload as EngineEvent;
    if (payload.type === "monitors_changed") cb();
  });

export type { SortKey, WallpaperKind };
