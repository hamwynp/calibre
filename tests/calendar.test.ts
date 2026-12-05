import { describe, expect, it } from "vitest";
import { jalaliMonthLabel, toJalali } from "../src/jalali";
import { monthCells } from "../src/month";
import { parseRRule, toRRule } from "../src/recurrence";
import { clockOf, lengthOf, slotFromDrag, snapMinutes } from "../src/dragcreate";
import { DEFAULT_SETTINGS, parseSettings } from "../src/store";
import { fmtKey } from "../src/dates";

describe("Shamsi dates", () => {
  it("agrees with the platform's Persian calendar from 2000 to 2060", () => {
    const icu = new Intl.DateTimeFormat("en-US-u-ca-persian-nu-latn", { year: "numeric", month: "numeric", day: "numeric" });
    const wrong: string[] = [];
    for (let d = new Date(2000, 0, 1, 12); d.getFullYear() <= 2060; d.setDate(d.getDate() + 1)) {
      const p = Object.fromEntries(icu.formatToParts(d).map((x) => [x.type, x.value]));
      const j = toJalali(d.getFullYear(), d.getMonth() + 1, d.getDate());
      if (j.join("/") !== `${Number(p.year)}/${Number(p.month)}/${Number(p.day)}`) wrong.push(fmtKey(d));
    }
    expect(wrong).toEqual([]);
  });
  it("labels months with their year", () => {
    expect(jalaliMonthLabel(new Date(2026, 11, 1), new Date(2026, 11, 31), true)).toBe("Azar–Dey 1405");
    expect(jalaliMonthLabel(new Date(2027, 2, 15), new Date(2027, 2, 25), true)).toBe("Esfand 1405–Farvardin 1406");
    expect(jalaliMonthLabel(new Date(2026, 11, 1), new Date(2026, 11, 31))).toBe("Azar–Dey");
  });
});

describe("month grid", () => {
  it("begins on the chosen week start, on or before the 1st", () => {
    const nov = new Date(2026, 10, 15); // November 2026 starts on a Sunday
    expect(fmtKey(monthCells(nov, 0)[0]!)).toBe("2026-11-01");
    expect(fmtKey(monthCells(nov, 1)[0]!)).toBe("2026-10-26");
    expect(fmtKey(monthCells(nov, 6)[0]!)).toBe("2026-10-31");
    expect(monthCells(nov, 1)).toHaveLength(42);
  });
});

describe("repeat rules", () => {
  const start = new Date(2026, 10, 30, 9);
  it("survive a round trip", () => {
    const rec = { freq: "weekly" as const, interval: 2, count: 5 };
    expect(parseRRule(toRRule(rec, false), start)).toEqual({ rec, exotic: false });
  });
  it("flag rules calibre can't show", () => {
    expect(parseRRule("RRULE:FREQ=DAILY;INTERVAL=3", start).exotic).toBe(true);
  });
});

describe("click and drag to create", () => {
  const px = 20; // per hour
  it("turns a click into an hour starting on the half hour", () => {
    expect(slotFromDrag(9.75 * px, 9.75 * px + 2, px)).toEqual({ start: 9 * 60 + 30, len: 60 });
  });
  it("covers the dragged range in quarter hours, in either direction", () => {
    expect(slotFromDrag(9.1 * px, 10.6 * px, px)).toEqual({ start: 9 * 60, len: 105 });
    expect(slotFromDrag(10.6 * px, 9.1 * px, px)).toEqual({ start: 9 * 60, len: 105 });
  });
  it("stays within the day", () => {
    expect(slotFromDrag(24 * px, 24 * px, px)).toEqual({ start: 23 * 60 + 30, len: 60 });
    expect(slotFromDrag(23 * px, 40 * px, px)).toEqual({ start: 23 * 60, len: 60 });
    expect(slotFromDrag(-50, 30, px).start).toBe(0);
  });
  it("writes form fields", () => {
    expect(clockOf(570)).toBe("09:30");
    expect([lengthOf(45), lengthOf(120), lengthOf(65)]).toEqual(["45m", "2h", "1h05"]);
  });
});

describe("settings", () => {
  it("defaults anything missing or invalid", () => {
    expect(parseSettings(null)).toEqual(DEFAULT_SETTINGS);
    expect(parseSettings({ shamsi: false, weekStart: 3, theme: "pink" })).toEqual({ ...DEFAULT_SETTINGS, shamsi: false });
    expect(parseSettings({ weekStart: 6, hour24: true, theme: "light" })).toMatchObject({ weekStart: 6, hour24: true, theme: "light" });
  });
});

describe("dragging an event", () => {
  it("moves in quarter hours, either way", () => {
    expect(snapMinutes(0, 40)).toBe(0);
    expect(snapMinutes(4, 40)).toBe(0); // a shake is not a move
    expect(snapMinutes(10, 40)).toBe(15);
    expect(snapMinutes(-21, 40)).toBe(-30);
    expect(snapMinutes(40, 40)).toBe(60);
  });
});
