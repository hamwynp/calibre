import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import type { Attendee, CalEvent, Calendar, CalendarProvider, EditPatch, EditScope, EditSource, EventExtras, EventTimes, NewEvent, Response, SyncStatus } from "./types";
import { addDays, fmtKey, pad2 } from "./dates";
import { parseRRule, toRRule } from "./recurrence";

interface CalDto {
  id: string;
  name: string;
  color: string;
  writable: boolean;
  defaultReminders?: number[];
}
interface EventDto {
  id: string;
  title: string;
  calendarId: string;
  start: string;
  end: string;
  allDay: boolean;
  recurring: boolean;
  recurringEventId?: string | null;
  /** Deleted since `updatedMin` (incremental fetches only). */
  cancelled?: boolean;
  location?: string | null;
  description?: string | null;
  meetUrl?: string | null;
  htmlLink?: string | null;
  colorId?: string | null;
  transparent?: boolean;
  reminders?: number[] | null;
  attendees?: Attendee[];
  myResponse?: Response | null;
  organizerSelf?: boolean;
}
interface EventsDto {
  events: EventDto[];
  /** Calendars whose events could not be fetched this time. */
  failed: { calendarId: string; message: string }[];
}
interface TimesDto {
  start: string;
  end: string;
  allDay: boolean;
  startTimeZone?: string | null;
  endTimeZone?: string | null;
}
type DetailDto = TimesDto & { series: (TimesDto & { id: string; recurrence: string | null }) | null };

export type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;
export type KeyValueStore = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const SNAPSHOT = "calibre.google.snapshot";
const CALENDARS = "calibre.google.calendars";
const QUEUE = "calibre.google.queue";
export const FRESH_MS = 2 * 60_000;
/** Background refreshes only ask for what changed; a full fetch is done at least this often. */
export const FULL_MS = 15 * 60_000;
/** Allowance for the difference between this computer's clock and Google's. */
const SKEW_MS = 5 * 60_000;
const PAD_DAYS = 45;

/** Rust marks errors where Google could not be reached with this prefix. */
const OFFLINE = "OFFLINE: ";
const msgOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const isOffline = (e: unknown): boolean => msgOf(e).startsWith(OFFLINE);
/** The error as the user should see it (without the OFFLINE marker), keeping its type. */
const clean = (e: unknown): unknown => (typeof e === "string" && e.startsWith(OFFLINE) ? e.slice(OFFLINE.length) : e instanceof Error && isOffline(e) ? new Error(e.message.slice(OFFLINE.length)) : e);

/** "2026-11-23" -> local midnight; RFC 3339 -> Date. */
function parse(s: string, allDay: boolean): Date {
  if (allDay) {
    const [y, m, d] = s.split("-").map(Number);
    return new Date(y!, m! - 1, d!);
  }
  return new Date(s);
}

const toEvent = (d: EventDto): CalEvent => ({
  id: d.calendarId + ":" + d.id,
  title: d.title,
  calendarId: d.calendarId,
  start: parse(d.start, d.allDay),
  end: parse(d.end, d.allDay),
  allDay: d.allDay,
  recurring: d.recurring,
  eventId: d.id,
  seriesId: d.recurringEventId ?? undefined,
  location: d.location ?? null,
  description: d.description ?? null,
  meetUrl: d.meetUrl ?? null,
  htmlLink: d.htmlLink ?? null,
  colorId: d.colorId ?? null,
  transparent: !!d.transparent,
  reminders: d.reminders ?? null,
  attendees: d.attendees ?? [],
  myResponse: d.myResponse ?? null,
  organizerSelf: d.organizerSelf ?? true,
});

const toTimes = (d: TimesDto): EventTimes => ({
  start: parse(d.start, d.allDay),
  end: parse(d.end, d.allDay),
  allDay: d.allDay,
  startZone: d.startTimeZone ?? undefined,
  endZone: d.endTimeZone ?? undefined,
});

