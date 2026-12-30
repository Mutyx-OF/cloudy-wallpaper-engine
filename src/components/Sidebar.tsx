/**
 * Persistent sidebar. Layout, spacing and colors follow the reference
 * mockup: 232px wide, gradient logo tile, 40px nav rows, footer meta.
 */
import type { LucideIcon } from "lucide-react";
import { Compass, House, Info, Image, ListVideo, Monitor, SlidersHorizontal } from "lucide-react";
import { useAppStore, type PageId } from "../state/AppStore";
import logoUrl from "../assets/cloudy-logo.png";

interface NavItem {
  id: PageId;
  label: string;
  icon: LucideIcon;
}

const NAV_ITEMS: NavItem[] = [
  { id: "home", label: "Home", icon: House },
  { id: "discover", label: "Discover", icon: Compass },
  { id: "library", label: "My Wallpapers", icon: Image },
  { id: "playlists", label: "Playlists", icon: ListVideo },
  { id: "monitors", label: "Monitor Settings", icon: Monitor },
  { id: "settings", label: "Settings", icon: SlidersHorizontal },
  { id: "about", label: "About Cloudy", icon: Info },
];

export function Sidebar() {
  const { page, navigate, info } = useAppStore();

  return (
    <aside className="flex w-[232px] flex-none flex-col border-r border-line-soft bg-[linear-gradient(180deg,#17142400,#171424),#131219] px-3.5 py-[18px]">
      {/* Brand */}
      <div className="flex items-center gap-2.5 px-1.5 pb-6">
        <img src={logoUrl} alt="" aria-hidden="true" className="h-11 w-11 flex-none object-contain" />
        <div className="leading-tight">
          <div className="text-base font-extrabold tracking-tight">Cloudy</div>
          <div className="text-xs text-muted">Wallpaper Engine</div>
        </div>
      </div>

      {/* Navigation */}
      <nav className="flex flex-col gap-1" aria-label="Main navigation">
        {NAV_ITEMS.map((item) => {
          const active = page === item.id;
          const Icon = item.icon;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => navigate(item.id)}
              aria-current={active ? "page" : undefined}
              className={`flex h-10 items-center gap-3 rounded-md border px-3 text-left text-[13px] font-semibold transition-colors ${
                active
                  ? "border-[#44356f] bg-[#27203f] text-white"
                  : "border-transparent bg-transparent text-faint hover:bg-white/5"
              }`}
            >
              <Icon
                size={18}
                strokeWidth={1.8}
                className={active ? "text-cyan-soft" : "text-dim"}
                aria-hidden="true"
              />
              {item.label}
            </button>
          );
        })}
      </nav>

      {/* Footer */}
      <div className="mt-auto px-2 text-xs leading-relaxed text-dim">
        <div>Free and open source, by MutyX</div>
        <div>Version {info?.version ?? "…"}</div>
      </div>
    </aside>
  );
}
