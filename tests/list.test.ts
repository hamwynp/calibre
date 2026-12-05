import { describe, expect, it } from "vitest";
import { buildRows } from "../src/list";
import { keyOf } from "../src/ui";
import type { CalEvent, Task } from "../src/types";

const now = new Date(2026, 11, 5, 10, 0); // Sat Dec 5 2026, 10am
const day = (d: number, h = 0, m = 0) => new Date(2026, 11, d, h, m);
const ev = (id: string, start: Date, end: Date, allDay = false): CalEvent => ({ id, title: id, calendarId: "c", start, end, allDay });
const rows = (events: CalEvent[], tasks: Task[] = []) => buildRows(events, tasks, new Set(), now, () => "#fff", "#000");

describe("list view", () => {
  it("lists an all-day event that started before today and is still going, under today", () => {
    const [r] = rows([ev("Trip", day(3), day(8), true)]);
    expect(r?.title).toBe("Trip");
    expect(r?.dayKey).toBe("2026-12-05");
    expect(r?.sub).toBe("All day · until Dec 7");
  });

  it("drops events that are over", () => {
    expect(rows([ev("Yesterday", day(4), day(5), true), ev("Earlier", day(5, 8), day(5, 9))]).map((r) => r.title)).toEqual(["Earlier"]);
    expect(rows([ev("Last week", day(1, 9), day(1, 10))])).toEqual([]);
  });

  it("keeps task days that come after the last event", () => {
    const tasks: Task[] = [{ id: "t", title: "Essay", due: day(12), priority: "H" }];
    expect(rows([ev("Tomorrow", day(6, 9), day(6, 10))], tasks).map((r) => r.title)).toEqual(["Tomorrow", "1 task due"]);
  });

  it("shows a time range for timed events", () => {
    expect(rows([ev("Talk", day(6, 9), day(6, 10, 30))])[0]?.sub).toBe("9am – 10:30am");
  });
});

describe("shortcuts on other keyboard layouts", () => {
  it("reads a Persian letter as the US key in the same place", () => {
    expect(keyOf({ key: "ا", code: "KeyH", shiftKey: false })).toBe("h");
    expect(keyOf({ key: "آ", code: "KeyH", shiftKey: true })).toBe("H");
    expect(keyOf({ key: "۰", code: "Digit0", shiftKey: false })).toBe("0");
  });

  it("leaves ASCII and named keys alone", () => {
    expect(keyOf({ key: "l", code: "KeyL", shiftKey: false })).toBe("l");
    expect(keyOf({ key: "q", code: "KeyA", shiftKey: false })).toBe("q"); // AZERTY: the letter, not the place
    expect(keyOf({ key: "Enter", code: "Enter", shiftKey: false })).toBe("Enter");
  });
});

import { stripItems, timedItems } from "../src/layout";

describe("long timed events", () => {
  const trip = { id: "t", title: "Trip", calendarId: "c", start: new Date(2026, 11, 4, 18), end: new Date(2026, 11, 6, 12), allDay: false };
  const fmt = () => "";
  it("go in the all-day strip of every day they cover, not on the grid", () => {
    for (const d of [4, 5, 6]) {
      expect(stripItems([trip], [], new Date(2026, 11, d), () => "#fff")).toHaveLength(1);
      expect(timedItems([trip], [], new Date(2026, 11, d), () => "#fff", fmt, 0.5)).toHaveLength(0);
    }
    expect(stripItems([trip], [], new Date(2026, 11, 7), () => "#fff")).toHaveLength(0);
    expect(stripItems([trip], [], new Date(2026, 11, 4), () => "#fff")[0]!.title).toBe("6pm Trip");
  });
  it("leave shorter overnight events on the grid", () => {
    const night = { ...trip, end: new Date(2026, 11, 5, 2) };
    expect(stripItems([night], [], new Date(2026, 11, 4), () => "#fff")).toHaveLength(0);
    expect(timedItems([night], [], new Date(2026, 11, 5), () => "#fff", fmt, 0.5)).toHaveLength(1);
  });
});