/** Local wall-clock time Google's API takes alongside a timeZone. */
const localStamp = (d: Date): string => `${fmtKey(d)}T${pad2(d.getHours())}:${pad2(d.getMinutes())}:00`;
/** An exact instant (UTC): lets an edit keep the event's own time zone. */
const instant = (d: Date): string => d.toISOString().replace(/\.\d{3}Z$/, "Z");
const localZone = (): string => Intl.DateTimeFormat().resolvedOptions().timeZone;

/** A random event id in the alphabet Google accepts (base32hex). */
function newEventId(): string {
  const abc = "0123456789abcdefghijklmnopqrstuv";
  return [...crypto.getRandomValues(new Uint8Array(26))].map((b) => abc[b % 32]).join("");
}

const overlapping = (events: CalEvent[], from: Date, to: Date): CalEvent[] => events.filter((e) => e.end > from && e.start < to);

/** The details part of a create / update call (only what is set). */
function extrasArgs(x: EventExtras | undefined): Record<string, unknown> {
  if (!x) return {};
  const out: Record<string, unknown> = {};
  if (x.location !== undefined) out.location = x.location ?? "";
  if (x.description !== undefined) out.description = x.description ?? "";
  if (x.colorId !== undefined) out.colorId = x.colorId ?? "";
  if (x.transparent !== undefined) out.transparent = x.transparent;
  if (x.reminders !== undefined) {
    if (x.reminders === null) out.useDefaultReminders = true;
    else out.reminders = x.reminders;
  }
  return out;
}

/** The one cached range of events. */
interface Win {
  from: Date;
  to: Date;
  syncedAt: number;
  /** When the whole range was last fetched (not just what changed). */
  fullAt: number;
  events: CalEvent[];
}

/** Which cached events a queued change touches. */
interface Match {
  calendarId: string;
  eventId: string;
  /** Every occurrence of the series `eventId`. */
  series?: boolean;
}
type Stored = Omit<CalEvent, "start" | "end"> & { start: string; end: string };
/** How a queued change shows in the cache until it reaches Google. */
type CacheEdit = { add: Stored } | { remove: Match } | { change: Match; set: Partial<Stored> };

/** A change made while Google could not be reached, sent at the next chance. */
interface QueuedOp {
  command: string;
  args: Record<string, unknown>;
  /** For messages: the event's title. */
  label: string;
  edit: CacheEdit;
}

const store = (e: CalEvent): Stored => ({ ...e, start: e.start.toISOString(), end: e.end.toISOString() });
const unstore = (e: Stored): CalEvent => ({ ...e, start: new Date(e.start), end: new Date(e.end) });
const hits = (e: CalEvent, m: Match): boolean => e.calendarId === m.calendarId && (e.eventId === m.eventId || (!!m.series && e.seriesId === m.eventId));

function applyEdit(events: CalEvent[], edit: CacheEdit): CalEvent[] {
  if ("add" in edit) return [...events.filter((e) => e.id !== edit.add.id), unstore(edit.add)];
  if ("remove" in edit) return events.filter((e) => !hits(e, edit.remove));
  const set = edit.set;
  return events.map((e) => {
    if (!hits(e, edit.change)) return e;
    const next = { ...e, ...set, start: set.start ? new Date(set.start) : e.start, end: set.end ? new Date(set.end) : e.end, pending: true };
    if (set.calendarId) next.id = set.calendarId + ":" + e.eventId;
    return next;
  });
}

export interface GoogleDeps {
  invoke?: Invoke;
  storage?: KeyValueStore;
  now?: () => number;
}

