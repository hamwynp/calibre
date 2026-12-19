import type { CalEvent, Calendar, CalendarProvider, EditPatch, EditSource, EventExtras, NewEvent, Recurrence } from "./types";
import { EVENT_COLORS } from "./colors";
import { reminderText } from "./details";
import { addDays, fmtKey, formLength, pad2, parseDate, parseTime, startOfDay } from "./dates";
import { REPEAT_OPTIONS } from "./recurrence";
import { keyOf } from "./ui";

const DRAFT_KEY = "calibre.draft";

interface Draft {
  title: string;
  date: string;
  start: string;
  len: string;
  until: string;
}

const EMPTY: Draft = { title: "", date: "", start: "", len: "", until: "" };

/** The calendar the last event was successfully added to (not just browsed past in the list). */
const LAST_CAL_KEY = "calibre.lastCalendar";
export const loadLastCal = (): string => {
  try {
    return localStorage.getItem(LAST_CAL_KEY) ?? "";
  } catch {
    return "";
  }
};
export const saveLastCal = (id: string): void => {
  try {
    localStorage.setItem(LAST_CAL_KEY, id);
  } catch {
    /* ignore */
  }
};

/** Length as the form shows it: days for all-day events, else "45m" / "2h" / "1h30". */
function fmtLen(start: Date, end: Date, allDay: boolean): string {
  if (allDay) return String(Math.max(1, Math.round((end.getTime() - start.getTime()) / 86_400_000)));
  const m = Math.max(1, Math.round((end.getTime() - start.getTime()) / 60_000));
  if (m < 60) return m + "m";
  return Math.floor(m / 60) + "h" + (m % 60 ? pad2(m % 60) : "");
}

/** Index in REPEAT_OPTIONS of a rule (0 = does not repeat). */
function repeatIndex(rec: Recurrence | null): number {
  if (!rec) return 0;
  return Math.max(0, REPEAT_OPTIONS.findIndex((o) => o.rec && o.rec.freq === rec.freq && o.rec.interval === rec.interval));
}

/** Reminder choices: null = the calendar's default reminders, [] = none. */
const REMINDERS: { label: string; value: number[] | null }[] = [
  { label: "Calendar default", value: null },
  { label: "No reminder", value: [] },
  { label: "At the start", value: [0] },
  ...[5, 10, 30, 60, 1440].map((m) => ({ label: reminderText(m), value: [m] })),
];
const sameList = (a: number[] | null, b: number[] | null): boolean => JSON.stringify(a) === JSON.stringify(b);

/** A clicked or dragged slot in the calendar: what the add form starts with. */
export interface Slot {
  date: Date;
  /** "HH:MM", or "" for all day. */
  start: string;
  len: string;
}

/** The "Until" field text for a rule: "10x", a date, or blank. */
const untilText = (rec: Recurrence | null): string => (rec?.count ? `${rec.count}x` : rec?.until ? fmtKey(rec.until) : "");

export interface FormDeps {
  provider: CalendarProvider;
  calendars: () => Calendar[];
  /** Date to prefill when there is no saved draft date. */
  defaultDate: () => Date;
  /** An event was added or changed. */
  onCreated: () => void;
  /** Show `label` in the header until the returned function is called. */
  saving: (label: string) => () => void;
  /** Nothing else has the keyboard, so a failed save may bring the form back. */
  canReopen: () => boolean;
  notify: (message: string) => void;
}

const $ = <T extends HTMLElement>(id: string): T => document.getElementById(id) as T;

function loadDraft(): Draft {
  try {
    return { ...EMPTY, ...(JSON.parse(localStorage.getItem(DRAFT_KEY) ?? "{}") as Partial<Draft>) };
  } catch {
    return { ...EMPTY };
  }
}

function saveDraft(d: Draft): void {
  try {
    localStorage.setItem(DRAFT_KEY, JSON.stringify(d));
  } catch {
    /* storage unavailable */
  }
}

interface Item {
  label: string;
  color?: string;
}

