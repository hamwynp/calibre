import type { CalEvent, Calendar } from "./types";
import { fmtTime } from "./dates";

/** A reminder that is due: which event, how long before it, and when it was meant to go off. */
export interface DueReminder {
  key: string;
  ev: CalEvent;
  minutes: number;
  at: number;
}

/**
 * Reminders that went off in (from, to]: each event's own popup reminders, or its calendar's
 * defaults. Events you declined and calendars you hid don't remind you.
 */
export function dueReminders(events: CalEvent[], calendars: Calendar[], hidden: Set<string>, from: number, to: number): DueReminder[] {
  const out: DueReminder[] = [];
  for (const ev of events) {
    if (hidden.has(ev.calendarId) || ev.myResponse === "declined") continue;
    const start = ev.start.getTime();
    if (start + 0 < from) continue; // already started before the window: nothing new to say
    const mins = ev.reminders ?? calendars.find((c) => c.id === ev.calendarId)?.defaultReminders ?? [];
    for (const m of mins) {
      const at = start - m * 60_000;
      if (at > from && at <= to) out.push({ key: `${ev.id}|${start}|${m}`, ev, minutes: m, at });
    }
  }
  return out.sort((a, b) => a.at - b.at);
}

/** "in 10 minutes · 3pm – 4pm · Room 4", "Now · ...", "Tomorrow, all day". */
export function reminderBody(r: DueReminder, now: number): string {
  const left = Math.round((r.ev.start.getTime() - now) / 60_000);
  const when = left <= 0 ? "Now" : left < 60 ? `In ${left} min` : left < 1440 ? `In ${Math.round(left / 60)} h` : `In ${Math.round(left / 1440)} days`;
  const time = r.ev.allDay ? "All day" : `${fmtTime(r.ev.start)} – ${fmtTime(r.ev.end)}`;
  return [when, time, r.ev.location].filter(Boolean).join(" · ");
}

/** The tray's line: the next event that hasn't started yet, today or tomorrow. */
export function nextLine(events: CalEvent[], hidden: Set<string>, now: Date): string {
  const limit = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 2);
  const next = events
    .filter((e) => !e.allDay && !hidden.has(e.calendarId) && e.myResponse !== "declined" && e.start > now && e.start < limit)
    .sort((a, b) => a.start.getTime() - b.start.getTime())[0];
  if (!next) return "Nothing coming up";
  const tomorrow = next.start.getDate() !== now.getDate();
  return `Next: ${next.title} · ${tomorrow ? "tomorrow " : ""}${fmtTime(next.start)}`;
}
