import type { CalEvent } from "./types";
import { fmtKey, type WeekStart } from "./dates";

const KEY = "calibre.dismissed";

/** Stable-ish key for an event in the list view (dismiss / select). */
export const eventKey = (ev: CalEvent): string =>
  `c:${fmtKey(ev.start)}|${ev.allDay ? "" : ev.start.getHours() + ":" + ev.start.getMinutes()}|${ev.title}`;

export function loadDismissed(): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(KEY) ?? "[]") as string[]);
  } catch {
    return new Set();
  }
}

export function saveDismissed(s: Set<string>): void {
  try {
    localStorage.setItem(KEY, JSON.stringify([...s]));
  } catch {
    /* ignore */
  }
}

const HIDDEN_KEY = "calibre.hiddenCalendars";
const COLLAPSED_KEY = "calibre.sideCollapsed";
const SIDE_KEY = "calibre.sidebar";

function loadSet(key: string): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(key) ?? "[]") as string[]);
  } catch {
    return new Set();
  }
}
function saveSet(key: string, s: Set<string>): void {
  try {
    localStorage.setItem(key, JSON.stringify([...s]));
  } catch {
    /* ignore */
  }
}

/** Calendars the user switched off (their events are hidden everywhere). */
export const loadHiddenCalendars = (): Set<string> => loadSet(HIDDEN_KEY);
export const saveHiddenCalendars = (s: Set<string>): void => saveSet(HIDDEN_KEY, s);
/** Sidebar sections that are folded. */
export const loadCollapsed = (): Set<string> => loadSet(COLLAPSED_KEY);
export const saveCollapsed = (s: Set<string>): void => saveSet(COLLAPSED_KEY, s);

export function loadSidebarShown(): boolean {
  try {
    return localStorage.getItem(SIDE_KEY) !== "0";
  } catch {
    return true;
  }
}
export function saveSidebarShown(v: boolean): void {
  try {
    localStorage.setItem(SIDE_KEY, v ? "1" : "0");
  } catch {
    /* ignore */
  }
}

// ---------- settings (Ctrl+I) ----------
const SETTINGS_KEY = "calibre.settings";

export type Theme = "dark" | "light" | "system";

export interface Settings {
  /** Show Shamsi (Jalali) dates next to the Gregorian ones. */
  shamsi: boolean;
  /** First day of the week in the week view, month view and mini calendar. */
  weekStart: WeekStart;
  /** 24-hour clock instead of am/pm. */
  hour24: boolean;
  theme: Theme;
  /** Desktop notifications for event reminders. */
  notifications: boolean;
  /** Closing the window keeps calibre in the tray (reminders keep coming). */
  closeToTray: boolean;
  /** Global shortcut that shows calibre with quick add, or "off". */
  hotkey: string;
}

export const HOTKEYS = ["off", "CommandOrControl+Alt+C", "CommandOrControl+Alt+Space", "Super+Shift+C"];

export const DEFAULT_SETTINGS: Settings = { shamsi: true, weekStart: 1, hour24: false, theme: "dark", notifications: true, closeToTray: true, hotkey: "CommandOrControl+Alt+C" };

/** Stored settings -> valid settings: anything missing or unknown gets its default. */
export function parseSettings(raw: unknown): Settings {
  const r = (raw && typeof raw === "object" ? raw : {}) as Partial<Record<keyof Settings, unknown>>;
  const d = DEFAULT_SETTINGS;
  return {
    shamsi: typeof r.shamsi === "boolean" ? r.shamsi : d.shamsi,
    weekStart: r.weekStart === 6 || r.weekStart === 0 || r.weekStart === 1 ? r.weekStart : d.weekStart,
    hour24: typeof r.hour24 === "boolean" ? r.hour24 : d.hour24,
    theme: r.theme === "dark" || r.theme === "light" || r.theme === "system" ? r.theme : d.theme,
    notifications: typeof r.notifications === "boolean" ? r.notifications : d.notifications,
    closeToTray: typeof r.closeToTray === "boolean" ? r.closeToTray : d.closeToTray,
    hotkey: typeof r.hotkey === "string" && HOTKEYS.includes(r.hotkey) ? r.hotkey : d.hotkey,
  };
}

export function loadSettings(): Settings {
  try {
    return parseSettings(JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? "{}"));
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}

export function saveSettings(s: Settings): void {
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(s));
  } catch {
    /* ignore */
  }
}