/**
 * Google Calendar via the Rust side. Fetches a padded window of events and serves
 * navigation from it; refreshes in the background (stale-while-revalidate, asking only for what
 * changed) and keeps the calendars and the last window in localStorage so the app opens instantly,
 * even offline.
 *
 * Rules that protect the cache: it is only replaced by a successful fetch made with a real
 * calendar list; a calendar that fails to load keeps its older events; and a fetch that started
 * before a newer one (or before a change you made) never overwrites it.
 *
 * Changes made while Google can't be reached are queued (in localStorage), shown at once, and sent
 * in order at the next fetch. A queued change Google then refuses is dropped and reported.
 */
export class GoogleProvider implements CalendarProvider {
  readonly name = "Google Calendar";
  private readonly invoke: Invoke;
  private readonly storage: KeyValueStore;
  private readonly now: () => number;

  private cals: Calendar[] = [];
  /** When the calendar list was last fetched in this run (0 = only the cached copy). */
  private calsAt = 0;
  private win: Win | null = null;
  private cb: (() => void) | null = null;

  /** Number of the latest fetch started, and the oldest number that may no longer be stored. */
  private seq = 0;
  private committed = 0;
  /** Bumped on sign-out, so answers for the old account are dropped. */
  private session = 0;
  private lastAttempt = 0;
  private background = false;
  private error: string | null = null;
  private failed: string[] = [];
  /** Ids of events whose creation failed, by content: retrying can't make a second copy. */
  private readonly pendingIds = new Map<string, string>();
  private queue: QueuedOp[] = [];
  private flushing: Promise<void> | null = null;
  /** Messages about queued changes Google refused, for the app to show once. */
  private notices: string[] = [];

  constructor(deps: GoogleDeps = {}) {
    this.invoke = deps.invoke ?? tauriInvoke;
    this.storage = deps.storage ?? localStorage;
    this.now = deps.now ?? Date.now;
    try {
      this.cals = JSON.parse(this.storage.getItem(CALENDARS) ?? "[]") as Calendar[];
    } catch {
      /* no cached calendars */
    }
    try {
      const raw = this.storage.getItem(SNAPSHOT);
      if (raw) {
        const s = JSON.parse(raw) as { from: string; to: string; syncedAt?: number; at?: number; fullAt?: number; events: Stored[] };
        const syncedAt = s.syncedAt ?? s.at ?? 0;
        this.win = { from: new Date(s.from), to: new Date(s.to), syncedAt, fullAt: s.fullAt ?? syncedAt, events: s.events.map(unstore) };
      }
    } catch {
      /* no snapshot */
    }
    try {
      this.queue = JSON.parse(this.storage.getItem(QUEUE) ?? "[]") as QueuedOp[];
    } catch {
      this.queue = [];
    }
  }

  onUpdate(cb: () => void): void {
    this.cb = cb;
  }

  readonly auth = {
    signedIn: () => this.invoke<boolean>("google_signed_in"),
    signIn: async () => {
      await this.invoke("google_sign_in");
      this.error = null;
      this.calsAt = 0;
      this.lastAttempt = 0;
    },
    cancelSignIn: async () => {
      await this.invoke("google_sign_in_cancel");
    },
    signOut: async () => {
      await this.invoke("google_sign_out");
      this.session++;
      this.invalidate();
      this.win = null;
      this.cals = [];
      this.calsAt = 0;
      this.lastAttempt = 0;
      this.error = null;
      this.failed = [];
      this.pendingIds.clear();
      this.queue = [];
      try {
        this.storage.removeItem(SNAPSHOT);
        this.storage.removeItem(CALENDARS);
        this.storage.removeItem(QUEUE);
      } catch {
        /* ignore */
      }
    },
  };

  syncStatus(): SyncStatus {
    return { syncedAt: this.win?.syncedAt || null, error: this.error, failed: this.failed };
  }

  pendingCount(): number {
    return this.queue.length;
  }

  /** Messages about queued changes that could not be saved (each returned once). */
  takeNotices(): string[] {
    const n = this.notices;
    this.notices = [];
    return n;
  }

  cachedCalendars(): Calendar[] {
    return this.cals;
  }

  cachedEvents(): CalEvent[] {
    return this.win?.events ?? [];
  }

