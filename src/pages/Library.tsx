/**
 * My Wallpapers — the full library grid with search, kind/favourite filters
 * and sorting. Query state lives here; data comes from the store.
 */
import { useMemo, useState } from "react";
import { Image, Upload } from "lucide-react";
import { WallpaperCard } from "../components/WallpaperCard";
import { Button, Chip, EmptyState, Input, Select, Skeleton } from "../components/ui";
import { useAppStore } from "../state/AppStore";
import type { SortKey, WallpaperKind } from "../lib/types";
import * as api from "../lib/tauri";

export function LibraryPage() {
  const {
    wallpapers,
    wallpapersLoading,
    search,
    setSearch,
    importFromPicker,
    notify,
    refreshWallpapers,
    refreshDashboard,
  } = useAppStore();
  const [kind, setKind] = useState<WallpaperKind | "all">("all");
  const [favoritesOnly, setFavoritesOnly] = useState(false);
  const [sort, setSort] = useState<SortKey>("date_added_desc");

  const filtered = useMemo(() => {
    const needle = search.trim().toLowerCase();
    let list = wallpapers.filter((w) => {
      if (kind !== "all" && w.kind !== kind) return false;
      if (favoritesOnly && !w.favorite) return false;
      if (needle && !w.title.toLowerCase().includes(needle) && !w.category.toLowerCase().includes(needle)) {
        return false;
      }
      return true;
    });

    const byName = (a: typeof list[number], b: typeof list[number]) => a.title.localeCompare(b.title);
    switch (sort) {
      case "date_added_asc":
        list = [...list].sort((a, b) => a.added_at.localeCompare(b.added_at));
        break;
      case "name_asc":
        list = [...list].sort(byName);
        break;
      case "name_desc":
        list = [...list].sort((a, b) => byName(b, a));
        break;
      case "type_asc":
        list = [...list].sort((a, b) => a.kind.localeCompare(b.kind) || byName(a, b));
        break;
      default:
        list = [...list].sort((a, b) => b.added_at.localeCompare(a.added_at));
    }
    return list;
  }, [wallpapers, kind, favoritesOnly, search, sort]);

  const prune = async () => {
    try {
      const removed = await api.pruneMissing();
      notify("info", removed > 0 ? `Removed ${removed} missing entries` : "No missing files found");
      await refreshWallpapers();
      await refreshDashboard();
    } catch (err) {
      notify("error", (err as Error).message);
    }
  };

  return (
    <div className="page-enter">
      <div className="mb-4 flex flex-wrap items-center gap-2.5">
        <Input
          aria-label="Filter wallpapers"
          placeholder="Filter by title or category…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          className="w-64"
        />

        <div className="flex gap-1.5">
          {(["all", "static", "video", "animated"] as const).map((k) => (
            <button
              key={k}
              type="button"
              onClick={() => setKind(k)}
              className={`h-8 rounded-md border px-3 text-xs font-semibold transition-colors ${
                kind === k
                  ? "border-primary-dim bg-primary/15 text-violet-soft"
                  : "border-line bg-elevated text-faint hover:border-violet-soft"
              }`}
            >
              {k}
            </button>
          ))}
        </div>

        <Button
          variant={favoritesOnly ? "secondary" : "ghost"}
          size="sm"
          onClick={() => setFavoritesOnly((v) => !v)}
          aria-pressed={favoritesOnly}
        >
          Favourites only
        </Button>

        <Select
          aria-label="Sort wallpapers"
          value={sort}
          onChange={(e) => setSort(e.target.value as SortKey)}
          className="ml-auto"
        >
          <option value="date_added_desc">Newest first</option>
          <option value="date_added_asc">Oldest first</option>
          <option value="name_asc">Name A→Z</option>
          <option value="name_desc">Name Z→A</option>
          <option value="type_asc">By type</option>
        </Select>
      </div>

      <div className="mb-4 flex items-center gap-3 text-xs text-dim">
        <span>
          {filtered.length} of {wallpapers.length} wallpapers
        </span>
        <button type="button" className="font-semibold text-cyan-soft hover:text-cyan" onClick={() => void prune()}>
          Check for missing files
        </button>
      </div>

      {wallpapersLoading ? (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-4">
          {Array.from({ length: 8 }).map((_, i) => (
            <Skeleton key={i} className="aspect-[1.6] w-full" />
          ))}
        </div>
      ) : filtered.length === 0 ? (
        wallpapers.length === 0 ? (
          <EmptyState
            icon={<Image size={22} strokeWidth={1.6} />}
            title="Your library is empty"
            description="Import image, video or animated wallpaper files to get started. You can also drag and drop files onto this window."
            action={
              <Button variant="primary" onClick={() => void importFromPicker()}>
                <Upload size={16} strokeWidth={2} aria-hidden="true" />
                Import wallpapers
              </Button>
            }
          />
        ) : (
          <EmptyState
            icon={<Image size={22} strokeWidth={1.6} />}
            title="No matches"
            description="Nothing matches the current filters. Try a different search term or clear the filters."
            action={
              <Button
                onClick={() => {
                  setKind("all");
                  setFavoritesOnly(false);
                  setSearch("");
                }}
              >
                Clear filters
              </Button>
            }
          />
        )
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(210px,1fr))] gap-4">
          {filtered.map((w) => (
            <WallpaperCard key={w.id} wallpaper={w} />
          ))}
        </div>
      )}

      {filtered.length > 0 && (
        <div className="mt-5 flex gap-2">
          <Chip tone="violet">static</Chip>
          <Chip tone="cyan">video</Chip>
          <Chip tone="cyan">animated</Chip>
        </div>
      )}
    </div>
  );
}
