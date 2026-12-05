import type { CalEvent, Task } from "./types";
import { addDays, fmtTime, hoursOf, sameDay, startOfDay } from "./dates";
import { ballRank, taskColor } from "./tasks";

/** One thing drawn on the time grid: a timed event or a task with a due time. */
export interface TimedItem {
  kind: "ev" | "task";
  title: string;
  sub: string;
  color: string;
  recurring: boolean;
  /** start / end hour within the day */
  s: number;
  e: number;
  lane: number;
  lanes: number;
  ev?: CalEvent;
}

/** An all-day event, or a task with a date but no time (due at local midnight). */
export interface StripItem {
  kind: "ev" | "task";
  title: string;
  color: string;
  recurring: boolean;
  rank: number;
  ev?: CalEvent;
}


/** Shown like an all-day event: all-day, or timed and 24 hours or longer (a trip, a conference). */
export const inStrip = (ev: CalEvent): boolean => ev.allDay || ev.end.getTime() - ev.start.getTime() >= 86_400_000;

const isDateOnly = (d: Date): boolean => d.getHours() === 0 && d.getMinutes() === 0;

export function timedItems(
  events: CalEvent[],
  tasks: Task[],
  day: Date,
  colorOf: (ev: CalEvent) => string,
  fmt: (d: Date) => string,
  /** Shortest an item can look on screen, in hours (= ~chip height / px per hour). */
  minLen: number,
): TimedItem[] {
  const dayStart = startOfDay(day);
  const dayEnd = addDays(dayStart, 1);
  const items: TimedItem[] = [];
  for (const ev of events) {
    if (inStrip(ev) || ev.end <= dayStart || ev.start >= dayEnd) continue;
    const s = ev.start < dayStart ? 0 : hoursOf(ev.start);
    const e = ev.end >= dayEnd ? 24 : hoursOf(ev.end);
    items.push({ kind: "ev", title: ev.title, sub: `${fmt(ev.start)} – ${fmt(ev.end)}`, color: colorOf(ev), recurring: !!ev.recurring, s, e: Math.max(e, s + minLen), lane: 0, lanes: 1, ev });
  }
  for (const t of tasks) {
    if (!t.due || isDateOnly(t.due) || t.due < dayStart || t.due >= dayEnd) continue;
    const s = hoursOf(t.due);
    items.push({ kind: "task", title: t.title, sub: "", color: taskColor(t.priority), recurring: false, s, e: s + minLen, lane: 0, lanes: 1 });
  }
  assignLanes(items);
  return items;
}

/** Side-by-side lanes wherever items overlap in time. */
function assignLanes(items: TimedItem[]): void {
  items.sort((a, b) => a.s - b.s || b.e - b.s - (a.e - a.s));
  let cluster: TimedItem[] = [];
  let laneEnds: number[] = [];
  let clusterEnd = -1;
  const flush = () => {
    for (const c of cluster) c.lanes = laneEnds.length;
  };
  for (const it of items) {
    if (it.s >= clusterEnd) {
      flush();
      cluster = [];
      laneEnds = [];
      clusterEnd = -1;
    }
    let lane = laneEnds.findIndex((end) => end <= it.s);
    if (lane === -1) {
      lane = laneEnds.length;
      laneEnds.push(0);
    }
    laneEnds[lane] = it.e;
    it.lane = lane;
    cluster.push(it);
    clusterEnd = Math.max(clusterEnd, it.e);
  }
  flush();
}


export function stripItems(events: CalEvent[], tasks: Task[], day: Date, colorOf: (ev: CalEvent) => string): StripItem[] {
  const d = startOfDay(day);
  const out: StripItem[] = [];
  for (const ev of events) {
    if (!inStrip(ev) || !(ev.start < addDays(d, 1) && ev.end > d)) continue;
    // a long timed event says when it starts and ends on those days
    const title = ev.allDay ? ev.title : sameDay(ev.start, d) ? `${fmtTime(ev.start)} ${ev.title}` : sameDay(ev.end, d) ? `${ev.title} (until ${fmtTime(ev.end)})` : ev.title;
    out.push({ kind: "ev", title, color: colorOf(ev), recurring: !!ev.recurring, rank: 0, ev });
  }
  for (const t of tasks) {
    if (t.due && isDateOnly(t.due) && startOfDay(t.due).getTime() === d.getTime())
      out.push({ kind: "task", title: t.title, color: taskColor(t.priority), recurring: false, rank: 3 - ballRank(t.priority) });
  }
  // events first, then tasks by priority (high first)
  return out.sort((a, b) => (a.kind === b.kind ? a.rank - b.rank : a.kind === "ev" ? -1 : 1));
}