  async listCalendars(): Promise<Calendar[]> {
    const session = this.session;
    let list: CalDto[];
    try {
      list = await this.invoke<CalDto[]>("google_calendars");
    } catch (e) {
      if (session === this.session) this.error = msgOf(clean(e));
      throw clean(e);
    }
    if (session !== this.session) return [];
    this.cals = list;
    this.calsAt = this.now();
    this.save(CALENDARS, list);
    return list;
  }

  private save(key: string, value: unknown): void {
    try {
      this.storage.setItem(key, JSON.stringify(value));
    } catch {
      /* storage full or unavailable: just not cached */
    }
  }

  private saveWin(): void {
    if (this.win) this.save(SNAPSHOT, { ...this.win, events: this.win.events.map(store) });
  }

  /** Nothing fetched before this moment may be stored any more. */
  private invalidate(): void {
    this.committed = ++this.seq;
  }

  /** The cache as it should look: what Google said, plus the changes still waiting to be sent. */
  private withQueue(events: CalEvent[]): CalEvent[] {
    return this.queue.reduce((evs, op) => applyEdit(evs, op.edit), events);
  }

  /**
   * Fetch a range (or, with `since`, only what changed in it since then), cache it unless something
   * newer happened meanwhile, and return its events.
   */
  private async fetchWindow(from: Date, to: Date, since?: number): Promise<CalEvent[]> {
    await this.flush();
    const seq = ++this.seq;
    this.lastAttempt = this.now();
    const started = this.now();
    try {
      // never fetch with an unknown calendar list: "no calendars" would look like "no events"
      if (!this.cals.length || this.now() - this.calsAt >= FRESH_MS) await this.listCalendars();
      const base = since !== undefined ? this.win : null;
      const res = await this.invoke<EventsDto>("google_events", {
        timeMin: from.toISOString(),
        timeMax: to.toISOString(),
        calendarIds: this.cals.map((c) => c.id),
        ...(base ? { updatedMin: new Date(since! - SKEW_MS).toISOString() } : {}),
      });
      const failedIds = new Set(res.failed.map((f) => f.calendarId));
      let events: CalEvent[];
      if (base) {
        // merge the changes into what we have; drop calendars that are gone
        const known = new Set(this.cals.map((c) => c.id));
        const byId = new Map(base.events.filter((e) => known.has(e.calendarId)).map((e) => [e.id, e]));
        for (const d of res.events) {
          const id = d.calendarId + ":" + d.id;
          if (d.cancelled) byId.delete(id);
          else byId.set(id, toEvent(d));
        }
        events = [...byId.values()];
      } else {
        const kept = overlapping(this.win?.events ?? [], from, to).filter((e) => failedIds.has(e.calendarId));
        events = [...res.events.map(toEvent), ...kept];
      }
      events = this.withQueue(events);
      if (seq > this.committed) {
        this.committed = seq;
        this.win = { from, to, syncedAt: started, fullAt: base ? base.fullAt : started, events };
        this.error = null;
        this.failed = [...failedIds].map((id) => this.cals.find((c) => c.id === id)?.name ?? id);
        this.saveWin();
      }
      return overlapping(events, from, to);
    } catch (e) {
      if (seq > this.committed) this.error = msgOf(clean(e));
      throw clean(e);
    }
  }

  private refreshInBackground(w: Win): void {
    if (this.background) return;
    this.background = true;
    const delta = this.now() - w.fullAt < FULL_MS && w.syncedAt > 0;
    void this.fetchWindow(w.from, w.to, delta ? w.syncedAt : undefined)
      .catch(() => {
        /* keep showing what we have; syncStatus() carries the reason */
      })
      .finally(() => {
        this.background = false;
        this.cb?.();
      });
  }

  private covers(from: Date, to: Date): boolean {
    return !!this.win && this.win.from <= from && this.win.to >= to;
  }

