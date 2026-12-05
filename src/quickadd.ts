import type { Recurrence } from "./types";
import { addDays, startOfDay } from "./dates";

/** What a one-line quick add ("lunch with Sam fri 1pm for 2h #uni every week") means. */
export interface QuickEvent {
  title: string;
  start: Date;
  /** Exclusive end (the day after the last day for all-day events). */
  end: Date;
  allDay: boolean;
  /** Text after "#": matched against calendar names by the caller. */
  calendar: string | null;
  recurrence: Recurrence | null;
}

const WEEKDAYS = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const MONTHS = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/** "fri", "friday", "thurs" -> 5; else -1. */
function weekdayOf(w: string): number {
  if (w.length < 3) return -1;
  return WEEKDAYS.findIndex((d) => w.startsWith(d) && /^[a-z]+$/.test(w) && ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sunday", "monday", "tuesday", "tues", "wednesday", "wednes", "thursday", "thur", "thurs", "friday", "saturday"].includes(w));
}

/** "dec", "december", "sept" -> 11; else -1. */
function monthOf(w: string): number {
  if (w.length < 3) return -1;
  const i = MONTHS.findIndex((m) => w.startsWith(m));
  if (i < 0) return -1;
  const full = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"][i]!;
  return full.startsWith(w) || w === "sept" ? i : -1;
}

/** "1pm", "1:30pm", "13:00", "noon", "midnight", "9am" -> minutes after midnight; "5" only if `bare`. */
function timeOf(w: string, bare = false, pmHint = false): number | null {
  if (w === "noon") return 12 * 60;
  if (w === "midnight") return 0;
  const m = w.match(/^(\d{1,2})(?::(\d{2}))?(am|pm|a|p)?$/);
  if (!m) return null;
  let h = +m[1]!;
  const mi = m[2] ? +m[2] : 0;
  const ap = m[3]?.[0];
  if (!ap && !m[2] && !bare) return null; // a bare number is not a time unless after "at"
  if (h > 23 || mi > 59) return null;
  if (ap) {
    if (h < 1 || h > 12) return null;
    if (ap === "p" && h < 12) h += 12;
    if (ap === "a" && h === 12) h = 0;
  } else if (!m[2] && pmHint && h >= 1 && h <= 7) h += 12; // "at 5" means 5pm
  return h * 60 + mi;
}

/** "2h", "90m", "1h30", "45min" -> minutes; "3d" -> days. */
function lengthOf(w: string): { min?: number; days?: number } | null {
  let m = w.match(/^(\d+)d(?:ays?)?$/);
  if (m) return { days: +m[1]! };
  m = w.match(/^(?:(\d+(?:\.\d+)?)h(?:rs?|ours?)?)?(?:(\d+)m(?:in(?:s|utes?)?)?)?$/);
  if (m && (m[1] || m[2])) return { min: Math.round((m[1] ? parseFloat(m[1]) * 60 : 0) + (m[2] ? +m[2] : 0)) };
  m = w.match(/^(\d+)h(\d{2})$/);
  if (m) return { min: +m[1]! * 60 + +m[2]! };
  return null;
}

const UNIT_MIN: Record<string, number> = { m: 1, min: 1, mins: 1, minute: 1, minutes: 1, h: 60, hr: 60, hrs: 60, hour: 60, hours: 60 };
const UNIT_DAY: Record<string, number> = { d: 1, day: 1, days: 1, w: 7, week: 7, weeks: 7 };

const REPEATS: Record<string, Recurrence> = {
  daily: { freq: "daily", interval: 1 },
  weekly: { freq: "weekly", interval: 1 },
  monthly: { freq: "monthly", interval: 1 },
  yearly: { freq: "yearly", interval: 1 },
  annually: { freq: "yearly", interval: 1 },
  biweekly: { freq: "weekly", interval: 2 },
  weekdays: { freq: "weekdays", interval: 1 },
};

/**
 * Read a quick-add line. Words that set the date, time, length, calendar or repeat are taken out;
 * the rest is the title. With a time and no date it is today; with neither it is an all-day event today.
 *
 * Dates: today, tomorrow (tmr), a weekday (fri, next fri), dec 8 / 8 dec, 2026-12-08, 12-08, +3,
 * in 3 days. Times: 1pm, 13:00, noon, at 5 (pm), 1-3pm, 1pm to 2:30pm. Length: for 2h, for 90 min,
 * for 3 days. Calendar: #name. Repeat: every day / weekday / week / 2 weeks / month / year, daily...
 */
export function parseQuick(input: string, now: Date): QuickEvent {
  const raw = input.trim().split(/\s+/).filter(Boolean);
  const words = raw.map((w) => w.toLowerCase().replace(/[,.;]+$/, ""));
  const used = new Array<boolean>(raw.length).fill(false);
  const take = (i: number, n = 1) => {
    for (let k = i; k < i + n; k++) used[k] = true;
  };
  const today = startOfDay(now);

  let date: Date | null = null;
  let startMin: number | null = null;
  let endMin: number | null = null;
  let lenMin: number | null = null;
  let lenDays: number | null = null;
  let allDay = false;
  let calendar: string | null = null;
  let recurrence: Recurrence | null = null;

  for (let i = 0; i < words.length; i++) {
    if (used[i]) continue;
    const w = words[i]!;
    const nx = words[i + 1] ?? "";
    const nx2 = words[i + 2] ?? "";

    if (w.startsWith("#") && w.length > 1) {
      calendar = raw[i]!.slice(1);
      take(i);
      continue;
    }
    if ((w === "all" && nx === "day") || w === "allday" || w === "all-day") {
      allDay = true;
      take(i, w === "all" ? 2 : 1);
      continue;
    }
    // repeat
    if (REPEATS[w]) {
      recurrence = { ...REPEATS[w]! };
      take(i);
      continue;
    }
    if (w === "every" || w === "each") {
      const n = parseInt(nx, 10);
      const unit = Number.isFinite(n) ? nx2 : nx;
      const k = Number.isFinite(n) ? n : unit === "other" ? 2 : 1;
      const u = unit === "other" ? nx2 : unit;
      const span = Number.isFinite(n) || unit === "other" ? 3 : 2;
      const freq = /^days?$/.test(u) ? "daily" : /^weekdays?$/.test(u) ? "weekdays" : /^weeks?$/.test(u) ? "weekly" : /^months?$/.test(u) ? "monthly" : /^years?$/.test(u) ? "yearly" : null;
      if (freq) {
        recurrence = { freq, interval: freq === "weekdays" ? 1 : k };
        take(i, span);
        continue;
      }
      const wd = weekdayOf(nx);
      if (wd >= 0) {
        // "every friday": weekly, starting on the next friday
        recurrence = { freq: "weekly", interval: 1 };
        date ??= addDays(today, (wd - today.getDay() + 7) % 7);
        take(i, 2);
        continue;
      }
    }
    // length: "for 2h", "for 2 hours", "for 3 days"
    if (w === "for") {
      const l = lengthOf(nx);
      if (l) {
        if (l.min !== undefined) lenMin = l.min;
        else lenDays = l.days!;
        take(i, 2);
        continue;
      }
      const n = parseFloat(nx);
      if (Number.isFinite(n) && (UNIT_MIN[nx2] || UNIT_DAY[nx2])) {
        if (UNIT_MIN[nx2]) lenMin = Math.round(n * UNIT_MIN[nx2]!);
        else lenDays = Math.round(n * UNIT_DAY[nx2]!);
        take(i, 3);
        continue;
      }
    }
    // dates
    if (w === "today" || w === "tonight") {
      date = today;
      if (w === "tonight" && startMin === null) startMin = 20 * 60;
      take(i);
      continue;
    }
    if (w === "tomorrow" || w === "tmr" || w === "tmrw" || w === "tomorow") {
      date = addDays(today, 1);
      take(i);
      continue;
    }
    if (w === "in" && /^\d+$/.test(nx) && UNIT_DAY[nx2]) {
      date = addDays(today, +nx * UNIT_DAY[nx2]!);
      take(i, 3);
      continue;
    }
    if ((w === "next" || w === "this" || w === "on") && weekdayOf(nx) >= 0) {
      // "fri" / "on fri" / "this fri": the coming one (today if it is friday); "next fri": never today
      let d = (weekdayOf(nx) - today.getDay() + 7) % 7;
      if (w === "next" && d === 0) d = 7;
      date = addDays(today, d);
      take(i, 2);
      continue;
    }
    if (weekdayOf(w) >= 0) {
      date = addDays(today, (weekdayOf(w) - today.getDay() + 7) % 7);
      take(i);
      continue;
    }
    let m = w.match(/^(\d{4})-(\d{1,2})-(\d{1,2})$/);
    if (m) {
      date = new Date(+m[1]!, +m[2]! - 1, +m[3]!);
      take(i);
      continue;
    }
    m = w.match(/^(\d{1,2})-(\d{1,2})$/);
    if (m && +m[1]! <= 12 && +m[2]! <= 31) {
      date = upcoming(today, +m[1]! - 1, +m[2]!);
      take(i);
      continue;
    }
    m = w.match(/^\+(\d+)$/);
    if (m) {
      date = addDays(today, +m[1]!);
      take(i);
      continue;
    }
    const mo = monthOf(w);
    const dayNum = (s: string): number => {
      const x = s.match(/^(\d{1,2})(?:st|nd|rd|th)?$/);
      return x && +x[1]! >= 1 && +x[1]! <= 31 ? +x[1]! : 0;
    };
    if (mo >= 0 && dayNum(nx)) {
      date = upcoming(today, mo, dayNum(nx));
      take(i, 2);
      continue;
    }
    if (dayNum(w) && monthOf(nx) >= 0) {
      // "8 dec", "8th december"
      date = upcoming(today, monthOf(nx), dayNum(w));
      take(i, 2);
      continue;
    }
    // time ranges: "1-3pm", "1pm-3pm", "13:00-14:30", "from 1pm to 3pm", "1pm to 3pm"
    m = w.match(/^([\d:]+(?:am|pm|a|p)?)-([\d:]+(?:am|pm|a|p)?)$/);
    if (m) {
      const r = range(m[1]!, m[2]!);
      if (r) {
        [startMin, endMin] = r;
        take(i);
        continue;
      }
    }
    const from = w === "from" || w === "at" ? 1 : 0;
    const a = words[i + from] ?? "";
    if ((words[i + from + 1] === "to" || words[i + from + 1] === "until" || words[i + from + 1] === "-") && words[i + from + 2]) {
      const r = range(a, words[i + from + 2]!);
      if (r) {
        [startMin, endMin] = r;
        take(i, from + 3);
        continue;
      }
    }
    const t = timeOf(a, from === 1 && w === "at", w === "at");
    if (t !== null && (from === 0 || w === "at")) {
      startMin = t;
      take(i, from + 1);
      continue;
    }
  }

  // "at"/"on"/"from" left dangling at the edges of what was taken out
  const titleWords = raw.filter((_, i) => !used[i]);
  while (titleWords.length && ["at", "on", "from", "for", "-"].includes(titleWords[titleWords.length - 1]!.toLowerCase())) titleWords.pop();
  const title = titleWords.join(" ").trim();

  const day = date ?? today;
  if (startMin === null || allDay) {
    const start = day;
    return { title, start, end: addDays(start, lenDays ?? 1), allDay: true, calendar, recurrence };
  }
  const start = new Date(day.getFullYear(), day.getMonth(), day.getDate(), Math.floor(startMin / 60), startMin % 60);
  let minutes = lenMin ?? (lenDays ? lenDays * 1440 : 60);
  if (endMin !== null) minutes = endMin > startMin ? endMin - startMin : endMin + 1440 - startMin;
  return { title, start, end: new Date(start.getTime() + minutes * 60_000), allDay: false, calendar, recurrence };
}

/** month/day this year, or next year if that day has passed. */
function upcoming(today: Date, month: number, day: number): Date {
  const d = new Date(today.getFullYear(), month, day);
  return d < today ? new Date(today.getFullYear() + 1, month, day) : d;
}

/** "1", "3pm" -> [13:00, 15:00]: an am/pm on either end applies to a bare other end. */
function range(a: string, b: string): [number, number] | null {
  const ap = (s: string) => s.match(/(am|pm|a|p)$/)?.[1] ?? "";
  const sa = ap(a) || ap(b);
  const s = timeOf(a + (ap(a) || /:/.test(a) ? "" : sa), true);
  const e = timeOf(b + (ap(b) || /:/.test(b) ? "" : sa), true);
  if (s === null || e === null) return null;
  // "11-1pm": 11am to 1pm
  if (!ap(a) && ap(b) === "pm" && s >= 12 * 60 && s > e) return [s - 12 * 60, e];
  return [s, e];
}
