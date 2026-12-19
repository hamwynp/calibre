import { jalaliOf } from "./jalali";
import type { CalEvent, Task } from "./types";
import { addDays, DAYS, fmtTime, hoursOf, sameDay } from "./dates";
import { dragAllDay, dragEvent, dragTimed, type EventDrag, type TimeSlot } from "./dragcreate";
import { stripItems, timedItems } from "./layout";
import { navKey } from "./nav";
import { textOn } from "./colors";
import { $, el } from "./ui";

/** Zoom levels for the time grid (px per hour). Default is 20px per hour (whole day at a glance). */
export const ZOOM_LEVELS = [14, 20, 28, 36, 44, 52, 60, 72, 86, 102, 120, 140];
const ZOOM_KEY = "calibre.zoom.px"; // stores px per hour (not an index), so changing the levels never breaks it
const DEFAULT_PX = 20;
let zoomIdx = (() => {
  let px = DEFAULT_PX;
  try {
    const v = parseInt(localStorage.getItem(ZOOM_KEY) ?? "", 10);
    if (ZOOM_LEVELS.includes(v)) px = v;
  } catch {
    /* use the default */
  }
  return ZOOM_LEVELS.indexOf(px);
})();

/**
 * px per hour that makes the whole day fill the view: the grid never ends halfway down the window.
 * Zoom levels below it are drawn at this size.
 */
let fitPx = 0;
/** Current px per hour, as drawn. */
export const hourPx = (): number => Math.max(ZOOM_LEVELS[zoomIdx]!, fitPx);

/** Zoom one level in (+1) or out (-1); returns false when already at the limit. */
export function stepZoom(dir: 1 | -1): boolean {
  const shown = hourPx();
  let n: number;
  if (dir === 1) n = ZOOM_LEVELS.findIndex((px) => px > shown); // the next level that is actually bigger
  else n = ZOOM_LEVELS[zoomIdx]! > fitPx ? zoomIdx - 1 : -1; // can't get smaller than the whole day
  if (n < 0) return false;
  zoomIdx = n;
  try {
    localStorage.setItem(ZOOM_KEY, String(ZOOM_LEVELS[zoomIdx]));
  } catch {
    /* ignore */
  }
  return true;
}

/** Back to the default zoom; returns false when already there. */
export function resetZoom(): boolean {
  const n = ZOOM_LEVELS.indexOf(DEFAULT_PX);
  if (n === zoomIdx || hourPx() === Math.max(DEFAULT_PX, fitPx)) return false;
  zoomIdx = n;
  try {
    localStorage.setItem(ZOOM_KEY, String(DEFAULT_PX));
  } catch {
    /* ignore */
  }
  return true;
}

let lastStripH = 0;
/** Height (px) of the all-day strip in the last render. */
export const stripHeight = (): number => lastStripH;
const STRIP_ROW = 19;
/** All-day rows before "+N more": the week view keeps the strip short, the day view shows more. */
const STRIP_MAX = 4;
const STRIP_MAX_DAY = 10;

export interface GridCtx {
  days: Date[];
  events: CalEvent[];
  tasks: Task[];
  colorOf: (ev: CalEvent) => string;
  now: Date;
  /** Show the Shamsi day under each date. */
  shamsi?: boolean;
  /** Key (see nav.ts) of the event the keyboard cursor is on. */
  cursor?: string | null;
  /** The selected day (week view). */
  picked?: Date;
  /** Right-click on an event. */
  onEventMenu?: (ev: CalEvent, x: number, y: number) => void;
  /** Left-click on an event, as drawn on `day`. */
  onEventOpen: (ev: CalEvent, day: Date) => void;
  /** An empty part of a day column was clicked or dragged over. */
  onCreateTimed: (day: Date, slot: TimeSlot) => void;
  /** Empty all-day cells were clicked or dragged over (first and last day, inclusive). */
  onCreateAllDay: (first: Date, last: Date) => void;
  /** 24-hour labels down the side. */
  hour24: boolean;
  /** Height (px) of the scroll area: the hours stretch to fill it. */
  viewHeight: number;
  /** "+N more" was clicked under a day. */
  onShowDay?: (day: Date) => void;
  /** Can this event be dragged (its calendar is writable)? */
  canEdit?: (ev: CalEvent) => boolean;
  /** An event was dragged to new times. */
  onMoveEvent?: (ev: CalEvent, start: Date, end: Date) => void;
}