  peekEvents(from: Date, to: Date): { events: CalEvent[]; complete: boolean } {
    return { events: overlapping(this.win?.events ?? [], from, to), complete: this.covers(from, to) };
  }

  async listEvents(from: Date, to: Date, force = false): Promise<CalEvent[]> {
    const w = this.win;
    if (!force && w && this.covers(from, to)) {
      if (this.now() - this.lastAttempt >= FRESH_MS) this.refreshInBackground(w);
      return overlapping(w.events, from, to);
    }
    const events = await this.fetchWindow(addDays(from, -PAD_DAYS), addDays(to, PAD_DAYS));
    return overlapping(events, from, to);
  }

  /**
   * A change reached Google: apply it to the cache, then fetch the real result. The change is
   * done, so a failing fetch is not an error for the caller (it would invite doing it twice).
   */
  private async afterChange(edit: CacheEdit): Promise<void> {
    this.invalidate();
    const w = this.win;
    if (!w) return;
    this.win = { ...w, events: applyEdit(w.events, edit) };
    this.saveWin();
    try {
      await this.fetchWindow(w.from, w.to);
    } catch {
      this.lastAttempt = 0; // try again at the next chance
    }
  }

  /** Keep a change Google could not be reached for, and show it in the cache right away. */
  private enqueue(op: QueuedOp): void {
    this.queue.push(op);
    this.save(QUEUE, this.queue);
    this.invalidate();
    if (this.win) {
      this.win = { ...this.win, events: applyEdit(this.win.events, op.edit) };
      this.saveWin();
    }
    this.lastAttempt = 0;
  }

  /**
   * Send a change now, or queue it when Google can't be reached. Returns true when it was queued.
   * Other errors are thrown as they are.
   */
  private async sendOrQueue(op: QueuedOp): Promise<boolean> {
    if (this.queue.length) {
      // keep the order: this waits behind the changes made before it
      this.enqueue(op);
      void this.flush();
      return true;
    }
    try {
      await this.invoke(op.command, op.args);
      return false;
    } catch (e) {
      if (!isOffline(e)) throw clean(e);
      this.enqueue(op);
      return true;
    }
  }

  /** Send the queued changes, in order, until one can't reach Google. */
  flush(): Promise<void> {
    if (!this.queue.length) return Promise.resolve();
    this.flushing ??= (async () => {
      try {
        while (this.queue.length) {
          const op = this.queue[0]!;
          try {
            await this.invoke(op.command, op.args);
          } catch (e) {
            if (isOffline(e)) return;
            this.notices.push(`Couldn't save "${op.label}": ${msgOf(clean(e))}`);
          }
          this.queue.shift();
          this.save(QUEUE, this.queue);
        }
      } finally {
        this.flushing = null;
      }
    })();
    return this.flushing;
  }

  async createEvent(ev: NewEvent): Promise<CalEvent> {
    const args = {
      calendarId: ev.calendarId,
      title: ev.title,
      allDay: ev.allDay,
      start: ev.allDay ? fmtKey(ev.start) : localStamp(ev.start),
      end: ev.allDay ? fmtKey(ev.end) : localStamp(ev.end),
      timeZone: localZone(),
      recurrence: ev.recurrence ? toRRule(ev.recurrence, ev.allDay) : null,
      ...extrasArgs(ev),
    };
    const content = JSON.stringify(args);
    const id = this.pendingIds.get(content) ?? newEventId();
    this.pendingIds.set(content, id);
    let created: CalEvent;
    try {
      created = toEvent(await this.invoke<EventDto>("google_create", { args: { ...args, id } }));
    } catch (e) {
      if (!isOffline(e)) throw clean(e);
      // offline: keep it, show it now, send it later (with the same id, so it can't be doubled)
      this.pendingIds.delete(content);
      const local: CalEvent = {
        id: ev.calendarId + ":" + id,
        eventId: id,
        title: ev.title,
        calendarId: ev.calendarId,
        start: ev.start,
        end: ev.end,
        allDay: ev.allDay,
        recurring: !!ev.recurrence,
        location: ev.location ?? null,
        description: ev.description ?? null,
        colorId: ev.colorId ?? null,
        transparent: !!ev.transparent,
        reminders: ev.reminders ?? null,
        organizerSelf: true,
        pending: true,
      };
      await this.sendOrQueue({ command: "google_create", args: { args: { ...args, id } }, label: ev.title, edit: { add: store(local) } });
      return local;
    }
    this.pendingIds.delete(content);
    await this.afterChange({ add: store(created) });
    return created;
  }

