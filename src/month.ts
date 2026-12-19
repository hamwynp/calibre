import type { CalEvent, Task } from "./types";
import { addDays, fmtTime, sameDay, startOfDay, weekDayNames, weekStartOf, type WeekStart } from "./dates";
import { dayBalls, dayKey, tasksByDay } from "./tasks";
import { jalaliOf } from "./jalali";
import { navKey } from "./nav";
import { textOn } from "./colors";
import { inStrip } from "./layout";
import { $, el } from "./ui";

export interface MonthCtx {
  /** Any date in the month to show. */
  anchor: Date;
  events: CalEvent[];
  tasks: Task[];
  colorOf: (ev: CalEvent) => string;
  now: Date;
  shamsi: boolean;
  weekStart: WeekStart;
  /** Outline the selected day (`anchor`). */
  showPicked?: boolean;
  /** Key (see nav.ts) of the event the keyboard cursor is on. */
  cursor?: string | null;
  /** Right-click on an event chip. */
  onEventMenu?: (ev: CalEvent, x: number, y: number) => void;
  /** Left-click on an event chip, as drawn on `day`. */
  onEventOpen: (ev: CalEvent, day: Date) => void;
  /** Clicking a day cell. */
  onPick: (d: Date) => void;
}

/** The 42 cells of a month grid, from the week start on or before the 1st. */
export function monthCells(anchor: Date, weekStart: WeekStart): Date[] {
  const start = weekStartOf(new Date(anchor.getFullYear(), anchor.getMonth(), 1), weekStart);
  return Array.from({ length: 42 }, (_, i) => addDays(start, i));
}

/**
 * Monthly overview, like the dashboard's: date number + small Shamsi day, task priority
 * balls (main = highest priority, lower ones peek out, hollow ring = overdue), a today pill.
 * Events show as chips (all-day solid, timed tinted with their start time) that fill the cell;
 * what does not fit becomes "+N more". Click a chip to open it. With `showPicked` the day at
 * `anchor` is outlined (h j k l move it) unless the Tab cursor is on an event.
 */
export function renderMonth(ctx: MonthCtx): void {
  const root = $<HTMLDivElement>("monthview");
  const byDay = tasksByDay(ctx.tasks);
  const month = ctx.anchor.getMonth();

  const head = el("div", "mhead");
  for (const d of weekDayNames(ctx.weekStart)) head.append(el("span", "", d.slice(0, 2)));

  const grid = el("div", "mgrid");
  for (const d of monthCells(ctx.anchor, ctx.weekStart)) {
    const today = sameDay(d, ctx.now);
    const picked = ctx.showPicked && !ctx.cursor && sameDay(d, ctx.anchor);
    const cell = el("div", "mc" + (d.getMonth() === month ? "" : " out") + (picked ? " picked" : ""));
    cell.addEventListener("click", () => ctx.onPick(d));

    const stack = el("div", "mstack" + (today ? " today" : ""));
    stack.append(el("span", "mnum", String(d.getDate())));
    if (ctx.shamsi) stack.append(el("span", "msham", String(jalaliOf(d)[2])));
    cell.append(stack);

    const balls = dayBalls(byDay.get(dayKey(d)), ctx.now).reverse();
    if (balls.length) {
      const row = el("div", "balls");
      balls.forEach((b, i) => {
        const last = balls.length - 1;
        const ball = el("i", i === last ? "b0" : i === last - 1 ? "b1" : "b2");
        if (b.overdue) {
          ball.style.border = `1.5px solid ${b.color}`;
        } else {
          ball.style.background = b.color;
        }
        row.append(ball);
      });
      cell.append(row);
    }

    const day = startOfDay(d);
    const next = addDays(day, 1);
    const todays = ctx.events
      .filter((ev) => ev.end > day && ev.start < next)
      .sort((a, b) => Number(inStrip(b)) - Number(inStrip(a)) || a.start.getTime() - b.start.getTime());
    if (todays.length) {
      const list = el("div", "mevs");
      for (const ev of todays) {
        const color = ctx.colorOf(ev);
        const long = inStrip(ev);
        const chip = el("div", "mev" + (long ? " allday" : "") + (ctx.cursor && navKey(ev, day) === ctx.cursor ? " kcur" : ""));
        chip.title = ev.title + (ev.allDay ? "" : "\n" + fmtTime(ev.start) + " – " + fmtTime(ev.end));
        if (long) {
          chip.style.background = color;
          chip.style.color = textOn(color);
        } else {
          chip.style.background = `color-mix(in srgb, ${color} 24%, transparent)`;
          chip.style.borderLeftColor = color;
          chip.append(el("small", "", fmtTime(ev.start)));
        }
        chip.append((ev.recurring ? "↻ " : "") + ev.title);
        chip.addEventListener("click", (e) => {
          e.stopPropagation(); // not a click on the day
          ctx.onEventOpen(ev, day);
        });
        chip.addEventListener("contextmenu", (e) => {
          e.preventDefault();
          e.stopPropagation();
          ctx.onEventMenu?.(ev, e.clientX, e.clientY);
        });
        list.append(chip);
      }
      cell.append(list);
    }
    grid.append(cell);
  }
  root.replaceChildren(head, grid);
  fitChips(grid);
}

const CHIP_H = 15; // chip height + gap, px

/** Hide the chips that do not fit in each cell and replace the last visible one with "+N more". */
function fitChips(grid: HTMLElement): void {
  // measure every cell first, then change them: reading after each change would lay the page out again per cell
  const lists = [...grid.querySelectorAll<HTMLElement>(".mevs")];
  const rooms = lists.map((list) => list.parentElement!.getBoundingClientRect().bottom - list.getBoundingClientRect().top);
  for (const [i, list] of lists.entries()) {
    const cap = Math.max(1, Math.floor(rooms[i]! / CHIP_H));
    const chips = [...list.children] as HTMLElement[];
    if (chips.length <= cap) continue;
    const keep = Math.max(0, cap - 1);
    let shown = chips.slice(0, keep);
    // the cursor's chip must never hide behind "+N more": it takes the last visible slot
    const sel = chips.find((c) => c.classList.contains("kcur"));
    if (sel && !shown.includes(sel)) shown = [...shown.slice(0, Math.max(0, keep - 1)), sel];
    for (const c of chips) if (!shown.includes(c)) c.remove();
    list.replaceChildren(...shown, el("div", "mmore", `+${chips.length - shown.length} more`));
  }
}