/**
 * Application shell: sidebar + title bar + routed page + toasts.
 * Navigation is store-driven (no router dependency); Rust can also push a
 * `navigate` event (used by the tray menu).
 */
import { CheckCircle2, Info, X, XCircle } from "lucide-react";
import { Sidebar } from "./components/Sidebar";
import { TitleBar } from "./components/TitleBar";
import { useAppStore } from "./state/AppStore";
import { HomePage } from "./pages/Home";
import { DiscoverPage } from "./pages/Discover";
import { LibraryPage } from "./pages/Library";
import { PlaylistsPage } from "./pages/Playlists";
import { MonitorsPage } from "./pages/Monitors";
import { SettingsPage } from "./pages/Settings";
import { AboutPage } from "./pages/About";

export default function App() {
  const { page, toasts, dismissToast } = useAppStore();

  return (
    <div className="h-full">
      <div className="flex h-full overflow-hidden bg-shell">
        <Sidebar />

        <div className="flex min-w-0 flex-1 flex-col">
          <TitleBar />

          <main className="min-h-0 flex-1 overflow-y-auto px-7 pb-8">
            {page === "home" && <HomePage />}
            {page === "discover" && <DiscoverPage />}
            {page === "library" && <LibraryPage />}
            {page === "playlists" && <PlaylistsPage />}
            {page === "monitors" && <MonitorsPage />}
            {page === "settings" && <SettingsPage />}
            {page === "about" && <AboutPage />}
          </main>
        </div>
      </div>

      {/* Toasts */}
      <div
        className="pointer-events-none fixed bottom-6 right-6 z-[60] flex w-80 flex-col gap-2"
        role="status"
        aria-live="polite"
      >
        {toasts.map((toast) => (
          <div
            key={toast.id}
            className={`toast-enter pointer-events-auto flex items-start gap-2.5 rounded-md border px-3.5 py-3 shadow-card backdrop-blur-sm ${
              toast.kind === "error"
                ? "border-danger/40 bg-[#241416]"
                : toast.kind === "success"
                  ? "border-success/40 bg-[#12231d]"
                  : "border-line bg-[#16151f]"
            }`}
          >
            {toast.kind === "error" ? (
              <XCircle size={16} strokeWidth={2} className="mt-px flex-none text-danger" aria-hidden="true" />
            ) : toast.kind === "success" ? (
              <CheckCircle2 size={16} strokeWidth={2} className="mt-px flex-none text-success" aria-hidden="true" />
            ) : (
              <Info size={16} strokeWidth={2} className="mt-px flex-none text-cyan-soft" aria-hidden="true" />
            )}
            <span className="min-w-0 flex-1 text-xs leading-relaxed">{toast.message}</span>
            <button
              type="button"
              aria-label="Dismiss notification"
              onClick={() => dismissToast(toast.id)}
              className="flex h-5 w-5 flex-none items-center justify-center rounded text-dim hover:bg-white/10 hover:text-text"
            >
              <X size={12} strokeWidth={2} />
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
