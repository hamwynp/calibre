import { describe, expect, it } from "vitest";
import { parseQuick } from "../src/quickadd";

const now = new Date(2026, 11, 5, 10, 0); // Saturday Dec 5 2026, 10am
const q = (s: string) => parseQuick(s, now);
const hm = (d: Date) => `${d.getMonth() + 1}/${d.getDate()} ${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`;

describe("quick add", () => {
  it("reads a weekday, a time and a length", () => {
    const e = q("Lunch with Sam fri 1pm for 2h");
    expect(e.title).toBe("Lunch with Sam");
    expect(hm(e.start)).toBe("12/11 13:00");
    expect(hm(e.end)).toBe("12/11 15:00");
    expect(e.allDay).toBe(false);
  });

  it("is an all-day event today without a time", () => {
    const e = q("Laundry");
    expect(e.allDay).toBe(true);
    expect(hm(e.start)).toBe("12/5 0:00");
    expect(hm(e.end)).toBe("12/6 0:00");
  });

  it("reads time ranges", () => {
    expect(hm(q("Exam tomorrow 9-11am").start)).toBe("12/6 9:00");
    expect(hm(q("Exam tomorrow 9-11am").end)).toBe("12/6 11:00");
    expect(hm(q("Talk 1-3pm").start)).toBe("12/5 13:00");
    expect(hm(q("Shift 11-1pm").start)).toBe("12/5 11:00");
    expect(hm(q("Call from 2pm to 3:30pm").end)).toBe("12/5 15:30");
    expect(hm(q("Party 10pm-1am").end)).toBe("12/6 1:00");
    expect(q("Party 10pm-1am").title).toBe("Party");
  });

  it("reads 'at 5' as the afternoon and keeps plain numbers in the title", () => {
    expect(hm(q("Gym at 5").start)).toBe("12/5 17:00");
    expect(q("Gym at 5").title).toBe("Gym");
    expect(q("Read chapter 4").title).toBe("Read chapter 4");
    expect(q("Read chapter 4").allDay).toBe(true);
  });

  it("reads dates", () => {
    expect(hm(q("Dentist dec 8 10am").start)).toBe("12/8 10:00");
    expect(hm(q("Dentist 8th dec").start)).toBe("12/8 0:00");
    expect(hm(q("Trip 2027-01-03").start)).toBe("1/3 0:00");
    expect(q("Trip 2027-01-03").start.getFullYear()).toBe(2027);
    expect(hm(q("Renew nov 2").start)).toBe("11/2 0:00"); // passed this year: next year
    expect(q("Renew nov 2").start.getFullYear()).toBe(2027);
    expect(hm(q("Call in 3 days").start)).toBe("12/8 0:00");
    expect(hm(q("Brunch sat 11am").start)).toBe("12/5 11:00"); // today is saturday
    expect(hm(q("Brunch next sat 11am").start)).toBe("12/12 11:00");
  });

  it("reads the calendar, repeat and all day", () => {
    const e = q("Signals lecture mon 9am for 90 min #uni every week");
    expect(e.calendar).toBe("uni");
    expect(e.recurrence).toEqual({ freq: "weekly", interval: 1 });
    expect(hm(e.end)).toBe("12/7 10:30");
    expect(e.title).toBe("Signals lecture");
    expect(q("Standup every weekday 9:30am").recurrence).toEqual({ freq: "weekdays", interval: 1 });
    expect(q("Payday every 2 weeks").recurrence).toEqual({ freq: "weekly", interval: 2 });
    expect(q("Conference dec 14 for 3 days").end.getDate()).toBe(17);
    expect(q("Holiday tomorrow 3pm all day").allDay).toBe(true);
  });
});

import { findCalendar, rankResults } from "../src/palette";

describe("quick add calendar and search order", () => {
  const cals = [
    { id: "1", name: "Personal", color: "", writable: true },
    { id: "2", name: "University", color: "", writable: true },
    { id: "3", name: "Uni clubs", color: "", writable: true },
  ];
  it("finds a calendar by its name, its start, or a part of it", () => {
    expect(findCalendar(cals, "uni")?.id).toBe("2");
    expect(findCalendar(cals, "uni-clubs")?.id).toBe("3");
    expect(findCalendar(cals, "sonal")?.id).toBe("1");
    expect(findCalendar(cals, "work")).toBeUndefined();
  });
  it("lists upcoming results first, then past ones from the latest", () => {
    const ev = (id: string, d: number) => ({ id, title: id, calendarId: "1", start: new Date(2026, 11, d, 9), end: new Date(2026, 11, d, 10), allDay: false });
    expect(rankResults([ev("old", 1), ev("soon", 6), ev("later", 9), ev("recent", 4)], now).map((e) => e.id)).toEqual(["soon", "later", "recent", "old"]);
  });
});