  async loadForEdit(ev: CalEvent): Promise<EditSource> {
    const one: EventTimes = { start: ev.start, end: ev.end, allDay: ev.allDay };
    // not on Google yet, or Google can't be reached: edit what we know (this event only)
    if (ev.pending || !ev.eventId) return { one };
    let d: DetailDto;
    try {
      d = await this.invoke<DetailDto>("google_event_detail", { calendarId: ev.calendarId, eventId: ev.eventId });
    } catch (e) {
      if (isOffline(e)) return { one };
      throw clean(e);
    }
    const series = d.series ? toTimes(d.series) : null;
    if (!d.series || !series) return { one: toTimes(d) };
    return { one: toTimes(d), series: { ...series, id: d.series.id, rule: parseRRule(d.series.recurrence, series.start) } };
  }

  /** Sends only what changed, so an event keeps its time zone and a series its exceptions. */
  async updateEvent(ev: CalEvent, src: EditSource, patch: EditPatch, scope: EditScope): Promise<void> {
    const whole = scope === "all" && !!src.series;
    const eventId = whole ? src.series!.id : ev.eventId!;
    const original: EventTimes = whole ? src.series! : src.one;
    // a single occurrence can't change its repeat rule
    const setRecurrence = (whole || !src.series) && patch.recurrence !== "keep";
    const rec = patch.recurrence === "keep" ? null : patch.recurrence.rec;
    const title = patch.title !== ev.title ? patch.title : null;
    // Google wants start, end and their zones along with a new repeat rule
    const times =
      patch.timesChanged || setRecurrence
        ? {
            allDay: patch.allDay,
            start: patch.allDay ? fmtKey(patch.start) : instant(patch.start),
            end: patch.allDay ? fmtKey(patch.end) : instant(patch.end),
            startTimeZone: original.startZone ?? localZone(),
            endTimeZone: original.endZone ?? original.startZone ?? localZone(),
          }
        : null;
    const extras = extrasArgs(patch.extras);
    const match: Match = { calendarId: ev.calendarId, eventId, series: whole };
    const set: Partial<Stored> = { ...(title !== null ? { title } : {}), ...(patch.extras ?? {}) };
    // the cache only moves this occurrence's times; a series' new times come with the next fetch
    if (!whole && times) Object.assign(set, { start: patch.start.toISOString(), end: patch.end.toISOString(), allDay: patch.allDay });
    // an event still waiting to be created: change what will be created instead
    if (ev.pending && this.rewriteQueuedCreate(ev, patch)) return;

    if (title !== null || times || setRecurrence || Object.keys(extras).length) {
      await this.sendOrQueue({
        command: "google_update",
        args: { args: { calendarId: ev.calendarId, eventId, title, times, setRecurrence, recurrence: setRecurrence && rec ? toRRule(rec, patch.allDay) : null, ...extras } },
        label: patch.title,
        edit: { change: match, set },
      });
    }
    if (patch.calendarId !== ev.calendarId) {
      try {
        const queued = await this.sendOrQueue({
          command: "google_move",
          args: { calendarId: ev.calendarId, eventId, destination: patch.calendarId },
          label: patch.title,
          edit: { change: match, set: { ...set, calendarId: patch.calendarId } },
        });
        if (queued) return;
      } catch (e) {
        await this.afterChange({ change: match, set });
        throw new Error("Saved, but could not move it to the other calendar: " + msgOf(e));
      }
      set.calendarId = patch.calendarId;
    }
    if (this.queue.length) return; // shown from the queue; synced later
    await this.afterChange({ change: match, set });
  }

