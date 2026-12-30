/**
 * About Cloudy — identity, credits and license. All values come from the
 * backend (`get_app_info`), so version/developer can never drift from the
 * Rust manifest.
 */
import { GitBranch, Heart, ShieldCheck } from "lucide-react";
import logoUrl from "../assets/cloudy-logo.png";
import { Chip } from "../components/ui";
import { useAppStore } from "../state/AppStore";

const STACK = [
  "Tauri 2",
  "React + TypeScript",
  "Rust",
  "Tailwind CSS",
  "Framer Motion",
  "Windows API (IDesktopWallpaper)",
];

export function AboutPage() {
  const { info } = useAppStore();

  return (
    <div className="page-enter max-w-2xl">
      <div className="rounded-card border border-line bg-surface p-6">
        <div className="flex items-center gap-4">
          <img
            src={logoUrl}
            alt=""
            aria-hidden="true"
            className="h-[72px] w-[72px] flex-none object-contain"
          />
          <div>
            <h1 className="text-2xl font-extrabold tracking-tight">{info?.name ?? "Cloudy"}</h1>
            <p className="text-sm text-muted">{info?.mission ?? "A beautiful, lightweight wallpaper engine for Windows."}</p>
          </div>
        </div>

        <div className="mt-5 flex flex-wrap gap-2">
          <Chip tone="violet">v{info?.version ?? "…"}</Chip>
          <Chip tone="cyan">{info?.license ?? "MIT"}</Chip>
          <Chip>Windows 10 / 11</Chip>
          <Chip>
            <Heart size={11} strokeWidth={2} className="text-danger" aria-hidden="true" />
            by {info?.developer ?? "MutyX"}
          </Chip>
        </div>

        <dl className="mt-6 space-y-2.5 text-[13px]">
          <Line label="License" value={`${info?.license ?? "MIT"} — free and open source`} />
          <Line label="Author" value={info?.developer ?? "MutyX"} />
          <Line label="Repository" value="github.com/MutyX/cloudy-wallpaper-engine" />
          <Line label="Platform" value="Windows 10/11 (x64)" />
        </dl>
      </div>

      <div className="mt-4 rounded-card border border-line bg-surface p-6">
        <h2 className="mb-3 text-sm font-bold">Built with</h2>
        <div className="flex flex-wrap gap-2">
          {STACK.map((tech) => (
            <Chip key={tech}>{tech}</Chip>
          ))}
        </div>

        <h2 className="mb-2 mt-6 flex items-center gap-2 text-sm font-bold">
          <ShieldCheck size={15} strokeWidth={2} className="text-success" aria-hidden="true" />
          Privacy
        </h2>
        <p className="text-xs leading-relaxed text-dim">
          Cloudy runs entirely on your machine. No telemetry, no accounts, no network calls — your
          wallpapers and settings never leave your computer.
        </p>
      </div>

      <div className="mt-4 rounded-card border border-line bg-surface p-6">
        <h2 className="mb-2 text-sm font-bold">Roadmap</h2>
        <ul className="space-y-1.5 text-xs leading-relaxed text-dim">
          <li>✓ Static wallpapers with per-monitor assignment</li>
          <li>✓ Library import (picker + drag &amp; drop), thumbnails, favourites</li>
          <li>✓ Playlists with interval/shuffle/repeat</li>
          <li>· Video &amp; animated playback via Media Foundation — planned</li>
          <li>· Fullscreen/battery auto-pause detection — planned</li>
          <li>· Online wallpaper providers for Discover — planned</li>
        </ul>
      </div>

      <p className="mt-4 flex items-center justify-center gap-1.5 text-xs text-dim">
        <GitBranch size={13} strokeWidth={2} aria-hidden="true" />
        MIT licensed · contributions welcome
      </p>
    </div>
  );
}

function Line({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex justify-between gap-4">
      <dt className="text-dim">{label}</dt>
      <dd className="truncate font-medium">{value}</dd>
    </div>
  );
}
