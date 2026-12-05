import { $, el, keyOf } from "./ui";
import { HOTKEYS, type Settings } from "./store";

export interface SettingsDeps {
  get: () => Settings;
  set: (patch: Partial<Settings>) => void;
  /** Sidebar visibility lives outside Settings (the `b` key), so it is passed separately. */
  sidebar: () => boolean;
  toggleSidebar: () => void;
}

interface Option {
  label: string;
  hint: string;
  /** The switch or the current value, drawn at the right. */
  value: () => HTMLElement;
  /** Flip a switch, or step through the choices. */
  change: (dir: 1 | -1) => void;
}

function toggleOption(label: string, hint: string, on: () => boolean, toggle: () => void): Option {
  return {
    label,
    hint,
    value: () => {
      const sw = el("span", "switch" + (on() ? " on" : ""));
      sw.append(el("i"));
      return sw;
    },
    change: toggle,
  };
}

function choiceOption<T>(label: string, hint: string, choices: [T, string][], get: () => T, set: (v: T) => void): Option {
  const at = () => Math.max(0, choices.findIndex(([v]) => v === get()));
  return {
    label,
    hint,
    value: () => el("span", "choice", `‹ ${choices[at()]![1]} ›`),
    change: (dir) => set(choices[(at() + dir + choices.length) % choices.length]![0]),
  };
}

/**
 * The Ctrl+I panel. j/k or arrows move, Space/Enter/l changes the option (h goes back),
 * Esc or Ctrl+I closes.
 */
/** "CommandOrControl+Alt+C" -> "Ctrl+Alt+C" (⌘ on a Mac). */
export const hotkeyLabel = (h: string): string => h.replace("CommandOrControl", navigator.platform.startsWith("Mac") ? "⌘" : "Ctrl");

export function createSettings(deps: SettingsDeps): { toggle: () => void; close: () => void; isOpen: () => boolean } {
  const overlay = $<HTMLDivElement>("settings");
  const list = $<HTMLDivElement>("settings-list");
  let cursor = 0;

  const options: Option[] = [
    choiceOption<Settings["theme"]>(
      "Theme",
      "System follows your desktop's light or dark setting",
      [["dark", "Dark"], ["light", "Light"], ["system", "System"]],
      () => deps.get().theme,
      (theme) => deps.set({ theme }),
    ),
    choiceOption<Settings["weekStart"]>(
      "Week starts on",
      "Week view, month view and the mini calendar",
      [[6, "Saturday"], [0, "Sunday"], [1, "Monday"]],
      () => deps.get().weekStart,
      (weekStart) => deps.set({ weekStart }),
    ),
    toggleOption("24-hour clock", "14:30 instead of 2:30pm", () => deps.get().hour24, () => deps.set({ hour24: !deps.get().hour24 })),
    toggleOption(
      "Shamsi calendar",
      "Show Jalali dates next to the Gregorian ones (week, day, month and the mini calendar)",
      () => deps.get().shamsi,
      () => deps.set({ shamsi: !deps.get().shamsi }),
    ),
    toggleOption("Sidebar", "Mini calendar and calendar list (same as the b key)", deps.sidebar, deps.toggleSidebar),
    toggleOption("Reminder notifications", "A desktop notification for each event reminder", () => deps.get().notifications, () => deps.set({ notifications: !deps.get().notifications })),
    toggleOption("Keep running in the tray", "Closing the window keeps calibre in the tray, so reminders still come", () => deps.get().closeToTray, () => deps.set({ closeToTray: !deps.get().closeToTray })),
    choiceOption<string>(
      "Quick add from anywhere",
      "A system-wide shortcut that shows calibre with quick add (X11, macOS, Windows)",
      HOTKEYS.map((h) => [h, h === "off" ? "Off" : hotkeyLabel(h)]),
      () => deps.get().hotkey,
      (hotkey) => deps.set({ hotkey }),
    ),
  ];

  const isOpen = () => !overlay.hidden;

  function refresh(): void {
    list.replaceChildren(
      ...options.map((o, i) => {
        const row = el("div", "opt" + (i === cursor ? " cur" : ""));
        const text = el("div", "opt-text");
        text.append(el("b", "", o.label), el("small", "", o.hint));
        row.append(text, o.value());
        row.addEventListener("click", () => {
          cursor = i;
          o.change(1);
          refresh();
        });
        return row;
      }),
    );
  }

  function open(): void {
    cursor = 0;
    overlay.hidden = false;
    refresh();
    overlay.focus();
  }
  function close(): void {
    overlay.hidden = true;
  }
  const toggle = () => (isOpen() ? close() : open());
  const change = (dir: 1 | -1) => {
    options[cursor]!.change(dir);
    refresh();
  };

  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay) close();
  });
  overlay.addEventListener("keydown", (e) => {
    if (e.ctrlKey && (e.key === "/" || e.key === "?" || e.key === "i")) return; // handled globally
    switch (keyOf(e)) {
      case "Escape": close(); break;
      case "j": case "ArrowDown": cursor = Math.min(options.length - 1, cursor + 1); refresh(); break;
      case "k": case "ArrowUp": cursor = Math.max(0, cursor - 1); refresh(); break;
      case " ": case "Enter": case "l": case "ArrowRight": change(1); break;
      case "h": case "ArrowLeft": change(-1); break;
      default: return;
    }
    e.preventDefault();
    e.stopPropagation();
  });

  return { toggle, close, isOpen };
}
