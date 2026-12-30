/**
 * Types mirroring the Rust command/event payloads (serde naming preserved).
 * Keep this file in sync with `crates/wallpaper-ui/src/commands`.
 */

export type WallpaperKind = "static" | "video" | "animated";

export type PlaybackState = "stopped" | "playing" | "paused";

export type EngineStatus =
  | { state: "starting" | "running" | "paused" | "stopped" }
  | { state: "degraded"; reason: string };

export interface WallpaperEntry {
  id: string;
  title: string;
  path: string;
  kind: WallpaperKind;
  category: string;
  added_at: string;
  favorite: boolean;
  width: number | null;
  height: number | null;
  file_size: number;
  thumbnail: string | null;
  /** True when the source file no longer exists on disk (computed by Rust). */
  missing: boolean;
}

export interface LibraryStats {
  total: number;
  favorites: number;
  static_count: number;
  video_count: number;
  animated_count: number;
  missing: number;
}

export interface ActiveOnMonitor {
  monitor: string;
  monitor_name: string | null;
  wallpaper_id: string;
  title: string;
  kind: WallpaperKind;
}

export interface AppInfo {
  name: string;
  version: string;
  developer: string;
  license: string;
  mission: string;
}

export interface Dashboard {
  info: AppInfo;
  stats: LibraryStats;
  monitor_count: number;
  monitors: ActiveOnMonitor[];
  engine_status: EngineStatus;
  playback: PlaybackState;
  playback_wallpaper: string | null;
  recent: WallpaperEntry[];
  has_wallpapers: boolean;
}

export type WallpaperPosition = "fit" | "fill" | "stretch" | "center" | "span";
export type VideoQuality = "auto" | "high" | "medium" | "low";
export type ResourceSaving = "off" | "reduced" | "full";
export type Language = "en";
export type Theme = "dark" | "light" | "system";

export interface Settings {
  general: {
    launch_on_startup: boolean;
    start_minimized: boolean;
    minimize_to_tray: boolean;
    language: Language;
    theme: Theme;
  };
  performance: {
    pause_on_fullscreen: boolean;
    pause_on_battery: boolean;
    pause_when_minimized: boolean;
    video_quality: VideoQuality;
    resource_saving: ResourceSaving;
  };
  wallpaper: {
    default_position: WallpaperPosition;
    default_volume: number;
    default_loop: boolean;
    default_autoplay: boolean;
    /** Video playback speed multiplier, 0.25..=4.0. */
    video_playback_rate: number;
    /** Video smoothness cap in FPS; 0 = every frame of the source. */
    video_fps: number;
  };
  storage: {
    library_path: string;
    thumbnail_cache_path: string;
  };
}

export interface MonitorDto {
  id: string;
  name: string;
  width: number;
  height: number;
  x: number;
  y: number;
  primary: boolean;
  wallpaper_id: string | null;
  wallpaper_title: string | null;
}

export type RepeatMode = "off" | "all" | "one";

export interface Playlist {
  id: string;
  name: string;
  wallpapers: string[];
  interval_secs: number;
  shuffle: boolean;
  repeat: RepeatMode;
  created_at: string;
}

export interface ImportFailure {
  path: string;
  error: string;
}

export interface ImportResult {
  imported: WallpaperEntry[];
  failed: ImportFailure[];
  already_present: number;
}

export interface PlaybackSnapshot {
  state: PlaybackState;
  volume: number;
  muted: boolean;
  rate: number;
  /** Video smoothness cap in FPS; 0 = source FPS. */
  fps: number;
  wallpaper_id: string | null;
}

/** Live rotation scheduler status (Phase 4 playlist rotation). */
export interface RotationStatus {
  active: boolean;
  playlist_id: string | null;
  playlist_name: string | null;
  monitor: string | null;
  current_wallpaper_id: string | null;
  current_title: string | null;
  next_in_secs: number;
  interval_secs: number;
}

export type PlaybackAction = "play" | "pause" | "stop";

export type SortKey =
  | "date_added_desc"
  | "date_added_asc"
  | "name_asc"
  | "name_desc"
  | "type_asc";

export interface WallpapersQuery {
  search?: string | null;
  kind?: WallpaperKind | null;
  favorites_only?: boolean;
  sort?: SortKey;
  limit?: number;
}

/** Events pushed from Rust. */
export type EngineEvent =
  | { type: "status_changed"; payload: { status: EngineStatus } }
  | {
      type: "wallpaper_applied";
      payload: { monitor: string; wallpaper: { wallpaper_id: string; title: string; kind: WallpaperKind } };
    }
  | { type: "wallpaper_cleared"; payload: { monitor: string } }
  | { type: "playback_changed"; payload: { wallpaper_id: string; state: PlaybackState } }
  | { type: "monitors_changed"; payload: null }
  | { type: "explorer_restarted"; payload: null }
  | { type: "error"; payload: { message: string } };

/** One wallpaper from the online livewallpapers4free.com catalog. */
export interface DiscoverItem {
  id: string;
  title: string;
  category: string;
  category_label: string;
  page_url: string;
  thumb_url: string;
  /** Resolution badge from the card, e.g. "HD · 2K +2". */
  resolutions: string;
  /** Library entry id when the wallpaper is already downloaded. */
  local_id: string | null;
}

/** One downloadable quality of a catalog wallpaper. */
export interface DiscoverDownloadOption {
  /** Quality name, e.g. "4K UHD". */
  name: string;
  /** Dimensions, e.g. "3840 × 2160". */
  dimensions: string;
  /** Download counter text, e.g. "137 downloads". */
  downloads: string;
  /** File size in bytes when the site reports it. */
  size: number | null;
  /** Site link that returns the MP4 file. */
  url: string;
}

export interface DiscoverCatalog {
  source: string;
  fetched_at: number;
  total_pages: number;
  items: DiscoverItem[];
  failed_pages: number;
  /** An old cache was returned while a fresh catalog loads in the background. */
  refreshing: boolean;
  downloads_dir: string;
}

export interface DiscoverDownloadProgress {
  url: string;
  downloaded: number;
  total: number;
}

/** Storage usage report for the Settings page. */
export interface StorageUsage {
  library_bytes: number;
  thumbnail_bytes: number;
  thumbnail_count: number;
  data_dir: string;
}