/**
 * The time grid shared by the week view (7 days) and the day view (1 day): day headers,
 * an all-day/task strip above 12am, a 24h grid with lane-packed events and tasks, and
 * the "now" line. Returns the strip height (px) so callers can scroll to "now".
 */
export function renderGrid(ctx: GridCtx): number {
  const { days, events, tasks, colorOf, now, shamsi, onEventMenu, onEventOpen, cursor, hour24 } = ctx;
  const dayhead = $<HTMLDivElement>("dayhead");
  const inner = $<HTMLDivElement>("inner");
  const cols = String(days.length);
  dayhead.style.setProperty("--cols", cols);
  inner.style.setProperty("--cols", cols);

  const isPicked = (d: Date): boolean => !!ctx.picked && sameDay(d, ctx.picked);
  dayhead.replaceChildren(el("div"));
  for (const d of days) {
    const h = el("div", "dh" + (sameDay(d, now) ? " today" : "") + (isPicked(d) ? " picked" : ""), DAYS[d.getDay()]);
    h.append(el("b", "", String(d.getDate())));
    if (shamsi) h.append(el("span", "dsh", String(jalaliOf(d)[2])));
    dayhead.append(h);
  }

  const strips = days.map((d) => stripItems(events, tasks, d, colorOf));
  const max = days.length === 1 ? STRIP_MAX_DAY : STRIP_MAX;
  // always at least one row: it is where you click to add an all-day event
  const rows = Math.min(max, Math.max(1, ...strips.map((a) => a.length)));
  const stripH = rows * STRIP_ROW + 8;
  fitPx = Math.floor((ctx.viewHeight - stripH) / 24);
  const HOUR = hourPx();
  inner.style.setProperty("--hour", HOUR + "px");

  inner.replaceChildren();
  {
    const strip = el("div", "strip");
    strip.style.height = stripH + "px";
    strip.append(el("div", "lbl", "all-day"));
    const cells: HTMLElement[] = [];
    for (const [di, list] of strips.entries()) {
      const cell = el("div", "sc" + (isPicked(days[di]!) ? " picked" : ""));
      const over = list.length > max;
      let vis = over ? list.slice(0, max - 1) : list;
      // the cursor's chip must never hide behind "+N more"
      const sel = over && cursor ? list.find((it) => it.ev && navKey(it.ev, days[di]!) === cursor) : undefined;
      if (sel && !vis.includes(sel)) vis = [...vis.slice(0, -1), sel];
      for (const it of vis) {
        const c = el("div", "chip " + (it.kind === "task" ? "task" : "evt") + (it.ev && cursor && navKey(it.ev, days[di]!) === cursor ? " kcur" : ""));
        c.title = it.title;
        if (it.kind === "task") {
          c.style.borderColor = it.color;
          const bar = el("i");
          bar.style.background = it.color;
          c.append(bar, it.title);
        } else {
          c.style.background = it.color;
          c.style.color = textOn(it.color);
          c.textContent = (it.recurring ? "↻ " : "") + it.title;
          const ev = it.ev;
          if (ev) {
            c.addEventListener("contextmenu", (e) => (e.preventDefault(), onEventMenu?.(ev, e.clientX, e.clientY)));
            c.addEventListener("click", () => onEventOpen(ev, days[di]!));
          }
        }
        cell.append(c);
      }
      if (over) {
        const more = el("div", "more", `+${list.length - (max - 1)} more`);
        if (ctx.onShowDay) {
          more.classList.add("link");
          more.title = "Show the whole day";
          more.addEventListener("click", () => ctx.onShowDay!(days[di]!));
        }
        cell.append(more);
      }
      strip.append(cell);
      cells.push(cell);
    }
    dragAllDay(cells, (a, b) => ctx.onCreateAllDay(days[a]!, days[b]!));
    inner.append(strip);
  }

  const hours = el("div", "hours");
  const labels = el("div", "glabels");
  for (let h = 0; h < 24; h++) {
    const line = el("div", "hl");
    line.style.top = h * HOUR + "px";
    hours.append(line);
    if (HOUR >= 40) {
      const half = el("div", "hl half");
      half.style.top = (h + 0.5) * HOUR + "px";
      hours.append(half);
    }
    if (h > 0) {
      const lab = el("div", "hlab", hour24 ? `${String(h).padStart(2, "0")}:00` : `${h % 12 === 0 ? 12 : h % 12}${h < 12 ? "am" : "pm"}`);
      lab.style.top = h * HOUR + "px";
      labels.append(lab);
    }
  }
  if (days.some((d) => sameDay(d, now))) {
    const lab = el("div", "nowlab", fmtTime(now));
    lab.style.top = hoursOf(now) * HOUR + "px";
    labels.append(lab);
  }
  hours.prepend(labels);

  const dayCols = days.map((d) => el("div", "col" + (sameDay(d, now) ? " today" : "") + (isPicked(d) ? " picked" : "")));
  for (const [di, d] of days.entries()) {
    const col = dayCols[di]!;
    for (const it of timedItems(events, tasks, d, colorOf, fmtTime, 22 / HOUR)) {
      const b = el("div", "ev" + (it.kind === "task" ? " tk" : "") + (it.ev?.transparent ? " free" : "") + (it.ev?.pending ? " pending" : "") + (it.ev && cursor && navKey(it.ev, d) === cursor ? " kcur" : ""));
      b.style.top = it.s * HOUR + "px";
      b.style.height = (it.kind === "task" ? 20 : Math.max(20, (it.e - it.s) * HOUR - 2)) + "px";
      b.style.left = `calc(${(it.lane / it.lanes) * 100}% + 2px)`;
      b.style.width = `calc(${100 / it.lanes}% - 4px)`;
      b.style.borderColor = it.color;
      if (it.kind === "ev") {
        // opaque, so overlapping events and the hour lines don't show through
        b.style.background = `color-mix(in srgb, ${it.color} 24%, var(--bg))`;
        b.style.color = `color-mix(in srgb, ${it.color} 28%, var(--text))`;
      }
      b.title = it.title + (it.sub ? "\n" + it.sub : "");
      if (it.kind === "task") {
        const bar = el("i");
        bar.style.background = it.color;
        b.append(bar, el("b", "", it.title));
      } else {
        b.append(el("b", "", (it.recurring ? "↻ " : "") + it.title));
        if ((it.e - it.s) * HOUR >= 34) b.append(el("small", "", it.sub));
        const ev = it.ev;
        if (ev) {
          b.addEventListener("contextmenu", (e) => (e.preventDefault(), onEventMenu?.(ev, e.clientX, e.clientY)));
          b.addEventListener("click", () => onEventOpen(ev, d));
          if (ctx.onMoveEvent && ctx.canEdit?.(ev)) {
            b.classList.add("movable");
            const moved = (m: EventDrag): [Date, Date] => {
              const shift = (t: Date, min: number, days: number) => new Date(addDays(t, days).getTime() + min * 60_000);
              return m.resize ? [ev.start, shift(ev.end, m.minutes, 0)] : [shift(ev.start, m.minutes, m.days), shift(ev.end, m.minutes, m.days)];
            };
            dragEvent(
              b,
              dayCols,
              di,
              HOUR,
              (m) => {
                const [s2, e2] = moved(m);
                return `${fmtTime(s2)} – ${fmtTime(e2)}`;
              },
              (m) => ctx.onMoveEvent!(ev, ...moved(m)),
            );
          }
        }
      }
      col.append(b);
    }
    if (sameDay(d, now)) {
      const line = el("div", "now");
      line.style.top = hoursOf(now) * HOUR + "px";
      col.append(line);
    }
    dragTimed(col, HOUR, (slot) => ctx.onCreateTimed(d, slot));
    hours.append(col);
  }
  inner.append(hours);
  lastStripH = stripH;
  return stripH;
}

