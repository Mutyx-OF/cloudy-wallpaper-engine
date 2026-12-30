/**
 * Discover — the online live-wallpaper catalog from livewallpapers4free.com.
 *
 * The Rust backend fetches and parses every listing page (cached for 6
 * hours). This page filters/searches that catalog locally. "Download" opens
 * a popup that lists the download qualities the site offers for that
 * wallpaper (Full HD, 2K QHD, 4K UHD, ...). Picking one asks Rust to stream
 * the MP4 into `Videos\Cloudy Wallpapers`, import it into the library, and
 * then the card button turns into "Apply".
 */
import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { Compass, Download, Film, Globe, Loader2, MonitorPlay, RefreshCw, X } from "lucide-react";
import { Button, Chip, EmptyState, Input, Select, Skeleton, Tooltip } from "../components/ui";
import { useAppStore } from "../state/AppStore";
import * as api from "../lib/tauri";
import type { DiscoverCatalog, DiscoverDownloadOption, DiscoverItem } from "../lib/types";

type SortKey = "site" | "name_asc" | "name_desc";

interface DownloadState {
  downloaded: number;
  total: number;
}

interface PickerState {
  item: DiscoverItem;
  options: DiscoverDownloadOption[] | null;
  loading: boolean;
  error: string | null;
}