/** A keyboard-friendly select: Space opens, j/k move, Enter/Space choose, h/l change while closed. */
class Dropdown {
  idx = 0;
  private readonly list: HTMLUListElement;
  private readonly name: HTMLElement;
  private readonly caret: HTMLElement;

  constructor(
    readonly box: HTMLElement,
    prefix: string,
    private readonly items: () => Item[],
    private readonly onChange: (i: number) => void,
  ) {
    this.list = $<HTMLUListElement>(prefix + "-list");
    this.name = $(prefix + "-name");
    this.caret = $(prefix + "-caret");

    box.addEventListener("mousedown", (e) => {
      e.preventDefault();
      box.focus();
      this.isOpen() ? this.close() : this.open();
    });
    box.addEventListener("blur", () => this.close());
    box.addEventListener("keydown", (e) => {
      const k = keyOf(e);
      if (this.isOpen()) {
        if (k === "ArrowDown" || k === "j") this.set(this.idx + 1);
        else if (k === "ArrowUp" || k === "k") this.set(this.idx - 1);
        else if (k === "Enter" || k === " " || k === "Escape") this.close();
        else return;
      } else if (k === " ") this.open();
      else if (k === "ArrowRight" || k === "l") this.set(this.idx + 1);
      else if (k === "ArrowLeft" || k === "h") this.set(this.idx - 1);
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
  }

  isOpen(): boolean {
    return !this.list.hidden;
  }
  open(): void {
    if (!this.items().length) return;
    this.list.hidden = false;
    this.caret.textContent = "▴";
  }
  close(): void {
    this.list.hidden = true;
    this.caret.textContent = "▾";
  }
  set(i: number): void {
    const n = this.items().length;
    if (!n) return;
    this.idx = (i + n) % n;
    this.render();
    this.onChange(this.idx);
  }
  /** Redraw the closed label and the option list (after items or idx changed). */
  render(): void {
    const items = this.items();
    this.name.textContent = items[this.idx]?.label ?? "None";
    this.list.replaceChildren(
      ...items.map((it, i) => {
        const li = document.createElement("li");
        li.className = i === this.idx ? "sel" : "";
        if (it.color) {
          const dot = document.createElement("span");
          dot.className = "dot";
          dot.style.background = it.color;
          li.append(dot);
        }
        li.append(it.label);
        li.addEventListener("mousedown", (e) => {
          e.preventDefault();
          this.set(i);
          this.close();
          this.box.focus();
        });
        return li;
      }),
    );
  }
}

/**
 * The event form: title / date / start / length / calendar / repeat / until.
 * Adding: the draft is saved on every edit and cleared when you submit it (or with Ctrl+L), and
 * put back if saving fails; it always starts at "Does not repeat" and on the calendar last added to.
 * Duplicating (y on an event): the add form prefilled with a copy of the event's details; it never
 * touches the saved draft.
 * From a slot (click or drag in the grid): the add form on that time; the draft is left alone.
 * Editing (click or right-click an event): the same fields prefilled; repeating events also ask whether the
 * change is for this occurrence or the whole series.
 */
export function initForm(deps: FormDeps): {
  open: () => void;
  openEdit: (ev: CalEvent, src: EditSource) => void;
  openDuplicate: (ev: CalEvent, src: EditSource) => void;
  openSlot: (slot: Slot) => void;
  isOpen: () => boolean;
} {
  const overlay = $<HTMLDivElement>("overlay");
  const form = $<HTMLFormElement>("form");
  const heading = $<HTMLElement>("f-heading");
  const fTitle = $<HTMLInputElement>("f-title");
  const fDate = $<HTMLInputElement>("f-date");
  const fStart = $<HTMLInputElement>("f-start");
  const fLen = $<HTMLInputElement>("f-len");
  const fUntil = $<HTMLInputElement>("f-until");
  const fLoc = $<HTMLInputElement>("f-loc");
  const fNotes = $<HTMLTextAreaElement>("f-notes");
  const untilRow = $<HTMLElement>("f-until-row");
  const repRow = $<HTMLElement>("f-rep-row");
  const scopeRow = $<HTMLElement>("f-scope-row");
  const status = $<HTMLParagraphElement>("f-status");

  let draft = loadDraft();
  /** Counts the times the form was opened: a failed save only returns to an untouched form. */
  let opened = 0;
  /** Set while editing an existing event. */
  let edit: { ev: CalEvent; src: EditSource; initialRep: number; initialUntil: string } | null = null;
  /** Editing a series whose rule calibre can't show: an extra "keep" entry is offered and preselected. */
  let customRule = false;
  /** Adding a prefilled event (a duplicate, or a slot): the draft is left alone. */
  let transient = false;
  /** Date / start / length as prefilled (editing, duplicating, slot); null for the draft form. */
  let filled: { date: string; start: string; len: string } | null = null;

  const persist = () => {
    if (!edit && !transient) saveDraft(draft);
  };
  /**
   * Calendars the form can pick from (the writable ones; when editing, choosing another one moves
   * the event). Taken when the form opens, so a background refresh can't shift the choice.
   */
  let calsAtOpen: Calendar[] = [];
  const calList = (): Calendar[] => calsAtOpen;
  const KEEP = REPEAT_OPTIONS.length; // index of the "keep current rule" entry
  /** Reminders of the event being edited when they are none of the usual choices (kept as an extra entry). */
  let ownReminders: number[] | null = null;
  /** Details as the form was opened with (editing), to send only what changed. */
  let initialExtras: Required<Pick<EventExtras, "location" | "description" | "colorId" | "transparent" | "reminders">> | null = null;

  const cal = new Dropdown($("f-cal"), "f-cal", () => calList().map((c) => ({ label: c.name, color: c.color })), () => {});
  const rep = new Dropdown(
    $("f-rep"),
    "f-rep",
    () => [...REPEAT_OPTIONS.map((o) => ({ label: o.label })), ...(customRule ? [{ label: "Keep current rule (custom)" }] : [])],
    () => syncRows(),
  );
  const color = new Dropdown($("f-color"), "f-color", () => [{ label: "Calendar color", color: calList()[cal.idx]?.color }, ...EVENT_COLORS.map((c) => ({ label: c.name, color: c.hex }))], () => {});
  const busyDd = new Dropdown($("f-busy"), "f-busy", () => [{ label: "Busy" }, { label: "Free" }], () => {});
  const remItems = (): { label: string; value: number[] | null }[] =>
    ownReminders ? [...REMINDERS, { label: ownReminders.map(reminderText).join(", "), value: ownReminders }] : REMINDERS;
  const rem = new Dropdown($("f-rem"), "f-rem", () => remItems(), () => {});
  const scope = new Dropdown($("f-scope"), "f-scope", () => [{ label: "This event only" }, { label: "All events in the series" }], () => {
    fillTimes();
    syncRows();
  });

  const isSeries = (): boolean => !!edit?.src.series;
  /** Editing just one occurrence of a series: its repeat rule can't change. */
  const oneOfSeries = (): boolean => isSeries() && scope.idx === 0;

  function syncRows(): void {
    scopeRow.hidden = !isSeries();
    repRow.hidden = oneOfSeries();
    untilRow.hidden = repRow.hidden || rep.idx === 0 || rep.idx >= KEEP;
  }

  function setStatus(msg: string, err = false): void {
    status.textContent = msg;
    status.classList.toggle("err", err);
  }

  /** Fill date / start / length from the event (or, for "all events", from the series). */
  function fillTimes(): void {
    const e = edit!;
    const src = scope.idx === 1 && e.src.series ? e.src.series : e.src.one;
    fDate.value = fmtKey(src.start);
    fStart.value = src.allDay ? "" : `${pad2(src.start.getHours())}:${pad2(src.start.getMinutes())}`;
    fLen.value = fmtLen(src.start, src.end, src.allDay);
    remember();
  }

  /** Note what the time fields were prefilled with, to tell later whether they were changed. */
  function remember(): void {
    filled = { date: fDate.value, start: fStart.value, len: fLen.value };
  }

  /** `pick` chooses the calendar from the list taken now. */
  function showAll(pick: (cals: Calendar[]) => number): void {
    calsAtOpen = deps.calendars();
    cal.idx = Math.max(0, pick(calsAtOpen));
    for (const d of [cal, rep, scope, color, busyDd, rem]) {
      d.render();
      d.close();
    }
    syncRows();
    setStatus("");
    opened++;
    overlay.hidden = false;
    fTitle.focus();
  }

  const lastUsed = (cals: Calendar[]): number => cals.findIndex((c) => c.id === loadLastCal());

  function open(): void {
    edit = null;
    transient = false;
    filled = null;
    customRule = false;
    heading.textContent = "New event";
    draft = loadDraft();
    fTitle.value = draft.title;
    fDate.value = draft.date || fmtKey(deps.defaultDate());
    fStart.value = draft.start;
    fLen.value = draft.len;
    fUntil.value = draft.until;
    rep.idx = 0; // a new event never repeats unless you say so
    fillExtras(null);
    initialExtras = null;
    showAll(lastUsed);
  }

  function openSlot(slot: Slot): void {
    edit = null;
    transient = true;
    customRule = false;
    heading.textContent = "New event";
    fTitle.value = fUntil.value = "";
    fDate.value = fmtKey(slot.date);
    fStart.value = slot.start;
    fLen.value = slot.len;
    remember();
    rep.idx = 0;
    fillExtras(null);
    initialExtras = null;
    showAll(lastUsed);
  }

  function openEdit(ev: CalEvent, src: EditSource): void {
    transient = false;
    const rule = src.series?.rule;
    customRule = !!rule?.exotic;
    edit = { ev, src, initialRep: customRule ? KEEP : repeatIndex(rule?.rec ?? null), initialUntil: rule && !rule.exotic ? untilText(rule.rec) : "" };
    heading.textContent = "Edit event";
    fTitle.value = ev.title;
    fUntil.value = edit.initialUntil;
    scope.idx = 0;
    rep.idx = edit.initialRep;
    fillExtras(ev);
    initialExtras = extrasNow();
    fillTimes();
    showAll((cals) => cals.findIndex((c) => c.id === ev.calendarId));
  }

  /** The add form, prefilled with everything about `ev` (this occurrence's date, the series' repeat rule). */
  function openDuplicate(ev: CalEvent, src: EditSource): void {
    edit = null;
    transient = true;
    customRule = false;
    heading.textContent = "Duplicate event";
    const { start, end, allDay } = src.one;
    fTitle.value = ev.title;
    fDate.value = fmtKey(start);
    fStart.value = allDay ? "" : `${pad2(start.getHours())}:${pad2(start.getMinutes())}`;
    fLen.value = fmtLen(start, end, allDay);
    const rule = src.series?.rule;
    const exotic = !!rule?.exotic;
    rep.idx = rule && !exotic ? repeatIndex(rule.rec) : 0;
    fUntil.value = rule && !exotic ? untilText(rule.rec) : "";
    fillExtras(ev);
    initialExtras = null;
    remember();
    showAll((cals) => {
      const own = cals.findIndex((c) => c.id === ev.calendarId);
      return own >= 0 ? own : lastUsed(cals);
    });
    if (exotic) setStatus("This event's custom repeat rule was not copied; set Repeat if you want one.");
  }

  /** Location, notes, color, free/busy and reminders: from an event, or blank. */
  function fillExtras(ev: CalEvent | null): void {
    fLoc.value = ev?.location ?? "";
    fNotes.value = ev?.description ?? "";
    color.idx = Math.max(0, EVENT_COLORS.findIndex((c) => c.id === ev?.colorId) + 1);
    busyDd.idx = ev?.transparent ? 1 : 0;
    const r = ev?.reminders ?? null;
    ownReminders = r && !REMINDERS.some((o) => sameList(o.value, r)) ? r : null;
    rem.idx = Math.max(0, remItems().findIndex((o) => sameList(o.value, r)));
  }

  function extrasNow(): Required<Pick<EventExtras, "location" | "description" | "colorId" | "transparent" | "reminders">> {
    return {
      location: fLoc.value.trim() || null,
      description: fNotes.value.trim() || null,
      colorId: color.idx > 0 ? EVENT_COLORS[color.idx - 1]!.id : null,
      transparent: busyDd.idx === 1,
      reminders: remItems()[rem.idx]?.value ?? null,
    };
  }

  function close(): void {
    for (const d of [cal, rep, scope, color, busyDd, rem]) d.close();
    overlay.hidden = true;
    edit = null;
    transient = false;
  }

  function clearForm(): void {
    if (edit || transient) return;
    draft = { ...EMPTY };
    fTitle.value = fDate.value = fStart.value = fLen.value = fUntil.value = "";
    rep.idx = 0;
    rep.render();
    fillExtras(null);
    for (const d of [color, busyDd, rem]) d.render();
    syncRows();
    persist();
    setStatus("Draft cleared");
    fTitle.focus();
  }

  function fail(msg: string, el: HTMLElement): void {
    setStatus(msg, true);
    el.focus();
  }

  /**
   * Close the form at once and save behind it, with `label` in the header. If saving fails the
   * form comes back as it was, with the reason.
   */
  async function inBackground(label: string, save: () => Promise<unknown>): Promise<void> {
    const was = { edit, transient, draft: { ...draft }, opened };
    const keptDraft = !edit && !transient;
    if (keptDraft) {
      draft = { ...EMPTY };
      persist();
    }
    close();
    const done = deps.saving(label);
    try {
      await save();
      deps.onCreated();
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      if (opened === was.opened && deps.canReopen()) {
        ({ edit, transient, draft } = was);
        persist();
        overlay.hidden = false;
        setStatus(message, true);
        fTitle.focus();
      } else {
        // something else is on screen: say so, and keep a new event's draft if there is room
        if (keptDraft && !loadDraft().title) saveDraft(was.draft);
        deps.notify(`${was.draft.title || "The event"} was not saved: ${message}`);
      }
    } finally {
      done();
    }
  }

  async function submit(): Promise<void> {
    if (overlay.hidden) return;
    const title = fTitle.value.trim();
    if (!title) return fail("Give it a title", fTitle);
    const today = new Date();
    const date = parseDate(fDate.value, startOfDay(today), today);
    if (!date) return fail("Date: yyyy-mm-dd, mm-dd, +N, tomorrow", fDate);
    const time = parseTime(fStart.value);
    if (time === null) return fail("Time: 14:30 or 2:30pm (blank = all day)", fStart);
    const allDay = time === "";
    const dur = formLength(fLen.value, allDay, filled);
    if (dur < 0) return fail(allDay ? "All day: length is a number of days, like 2" : "Length: 90, 45m, 1h30", fLen);
    const calendar = calList()[cal.idx];
    if (!calendar) return fail("No calendar to add to", cal.box);

    if (edit && calendar.id !== edit.ev.calendarId && isSeries() && scope.idx === 0) {
      return fail("A repeating event moves as a whole: set Change to \"All events in the series\"", scope.box);
    }

    let recurrence: Recurrence | undefined;
    const opt = rep.idx < KEEP ? REPEAT_OPTIONS[rep.idx]?.rec : null;
    if (opt && !repRow.hidden) {
      recurrence = { ...opt };
      const u = fUntil.value.trim().toLowerCase();
      const count = u.match(/^(\d+)x$/);
      if (count) recurrence.count = parseInt(count[1]!, 10);
      else if (u !== "") {
        const until = parseDate(u, date, today);
        if (!until) return fail("Until: a date, 10x for 10 times, or blank", fUntil);
        if (until < date) return fail("Until is before the start date", fUntil);
        recurrence.until = until;
      }
    }

    let start: Date;
    let end: Date;
    if (time === "") {
      start = date;
      end = addDays(date, dur);
    } else {
      start = new Date(date.getFullYear(), date.getMonth(), date.getDate(), time.h, time.m);
      end = new Date(start.getTime() + dur * 60_000);
    }

    if (edit) {
      const e = edit;
      // only send a repeat rule when it was actually changed: re-sending would drop the series' skipped dates
      const changed = rep.idx !== e.initialRep || (rep.idx > 0 && rep.idx < KEEP && fUntil.value.trim() !== e.initialUntil);
      const timesChanged = !filled || fDate.value !== filled.date || fStart.value !== filled.start || fLen.value !== filled.len;
      const now = extrasNow();
      const extras: EventExtras = {};
      for (const k of Object.keys(now) as (keyof typeof now)[]) {
        if (JSON.stringify(now[k]) !== JSON.stringify(initialExtras?.[k])) (extras as Record<string, unknown>)[k] = now[k];
      }
      const patch: EditPatch = { title, calendarId: calendar.id, start, end, allDay, timesChanged, recurrence: changed && !oneOfSeries() && rep.idx < KEEP ? { rec: recurrence ?? null } : "keep", extras };
      const which = e.src.series && scope.idx === 1 ? "all" : "one";
      await inBackground("Saving…", () => deps.provider.updateEvent(e.ev, e.src, patch, which));
    } else {
      const x = extrasNow();
      // only what was set: a new event otherwise follows its calendar's defaults
      const ev: NewEvent = {
        title, calendarId: calendar.id, start, end, allDay, recurrence,
        ...(x.location ? { location: x.location } : {}),
        ...(x.description ? { description: x.description } : {}),
        ...(x.colorId ? { colorId: x.colorId } : {}),
        ...(x.transparent ? { transparent: true } : {}),
        ...(x.reminders ? { reminders: x.reminders } : {}),
      };
      await inBackground(`Adding to ${calendar.name}…`, async () => {
        await deps.provider.createEvent(ev);
        saveLastCal(calendar.id);
      });
    }
  }

  const bind = (el: HTMLInputElement, key: "title" | "date" | "start" | "len" | "until") =>
    el.addEventListener("input", () => {
      draft[key] = el.value;
      persist();
    });
  bind(fTitle, "title");
  bind(fDate, "date");
  bind(fStart, "start");
  bind(fLen, "len");
  bind(fUntil, "until");

  form.addEventListener("submit", (e) => e.preventDefault());
  overlay.addEventListener("mousedown", (e) => {
    if (e.target === overlay) close();
  });

  overlay.addEventListener("keydown", (e) => {
    if (e.isComposing) return; // Enter confirms an input method's text, not the form
    const k = keyOf(e);
    if (e.ctrlKey && (k === "?" || k === "/")) return; // handled globally (help)
    if (k === "Escape") {
      close();
    } else if (e.ctrlKey && k.toLowerCase() === "l") {
      clearForm();
    } else if (k === "Enter") {
      if (e.shiftKey && document.activeElement === fNotes) return; // a new line in the notes
      void submit();
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && !(document.activeElement === fNotes && fNotes.value.includes("\n"))) {
      const order: HTMLElement[] = [];
      if (!scopeRow.hidden) order.push(scope.box);
      order.push(fTitle, fDate, fStart, fLen, cal.box);
      if (!repRow.hidden) order.push(rep.box);
      if (!untilRow.hidden) order.push(fUntil);
      order.push(fLoc, color.box, busyDd.box, rem.box, fNotes);
      const i = order.indexOf(document.activeElement as HTMLElement);
      if (i < 0) return;
      order[(i + (e.key === "ArrowDown" ? 1 : order.length - 1)) % order.length]!.focus();
    } else return;
    e.preventDefault();
  });

  return { open, openEdit, openDuplicate, openSlot, isOpen: () => !overlay.hidden };
}
