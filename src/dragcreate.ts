import { pad2 } from "./dates";
import { el } from "./ui";

const SNAP = 15; // minutes
const CLICK_LEN = 60;
const CLICK_PX = 5;
const DAY_MIN = 24 * 60;

/** A timed slot: minutes from midnight and length in minutes. */
export interface TimeSlot {
  start: number;
  len: number;
}

/**
 * The slot for a press at `y0` px and release at `y1` px below midnight, with `hourPx` per hour.
 * A click gives the half hour under it, one hour long; a drag covers what was dragged over,
 * snapped outward to quarter hours.
 */
export function slotFromDrag(y0: number, y1: number, hourPx: number): TimeSlot {
  const at = (y: number): number => Math.max(0, Math.min(DAY_MIN, (y / hourPx) * 60));
  if (Math.abs(y1 - y0) < CLICK_PX) return { start: Math.min(DAY_MIN - 30, Math.floor(at(y0) / 30) * 30), len: CLICK_LEN };
  const start = Math.min(DAY_MIN - SNAP, Math.floor(at(Math.min(y0, y1)) / SNAP) * SNAP);
  const end = Math.max(start + SNAP, Math.ceil(at(Math.max(y0, y1)) / SNAP) * SNAP);
  return { start, len: end - start };
}

export const clockOf = (minutes: number): string => `${pad2(Math.floor(minutes / 60))}:${pad2(minutes % 60)}`;
/** A length as the form writes it: "45m", "2h", "1h30". */
export const lengthOf = (minutes: number): string => (minutes < 60 ? `${minutes}m` : `${Math.floor(minutes / 60)}h${minutes % 60 ? pad2(minutes % 60) : ""}`);

let active = false;
/** True while the mouse is dragging out a new event (re-rendering would cut the drag off). */
export const dragging = (): boolean => active;

/** Follow the mouse from `down` until release; Esc or leaving the window cancels. */
function track(down: MouseEvent, move: (e: MouseEvent) => void, done: (e: MouseEvent) => void, cleanup: () => void): void {
  if (down.button !== 0 || active) return;
  down.preventDefault(); // no text selection while dragging
  active = true;
  const stop = new AbortController();
  const opts = { capture: true, signal: stop.signal };
  const end = () => {
    stop.abort();
    active = false;
    cleanup();
  };
  document.addEventListener(
    "mousemove",
    // no button held any more: the release happened somewhere we didn't hear about it
    (e) => (e.buttons === 0 ? end() : move(e)),
    opts,
  );
  document.addEventListener(
    "mouseup",
    (e) => {
      if (e.button !== 0) return;
      end();
      done(e);
    },
    opts,
  );
  document.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "Escape") end();
      e.preventDefault();
      e.stopPropagation();
    },
    opts,
  );
  window.addEventListener("blur", end, { signal: stop.signal });
  move(down);
}

/** Click or drag an empty part of a day column to create a timed event. */
export function dragTimed(col: HTMLElement, hourPx: number, create: (slot: TimeSlot) => void): void {
  col.addEventListener("mousedown", (down) => {
    if ((down.target as HTMLElement).closest(".ev")) return;
    const y = (e: MouseEvent): number => e.clientY - col.getBoundingClientRect().top;
    const y0 = y(down);
    const ghost = el("div", "ghost");
    track(
      down,
      (e) => {
        const s = slotFromDrag(y0, y(e), hourPx);
        ghost.style.top = (s.start / 60) * hourPx + "px";
        ghost.style.height = (s.len / 60) * hourPx + "px";
        ghost.textContent = `${clockOf(s.start)} · ${lengthOf(s.len)}`;
        if (!ghost.isConnected) col.append(ghost);
      },
      (e) => create(slotFromDrag(y0, y(e), hourPx)),
      () => ghost.remove(),
    );
  });
}

/** Click an empty all-day cell, or drag across several, to create an all-day event. */
export function dragAllDay(cells: HTMLElement[], create: (first: number, last: number) => void): void {
  cells.forEach((cell, from) => {
    cell.addEventListener("mousedown", (down) => {
      if ((down.target as HTMLElement).closest(".chip, .more")) return;
      const under = (e: MouseEvent): number => {
        const i = cells.findIndex((c) => e.clientX < c.getBoundingClientRect().right);
        return i < 0 ? cells.length - 1 : i;
      };
      const mark = (a: number, b: number) => cells.forEach((c, i) => c.classList.toggle("picking", i >= a && i <= b));
      track(
        down,
        (e) => mark(Math.min(from, under(e)), Math.max(from, under(e))),
        (e) => create(Math.min(from, under(e)), Math.max(from, under(e))),
        () => mark(1, 0),
      );
    });
  });
}
