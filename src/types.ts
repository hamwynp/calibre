export interface Calendar {
  id: string;
  name: string;
  color: string;
  /** false for read-only calendars (holidays, subscribed...). */
  writable: boolean;
  /** Minutes before the start of the calendar's default reminders. */
  defaultReminders?: number[];
}

export type Response = "accepted" | "declined" | "tentative" | "needsAction";

export interface Attendee {
  email: string;
  name?: string | null;
  response: Response;
  self: boolean;
  organizer: boolean;
}

/** What an event has besides its times; also what the form can set. */
export interface EventExtras {
  location?: string | null;
  description?: string | null;
  /** Google event color "1".."11"; empty / missing = the calendar's color. */
  colorId?: string | null;
  /** Shown as free (doesn't block time). */
  transparent?: boolean;
  /** Popup reminders, minutes before; null / missing = the calendar's defaults. */
  reminders?: number[] | null;
}

export type Freq = "daily" | "weekdays" | "weekly" | "monthly" | "yearly";

export interface Recurrence {
  freq: Freq;
  /** Repeat every N days/weeks/months/years (ignored for weekdays). */
  interval: number;
  /** Last day (inclusive) an occurrence may start on. */
  until?: Date | null;
  /** Total number of occurrences. */
  count?: number | null;
}

export interface CalEvent {
  id: string;
  title: string;
  calendarId: string;
  start: Date;
  /** For all-day events `end` is exclusive (the day after the last day). */
  end: Date;
  allDay: boolean;
  /** True when this is one occurrence of a repeating event. */
  recurring?: boolean;
  /** The provider's own id for this event (Google: without the calendar prefix). */
  eventId?: string;
  /** For an occurrence of a repeating event: the id of the whole series (when the provider knows it). */
  seriesId?: string;
  location?: string | null;
  description?: string | null;
  meetUrl?: string | null;
  htmlLink?: string | null;
  colorId?: string | null;
  transparent?: boolean;
  reminders?: number[] | null;
  attendees?: Attendee[];
  /** Your answer when you are a guest. */
  myResponse?: Response | null;
  /** You organize it (or it has no other organizer). */
  organizerSelf?: boolean;
  /** Not yet saved to the provider (made offline). */
  pending?: boolean;
}

export interface NewEvent extends EventExtras {
  title: string;
  calendarId: string;
  start: Date;
  end: Date;
  allDay: boolean;
  recurrence?: Recurrence;
}

/** A repeat rule as read back from the provider. */
export interface ParsedRule {
  /** The rule in calibre's terms; null = does not repeat. */
  rec: Recurrence | null;
  /** True when the rule has parts calibre can't show (e.g. "every 3 days", BYMONTHDAY): it is kept unless changed. */
  exotic: boolean;
}

/** One event's times, as the edit form needs them. */
export interface EventTimes {
  start: Date;
  end: Date;
  allDay: boolean;
  /** The time zones the event was written in (IANA names); edits keep them. */
  startZone?: string;
  endZone?: string;
}

/** What the edit form needs to know about an event. */
export interface EditSource {
  /** This exact event / occurrence. */
  one: EventTimes;
  /** Present when the event repeats: the whole series (its first start and rule). */
  series?: EventTimes & { id: string; rule: ParsedRule };
}

export type EditScope = "one" | "all";

export interface EditPatch {
  title: string;
  /** The calendar the event should be on (differs from its current one = move it). */
  calendarId: string;
  start: Date;
  end: Date;
  allDay: boolean;
  /** False when date, start and length were left as they were: the times are then not sent. */
  timesChanged: boolean;
  /** "keep" leaves the repeat rule alone; otherwise it is replaced (null = stop repeating). */
  recurrence: "keep" | { rec: Recurrence | null };
  /** Only the details that changed (a missing key is left alone). */
  extras?: EventExtras;
}

export type Priority = "H" | "M" | "L" | "";

/** A Taskwarrior task (read-only here). */
export interface Task {
  id: string;
  title: string;
  due: Date | null;
  priority: Priority;
}

/** How up to date the data on screen is. */
export interface SyncStatus {
  /** When the events were last fetched (ms since the epoch), or null if never. */
  syncedAt: number | null;
  /** Why the latest sync failed, or null. */
  error: string | null;
  /** Names of calendars that could not be loaded (their older events are still shown). */
  failed: string[];
}

/** Anything that can supply calendars/events. */
export interface CalendarProvider {
  readonly name: string;
  listCalendars(): Promise<Calendar[]>;
  /** The calendars already on hand, without waiting for the network. */
  cachedCalendars(): Calendar[];
  /** `force` fetches from the source even if what's cached looks fresh. */
  listEvents(from: Date, to: Date, force?: boolean): Promise<CalEvent[]>;
  /** The cached events in a range, at once; `complete` is false if part of it was never fetched. */
  peekEvents?(from: Date, to: Date): { events: CalEvent[]; complete: boolean };
  syncStatus?(): SyncStatus;
  createEvent(ev: NewEvent): Promise<CalEvent>;
  /** Fetch what the edit form needs (for repeating events: the series too). */
  loadForEdit(ev: CalEvent): Promise<EditSource>;
  /** Delete an event; scope "one" = just this occurrence, "all" = the whole series. */
  deleteEvent(ev: CalEvent, scope: EditScope): Promise<void>;
  /** Change an event; scope "one" = just this occurrence, "all" = the whole series. */
  updateEvent(ev: CalEvent, src: EditSource, patch: EditPatch, scope: EditScope): Promise<void>;
  /** Answer an invitation (this event / occurrence). */
  respond?(ev: CalEvent, response: Exclude<Response, "needsAction">): Promise<void>;
  /** Search events beyond what is cached. */
  search?(query: string): Promise<CalEvent[]>;
  /** Everything cached (for local search and reminders). */
  cachedEvents?(): CalEvent[];
  /** Changes waiting to be sent (made offline). */
  pendingCount?(): number;
  /** Register a callback for when fresher data arrived in the background. */
  onUpdate?(cb: () => void): void;
  /** Present for providers that need a sign-in (Google). */
  auth?: {
    signedIn(): Promise<boolean>;
    signIn(): Promise<void>;
    /** Stop waiting for a sign-in that is in progress. */
    cancelSignIn(): Promise<void>;
    signOut(): Promise<void>;
  };
}