export function DiscoverPage() {
  const { applyWallpaper, notify, refreshWallpapers, refreshDashboard, search, setSearch } =
    useAppStore();
  const [catalog, setCatalog] = useState<DiscoverCatalog | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [category, setCategory] = useState<string>("all");
  const [sort, setSort] = useState<SortKey>("site");
  const [downloads, setDownloads] = useState<Record<string, DownloadState>>({});
  const [installed, setInstalled] = useState<Record<string, string>>({});
  const [brokenThumbs, setBrokenThumbs] = useState<Record<string, boolean>>({});
  const [applying, setApplying] = useState<string | null>(null);
  const [picker, setPicker] = useState<PickerState | null>(null);
  const [limit, setLimit] = useState(60);
  const deferredSearch = useDeferredValue(search);
  const [remote, setRemote] = useState<{ query: string; items: DiscoverItem[] } | null>(null);
  const [searching, setSearching] = useState(false);
  const searchCache = useRef<Map<string, DiscoverItem[]>>(new Map());
  const mounted = useRef(true);
  // Maps a download URL to the catalog card (page URL) that started it.
  const downloadOwner = useRef<Record<string, string>>({});
  const pickerRequest = useRef(0);

  const load = useCallback(
    async (refresh: boolean, silent = false) => {
      if (refresh) setRefreshing(true);
      else if (!silent) setLoading(true);
      if (!silent) setError(null);
      try {
        const data = await api.discoverCatalog(refresh);
        if (!mounted.current) return;
        setCatalog(data);
      } catch (err) {
        if (!mounted.current) return;
        if (!silent) setError((err as Error).message);
      } finally {
        if (!mounted.current) return;
        setLoading(false);
        setRefreshing(false);
      }
    },
    [],
  );

  useEffect(() => {
    mounted.current = true;
    void load(false);
    let unlisten: (() => void) | undefined;
    let unlistenUpdated: (() => void) | undefined;
    let unlistenLibrary: (() => void) | undefined;
    void api
      .onLibraryChanged(() => {
        if (mounted.current) void load(false, true);
      })
      .then((fn) => {
        unlistenLibrary = fn;
      })
      .catch(() => undefined);
    void api
      .onDiscoverDownloadProgress((progress) => {
        if (!mounted.current) return;
        const owner = downloadOwner.current[progress.url] ?? progress.url;
        setDownloads((prev) => ({
          ...prev,
          [owner]: { downloaded: progress.downloaded, total: progress.total },
        }));
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => undefined);
    void api
      .onDiscoverCatalogUpdated(() => {
        if (mounted.current) void load(false, true);
      })
      .then((fn) => {
        unlistenUpdated = fn;
      })
      .catch(() => undefined);
    return () => {
      mounted.current = false;
      unlisten?.();
      unlistenUpdated?.();
      unlistenLibrary?.();
    };
  }, [load]);

  // Search the site (titles, text and tags) once the typed text settles.
  const trimmedSearch = deferredSearch.trim();
  useEffect(() => {
    if (trimmedSearch.length < 2) {
      setRemote(null);
      setSearching(false);
      return;
    }
    const cached = searchCache.current.get(trimmedSearch.toLowerCase());
    if (cached) {
      setRemote({ query: trimmedSearch, items: cached });
      setSearching(false);
      return;
    }
    let cancelled = false;
    setSearching(true);
    const timer = window.setTimeout(() => {
      api
        .discoverSearch(trimmedSearch)
        .then((items) => {
          searchCache.current.set(trimmedSearch.toLowerCase(), items);
          if (cancelled || !mounted.current) return;
          setRemote({ query: trimmedSearch, items });
        })
        .catch(() => {
          // Keep the local title matches when the site search fails.
          if (!cancelled && mounted.current) setRemote(null);
        })
        .finally(() => {
          if (!cancelled && mounted.current) setSearching(false);
        });
    }, 350);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [trimmedSearch]);

  // Close the download popup with Escape.
  useEffect(() => {
    if (!picker) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setPicker(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [picker]);

  const items = catalog?.items ?? [];

  const categories = useMemo(() => {
    const map = new Map<string, { label: string; count: number }>();
    for (const item of items) {
      const entry = map.get(item.category) ?? { label: item.category_label, count: 0 };
      entry.count += 1;
      map.set(item.category, entry);
    }
    return [...map.entries()]
      .map(([slug, info]) => ({ slug, ...info }))
      .sort((a, b) => b.count - a.count);
  }, [items]);

  const needle = trimmedSearch.toLowerCase();
  // Site search results (titles, text and tags) win over local title matches.
  const useRemote = needle.length > 0 && remote?.query === trimmedSearch;
  const remoteQuery = remote?.query ?? "";
  const remoteItems = remote?.items;

  const filtered = useMemo(() => {
    const source = useRemote && remoteItems ? remoteItems : items;
    let list = source.filter((item) => {
      if (category !== "all" && item.category !== category) return false;
      if (needle && !useRemote) {
        const haystack = `${item.title} ${item.category_label} ${item.resolutions}`.toLowerCase();
        if (!haystack.includes(needle)) return false;
      }
      return true;
    });
    switch (sort) {
      case "name_asc":
        list = [...list].sort((a, b) => a.title.localeCompare(b.title));
        break;
      case "name_desc":
        list = [...list].sort((a, b) => b.title.localeCompare(a.title));
        break;
      default:
        break; // site order: newest first
    }
    return list;
  }, [items, category, sort, needle, useRemote, remoteItems, remoteQuery]);

  // Render only the first cards (60 at a time) so big catalogs and search
  // stay fast; "Show more" adds the next batch.
  useEffect(() => {
    setLimit(60);
  }, [deferredSearch, category, sort, remote]);

  const localIdFor = (item: DiscoverItem): string | null =>
    installed[item.page_url] ?? item.local_id ?? null;

  const loadOptions = useCallback(async (item: DiscoverItem) => {
    const request = ++pickerRequest.current;
    setPicker({ item, options: null, loading: true, error: null });
    try {
      const options = await api.discoverDownloadOptions(item.page_url);
      if (!mounted.current || pickerRequest.current !== request) return;
      setPicker({ item, options, loading: false, error: null });
    } catch (err) {
      if (!mounted.current || pickerRequest.current !== request) return;
      setPicker({ item, options: null, loading: false, error: (err as Error).message });
    }
  }, []);

  const download = async (item: DiscoverItem, option: DiscoverDownloadOption) => {
    if (downloads[item.page_url]) return;
    downloadOwner.current[option.url] = item.page_url;
    setPicker(null);
    setDownloads((prev) => ({ ...prev, [item.page_url]: { downloaded: 0, total: 0 } }));
    try {
      const entry = await api.discoverDownload(option.url, item.title, option.name);
      if (!mounted.current) return;
      setInstalled((prev) => ({ ...prev, [item.page_url]: entry.id }));
      notify(
        "success",
        `Downloaded "${item.title}" (${option.name}) and added it to your library`,
      );
      await Promise.all([refreshWallpapers(), refreshDashboard()]);
    } catch (err) {
      notify(
        "error",
        `Could not download "${item.title}" (${option.name}): ${(err as Error).message}`,
      );
    } finally {
      delete downloadOwner.current[option.url];
      if (mounted.current) {
        setDownloads((prev) => {
          const next = { ...prev };
          delete next[item.page_url];
          return next;
        });
      }
    }
  };

  const apply = async (item: DiscoverItem) => {
    const id = localIdFor(item);
    if (!id) return;
    setApplying(item.page_url);
    try {
      await applyWallpaper(id);
    } finally {
      if (mounted.current) setApplying(null);
    }
  };

  return (
    <div className="page-enter">
      <div className="mb-4 flex items-start justify-between gap-4">
        <div>
          <h1 className="text-xl font-extrabold tracking-tight">Discover</h1>
          <p className="mt-1 max-w-2xl text-xs text-dim">
            Live wallpapers from livewallpapers4free.com. Download saves the MP4 into{" "}
            <span className="text-faint">Videos\Cloudy Wallpapers</span> and adds it to your library.
          </p>
        </div>
        <div className="flex flex-none items-center gap-2">
          <Chip tone="cyan">
            <Globe size={11} strokeWidth={2} aria-hidden="true" />
            livewallpapers4free.com
          </Chip>
          <Tooltip label="Fetch the catalog again">
            <Button
              variant="ghost"
              size="sm"
              disabled={loading || refreshing}
              onClick={() => void load(true)}
            >
              <RefreshCw
                size={14}
                strokeWidth={2}
                className={refreshing ? "animate-spin" : ""}
                aria-hidden="true"
              />
              Refresh
            </Button>
          </Tooltip>
        </div>
      </div>

      {error && !catalog ? (
        <EmptyState
          icon={<Globe size={22} strokeWidth={1.6} />}
          title="Could not load the online catalog"
          description={error}
          action={
            <Button variant="primary" onClick={() => void load(true)}>
              <RefreshCw size={15} strokeWidth={2} aria-hidden="true" />
              Try again
            </Button>
          }
        />
      ) : (
        <>
          {/* Controls */}
          <div className="mb-3 flex flex-wrap items-center gap-2.5">
            <div className="relative">
              <Input
                aria-label="Search wallpapers"
                placeholder="Search titles, categories, resolutions…"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                className="w-64 pr-8"
              />
              {search && (
                <button
                  type="button"
                  aria-label="Clear search"
                  onClick={() => setSearch("")}
                  className="absolute right-2 top-1/2 flex h-5 w-5 -translate-y-1/2 items-center justify-center rounded text-dim hover:bg-white/10 hover:text-text"
                >
                  <X size={12} strokeWidth={2} />
                </button>
              )}
            </div>
            <Select
              aria-label="Sort results"
              value={sort}
              onChange={(e) => setSort(e.target.value as SortKey)}
              className="ml-auto"
            >
              <option value="site">Newest on livewallpapers4free</option>
              <option value="name_asc">Name A→Z</option>
              <option value="name_desc">Name Z→A</option>
            </Select>
          </div>

          {/* Category chips */}
          {categories.length > 0 && (
            <div className="mb-4 flex flex-wrap gap-1.5">
              <button
                type="button"
                onClick={() => setCategory("all")}
                className={`h-8 rounded-md border px-3 text-xs font-semibold transition-colors ${
                  category === "all"
                    ? "border-primary-dim bg-primary/15 text-violet-soft"
                    : "border-line bg-elevated text-faint hover:border-violet-soft"
                }`}
              >
                All {items.length > 0 && <span className="ml-1 opacity-60">{items.length}</span>}
              </button>
              {categories.map((c) => (
                <button
                  key={c.slug}
                  type="button"
                  onClick={() => setCategory(c.slug)}
                  className={`h-8 rounded-md border px-3 text-xs font-semibold capitalize transition-colors ${
                    category === c.slug
                      ? "border-primary-dim bg-primary/15 text-violet-soft"
                      : "border-line bg-elevated text-faint hover:border-violet-soft"
                  }`}
                >
                  {c.label}
                  <span className="ml-1 opacity-60">{c.count}</span>
                </button>
              ))}
            </div>
          )}

          <div className="mb-4 flex items-center gap-3 text-xs text-dim">
            <span>
              {loading
                ? "Loading wallpapers from livewallpapers4free.com…"
                : useRemote
                  ? `${filtered.length} search result${filtered.length === 1 ? "" : "s"} from livewallpapers4free.com`
                  : `${filtered.length} of ${items.length} live wallpapers`}
            </span>
            {searching && trimmedSearch.length >= 2 && (
              <span className="inline-flex items-center gap-1.5 text-cyan-soft">
                <Loader2 size={11} strokeWidth={2} className="animate-spin" aria-hidden="true" />
                Searching livewallpapers4free.com…
              </span>
            )}
            {!loading && catalog?.refreshing && (
              <span className="inline-flex items-center gap-1.5 text-cyan-soft">
                <RefreshCw size={11} strokeWidth={2} className="animate-spin" aria-hidden="true" />
                Updating catalog…
              </span>
            )}
            {Object.keys(downloads).length > 0 && (
              <span className="inline-flex items-center gap-1.5 text-cyan-soft">
                <Loader2 size={11} strokeWidth={2} className="animate-spin" aria-hidden="true" />
                Downloading {Object.keys(downloads).length} wallpaper
                {Object.keys(downloads).length === 1 ? "" : "s"}…
              </span>
            )}
            {catalog && catalog.failed_pages > 0 && (
              <span className="text-danger">
                {catalog.failed_pages} listing page(s) could not be loaded
              </span>
            )}
          </div>

          {loading ? (
            <div className="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-4">
              {Array.from({ length: 9 }).map((_, i) => (
                <Skeleton key={i} className="aspect-[1.6] w-full" />
              ))}
            </div>
          ) : filtered.length === 0 ? (
            <EmptyState
              icon={<Compass size={22} strokeWidth={1.6} />}
              title="No matches"
              description={
                searching && trimmedSearch.length >= 2
                  ? "Searching livewallpapers4free.com…"
                  : items.length === 0
                    ? "The catalog is empty right now. Press Refresh to fetch it again."
                    : needle
                      ? "No wallpaper on livewallpapers4free.com matches this search and category."
                      : "No wallpaper matches the current category."
              }
              action={
                <Button
                  onClick={() => {
                    setCategory("all");
                    setSearch("");
                  }}
                >
                  Clear filters
                </Button>
              }
            />
          ) : (
            <>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-4">
                {filtered.slice(0, limit).map((item) => {
                  const progress = downloads[item.page_url];
                  const localId = localIdFor(item);
                  const percent =
                    progress && progress.total > 0
                      ? Math.min(100, Math.round((progress.downloaded / progress.total) * 100))
                      : null;
                  return (
                    <article
                      key={item.page_url}
                      className="card-lift group overflow-hidden rounded-card border border-line bg-surface"
                    >
                      <div className="relative aspect-video overflow-hidden bg-[#111019]">
                        {item.thumb_url && !brokenThumbs[item.page_url] ? (
                          <img
                            src={item.thumb_url}
                            alt=""
                            loading="lazy"
                            decoding="async"
                            referrerPolicy="no-referrer"
                            onError={() =>
                              setBrokenThumbs((prev) => ({ ...prev, [item.page_url]: true }))
                            }
                            className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
                          />
                        ) : (
                          <div className="flex h-full w-full items-center justify-center text-dim">
                            <Film size={22} strokeWidth={1.6} aria-hidden="true" />
                          </div>
                        )}

                        {/* Action overlay: always shown while downloading, hover otherwise */}
                        <div
                          className={`absolute inset-0 flex items-end justify-center gap-2 p-3 transition-opacity duration-200 ${
                            progress
                              ? "bg-gradient-to-t from-black/85 via-black/40 to-black/10 opacity-100"
                              : "bg-gradient-to-t from-black/85 via-black/20 to-transparent opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
                          }`}
                        >
                          {progress ? (
                            <div className="w-full rounded-md border border-line bg-[rgba(14,12,28,.85)] px-3 py-2 backdrop-blur-md">
                              <div className="mb-1.5 flex items-center justify-between text-[11px] font-semibold">
                                <span>Downloading…</span>
                                <span>
                                  {percent !== null ? `${percent}%` : formatBytes(progress.downloaded)}
                                </span>
                              </div>
                              <div className="h-1.5 overflow-hidden rounded-full bg-white/10">
                                <div
                                  className="h-full rounded-full bg-gradient-to-r from-primary to-cyan transition-[width] duration-200"
                                  style={{ width: `${percent ?? 15}%` }}
                                />
                              </div>
                            </div>
                          ) : localId ? (
                            <Button
                              variant="primary"
                              size="sm"
                              disabled={applying === item.page_url}
                              onClick={() => void apply(item)}
                            >
                              <MonitorPlay size={14} strokeWidth={2} aria-hidden="true" />
                              {applying === item.page_url ? "Applying…" : "Apply"}
                            </Button>
                          ) : (
                            <Button
                              variant="primary"
                              size="sm"
                              onClick={() => void loadOptions(item)}
                            >
                              <Download size={14} strokeWidth={2} aria-hidden="true" />
                              Download
                            </Button>
                          )}
                        </div>

                        {localId && !progress && (
                          <span className="absolute right-2 top-2 rounded-md border border-white/15 bg-[rgba(14,12,28,.72)] px-1.5 py-0.5 text-[10px] font-semibold text-cyan-soft backdrop-blur-md">
                            In library
                          </span>
                        )}
                      </div>

                      <div className="px-3.5 py-3">
                        <h3 className="truncate text-[13px] font-bold text-text" title={item.title}>
                          {item.title}
                        </h3>
                        <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
                          <Chip tone="violet">{item.category_label}</Chip>
                          {item.resolutions && <Chip tone="cyan">{item.resolutions}</Chip>}
                        </div>
                      </div>
                    </article>
                  );
                })}
              </div>
              {filtered.length > limit && (
                <div className="mt-6 flex justify-center">
                  <Button variant="ghost" size="sm" onClick={() => setLimit((n) => n + 60)}>
                    Show more ({filtered.length - limit} left)
                  </Button>
                </div>
              )}
            </>
          )}
        </>
      )}

      {/* Download quality popup */}
      {picker && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
          role="presentation"
          onClick={() => setPicker(null)}
        >
          <div
            role="dialog"
            aria-modal="true"
            aria-label={`Download ${picker.item.title}`}
            className="w-full max-w-lg rounded-card border border-line bg-surface shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-3 border-b border-line px-5 py-4">
              <div className="min-w-0">
                <h2 className="text-base font-extrabold tracking-tight">Download Live Wallpaper</h2>
                <p className="mt-0.5 truncate text-xs text-dim" title={picker.item.title}>
                  {picker.item.title}
                </p>
              </div>
              <button
                type="button"
                aria-label="Close"
                onClick={() => setPicker(null)}
                className="flex h-7 w-7 flex-none items-center justify-center rounded-md text-dim hover:bg-white/10 hover:text-text"
              >
                <X size={15} strokeWidth={2} />
              </button>
            </div>

            <div className="max-h-[65vh] overflow-y-auto px-5 py-4">
              {picker.loading ? (
                <div className="flex items-center justify-center gap-2 py-8 text-sm text-dim">
                  <Loader2 size={16} strokeWidth={2} className="animate-spin" aria-hidden="true" />
                  Looking for available downloads…
                </div>
              ) : picker.error ? (
                <div className="flex flex-col items-center gap-3 py-6 text-center">
                  <p className="max-w-sm text-sm text-danger">{picker.error}</p>
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => void loadOptions(picker.item)}
                  >
                    <RefreshCw size={13} strokeWidth={2} aria-hidden="true" />
                    Try again
                  </Button>
                </div>
              ) : (
                <div className="flex flex-col gap-2.5">
                  {(picker.options ?? []).map((option) => (
                    <div
                      key={option.url}
                      className="flex items-center justify-between gap-3 rounded-lg border border-line bg-elevated px-4 py-3"
                    >
                      <div className="min-w-0">
                        <div className="text-sm font-bold text-text">{option.name}</div>
                        <div className="mt-0.5 text-xs text-dim">
                          {[
                            option.dimensions,
                            option.size ? formatBytes(option.size) : "",
                            option.downloads,
                          ]
                            .filter(Boolean)
                            .join(" · ")}
                        </div>
                      </div>
                      <Button
                        variant="primary"
                        size="sm"
                        className="flex-none"
                        onClick={() => void download(picker.item, option)}
                      >
                        <Download size={14} strokeWidth={2} aria-hidden="true" />
                        Download
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB"];
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}
