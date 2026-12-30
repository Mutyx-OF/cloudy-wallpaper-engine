/**
 * Settings — grouped toggles/selects matching the Settings struct in Rust.
 * Every change is validated in Rust (`Settings::validate`) and persisted as
 * TOML; the store refreshes from the saved result.
 */
import { useEffect, useState } from "react";
import { HardDrive, RotateCcw, Save } from "lucide-react";
import { Button, SectionHeader, Skeleton, Toggle } from "../components/ui";
import { useAppStore } from "../state/AppStore";
import type { Settings } from "../lib/types";
import * as api from "../lib/tauri";
import { THEMES, applyTheme, getStoredTheme } from "../lib/theme";

export function SettingsPage() {
  const { settings, persistSettings, storage, refreshStorage, notify } = useAppStore();
  const [draft, setDraft] = useState<Settings | null>(settings);
  const [saving, setSaving] = useState(false);
  const [theme, setTheme] = useState(getStoredTheme());

  const chooseTheme = (id: string) => {
    setTheme(applyTheme(id));
  };

  useEffect(() => {
    setDraft(settings);
  }, [settings]);

  useEffect(() => {
    void refreshStorage();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!draft) {
    return (
      <div className="space-y-3">
        <Skeleton className="h-8 w-48" />
        <Skeleton className="h-40 w-full" />
        <Skeleton className="h-40 w-full" />
      </div>
    );
  }

  const patch = (mutate: (next: Settings) => void) => {
    setDraft((prev) => {
      if (!prev) return prev;
      const next: Settings = structuredClone(prev);
      mutate(next);
      return next;
    });
  };

  const save = async () => {
    setSaving(true);
    try {
      await persistSettings(draft);
    } catch (err) {
      notify("error", (err as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const resetDefaults = async () => {
    if (!window.confirm("Reset all settings to their defaults?")) return;
    try {
      const fresh = await api.getSettings();
      setDraft(fresh);
      await persistSettings(fresh);
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const clearThumbnails = async () => {
    try {
      const freed = await api.clearThumbnailCache();
      await refreshStorage();
      notify("info", `Thumbnail cache cleared (${formatBytes(freed)} freed)`);
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const dirty = JSON.stringify(draft) !== JSON.stringify(settings);

  return (
    <div className="page-enter max-w-3xl">
      <div className="mb-5 flex items-center justify-between">
        <div>
          <h1 className="text-xl font-extrabold tracking-tight">Settings</h1>
          <p className="mt-1 text-xs text-dim">Stored as TOML in your Cloudy data directory.</p>
        </div>
        <div className="flex gap-2">
          <Button variant="ghost" onClick={() => void resetDefaults()}>
            <RotateCcw size={15} strokeWidth={2} aria-hidden="true" />
            Defaults
          </Button>
          <Button variant="primary" disabled={!dirty || saving} onClick={() => void save()}>
            <Save size={15} strokeWidth={2} aria-hidden="true" />
            {saving ? "Saving…" : "Save changes"}
          </Button>
        </div>
      </div>

      {/* ----------------------------------------------------- appearance */}
      <section className="mb-4 rounded-card border border-line bg-surface px-4 py-3">
        <SectionHeader title="Appearance" />
        <p className="mt-1 text-xs text-dim">
          Choose the main colors of the app. Changes apply at once and are saved on this computer.
        </p>
        <div className="mt-3 grid grid-cols-2 gap-2.5">
          {THEMES.map((t) => (
            <button
              key={t.id}
              type="button"
              aria-pressed={theme === t.id}
              onClick={() => chooseTheme(t.id)}
              className={`flex items-start gap-3 rounded-lg border px-3 py-2.5 text-left transition-colors ${
                theme === t.id
                  ? "border-primary-line bg-primary/15"
                  : "border-line bg-elevated hover:border-violet-soft"
              }`}
            >
              <span className="flex flex-none gap-1 pt-0.5" aria-hidden="true">
                {t.swatches.map((c) => (
                  <span
                    key={c}
                    className="h-4 w-4 rounded-full border border-white/20"
                    style={{ background: c }}
                  />
                ))}
              </span>
              <span className="min-w-0">
                <span className="block text-sm font-bold text-text">{t.label}</span>
                <span className="block text-[11px] leading-snug text-dim">{t.description}</span>
              </span>
            </button>
          ))}
        </div>
      </section>

      {/* -------------------------------------------------------- general */}
      <section className="mb-4 rounded-card border border-line bg-surface px-4 py-3">
        <SectionHeader title="General" />
        <Toggle
          label="Launch at startup"
          description="Start Cloudy when you sign in to Windows (current user, no admin needed)."
          checked={draft.general.launch_on_startup}
          onChange={(v) => patch((n) => void (n.general.launch_on_startup = v))}
        />
        <Toggle
          label="Start minimised"
          description="Open directly to the tray instead of showing the window."
          checked={draft.general.start_minimized}
          onChange={(v) => patch((n) => void (n.general.start_minimized = v))}
        />
        <Toggle
          label="Close button hides to tray"
          description="The engine keeps running when the window is closed."
          checked={draft.general.minimize_to_tray}
          onChange={(v) => patch((n) => void (n.general.minimize_to_tray = v))}
        />
        <div className="flex items-center justify-between gap-6 py-3">
          <span className="text-[13px] font-semibold">Theme</span>
          <select
            aria-label="Theme"
            value={draft.general.theme}
            onChange={(e) => patch((n) => void (n.general.theme = e.target.value as Settings["general"]["theme"]))}
            className="h-9 rounded-md border border-line bg-elevated px-2.5 text-[13px] outline-none focus:border-violet-soft"
          >
            <option value="dark">Dark (default)</option>
            <option value="light">Light — planned</option>
            <option value="system">Follow system — planned</option>
          </select>
        </div>
      </section>

      {/* --------------------------------------------------- performance */}
      <section className="mb-4 rounded-card border border-line bg-surface px-4 py-3">
        <SectionHeader title="Performance" />
        <Toggle
          label="Pause when a fullscreen app is running"
          description="Detects fullscreen games/video and suspends rendering."
          checked={draft.performance.pause_on_fullscreen}
          onChange={(v) => patch((n) => void (n.performance.pause_on_fullscreen = v))}
        />
        <Toggle
          label="Pause on battery"
          description="Stops animated wallpapers while running on battery power."
          checked={draft.performance.pause_on_battery}
          onChange={(v) => patch((n) => void (n.performance.pause_on_battery = v))}
        />
        <Toggle
          label="Pause when minimised"
          description="Only matters for animated wallpapers."
          checked={draft.performance.pause_when_minimized}
          onChange={(v) => patch((n) => void (n.performance.pause_when_minimized = v))}
        />
        <div className="flex items-center justify-between gap-6 py-3">
          <span className="text-[13px] font-semibold">Video quality</span>
          <select
            aria-label="Video quality"
            value={draft.performance.video_quality}
            onChange={(e) =>
              patch((n) => void (n.performance.video_quality = e.target.value as Settings["performance"]["video_quality"]))
            }
            className="h-9 rounded-md border border-line bg-elevated px-2.5 text-[13px] outline-none focus:border-violet-soft"
          >
            <option value="auto">Auto</option>
            <option value="high">High</option>
            <option value="medium">Medium</option>
            <option value="low">Low</option>
          </select>
        </div>
        <div className="flex items-center justify-between gap-6 py-3">
          <span className="text-[13px] font-semibold">Resource saving</span>
          <select
            aria-label="Resource saving"
            value={draft.performance.resource_saving}
            onChange={(e) =>
              patch((n) =>
                void (n.performance.resource_saving = e.target.value as Settings["performance"]["resource_saving"]),
              )
            }
            className="h-9 rounded-md border border-line bg-elevated px-2.5 text-[13px] outline-none focus:border-violet-soft"
          >
            <option value="off">Off</option>
            <option value="reduced">Reduced frame rate</option>
            <option value="full">Aggressive (planned)</option>
          </select>
        </div>
      </section>

      {/* ------------------------------------------------------ wallpaper */}
      <section className="mb-4 rounded-card border border-line bg-surface px-4 py-3">
        <SectionHeader title="Wallpaper defaults" />
        <div className="flex items-center justify-between gap-6 py-3">
          <span className="text-[13px] font-semibold">Default position</span>
          <select
            aria-label="Default position"
            value={draft.wallpaper.default_position}
            onChange={(e) =>
              patch((n) =>
                void (n.wallpaper.default_position = e.target.value as Settings["wallpaper"]["default_position"]),
              )
            }
            className="h-9 rounded-md border border-line bg-elevated px-2.5 text-[13px] outline-none focus:border-violet-soft"
          >
            <option value="fit">Fit</option>
            <option value="fill">Fill</option>
            <option value="stretch">Stretch</option>
            <option value="center">Center</option>
            <option value="span">Span</option>
          </select>
        </div>
        <div className="flex items-center justify-between gap-6 py-3">
          <span className="text-[13px] font-semibold">Default volume</span>
          <div className="flex items-center gap-3">
            <input
              type="range"
              aria-label="Default volume"
              min={0}
              max={100}
              value={draft.wallpaper.default_volume}
              onChange={(e) => patch((n) => void (n.wallpaper.default_volume = Number(e.target.value)))}
              className="w-44 accent-[#7038e0]"
            />
            <span className="w-8 text-right text-xs text-dim">{draft.wallpaper.default_volume}%</span>
          </div>
        </div>
        <Toggle
          label="Loop videos by default"
          checked={draft.wallpaper.default_loop}
          onChange={(v) => patch((n) => void (n.wallpaper.default_loop = v))}
        />
        <Toggle
          label="Autoplay on apply"
          checked={draft.wallpaper.default_autoplay}
          onChange={(v) => patch((n) => void (n.wallpaper.default_autoplay = v))}
        />
        <div className="flex items-center justify-between gap-6 py-3">
          <div>
            <div className="text-[13px] font-semibold">Video smoothness (FPS)</div>
            <div className="mt-0.5 text-xs text-dim">
              Maximum frames per second drawn on the desktop. Lower is smoother on weak GPUs and saves power; Auto shows every frame of the video.
            </div>
          </div>
          <select
            aria-label="Video smoothness"
            value={String(draft.wallpaper.video_fps)}
            onChange={(e) => patch((n) => void (n.wallpaper.video_fps = Number(e.target.value)))}
            className="h-9 flex-none rounded-md border border-line bg-elevated px-2.5 text-[13px] outline-none focus:border-violet-soft"
          >
            <option value="0">Auto (every frame)</option>
            <option value="60">60 FPS — Ultra smooth</option>
            <option value="48">48 FPS — Very smooth</option>
            <option value="30">30 FPS — Smooth</option>
            <option value="24">24 FPS — Cinematic</option>
            <option value="15">15 FPS — Power saver</option>
          </select>
        </div>
        <div className="flex items-center justify-between gap-6 py-3">
          <span className="text-[13px] font-semibold">Video playback speed</span>
          <select
            aria-label="Video playback speed"
            value={String(draft.wallpaper.video_playback_rate)}
            onChange={(e) =>
              patch((n) => void (n.wallpaper.video_playback_rate = Number(e.target.value)))
            }
            className="h-9 rounded-md border border-line bg-elevated px-2.5 text-[13px] outline-none focus:border-violet-soft"
          >
            <option value="0.25">0.25×</option>
            <option value="0.5">0.5×</option>
            <option value="0.75">0.75×</option>
            <option value="1">1× (normal)</option>
            <option value="1.25">1.25×</option>
            <option value="1.5">1.5×</option>
            <option value="2">2×</option>
            <option value="3">3×</option>
            <option value="4">4×</option>
          </select>
        </div>
      </section>

      {/* -------------------------------------------------------- storage */}
      <section className="rounded-card border border-line bg-surface px-4 py-3">
        <SectionHeader title="Storage" />
        <div className="space-y-2 py-2 text-xs">
          <Row label="Data directory" value={storage?.data_dir ?? "…"} />
          <Row label="Library file" value={storage ? formatBytes(storage.library_bytes) : "…"} />
          <Row
            label="Thumbnail cache"
            value={
              storage ? `${formatBytes(storage.thumbnail_bytes)} · ${storage.thumbnail_count} files` : "…"
            }
          />
        </div>
        <div className="flex gap-2 pb-2">
          <Button size="sm" onClick={() => void clearThumbnails()}>
            <HardDrive size={14} strokeWidth={2} aria-hidden="true" />
            Clear thumbnail cache
          </Button>
        </div>
      </section>

      {dirty && (
        <p className="mt-4 text-xs text-cyan-soft">You have unsaved changes.</p>
      )}
    </div>
  );
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start justify-between gap-4">
      <span className="text-dim">{label}</span>
      <span className="min-w-0 truncate font-medium" title={value}>
        {value}
      </span>
    </div>
  );
}

function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}
