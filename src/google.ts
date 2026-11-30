import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import type { CalEvent, Calendar, CalendarProvider, EditPatch, EditScope, EditSource, EventTimes, NewEvent, SyncStatus } from "./types";
import { addDays, fmtKey, pad2 } from "./dates";
import { parseRRule, toRRule } from "./recurrence";

interface CalDto {
  id: string;
  name: string;
  color: string;
  writable: boolean;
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
export const FRESH_MS = 2 * 60_000;
const PAD_DAYS = 45;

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

const msgOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));
const overlapping = (events: CalEvent[], from: Date, to: Date): CalEvent[] => events.filter((e) => e.end > from && e.start < to);

/** The one cached range of events. */
interface Win {
  from: Date;
  to: Date;
  syncedAt: number;
  events: CalEvent[];
}

export interface GoogleDeps {
  invoke?: Invoke;
  storage?: KeyValueStore;
  now?: () => number;
}

/**
 * Google Calendar via the Rust side. Fetches a padded window of events and serves
 * navigation from it; refreshes in the background (stale-while-revalidate) and keeps
 * the calendars and the last window in localStorage so the app opens instantly, even offline.
 *
 * Rules that protect the cache: it is only replaced by a successful fetch made with a real
 * calendar list; a calendar that fails to load keeps its older events; and a fetch that started
 * before a newer one (or before a change you made) never overwrites it.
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
        const s = JSON.parse(raw) as { from: string; to: string; syncedAt?: number; at?: number; events: (Omit<CalEvent, "start" | "end"> & { start: string; end: string })[] };
        this.win = {
          from: new Date(s.from),
          to: new Date(s.to),
          syncedAt: s.syncedAt ?? s.at ?? 0,
          events: s.events.map((e) => ({ ...e, start: new Date(e.start), end: new Date(e.end) })),
        };
      }
    } catch {
      /* no snapshot */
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
      try {
        this.storage.removeItem(SNAPSHOT);
        this.storage.removeItem(CALENDARS);
      } catch {
        /* ignore */
      }
    },
  };

  syncStatus(): SyncStatus {
    return { syncedAt: this.win?.syncedAt || null, error: this.error, failed: this.failed };
  }

  cachedCalendars(): Calendar[] {
    return this.cals;
  }

  async listCalendars(): Promise<Calendar[]> {
    const session = this.session;
    let list: CalDto[];
    try {
      list = await this.invoke<CalDto[]>("google_calendars");
    } catch (e) {
      if (session === this.session) this.error = msgOf(e);
      throw e;
    }
    if (session !== this.session) return [];
    this.cals = list;
    this.calsAt = this.now();
    this.store(CALENDARS, list);
    return list;
  }

  private store(key: string, value: unknown): void {
    try {
      this.storage.setItem(key, JSON.stringify(value));
    } catch {
      /* storage full or unavailable: just not cached */
    }
  }

  /** Nothing fetched before this moment may be stored any more. */
  private invalidate(): void {
    this.committed = ++this.seq;
  }

  /** Fetch a range, cache it unless something newer happened meanwhile, and return its events. */
  private async fetchWindow(from: Date, to: Date): Promise<CalEvent[]> {
    const seq = ++this.seq;
    this.lastAttempt = this.now();
    try {
      // never fetch with an unknown calendar list: "no calendars" would look like "no events"
      if (!this.cals.length || this.now() - this.calsAt >= FRESH_MS) await this.listCalendars();
      const res = await this.invoke<EventsDto>("google_events", { timeMin: from.toISOString(), timeMax: to.toISOString(), calendarIds: this.cals.map((c) => c.id) });
      const failedIds = new Set(res.failed.map((f) => f.calendarId));
      const kept = overlapping(this.win?.events ?? [], from, to).filter((e) => failedIds.has(e.calendarId));
      const events = [...res.events.map(toEvent), ...kept];
      if (seq > this.committed) {
        this.committed = seq;
        this.win = { from, to, syncedAt: this.now(), events };
        this.error = null;
        this.failed = [...failedIds].map((id) => this.cals.find((c) => c.id === id)?.name ?? id);
        this.store(SNAPSHOT, this.win);
      }
      return events;
    } catch (e) {
      if (seq > this.committed) this.error = msgOf(e);
      throw e;
    }
  }

  private refreshInBackground(from: Date, to: Date): void {
    if (this.background) return;
    this.background = true;
    void this.fetchWindow(from, to)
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
      if (this.now() - this.lastAttempt >= FRESH_MS) this.refreshInBackground(w.from, w.to);
      return overlapping(w.events, from, to);
    }
    const events = await this.fetchWindow(addDays(from, -PAD_DAYS), addDays(to, PAD_DAYS));
    return overlapping(events, from, to);
  }

  /**
   * A change reached Google: apply it to the cache, then fetch the real result. The change is
   * done, so a failing fetch is not an error for the caller (it would invite doing it twice).
   */
  private async afterChange(apply: (events: CalEvent[]) => CalEvent[]): Promise<void> {
    this.invalidate();
    const w = this.win;
    if (!w) return;
    this.win = { ...w, events: apply(w.events) };
    this.store(SNAPSHOT, this.win);
    try {
      await this.fetchWindow(w.from, w.to);
    } catch {
      this.lastAttempt = 0; // try again at the next chance
    }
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
    };
    const content = JSON.stringify(args);
    const id = this.pendingIds.get(content) ?? newEventId();
    this.pendingIds.set(content, id);
    const created = toEvent(await this.invoke<EventDto>("google_create", { args: { ...args, id } }));
    this.pendingIds.delete(content);
    await this.afterChange((events) => [...events, created]);
    return created;
  }

  async loadForEdit(ev: CalEvent): Promise<EditSource> {
    const d = await this.invoke<DetailDto>("google_event_detail", { calendarId: ev.calendarId, eventId: ev.eventId });
    const one = toTimes(d);
    if (!d.series) return { one };
    const series = toTimes(d.series);
    return { one, series: { ...series, id: d.series.id, rule: parseRRule(d.series.recurrence, series.start) } };
  }

  /** Sends only what changed, so an event keeps its time zone and a series its exceptions. */
  async updateEvent(ev: CalEvent, src: EditSource, patch: EditPatch, scope: EditScope): Promise<void> {
    const whole = scope === "all" && !!src.series;
    const eventId = whole ? src.series!.id : ev.eventId;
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
    if (title !== null || times || setRecurrence) {
      await this.invoke("google_update", {
        args: { calendarId: ev.calendarId, eventId, title, times, setRecurrence, recurrence: setRecurrence && rec ? toRRule(rec, patch.allDay) : null },
      });
    }

    const changed = (events: CalEvent[], calendarId: string): CalEvent[] =>
      events.map((e) => {
        if (e.calendarId !== ev.calendarId) return e;
        const hit = whole ? e.seriesId === eventId || e.eventId === eventId : e.eventId === eventId;
        if (!hit) return e;
        const moved = { ...e, calendarId, id: calendarId + ":" + e.eventId, title: title ?? e.title };
        return !whole && times ? { ...moved, start: patch.start, end: patch.end, allDay: patch.allDay } : moved;
      });

    if (patch.calendarId !== ev.calendarId) {
      try {
        await this.invoke("google_move", { calendarId: ev.calendarId, eventId, destination: patch.calendarId });
      } catch (e) {
        await this.afterChange((events) => changed(events, ev.calendarId));
        throw new Error("Saved, but could not move it to the other calendar: " + msgOf(e));
      }
    }
    await this.afterChange((events) => changed(events, patch.calendarId));
  }

  async deleteEvent(ev: CalEvent, scope: EditScope): Promise<void> {
    let id = ev.eventId ?? "";
    const whole = scope === "all" && !!ev.recurring;
    // events cached before series ids were tracked: ask Google
    if (whole) id = ev.seriesId ?? (await this.loadForEdit(ev)).series?.id ?? id;
    await this.invoke("google_delete", { calendarId: ev.calendarId, eventId: id });
    await this.afterChange((events) => events.filter((e) => !(e.calendarId === ev.calendarId && (e.eventId === id || (whole && e.seriesId === id)))));
  }
}
