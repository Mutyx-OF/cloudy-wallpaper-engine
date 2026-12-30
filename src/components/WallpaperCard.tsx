/**
 * Wallpaper card used by Home, Discover and My Wallpapers.
 * Preview images come back from Rust as data URLs (see get_wallpaper_preview),
 * so no asset protocol or external fetch is needed.
 */
import { useEffect, useState } from "react";
import { Clock, FileWarning, Film, Heart, ImageOff, MonitorPlay, Trash2 } from "lucide-react";
import type { WallpaperEntry } from "../lib/types";
import * as api from "../lib/tauri";
import { useAppStore } from "../state/AppStore";
import { Chip, Button, Tooltip } from "./ui";

interface Props {
  wallpaper: WallpaperEntry;
  /** Show the remove/apply affordances (library grid). */
  showActions?: boolean;
}

const kindTone = {
  static: "violet",
  video: "cyan",
  animated: "cyan",
} as const;

export function WallpaperCard({ wallpaper, showActions = true }: Props) {
  const { applyWallpaper, notify, refreshWallpapers, refreshDashboard } = useAppStore();
  // `wallpaper.thumbnail` is a cache file path, not an image source. Always
  // load the JPEG data URL from Rust (it serves the cached file when present).
  const [preview, setPreview] = useState<string | null>(null);
  // Missing means the source file is gone, as reported by Rust. A missing
  // preview (videos and animated files have no thumbnail yet) is not a
  // missing file and must never block Apply.
  const missing = wallpaper.missing;
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let disposed = false;
    if (preview || missing) return;
    api
      .getWallpaperPreview(wallpaper.id)
      .then((url) => {
        if (!disposed && url) setPreview(url);
      })
      .catch(() => {
        // No preview available: keep the placeholder icon.
      });
    return () => {
      disposed = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wallpaper.id, missing]);

  const apply = async () => {
    setBusy(true);
    try {
      await applyWallpaper(wallpaper.id);
    } finally {
      setBusy(false);
    }
  };

  const toggleFavorite = async () => {
    try {
      await api.toggleFavorite(wallpaper.id);
      await refreshWallpapers();
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const remove = async () => {
    const confirmed = window.confirm(
      `Remove "${wallpaper.title}" from the library? (The file on disk stays untouched.)`,
    );
    if (!confirmed) return;
    try {
      await api.deleteWallpaper(wallpaper.id, false);
      notify("info", `Removed "${wallpaper.title}" from the library`);
      await refreshWallpapers();
      await refreshDashboard();
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  return (
    <article className="card-lift group overflow-hidden rounded-card border border-line bg-surface">
      {/* Preview */}
      <div className="relative aspect-video overflow-hidden bg-[#111019]">
        {preview ? (
          <img
            src={preview}
            alt=""
            className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
          />
        ) : missing ? (
          <div className="flex h-full w-full flex-col items-center justify-center gap-1.5 text-dim">
            <FileWarning size={22} strokeWidth={1.6} aria-hidden="true" />
            <span className="text-[11px]">File missing</span>
          </div>
        ) : (
          <div className="flex h-full w-full items-center justify-center text-dim">
            {wallpaper.kind === "video" ? (
              <Film size={22} strokeWidth={1.6} aria-hidden="true" />
            ) : (
              <ImageOff size={22} strokeWidth={1.6} aria-hidden="true" />
            )}
          </div>
        )}

        {/* Hover overlay */}
        <div className="absolute inset-0 flex items-end justify-center gap-2 bg-gradient-to-t from-black/85 via-black/20 to-transparent p-3 opacity-0 transition-opacity duration-200 group-hover:opacity-100">
          <Button variant="primary" size="sm" disabled={busy || missing} onClick={() => void apply()}>
            <MonitorPlay size={14} strokeWidth={2} aria-hidden="true" />
            Apply
          </Button>
          {showActions && (
            <Button variant="outline" size="sm" onClick={() => void toggleFavorite()}>
              <Heart
                size={14}
                strokeWidth={2}
                fill={wallpaper.favorite ? "currentColor" : "none"}
                className={wallpaper.favorite ? "text-danger" : ""}
                aria-hidden="true"
              />
              {wallpaper.favorite ? "Unfav" : "Fav"}
            </Button>
          )}
        </div>
      </div>

      {/* Meta */}
      <div className="flex items-start gap-2 px-3.5 py-3">
        <div className="min-w-0 flex-1">
          <h3 className="truncate text-[13px] font-bold text-text" title={wallpaper.title}>
            {wallpaper.title}
          </h3>
          <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
            <Chip tone={kindTone[wallpaper.kind]}>{wallpaper.kind}</Chip>
            <Chip>{wallpaper.category}</Chip>
            <span className="inline-flex items-center gap-1 text-[11px] text-dim">
              <Clock size={11} strokeWidth={2} aria-hidden="true" />
              {formatDate(wallpaper.added_at)}
            </span>
          </div>
          {wallpaper.width && wallpaper.height && (
            <div className="mt-1.5 text-[11px] text-dim">
              {wallpaper.width}×{wallpaper.height} · {formatBytes(wallpaper.file_size)}
            </div>
          )}
        </div>

        {showActions && (
          <Tooltip label="Remove from library">
            <button
              type="button"
              aria-label={`Remove ${wallpaper.title} from library`}
              onClick={() => void remove()}
              className="flex h-7 w-7 flex-none items-center justify-center rounded-md text-dim opacity-0 transition-opacity hover:bg-danger/10 hover:text-danger group-hover:opacity-100"
            >
              <Trash2 size={14} strokeWidth={2} />
            </button>
          </Tooltip>
        )}
      </div>
    </article>
  );
}

function formatDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

export function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}