  /** Change a create that is still queued; false if there is none for this event. */
  private rewriteQueuedCreate(ev: CalEvent, patch: EditPatch): boolean {
    const op = this.queue.find((o) => o.command === "google_create" && "add" in o.edit && o.edit.add.eventId === ev.eventId);
    if (!op || !("add" in op.edit)) return false;
    const args = (op.args as { args: Record<string, unknown> }).args;
    Object.assign(args, {
      title: patch.title,
      calendarId: patch.calendarId,
      allDay: patch.allDay,
      start: patch.allDay ? fmtKey(patch.start) : localStamp(patch.start),
      end: patch.allDay ? fmtKey(patch.end) : localStamp(patch.end),
      ...extrasArgs(patch.extras),
    });
    if (patch.recurrence !== "keep") args.recurrence = patch.recurrence.rec ? toRRule(patch.recurrence.rec, patch.allDay) : null;
    op.label = patch.title;
    op.edit = { add: store({ ...unstore(op.edit.add), ...(patch.extras ?? {}), title: patch.title, calendarId: patch.calendarId, id: patch.calendarId + ":" + ev.eventId, start: patch.start, end: patch.end, allDay: patch.allDay }) };
    this.save(QUEUE, this.queue);
    this.invalidate();
    if (this.win) {
      this.win = { ...this.win, events: applyEdit(this.win.events.filter((e) => e.eventId !== ev.eventId), op.edit) };
      this.saveWin();
    }
    return true;
  }

  async deleteEvent(ev: CalEvent, scope: EditScope): Promise<void> {
    let id = ev.eventId ?? "";
    const whole = scope === "all" && !!ev.recurring;
    // never sent: forget it, and everything queued for it
    if (ev.pending && this.queue.some((o) => o.command === "google_create" && "add" in o.edit && o.edit.add.eventId === id)) {
      this.queue = this.queue.filter((o) => JSON.stringify(o.args).indexOf(`"${id}"`) < 0);
      this.save(QUEUE, this.queue);
      this.invalidate();
      if (this.win) {
        this.win = { ...this.win, events: this.win.events.filter((e) => e.eventId !== id) };
        this.saveWin();
      }
      return;
    }
    // events cached before series ids were tracked: ask Google
    if (whole) id = ev.seriesId ?? (await this.loadForEdit(ev)).series?.id ?? id;
    const edit: CacheEdit = { remove: { calendarId: ev.calendarId, eventId: id, series: whole } };
    const queued = await this.sendOrQueue({ command: "google_delete", args: { calendarId: ev.calendarId, eventId: id }, label: ev.title, edit });
    if (!queued) await this.afterChange(edit);
  }

  async respond(ev: CalEvent, response: Exclude<Response, "needsAction">): Promise<void> {
    const edit: CacheEdit = { change: { calendarId: ev.calendarId, eventId: ev.eventId! }, set: { myResponse: response } };
    const queued = await this.sendOrQueue({ command: "google_rsvp", args: { calendarId: ev.calendarId, eventId: ev.eventId, response }, label: ev.title, edit });
    if (!queued) await this.afterChange(edit);
  }

  async search(query: string): Promise<CalEvent[]> {
    const now = this.now();
    const found = await this.invoke<EventDto[]>("google_search", {
      query,
      timeMin: new Date(now - 365 * 86_400_000).toISOString(),
      timeMax: new Date(now + 2 * 365 * 86_400_000).toISOString(),
      calendarIds: this.cals.map((c) => c.id),
    }).catch((e) => {
      throw clean(e);
    });
    return found.map(toEvent);
  }
}
