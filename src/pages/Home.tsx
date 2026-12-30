/**
 * Home — faithful to the reference mockup: hero scene with info chips and
 * playback controls, stats strip, then the "Recently added" card grid.
 *
 * The hero background is the mockup's SVG scene when no preview is available;
 * once a wallpaper preview loads it takes its place, like a real preview.
 */
import { useEffect, useState } from "react";
import { Info, MonitorPlay, Pause, Play, Volume2, VolumeX } from "lucide-react";
import { WallpaperCard } from "../components/WallpaperCard";
import { Button, SectionHeader, Skeleton } from "../components/ui";
import { useAppStore } from "../state/AppStore";
import * as api from "../lib/tauri";

export function HomePage() {
  const {
    dashboard,
    dashboardLoading,
    wallpapers,
    wallpapersLoading,
    navigate,
    applyWallpaper,
    playback,
    refreshPlayback,
    setPlaybackAction,
    setVideoFps,
    notify,
  } = useAppStore();

  const dashboardActive = dashboard?.monitors[0];
  // Fallback: if the monitor list is empty but a wallpaper is playing, still
  // show it in the hero (title comes from the library entry).
  const playing = playback?.wallpaper_id
    ? wallpapers.find((w) => w.id === playback.wallpaper_id)
    : undefined;
  const active =
    dashboardActive ??
    (playing
      ? {
          monitor: "",
          monitor_name: "All monitors",
          wallpaper_id: playing.id,
          title: playing.title,
          kind: playing.kind,
        }
      : undefined);
  const recent = dashboard?.recent ?? [];
  const [heroPreview, setHeroPreview] = useState<string | null>(null);

  // Load a preview for the active wallpaper so the hero shows real content.
  useEffect(() => {
    let disposed = false;
    setHeroPreview(null);
    if (!active?.wallpaper_id) return;
    void api
      .getWallpaperPreview(active.wallpaper_id)
      .then((url) => {
        if (!disposed && url) setHeroPreview(url);
      })
      .catch(() => undefined);
    return () => {
      disposed = true;
    };
  }, [active?.wallpaper_id]);

  const stats = dashboard?.stats;
  const chips = active
    ? [
        active.title,
        active.monitor_name ?? active.monitor,
        dashboard?.engine_status.state === "degraded"
          ? "Engine degraded"
          : "Engine " + dashboard?.engine_status.state,
      ]
    : ["No monitors detected"];

  return (
    <div className="page-enter">
      {/* ---------------------------------------------------------- hero */}
      <section className="relative h-[400px] overflow-hidden rounded-hero border border-line-strong">
        <HeroScene preview={heroPreview} />

        {/* Info chips */}
        <div className="absolute right-4 top-4 flex gap-2">
          {chips.map((chip) => (
            <span
              key={chip}
              className="rounded-lg border border-white/15 bg-[rgba(14,12,28,.72)] px-2.5 py-1.5 text-xs font-semibold backdrop-blur-md"
            >
              {chip}
            </span>
          ))}
        </div>

        {/* Title + controls */}
        <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-[rgba(7,6,16,.9)] to-transparent pb-5 pt-14">
          <div className="flex items-end justify-between px-7">
            <div className="min-w-0">
              <h1 className="truncate text-4xl font-extrabold tracking-tight" title={active?.title}>
                {active?.title ?? "No wallpaper applied"}
              </h1>
              <div className="mt-1 text-sm text-[#cfcbe4]">
                {active ? `${kindLabel(active.kind)} · ${active.monitor_name ?? active.monitor}` : "Import a wallpaper to get started"}
              </div>
            </div>

            <div className="flex flex-none items-center gap-2 rounded-[14px] border border-white/15 bg-[rgba(18,15,34,.66)] p-2 backdrop-blur-lg">
              <button
                type="button"
                aria-label={playback?.state === "playing" ? "Pause preview" : "Play preview"}
                className="flex h-11 w-11 items-center justify-center rounded-[10px] border-0 bg-white/10 text-text hover:bg-white/20"
                onClick={() => void setPlaybackAction(playback?.state === "playing" ? "pause" : "play")}
              >
                {playback?.state === "playing" ? <Pause size={18} strokeWidth={1.8} /> : <Play size={18} strokeWidth={1.8} />}
              </button>
              <button
                type="button"
                aria-label={playback?.muted ? "Unmute sound" : "Mute sound"}
                className="flex h-11 w-11 items-center justify-center rounded-[10px] border-0 bg-white/10 text-text hover:bg-white/20"
                onClick={() => {
                  if (!playback) return;
                  void api
                    .setMuted(!playback.muted)
                    .then(refreshPlayback)
                    .catch((err) => notify("error", err.message));
                }}
              >
                {playback?.muted ? <VolumeX size={18} strokeWidth={1.8} /> : <Volume2 size={18} strokeWidth={1.8} />}
              </button>
              <select
                aria-label="Video smoothness"
                title="Video smoothness (frames per second shown on the desktop)"
                value={String(playback?.fps ?? 0)}
                onChange={(e) => void setVideoFps(Number(e.target.value))}
                className="h-11 rounded-[10px] border-0 bg-white/10 px-2.5 text-xs font-semibold text-text outline-none hover:bg-white/20"
              >
                <option value="0">Auto FPS</option>
                <option value="60">60 FPS</option>
                <option value="30">30 FPS</option>
                <option value="24">24 FPS</option>
                <option value="15">15 FPS</option>
              </select>
              <button
                type="button"
                aria-label="Wallpaper details"
                className="flex h-11 w-11 items-center justify-center rounded-[10px] border-0 bg-white/10 text-text hover:bg-white/20"
                onClick={() => navigate("monitors")}
              >
                <Info size={18} strokeWidth={1.8} />
              </button>
              <Button
                variant="primary"
                size="lg"
                disabled={!active}
                onClick={() => active && void applyWallpaper(active.wallpaper_id)}
              >
                <MonitorPlay size={16} strokeWidth={2} aria-hidden="true" />
                Apply Wallpaper
              </Button>
            </div>
          </div>
        </div>
      </section>

      {/* --------------------------------------------------------- stats */}
      <div className="mt-4 grid grid-cols-4 gap-3">
        <StatCard label="Wallpapers" value={stats?.total ?? "—"} />
        <StatCard label="Favourites" value={stats?.favorites ?? "—"} />
        <StatCard label="Videos" value={stats?.video_count ?? "—"} />
        <StatCard label="Monitors" value={dashboard?.monitor_count ?? "—"} />
      </div>

      {/* ------------------------------------------------ recently added */}
      <div className="mt-5">
        <SectionHeader
          title="Recently added"
          action={
            <button
              type="button"
              onClick={() => navigate("library")}
              className="text-sm font-semibold text-cyan-soft hover:text-cyan"
            >
              View all wallpapers
            </button>
          }
        />

        {dashboardLoading || wallpapersLoading ? (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-4">
            {Array.from({ length: 5 }).map((_, i) => (
              <Skeleton key={i} className="aspect-[1.6] w-full" />
            ))}
          </div>
        ) : recent.length === 0 ? (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-4">
            {wallpapers.slice(0, 5).map((w) => (
              <WallpaperCard key={w.id} wallpaper={w} />
            ))}
          </div>
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-4">
            {recent.slice(0, 10).map((w) => (
              <WallpaperCard key={w.id} wallpaper={w} />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

function StatCard({ label, value }: { label: string; value: string | number }) {
  return (
    <div className="rounded-card border border-line bg-surface px-4 py-3.5">
      <div className="text-lg font-extrabold tracking-tight">{value}</div>
      <div className="mt-0.5 text-xs text-dim">{label}</div>
    </div>
  );
}

function kindLabel(kind: string): string {
  // Backend may send "Video" (monitor assignment) or "video" (library entry).
  switch (kind.toLowerCase()) {
    case "video":
      return "Video wallpaper";
    case "animated":
      return "Animated wallpaper";
    default:
      return "Static wallpaper";
  }
}

/**
 * The mockup's hero artwork: violet mountains above a still lake under a pale
 * moon. Used as the fallback when the active wallpaper has no preview yet.
 */
function HeroScene({ preview }: { preview: string | null }) {
  if (preview) {
    return (
      <img src={preview} alt="" className="absolute inset-0 h-full w-full object-cover" />
    );
  }
  return (
    <svg
      width="100%"
      height="100%"
      viewBox="0 0 1100 400"
      preserveAspectRatio="xMidYMid slice"
      role="img"
      aria-label="Violet mountains above a still lake under a pale moon"
      className="absolute inset-0 block"
    >
      <defs>
        <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#100b2e" />
          <stop offset=".55" stopColor="#4c2889" />
          <stop offset=".8" stopColor="#b279d8" />
        </linearGradient>
        <linearGradient id="lake" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#3b4f91" />
          <stop offset="1" stopColor="#07101f" />
        </linearGradient>
      </defs>
      <rect width="1100" height="400" fill="url(#sky)" />
      <circle cx="810" cy="105" r="80" fill="#c4b5fd" opacity=".14" />
      <circle cx="810" cy="105" r="42" fill="#e9e3ff" />
      <path
        d="M90 60h2M210 110h2M330 45h2M455 90h2M560 40h2M660 130h2M940 55h2M1030 140h2M150 170h2M510 165h2"
        stroke="#fff"
        strokeWidth="2"
        strokeLinecap="round"
      />
      <path d="M0 270 130 180 210 230 340 130 470 250 590 190 700 260 870 160 980 235 1100 180V300H0Z" fill="#6d4aa8" />
      <path d="M340 130 378 165 355 160 338 178 320 150ZM870 160 905 184 880 182 862 196 850 174Z" fill="#cbb8f5" />
      <path d="M0 250 90 225 240 285 420 215 560 290 760 230 920 290 1100 235V310H0Z" fill="#35205f" />
      <rect y="295" width="1100" height="105" fill="url(#lake)" />
      <path d="M760 312h100M780 328h60M796 345h30M180 330h120M470 355h90" stroke="#9ee7f5" strokeWidth="2" opacity=".5" />
      <path d="M0 270Q130 260 280 315L0 345ZM1100 265Q990 270 860 305L1100 340Z" fill="#160f2e" />
    </svg>
  );
}
