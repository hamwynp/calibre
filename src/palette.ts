import type { CalEvent, Calendar, NewEvent } from "./types";
import { parseQuick } from "./quickadd";
import { whenText } from "./details";
import { REPEAT_OPTIONS } from "./recurrence";
import { $, el } from "./ui";

/** A one-line box over the app (search or quick add): Esc closes, clicks outside close. */
function box(id: string): { overlay: HTMLDivElement; input: HTMLInputElement; list: HTMLDivElement; status: HTMLElement; open: () => void; close: () => void; isOpen: () => boolean } {
  const overlay = $<HTMLDivElement>(id);
  const input = $<HTMLInputElement>(id + "-input");
  const list = $<HTMLDivElement>(id + "-list");
  const status = $<HTMLElement>(id + "-status");
  const close = () => {
    input.blur();
    overlay.hidden = true;
  };
  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay) close();
  });
  return {
    overlay,
    input,
    list,
    status,
    close,
    isOpen: () => !overlay.hidden,
    open: () => {
      input.value = "";
      status.textContent = "";
      status.classList.remove("err");
      list.replaceChildren();
      overlay.hidden = false;
      input.focus();
    },
  };
}

const matches = (ev: CalEvent, words: string[]): boolean => {
  const text = [ev.title, ev.location, ev.description].filter(Boolean).join(" ").toLowerCase();
  return words.every((w) => text.includes(w));
};

/** Upcoming first (soonest first), then past ones (latest first). */
export function rankResults(events: CalEvent[], now: Date): CalEvent[] {
  const seen = new Set<string>();
  const unique = events.filter((e) => !seen.has(e.id + e.start.getTime()) && seen.add(e.id + e.start.getTime()));
  const upcoming = unique.filter((e) => e.end > now).sort((a, b) => a.start.getTime() - b.start.getTime());
  const past = unique.filter((e) => e.end <= now).sort((a, b) => b.start.getTime() - a.start.getTime());
  return [...upcoming, ...past];
}

export interface SearchDeps {
  cached: () => CalEvent[];
  remote?: (q: string) => Promise<CalEvent[]>;
  hidden: () => Set<string>;
  calendars: () => Calendar[];
  colorOf: (ev: CalEvent) => string;
  /** A result was chosen. */
  go: (ev: CalEvent) => void;
}

/**
 * "/": search events by title, place and notes. What is cached answers at once; Google is asked
 * too (after a short pause in typing, or right away with Enter on no result) for older and later ones.
 * ↑ ↓ (or Ctrl+J / Ctrl+K) move, Enter opens, Esc closes.
 */
export function createSearch(deps: SearchDeps): { open: () => void; isOpen: () => boolean } {
  const b = box("search");
  let results: CalEvent[] = [];
  let cur = 0;
  let remoteFor = "";
  let remote: CalEvent[] = [];
  let timer = 0;

  function show(): void {
    const q = b.input.value.trim().toLowerCase();
    const words = q.split(/\s+/).filter(Boolean);
    if (!words.length) {
      results = [];
      b.list.replaceChildren();
      b.status.textContent = "";
      return;
    }
    const hidden = deps.hidden();
    const local = deps.cached().filter((e) => !hidden.has(e.calendarId) && matches(e, words));
    const extra = remoteFor === q ? remote.filter((e) => !hidden.has(e.calendarId)) : [];
    results = rankResults([...local, ...extra], new Date()).slice(0, 60);
    cur = Math.max(0, Math.min(cur, results.length - 1));
    b.list.replaceChildren(
      ...results.map((ev, i) => {
        const row = el("div", "sr" + (i === cur ? " cur" : "") + (ev.end <= new Date() ? " past" : ""));
        const dot = el("i");
        dot.style.background = deps.colorOf(ev);
        const text = el("div", "sr-text");
        text.append(el("b", "", ev.title || "(no title)"), el("span", "", whenText(ev) + " · " + (deps.calendars().find((c) => c.id === ev.calendarId)?.name ?? "")));
        row.append(dot, text);
        row.addEventListener("mousedown", (e) => e.preventDefault());
        row.addEventListener("click", () => choose(i));
        return row;
      }),
    );
    b.list.querySelector(".cur")?.scrollIntoView({ block: "nearest" });
    if (b.status.classList.contains("err")) return;
    b.status.textContent = results.length ? "" : remoteFor === q ? "Nothing found" : deps.remote ? "Searching Google…" : "Nothing found";
  }

  async function askGoogle(): Promise<void> {
    const q = b.input.value.trim().toLowerCase();
    if (!deps.remote || q.length < 2 || q === remoteFor) return;
    try {
      const found = await deps.remote(q);
      if (b.input.value.trim().toLowerCase() !== q) return;
      remote = found;
      remoteFor = q;
      b.status.classList.remove("err");
    } catch (e) {
      b.status.classList.add("err");
      b.status.textContent = "Only cached events: " + (e instanceof Error ? e.message : String(e));
      remoteFor = q;
      remote = [];
    }
    show();
  }

  function choose(i: number): void {
    const ev = results[i];
    if (!ev) return;
    b.close();
    deps.go(ev);
  }

  b.input.addEventListener("input", () => {
    cur = 0;
    b.status.classList.remove("err");
    show();
    clearTimeout(timer);
    timer = window.setTimeout(() => void askGoogle(), 450);
  });
  b.overlay.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    const down = e.key === "ArrowDown" || (e.ctrlKey && e.code === "KeyJ");
    const up = e.key === "ArrowUp" || (e.ctrlKey && e.code === "KeyK");
    if (e.key === "Escape") b.close();
    else if (down || up) {
      cur = Math.max(0, Math.min(results.length - 1, cur + (down ? 1 : -1)));
      show();
    } else if (e.key === "Enter") {
      if (results.length) choose(cur);
      else void askGoogle();
    } else return;
    e.preventDefault();
    e.stopPropagation();
  });

  return {
    isOpen: b.isOpen,
    open: () => {
      b.open();
      remoteFor = "";
      remote = [];
      results = [];
    },
  };
}

