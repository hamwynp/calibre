import type { CalEvent, Calendar } from "./types";
import type { Settings } from "./store";
import { dueReminders, nextLine, reminderBody } from "./reminders";
import { inTauri } from "./tasks";

/**
 * The desktop side of calibre: reminder notifications, the tray's "next event" line,
 * close-to-tray, the system-wide quick-add shortcut and the update check. In the browser demo
 * only notifications (via the web API, if allowed) do anything.
 */
export interface DesktopDeps {
  events: () => CalEvent[];
  calendars: () => Calendar[];
  hidden: () => Set<string>;
  settings: () => Settings;
  quickAdd: () => void;
  /** A notification was clicked / an update is ready: tell the user in the status line. */
  notify: (msg: string) => void;
}

const FIRED = "calibre.reminders.fired";
const TICK_MS = 30_000;
/** A reminder missed by up to this much (asleep, closed) still shows; older ones don't. */
const LATE_MS = 10 * 60_000;

const loadFired = (): Map<string, number> => {
  try {
    return new Map(JSON.parse(localStorage.getItem(FIRED) ?? "[]") as [string, number][]);
  } catch {
    return new Map();
  }
};

export function startDesktop(deps: DesktopDeps): { settingsChanged: () => void; refresh: () => void } {
  const fired = loadFired();
  let last = Date.now() - LATE_MS;
  let allowed: boolean | null = null;
  let hotkey = "off";

  const saveFired = () => {
    const cutoff = Date.now() - 2 * 86_400_000;
    for (const [k, t] of fired) if (t < cutoff) fired.delete(k);
    localStorage.setItem(FIRED, JSON.stringify([...fired]));
  };

  async function permitted(): Promise<boolean> {
    if (allowed !== null) return allowed;
    try {
      if (inTauri()) {
        const n = await import("@tauri-apps/plugin-notification");
        allowed = (await n.isPermissionGranted()) || (await n.requestPermission()) === "granted";
      } else if ("Notification" in window) {
        allowed = Notification.permission === "granted" || (await Notification.requestPermission()) === "granted";
      } else allowed = false;
    } catch {
      allowed = false;
    }
    return allowed;
  }

  async function show(title: string, body: string): Promise<void> {
    if (!(await permitted())) return;
    if (inTauri()) {
      const n = await import("@tauri-apps/plugin-notification");
      n.sendNotification({ title, body });
    } else new Notification(title, { body });
  }

  async function tick(): Promise<void> {
    const now = Date.now();
    const from = last;
    last = now;
    if (!deps.settings().notifications) return;
    const due = dueReminders(deps.events(), deps.calendars(), deps.hidden(), from, now).filter((r) => !fired.has(r.key));
    if (!due.length) return;
    for (const r of due) fired.set(r.key, now);
    saveFired();
    // several at once (after sleep): only the latest for each event
    const byEvent = new Map(due.map((r) => [r.ev.id + r.ev.start.getTime(), r]));
    for (const r of byEvent.values()) await show(r.ev.title || "(no title)", reminderBody(r, now));
  }

  async function tray(): Promise<void> {
    if (!inTauri()) return;
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("set_tray_next", { text: nextLine(deps.events(), deps.hidden(), new Date()) }).catch(() => {});
  }

  async function settingsChanged(): Promise<void> {
    if (!inTauri()) return;
    const s = deps.settings();
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("set_close_to_tray", { on: s.closeToTray }).catch(() => {});
    if (s.notifications) void permitted();
    if (s.hotkey === hotkey) return;
    const gs = await import("@tauri-apps/plugin-global-shortcut");
    if (hotkey !== "off") await gs.unregister(hotkey).catch(() => {});
    hotkey = s.hotkey;
    if (hotkey === "off") return;
    try {
      await gs.register(hotkey, (e) => {
        if (e.state === "Pressed") void showAndQuickAdd();
      });
    } catch {
      deps.notify(`Couldn't use ${hotkey} system-wide (taken, or not supported on this desktop)`);
      hotkey = "off";
    }
  }

  async function showAndQuickAdd(): Promise<void> {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const w = getCurrentWindow();
    await w.unminimize().catch(() => {});
    await w.show().catch(() => {});
    await w.setFocus().catch(() => {});
    deps.quickAdd();
  }

  async function checkUpdate(): Promise<void> {
    if (!inTauri() || import.meta.env.DEV) return;
    try {
      const { check } = await import("@tauri-apps/plugin-updater");
      const up = await check();
      if (!up) return;
      await up.downloadAndInstall();
      deps.notify(`calibre ${up.version} is installed: it starts next time you open calibre`);
    } catch {
      // offline, no release yet, or an install the updater can't replace (a package manager's): stay quiet
    }
  }

  if (inTauri()) {
    void import("@tauri-apps/api/event").then(({ listen }) => listen("quick-add", () => deps.quickAdd()));
    setTimeout(() => void checkUpdate(), 20_000);
    setInterval(() => void checkUpdate(), 6 * 3_600_000);
  }
  void settingsChanged();
  setInterval(() => {
    void tick();
    void tray();
  }, TICK_MS);
  setTimeout(() => void tick(), 3_000);

  return {
    settingsChanged: () => void settingsChanged(),
    refresh: () => void tray(),
  };
}
