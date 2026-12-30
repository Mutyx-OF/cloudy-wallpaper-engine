/**
 * Monitor Settings — per-monitor wallpaper assignment and clearing.
 * Monitor data comes from the Windows display APIs via `list_monitors`.
 */
import { useEffect, useState } from "react";
import { LayoutGrid, Monitor, RefreshCw, Trash2 } from "lucide-react";
import { Button, Chip, EmptyState, Skeleton } from "../components/ui";
import { useAppStore } from "../state/AppStore";
import type { MonitorDto } from "../lib/types";
import * as api from "../lib/tauri";

export function MonitorsPage() {
  const { wallpapers, applyWallpaper, notify, refreshDashboard } = useAppStore();
  const [monitors, setMonitors] = useState<MonitorDto[]>([]);
  const [loading, setLoading] = useState(true);
  const [busyId, setBusyId] = useState<string | null>(null);

  const load = async () => {
    setLoading(true);
    try {
      setMonitors(await api.listMonitors());
    } catch (err) {
      notify("error", (err as Error).message);
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const assign = async (monitorId: string, wallpaperId: string) => {
    setBusyId(monitorId);
    try {
      await applyWallpaper(wallpaperId, monitorId);
      setMonitors((prev) =>
        prev.map((m) =>
          m.id === monitorId
            ? {
                ...m,
                wallpaper_id: wallpaperId,
                wallpaper_title: wallpapers.find((w) => w.id === wallpaperId)?.title ?? wallpaperId,
              }
            : m,
        ),
      );
    } finally {
      setBusyId(null);
    }
  };

  const clearAll = async () => {
    if (!window.confirm("Reset all monitors to the default Windows wallpaper?")) return;
    try {
      await api.clearWallpapers();
      setMonitors((prev) => prev.map((m) => ({ ...m, wallpaper_id: null, wallpaper_title: null })));
      await refreshDashboard();
      notify("info", "All monitors reset to the default wallpaper");
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  return (
    <div className="page-enter">
      <div className="mb-4 flex items-center justify-between">
        <div>
          <h1 className="text-xl font-extrabold tracking-tight">Monitor Settings</h1>
          <p className="mt-1 text-xs text-dim">
            Assign a different wallpaper to each connected display.
          </p>
        </div>
        <div className="flex gap-2">
          <Button onClick={() => void load()} disabled={loading}>
            <RefreshCw size={15} strokeWidth={2} className={loading ? "animate-spin" : ""} aria-hidden="true" />
            Refresh
          </Button>
          <Button variant="danger" onClick={() => void clearAll()}>
            <Trash2 size={15} strokeWidth={2} aria-hidden="true" />
            Reset all to default
          </Button>
        </div>
      </div>

      {loading ? (
        <div className="grid grid-cols-2 gap-4">
          {Array.from({ length: 2 }).map((_, i) => (
            <Skeleton key={i} className="h-48 w-full" />
          ))}
        </div>
      ) : monitors.length === 0 ? (
        <EmptyState
          icon={<Monitor size={22} strokeWidth={1.6} />}
          title="No monitors detected"
          description="Windows did not report any active displays. Reconnect a monitor and press Refresh."
          action={<Button onClick={() => void load()}>Retry</Button>}
        />
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(340px,1fr))] gap-4">
          {monitors.map((m) => (
            <section key={m.id} className="rounded-card border border-line bg-surface p-4">
              <header className="mb-3 flex items-start justify-between gap-2">
                <div>
                  <h2 className="flex items-center gap-2 text-sm font-bold">
                    <LayoutGrid size={15} strokeWidth={2} className="text-cyan-soft" aria-hidden="true" />
                    {m.name}
                  </h2>
                  <p className="mt-1 text-[11px] text-dim">
                    {m.width}×{m.height} · position {m.x},{m.y} · {m.id}
                  </p>
                </div>
                {m.primary && <Chip tone="violet">Primary</Chip>}
              </header>

              {/* Current assignment */}
              <div className="mb-3 rounded-md border border-line-soft bg-elevated px-3 py-2.5">
                <div className="text-[11px] font-semibold uppercase tracking-wide text-dim">Current wallpaper</div>
                <div className="mt-1 truncate text-[13px] font-bold">
                  {m.wallpaper_title ?? "Windows default"}
                </div>
              </div>

              {/* Assign */}
              <label className="block text-xs font-semibold text-dim">
                Assign wallpaper
                <select
                  aria-label={`Assign wallpaper to ${m.name}`}
                  value={m.wallpaper_id ?? ""}
                  disabled={busyId === m.id || wallpapers.length === 0}
                  onChange={(e) => {
                    const id = e.target.value;
                    if (id) void assign(m.id, id);
                  }}
                  className="mt-1.5 h-9 w-full rounded-md border border-line bg-elevated px-2.5 text-[13px] text-text outline-none focus:border-violet-soft"
                >
                  <option value="">{wallpapers.length === 0 ? "Import wallpapers first" : "Windows default"}</option>
                  {wallpapers.map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.title} ({w.kind})
                    </option>
                  ))}
                </select>
              </label>

              {busyId === m.id && (
                <p className="mt-2 text-[11px] text-cyan-soft">Applying…</p>
              )}
            </section>
          ))}
        </div>
      )}

      <p className="mt-6 rounded-card border border-line-soft bg-elevated px-4 py-3 text-xs leading-relaxed text-dim">
        Per-monitor wallpapers use the Windows <code>IDesktopWallpaper</code> API. Video wallpapers will
        render on this page once the animated playback backend lands (planned).
      </p>
    </div>
  );
}