export interface QuickDeps {
  calendars: () => Calendar[];
  /** The calendar new events go to unless "#name" says otherwise. */
  defaultCalendar: () => Calendar | undefined;
  create: (ev: NewEvent) => Promise<void>;
  /** As in the form: header label while saving, and what to do when it fails. */
  saving: (label: string) => () => void;
  canReopen: () => boolean;
  notify: (message: string) => void;
}

/** The calendar a "#name" means: an exact name, else the first that starts with it, else one containing it. */
export function findCalendar(cals: Calendar[], q: string): Calendar | undefined {
  const s = q.toLowerCase().replace(/[-_]/g, " ");
  const name = (c: Calendar) => c.name.toLowerCase();
  return cals.find((c) => name(c) === s) ?? cals.find((c) => name(c).startsWith(s)) ?? cals.find((c) => name(c).includes(s));
}

/**
 * "A": add an event from one line ("lunch with Sam fri 1pm for 2h #uni every week"), with a live
 * preview of how it was understood. Enter adds it, Esc closes.
 */
export function createQuickAdd(deps: QuickDeps): { open: () => void; isOpen: () => boolean } {
  const b = box("quick");

  function understood(): { ev: NewEvent | null; text: string; err: string } {
    const line = b.input.value.trim();
    if (!line) return { ev: null, text: "", err: "" };
    const q = parseQuick(line, new Date());
    const cal = q.calendar ? findCalendar(deps.calendars(), q.calendar) : deps.defaultCalendar();
    if (!q.title) return { ev: null, text: "", err: "Add a title" };
    if (!cal) return { ev: null, text: "", err: q.calendar ? `No writable calendar called "${q.calendar}"` : "No calendar to add to" };
    const rep = q.recurrence && REPEAT_OPTIONS.find((o) => o.rec && o.rec.freq === q.recurrence!.freq && o.rec.interval === q.recurrence!.interval);
    const repText = q.recurrence ? (rep ? rep.label : `Every ${q.recurrence.interval} ${q.recurrence.freq.replace("ly", "").replace("dai", "day")}s`) : "";
    const preview = { id: "", title: q.title, calendarId: cal.id, start: q.start, end: q.end, allDay: q.allDay };
    return {
      ev: { title: q.title, calendarId: cal.id, start: q.start, end: q.end, allDay: q.allDay, recurrence: q.recurrence ?? undefined },
      text: [q.title, whenText(preview), cal.name, repText].filter(Boolean).join("  ·  "),
      err: "",
    };
  }

  function show(): void {
    const u = understood();
    b.list.replaceChildren();
    if (u.text) {
      const row = el("div", "qa-preview");
      const dot = el("i");
      dot.style.background = deps.calendars().find((c) => c.id === u.ev?.calendarId)?.color ?? "var(--accent)";
      row.append(dot, el("span", "", u.text));
      b.list.append(row);
    }
    b.status.classList.toggle("err", !!u.err);
    b.status.textContent = u.err || (u.text ? "Enter adds it" : "e.g. Lunch with Sam fri 1pm for 2h #personal  ·  Standup every weekday 9:30am");
  }

  /** Close at once and add behind it; if that fails, come back with the line and the reason. */
  async function submit(): Promise<void> {
    const u = understood();
    if (!u.ev || !b.isOpen()) return show();
    const line = b.input.value;
    b.close();
    const done = deps.saving("Adding…");
    try {
      await deps.create(u.ev);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      if (!deps.canReopen()) return deps.notify(`"${line}" was not added: ${message}`);
      b.open();
      b.input.value = line;
      show();
      b.status.classList.add("err");
      b.status.textContent = message;
    } finally {
      done();
    }
  }

  b.input.addEventListener("input", show);
  b.overlay.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    if (e.key === "Escape") b.close();
    else if (e.key === "Enter") void submit();
    else return;
    e.preventDefault();
    e.stopPropagation();
  });

  return {
    isOpen: b.isOpen,
    open: () => {
      b.open();
      show();
    },
  };
}
