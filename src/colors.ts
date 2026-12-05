import type { CalEvent, Calendar } from "./types";

/** Google Calendar's event colors (the `colorId` palette), with their names. */
export const EVENT_COLORS: { id: string; name: string; hex: string }[] = [
  { id: "1", name: "Lavender", hex: "#a4bdfc" },
  { id: "2", name: "Sage", hex: "#7ae7bf" },
  { id: "3", name: "Grape", hex: "#dbadff" },
  { id: "4", name: "Flamingo", hex: "#ff887c" },
  { id: "5", name: "Banana", hex: "#fbd75b" },
  { id: "6", name: "Tangerine", hex: "#ffb878" },
  { id: "7", name: "Peacock", hex: "#46d6db" },
  { id: "8", name: "Graphite", hex: "#e1e1e1" },
  { id: "9", name: "Blueberry", hex: "#5484ed" },
  { id: "10", name: "Basil", hex: "#51b749" },
  { id: "11", name: "Tomato", hex: "#dc2127" },
];

/** The event's own color if it has one, else its calendar's. */
export function eventColor(ev: CalEvent, calendars: Calendar[]): string {
  const own = ev.colorId ? EVENT_COLORS.find((c) => c.id === ev.colorId)?.hex : undefined;
  return own ?? calendars.find((c) => c.id === ev.calendarId)?.color ?? "#8b93a7";
}
