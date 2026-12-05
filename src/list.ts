import type { CalEvent, Task } from "./types";
import { addDays, fmtKey, fmtTime, monthShort, sameDay, startOfDay } from "./dates";
import { dayBalls, tasksByDay } from "./tasks";
import { eventKey } from "./store";
import { $, el } from "./ui";

export interface ListRow {
  key: string;
  date: Date;
  title: string;
  sub: string;
  color: string;
  allDay: boolean;
  taskOnly: boolean;
  ev?: CalEvent;
  dayKey: string;
}

/** How many days ahead the list view looks. */
export const LIST_DAYS = 120;

/** "9am – 10:30am", "All day", "All day · until Dec 8", "Until 11am" (started earlier)... */
function rowSub(ev: CalEvent, today: Date): string {
  if (ev.allDay) {
    const last = addDays(ev.end, -1);
    if (sameDay(ev.start, last) || last < ev.start) return "All day";
    return sameDay(last, today) ? "All day · ends today" : `All day · until ${monthShort(last.getMonth())} ${last.getDate()}`;
  }
  if (ev.start < today) return ev.end <= addDays(today, 1) ? `Until ${fmtTime(ev.end)}` : "Ongoing";
  return `${fmtTime(ev.start)} – ${fmtTime(ev.end)}`;
}

/**
 * Upcoming events (still going on today, or later; minus dismissed ones), with a "N tasks due"
 * row for every day in the next LIST_DAYS days that has tasks but no events - the dashboard's
 * calendar list. An event that began before today (a trip, a multi-day exam week) is listed under today.
 */
export function buildRows(events: CalEvent[], tasks: Task[], dismissed: Set<string>, now: Date, colorOf: (ev: CalEvent) => string, accent: string): ListRow[] {
  const today = startOfDay(now);
  const todayKey = fmtKey(today);
  const shownDay = (ev: CalEvent): Date => (ev.start < today ? today : startOfDay(ev.start));
  const evs = events
    .filter((ev) => ev.end > today && !dismissed.has(eventKey(ev)))
    .sort((a, b) => a.start.getTime() - b.start.getTime() || Number(b.allDay) - Number(a.allDay));
  const evDates = new Set(evs.map((e) => fmtKey(shownDay(e))));
  const maxDate = fmtKey(addDays(today, LIST_DAYS));
  const byDay = tasksByDay(tasks);
  const taskKeys = [...byDay.keys()].filter((k) => !evDates.has(k) && k >= todayKey && k <= maxDate).sort();

  const taskRow = (k: string): ListRow => {
    const ts = byDay.get(k)!;
    const top = ts.reduce((a, b) => (dayBalls([b])[0]!.rank > dayBalls([a])[0]!.rank ? b : a));
    const [y, m, d] = k.split("-").map(Number);
    return {
      key: "t:" + k,
      date: new Date(y!, m! - 1, d!),
      title: `${ts.length} task${ts.length === 1 ? "" : "s"} due`,
      sub: top.title,
      color: dayBalls(ts, now)[0]?.color ?? accent,
      allDay: false,
      taskOnly: true,
      dayKey: k,
    };
  };

  const out: ListRow[] = [];
  let ti = 0;
  for (const ev of evs) {
    const day = shownDay(ev);
    const k = fmtKey(day);
    while (ti < taskKeys.length && taskKeys[ti]! < k) out.push(taskRow(taskKeys[ti++]!));
    out.push({
      key: eventKey(ev),
      date: day,
      title: ev.title,
      sub: rowSub(ev, today),
      color: colorOf(ev),
      allDay: ev.allDay,
      taskOnly: false,
      ev,
      dayKey: k,
    });
  }
  while (ti < taskKeys.length) out.push(taskRow(taskKeys[ti++]!));
  return out;
}

export interface ListState {
  rows: ListRow[];
  cursor: number;
  selected: Set<string>;
  tasks: Task[];
  now: Date;
  onClick: (i: number) => void;
  /** Left-click on an event row opens it. */
  onOpen: (ev: CalEvent) => void;
  /** Right-click on an event row. */
  onMenu?: (ev: CalEvent, x: number, y: number) => void;
}

/** "Today", "Tomorrow", or "Monday · Dec 7" above each day's rows. */
function dayHeading(d: Date, today: Date): HTMLElement {
  const n = Math.round((d.getTime() - today.getTime()) / 86_400_000);
  const name = n === 0 ? "Today" : n === 1 ? "Tomorrow" : WEEKDAYS[d.getDay()]!;
  const h = el("div", "lday" + (n === 0 ? " today" : ""), name);
  h.append(el("span", "", `${monthShort(d.getMonth())} ${d.getDate()}`));
  return h;
}
const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

export function renderList(st: ListState): void {
  const root = $<HTMLDivElement>("listview");
  if (!st.rows.length) {
    root.replaceChildren(el("div", "empty", "No upcoming events or task days"));
    return;
  }
  const byDay = tasksByDay(st.tasks);
  let cursorEl: HTMLElement | null = null;
  const today = startOfDay(st.now);
  const nodes: HTMLElement[] = [];
  st.rows.forEach((r, i) => {
    if (i === 0 || st.rows[i - 1]!.dayKey !== r.dayKey) nodes.push(dayHeading(r.date, today));
    const row = el("div", "lr" + (i === st.cursor ? " cur" : "") + (st.selected.has(r.key) ? " sel" : ""));
    const bar = el("i", "lbar");
    bar.style.background = r.color;
    const date = el("div", "ldate");
    const mon = el("span", "lmon", monthShort(r.date.getMonth()));
    mon.style.color = r.color;
    date.append(mon, el("b", "", String(r.date.getDate())));
    if (i === 0 || st.rows[i - 1]!.dayKey !== r.dayKey) {
      const balls = dayBalls(byDay.get(r.dayKey), st.now).reverse();
      if (balls.length) {
        const bl = el("div", "balls");
        balls.forEach((b, bi) => {
          const last = balls.length - 1;
          const ball = el("i", bi === last ? "b0" : bi === last - 1 ? "b1" : "b2");
          if (b.overdue) ball.style.border = `1.5px solid ${b.color}`;
          else ball.style.background = b.color;
          bl.append(ball);
        });
        date.append(bl);
      }
    }
    const body = el("div", "lbody");
    body.append(el("b", "", r.title), el("span", "", r.sub));
    row.append(bar, date, body);
    const ev = r.ev;
    row.addEventListener("click", () => {
      st.onClick(i);
      if (ev) st.onOpen(ev);
    });
    if (ev) row.addEventListener("contextmenu", (e) => (e.preventDefault(), st.onClick(i), st.onMenu?.(ev, e.clientX, e.clientY)));
    if (i === st.cursor) cursorEl = row;
    nodes.push(row);
  });
  root.replaceChildren(...nodes);
  (cursorEl as HTMLElement | null)?.scrollIntoView({ block: "nearest" });
}
