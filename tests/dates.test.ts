import { afterEach, describe, expect, it } from "vitest";
import { addMonths, fmtKey, fmtTime, formLength, parseDays, parseDuration, parseGoto, parseTime, rollover, setHour24, weekDayNames, weekStartOf } from "../src/dates";

const day = (y: number, m: number, d: number) => new Date(y, m - 1, d);
const key = (d: Date | null) => d && fmtKey(d);

describe("weeks", () => {
  // 2026-11-30 is a Monday
  it("starts the week on the chosen day", () => {
    expect(key(weekStartOf(day(2026, 12, 3), 1))).toBe("2026-11-30");
    expect(key(weekStartOf(day(2026, 12, 3), 0))).toBe("2026-11-29");
    expect(key(weekStartOf(day(2026, 12, 3), 6))).toBe("2026-11-28");
  });
  it("keeps a day that is itself the week start", () => {
    expect(key(weekStartOf(day(2026, 11, 28), 6))).toBe("2026-11-28");
  });
  it("names the days in that order", () => {
    expect(weekDayNames(6)).toEqual(["Sat", "Sun", "Mon", "Tue", "Wed", "Thu", "Fri"]);
  });
});

describe("lengths", () => {
  it("does not read a time length as a number of days", () => {
    expect(parseDays("1h", 1)).toBe(-1);
    expect(parseDays("45m", 1)).toBe(-1);
    expect(parseDays("0", 1)).toBe(-1);
    expect(parseDays("3", 1)).toBe(3);
    expect(parseDays("3d", 1)).toBe(3);
    expect(parseDays("", 1)).toBe(1);
    expect(parseDuration("1h30", 60)).toBe(90);
  });
  it("uses the default when an untouched length changes unit", () => {
    // timed -> all day: "1h" must not become 60 days
    expect(formLength("1h", true, { start: "09:00", len: "1h" })).toBe(1);
    // all day -> timed: "3" days must not become 3 minutes
    expect(formLength("3", false, { start: "", len: "3" })).toBe(60);
  });
  it("reads a length the user typed after switching", () => {
    expect(formLength("2", true, { start: "09:00", len: "1h" })).toBe(2);
    expect(formLength("45m", false, { start: "", len: "3" })).toBe(45);
  });
  it("rejects a time length for a new all-day event", () => {
    expect(formLength("1h", true, null)).toBe(-1);
  });
});

describe("clock", () => {
  afterEach(() => setHour24(false));
  it("shows 12 or 24 hour times", () => {
    const t = new Date(2026, 0, 1, 14, 5);
    expect(fmtTime(t)).toBe("2:05pm");
    setHour24(true);
    expect(fmtTime(t)).toBe("14:05");
  });
  it("parses typed times", () => {
    expect(parseTime("2:30pm")).toEqual({ h: 14, m: 30 });
    expect(parseTime("")).toBe("");
    expect(parseTime("25:00")).toBeNull();
  });
});

describe("go to date", () => {
  const today = day(2026, 11, 30);
  const viewing = day(2027, 3, 10);
  const go = (s: string) => key(parseGoto(s, viewing, today));
  it("reads dates relative to what is on screen", () => {
    expect(go("2026-12-08")).toBe("2026-12-08");
    expect(go("01-05")).toBe("2027-01-05");
    expect(go("15")).toBe("2027-03-15");
  });
  it("reads offsets from today", () => {
    expect(go("+2")).toBe("2026-12-02");
    expect(go("-1")).toBe("2026-11-29");
    expect(go("yesterday")).toBe("2026-11-29");
    expect(go("tomorrow")).toBe("2026-12-01");
  });
  it("rejects nonsense", () => {
    for (const s of ["", "32", "13-01", "soon"]) expect(parseGoto(s, viewing, today)).toBeNull();
  });
});

describe("months", () => {
  it("clamps to the end of a shorter month", () => {
    expect(key(addMonths(day(2027, 1, 31), 1))).toBe("2027-02-28");
    expect(key(addMonths(day(2027, 1, 15), -1))).toBe("2026-12-15");
  });
});

describe("midnight rollover", () => {
  const sun = day(2026, 11, 29);
  const mon = day(2026, 11, 30);
  const tue = day(2026, 12, 1);
  it("follows today in the day view", () => {
    expect(key(rollover("day", mon, mon, tue, 1))).toBe("2026-12-01");
  });
  it("stays on a day you navigated to", () => {
    expect(key(rollover("day", day(2026, 12, 20), mon, tue, 1))).toBe("2026-12-20");
  });
  it("moves to the new week only if it was showing the current one", () => {
    expect(key(rollover("week", day(2026, 11, 25), sun, mon, 1))).toBe("2026-11-30");
    expect(key(rollover("week", day(2026, 11, 10), sun, mon, 1))).toBe("2026-11-10");
  });
  it("leaves a selected day alone while the week or month stays the same", () => {
    expect(key(rollover("week", day(2026, 12, 3), mon, tue, 1))).toBe("2026-12-03");
    expect(key(rollover("month", day(2026, 11, 3), sun, mon, 1))).toBe("2026-11-03");
  });
  it("turns the month page", () => {
    expect(key(rollover("month", day(2026, 11, 3), mon, tue, 1))).toBe("2026-12-01");
  });
});
