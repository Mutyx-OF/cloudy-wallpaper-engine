/**
 * Playlists — create/rename/delete playlists, manage their wallpaper
 * sequence, and edit interval/shuffle/repeat. The rotation engine itself
 * runs in Rust; this page only manages playlist data.
 */
import { useState } from "react";
import { Clock, ListVideo, Plus, Shuffle, Trash2 } from "lucide-react";
import { Button, Chip, EmptyState, Input, Modal, Select } from "../components/ui";
import { useAppStore } from "../state/AppStore";
import type { Playlist, RepeatMode } from "../lib/types";
import * as api from "../lib/tauri";

export function PlaylistsPage() {
  const {
    playlists,
    wallpapers,
    refreshPlaylists,
    notify,
    applyWallpaper,
    rotation,
    startRotation,
    stopRotation,
    rotationNext,
  } = useAppStore();
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [newName, setNewName] = useState("");
  const [creating, setCreating] = useState(false);
  const [busy, setBusy] = useState(false);

  const selected = playlists.find((p) => p.id === selectedId) ?? playlists[0] ?? null;
  const available = wallpapers.filter((w) => !selected?.wallpapers.includes(w.id));

  const create = async () => {
    const name = newName.trim();
    if (!name) return;
    setBusy(true);
    try {
      const playlist = await api.createPlaylist(name);
      setSelectedId(playlist.id);
      setNewName("");
      setCreating(false);
      await refreshPlaylists();
      notify("success", `Playlist "${name}" created`);
    } catch (err) {
      notify("error", (err as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const rename = async (id: string, name: string) => {
    try {
      await api.renamePlaylist(id, name);
      await refreshPlaylists();
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const remove = async (playlist: Playlist) => {
    if (!window.confirm(`Delete playlist "${playlist.name}"?`)) return;
    try {
      await api.deletePlaylist(playlist.id);
      if (selectedId === playlist.id) setSelectedId(null);
      await refreshPlaylists();
      notify("info", "Playlist deleted");
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const update = async (id: string, patch: Parameters<typeof api.updatePlaylist>[1]) => {
    setBusy(true);
    try {
      await api.updatePlaylist(id, patch);
      await refreshPlaylists();
    } catch (err) {
      notify("error", (err as Error).message);
    } finally {
      setBusy(false);
    }
  };

  const addWallpaper = async (wallpaperId: string) => {
    if (!selected) return;
    try {
      await api.playlistAddWallpaper(selected.id, wallpaperId);
      await refreshPlaylists();
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const removeWallpaper = async (wallpaperId: string) => {
    if (!selected) return;
    try {
      await api.playlistRemoveWallpaper(selected.id, wallpaperId);
      await refreshPlaylists();
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const move = async (from: number, to: number) => {
    if (!selected || to < 0 || to >= selected.wallpapers.length) return;
    try {
      await api.playlistReorder(selected.id, from, to);
      await refreshPlaylists();
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  const titleOf = (id: string) => wallpapers.find((w) => w.id === id)?.title ?? id;

  return (
    <div className="page-enter">
      <div className="mb-4 flex items-center justify-between">
        <div>
          <h1 className="text-xl font-extrabold tracking-tight">Playlists</h1>
          <p className="mt-1 text-xs text-dim">
            Rotate wallpapers automatically on an interval, per monitor.
          </p>
        </div>
        <Button variant="primary" onClick={() => setCreating(true)}>
          <Plus size={16} strokeWidth={2} aria-hidden="true" />
          New playlist
        </Button>
      </div>

      {playlists.length === 0 ? (
        <EmptyState
          icon={<ListVideo size={22} strokeWidth={1.6} />}
          title="No playlists yet"
          description="A playlist cycles through its wallpapers on a timer, with optional shuffle and repeat. Create one to get started."
          action={
            <Button variant="primary" onClick={() => setCreating(true)}>
              <Plus size={16} strokeWidth={2} aria-hidden="true" />
              Create playlist
            </Button>
          }
        />
      ) : (
        <div className="grid grid-cols-[260px_1fr] gap-4">
          {/* Playlist list */}
          <div className="rounded-card border border-line bg-surface p-2">
            {playlists.map((p) => (
              <button
                key={p.id}
                type="button"
                onClick={() => setSelectedId(p.id)}
                className={`mb-1 flex w-full items-center justify-between gap-2 rounded-md border px-3 py-2.5 text-left transition-colors ${
                  selected?.id === p.id
                    ? "border-primary-dim bg-primary/15"
                    : "border-transparent hover:bg-white/5"
                }`}
              >
                <span className="min-w-0">
                  <span className="block truncate text-[13px] font-bold">{p.name}</span>
                  <span className="text-[11px] text-dim">
                    {p.wallpapers.length} wallpaper(s) · every {formatInterval(p.interval_secs)}
                  </span>
                </span>
                <Trash2
                  size={14}
                  strokeWidth={2}
                  className="flex-none text-dim hover:text-danger"
                  aria-hidden="true"
                />
              </button>
            ))}
          </div>

          {/* Detail */}
          {selected && (
            <div className="rounded-card border border-line bg-surface p-4">
              <div className="mb-4 flex items-center gap-2.5">
                <Input
                  aria-label="Playlist name"
                  value={selected.name}
                  onChange={(e) => rename(selected.id, e.target.value)}
                  className="w-56 font-bold"
                />
                <Chip tone="violet">{selected.wallpapers.length} items</Chip>
                <Button variant="danger" size="sm" className="ml-auto" onClick={() => void remove(selected)}>
                  <Trash2 size={14} strokeWidth={2} aria-hidden="true" />
                  Delete
                </Button>
              </div>

              {/* Rotation settings */}
              <div className="mb-4 grid grid-cols-3 gap-3 rounded-md border border-line-soft bg-elevated p-3">
                <label className="flex flex-col gap-1.5 text-xs font-semibold text-dim">
                  <span className="inline-flex items-center gap-1.5">
                    <Clock size={12} strokeWidth={2} aria-hidden="true" /> Interval
                  </span>
                  <Select
                    aria-label="Rotation interval"
                    value={selected.interval_secs}
                    disabled={busy}
                    onChange={(e) => void update(selected.id, { interval_secs: Number(e.target.value) })}
                  >
                    {[10, 30, 60, 300, 900, 1800, 3600].map((s) => (
                      <option key={s} value={s}>
                        {formatInterval(s)}
                      </option>
                    ))}
                  </Select>
                </label>

                <label className="flex flex-col gap-1.5 text-xs font-semibold text-dim">
                  <span className="inline-flex items-center gap-1.5">
                    <Shuffle size={12} strokeWidth={2} aria-hidden="true" /> Shuffle
                  </span>
                  <Select
                    aria-label="Shuffle"
                    value={selected.shuffle ? "on" : "off"}
                    disabled={busy}
                    onChange={(e) => void update(selected.id, { shuffle: e.target.value === "on" })}
                  >
                    <option value="off">Off</option>
                    <option value="on">On</option>
                  </Select>
                </label>

                <label className="flex flex-col gap-1.5 text-xs font-semibold text-dim">
                  Repeat
                  <Select
                    aria-label="Repeat mode"
                    value={selected.repeat}
                    disabled={busy}
                    onChange={(e) => void update(selected.id, { repeat: e.target.value as RepeatMode })}
                  >
                    <option value="off">Off</option>
                    <option value="all">Repeat all</option>
                    <option value="one">Repeat one</option>
                  </Select>
                </label>
              </div>

              {/* Live rotation control */}
              <div className="mb-4 flex items-center gap-3 rounded-md border border-primary-dim bg-primary/10 px-3 py-2.5">
                <div className="min-w-0 flex-1">
                  <div className="text-[11px] font-semibold uppercase tracking-wide text-violet-soft">
                    {rotation?.active && rotation.playlist_id === selected.id
                      ? "Rotating now"
                      : rotation?.active
                        ? `Rotating "${rotation.playlist_name ?? "…"}"`
                        : "Rotation paused"}
                  </div>
                  <div className="mt-0.5 truncate text-xs text-faint">
                    {rotation?.active && rotation.playlist_id === selected.id ? (
                      <>
                        {rotation.current_title ?? "…"} · next in {formatInterval(
                          Math.max(rotation.next_in_secs, 1),
                        )}
                      </>
                    ) : (
                      "Start to cycle this playlist automatically on the interval above."
                    )}
                  </div>
                </div>
                {rotation?.active && rotation.playlist_id === selected.id ? (
                  <>
                    <Button size="sm" variant="outline" onClick={() => void rotationNext()}>
                      Skip
                    </Button>
                    <Button size="sm" variant="danger" onClick={() => void stopRotation()}>
                      Stop
                    </Button>
                  </>
                ) : (
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={selected.wallpapers.length === 0}
                    onClick={() => void startRotation(selected.id)}
                  >
                    Start rotation
                  </Button>
                )}
              </div>

              {/* Sequence */}
              <h2 className="mb-2 text-sm font-bold">Sequence</h2>
              {selected.wallpapers.length === 0 ? (
                <p className="text-xs text-dim">Add wallpapers from the list on the right.</p>
              ) : (
                <ol className="mb-4 space-y-1.5">
                  {selected.wallpapers.map((wid, index) => (
                    <li
                      key={`${wid}-${index}`}
                      className="flex items-center gap-2 rounded-md border border-line-soft bg-elevated px-3 py-2"
                    >
                      <span className="w-5 text-[11px] text-dim">{index + 1}</span>
                      <span className="min-w-0 flex-1 truncate text-[13px] font-semibold">{titleOf(wid)}</span>
                      <button
                        type="button"
                        aria-label="Move up"
                        disabled={index === 0}
                        onClick={() => void move(index, index - 1)}
                        className="rounded border border-line px-1.5 text-xs hover:border-violet-soft disabled:opacity-40"
                      >
                        ↑
                      </button>
                      <button
                        type="button"
                        aria-label="Move down"
                        disabled={index === selected.wallpapers.length - 1}
                        onClick={() => void move(index, index + 1)}
                        className="rounded border border-line px-1.5 text-xs hover:border-violet-soft disabled:opacity-40"
                      >
                        ↓
                      </button>
                      <Button variant="ghost" size="sm" onClick={() => void removeWallpaper(wid)}>
                        Remove
                      </Button>
                    </li>
                  ))}
                </ol>
              )}

              {/* Add wallpapers */}
              <h3 className="mb-2 text-xs font-bold uppercase tracking-wide text-dim">Add wallpaper</h3>
              <div className="flex max-h-44 flex-wrap gap-2 overflow-y-auto pr-1">
                {available.length === 0 && <p className="text-xs text-dim">All library wallpapers are in this playlist.</p>}
                {available.map((w) => (
                  <button
                    key={w.id}
                    type="button"
                    onClick={() => void addWallpaper(w.id)}
                    className="rounded-md border border-line bg-elevated px-2.5 py-1.5 text-xs font-semibold hover:border-violet-soft"
                  >
                    + {w.title}
                  </button>
                ))}
              </div>

              <div className="mt-4 flex gap-2">
                <Button
                  variant="secondary"
                  disabled={selected.wallpapers.length === 0}
                  onClick={() => {
                    const first = selected.wallpapers[0];
                    if (first) void applyWallpaper(first);
                  }}
                >
                  Apply first wallpaper
                </Button>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Create dialog */}
      <Modal open={creating} onClose={() => setCreating(false)} title="New playlist">
        <label className="block text-xs font-semibold text-dim">
          Playlist name
          <Input
            autoFocus
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && void create()}
            placeholder="Weekend vibes"
            className="mt-1.5 w-full"
          />
        </label>
        <div className="mt-4 flex justify-end gap-2">
          <Button onClick={() => setCreating(false)}>Cancel</Button>
          <Button variant="primary" disabled={busy || !newName.trim()} onClick={() => void create()}>
            Create
          </Button>
        </div>
      </Modal>
    </div>
  );
}

function formatInterval(secs: number): string {
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${secs / 60}m`;
  return `${secs / 3600}h`;
}
