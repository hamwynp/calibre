import type { CalEvent, Calendar } from "./types";

/** Google Calendar's event colors (the `colorId` palette) as calendar.google.com draws them, with their names. */
export const EVENT_COLORS: { id: string; name: string; hex: string }[] = [
  { id: "1", name: "Lavender", hex: "#7986cb" },
  { id: "2", name: "Sage", hex: "#33b679" },
  { id: "3", name: "Grape", hex: "#8e24aa" },
  { id: "4", name: "Flamingo", hex: "#e67c73" },
  { id: "5", name: "Banana", hex: "#f6bf26" },
  { id: "6", name: "Tangerine", hex: "#f4511e" },
  { id: "7", name: "Peacock", hex: "#039be5" },
  { id: "8", name: "Graphite", hex: "#616161" },
  { id: "9", name: "Blueberry", hex: "#3f51b5" },
  { id: "10", name: "Basil", hex: "#0b8043" },
  { id: "11", name: "Tomato", hex: "#d50000" },
];

/** The event's own color if it has one, else its calendar's. */
export function eventColor(ev: CalEvent, calendars: Calendar[]): string {
  const own = ev.colorId ? EVENT_COLORS.find((c) => c.id === ev.colorId)?.hex : undefined;
  return own ?? calendars.find((c) => c.id === ev.calendarId)?.color ?? "#8b93a7";
}

/** Text on a solid calendar color: white or near-black, whichever reads better. */
export function textOn(hex: string): string {
  const n = /^#([0-9a-f]{6})$/i.exec(hex)?.[1];
  if (!n) return "var(--on-color)";
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(n.slice(i, i + 2), 16));
  return 0.299 * r! + 0.587 * g! + 0.114 * b! > 153 ? "#11131a" : "#ffffff";
}
