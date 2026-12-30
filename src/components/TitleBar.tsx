/**
 * Custom title bar + global search + import action.
 *
 * The window is undecorated (see tauri.conf.json), so this row provides the
 * standard Windows control buttons and a drag region, matching the mockup's
 * header layout: search on the left, import action, then window controls.
 */
import { useEffect, useRef } from "react";
import { Download, Minus, Search, Square, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useAppStore } from "../state/AppStore";
import { Button, Tooltip } from "./ui";

export function TitleBar() {
  const { search, setSearch, navigate, importFromPicker } = useAppStore();
  const inputRef = useRef<HTMLInputElement>(null);
  const appWindow = getCurrentWindow();

  // Ctrl+K focuses the search field (advertised in the mockup).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        inputRef.current?.focus();
        inputRef.current?.select();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const controlButton =
    "flex h-[34px] w-[46px] items-center justify-center bg-transparent border-0 text-[#d7d5e2] hover:bg-white/10";

  return (
    <header
      data-tauri-drag-region
      onDoubleClick={() => void appWindow.toggleMaximize()}
      className="flex h-16 flex-none items-center gap-3 pl-7"
    >
      {/* Search */}
      <label className="flex h-[38px] w-[420px] items-center gap-2.5 rounded-md border border-[#2c2b39] bg-elevated px-3 text-dim transition-colors focus-within:border-violet-soft">
        <Search size={16} strokeWidth={2} aria-hidden="true" />
        <input
          ref={inputRef}
          aria-label="Search wallpapers"
          placeholder="Search wallpapers"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && search.trim()) navigate("library");
          }}
          className="min-w-0 flex-1 bg-transparent text-[13px] text-text outline-none placeholder:text-dim"
        />
        <span className="rounded-sm border border-[#393747] px-1.5 py-px text-[11px] font-medium text-dim">
          Ctrl K
        </span>
      </label>

      {/* Import */}
      <Button
        variant="secondary"
        className="ml-auto"
        onClick={() => void importFromPicker()}
        title="Import wallpaper files from disk"
      >
        <Download size={16} strokeWidth={2} className="text-cyan-soft" aria-hidden="true" />
        Import wallpaper
      </Button>

      {/* Window controls */}
      <div className="ml-2 flex self-start" data-tauri-drag-region={false}>
        <Tooltip label="Minimise">
          <button
            type="button"
            aria-label="Minimise"
            className={controlButton}
            onClick={() => void appWindow.minimize()}
          >
            <Minus size={12} strokeWidth={1.5} />
          </button>
        </Tooltip>
        <Tooltip label="Maximise">
          <button
            type="button"
            aria-label="Maximise"
            className={controlButton}
            onClick={() => void appWindow.toggleMaximize()}
          >
            <Square size={11} strokeWidth={1.5} />
          </button>
        </Tooltip>
        <Tooltip label="Close">
          <button
            type="button"
            aria-label="Close"
            className={`${controlButton} hover:!bg-[#e81123] hover:!text-white`}
            onClick={() => void appWindow.close()}
          >
            <X size={12} strokeWidth={1.5} />
          </button>
        </Tooltip>
      </div>
    </header>
  );
}
