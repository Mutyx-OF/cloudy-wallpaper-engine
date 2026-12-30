/**
 * App themes. Each theme is a set of CSS variables defined in
 * `styles/index.css` under `html[data-theme="<id>"]`.
 * The chosen theme is saved in localStorage and applied at startup.
 */
export interface ThemeOption {
  id: string;
  label: string;
  description: string;
  /** Four preview colors shown on the theme card. */
  swatches: string[];
}

export const DEFAULT_THEME = "cloudy-blue";

export const THEMES: ThemeOption[] = [
  {
    id: "cloudy-blue",
    label: "Cloudy Blue",
    description: "Deep night blue with glowing cyan and violet.",
    swatches: ["#06122b", "#2563eb", "#35dcff", "#6d4bff"],
  },
  {
    id: "violet",
    label: "Violet",
    description: "The original dark violet and cyan palette.",
    swatches: ["#101016", "#7038e0", "#22d3ee", "#a78bfa"],
  },
  {
    id: "aurora",
    label: "Aurora",
    description: "Dark green with mint and cyan glows.",
    swatches: ["#071a16", "#0b9a6c", "#22d3ee", "#6ee7b7"],
  },
  {
    id: "sunset",
    label: "Sunset",
    description: "Warm dark brown with orange and rose.",
    swatches: ["#1c100d", "#ea580c", "#fb7185", "#fdba74"],
  },
];

const STORAGE_KEY = "cloudy-theme";

function validTheme(id: string | null | undefined): string {
  return THEMES.some((t) => t.id === id) ? (id as string) : DEFAULT_THEME;
}

/** Theme saved on this computer, or the default one. */
export function getStoredTheme(): string {
  try {
    return validTheme(window.localStorage.getItem(STORAGE_KEY));
  } catch {
    return DEFAULT_THEME;
  }
}

/** Apply a theme now and remember it for the next start. */
export function applyTheme(id: string): string {
  const theme = validTheme(id);
  document.documentElement.dataset.theme = theme;
  try {
    window.localStorage.setItem(STORAGE_KEY, theme);
  } catch {
    // Storage may be unavailable; the theme still applies for this run.
  }
  return theme;
}
