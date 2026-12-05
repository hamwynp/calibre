import { describe, expect, it } from "vitest";
import { FRESH_MS, FULL_MS, GoogleProvider, type KeyValueStore } from "../src/google";
import type { CalEvent, EditPatch, EditSource } from "../src/types";

const FROM = new Date(2026, 10, 30);
const TO = new Date(2026, 11, 7);
const CALS = [
  { id: "a", name: "Alpha", color: "#fff", writable: true },
  { id: "b", name: "Beta", color: "#000", writable: true },
];
const dto = (id: string, calendarId = "a", title = id) => ({ id, title, calendarId, start: "2026-12-01T09:00:00Z", end: "2026-12-01T10:00:00Z", allDay: false, recurring: false });

function memory(): KeyValueStore {
  const m = new Map<string, string>();
  return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => void m.set(k, v), removeItem: (k) => void m.delete(k) };
}

type Handler = (args: Record<string, any>) => unknown;

/** A stand-in for the Rust side: every command is a handler a test can replace. */
function setup(storage = memory()) {
  const calls: { command: string; args: Record<string, any> }[] = [];
  const server = { events: [dto("1"), dto("2", "b")], failed: [] as { calendarId: string; message: string }[] };
  const on: Record<string, Handler> = {
    google_calendars: () => CALS,
    google_events: () => ({ events: server.events, failed: server.failed }),
    google_create: ({ args }) => dto(args.id, args.calendarId, args.title),
    google_update: () => null,
    google_delete: () => null,
    google_move: () => null,
    google_rsvp: () => null,
    google_sign_out: () => null,
  };
  const clock = { now: 1_000_000 };
  const provider = new GoogleProvider({
    storage,
    now: () => clock.now,
    invoke: async <T>(command: string, args: Record<string, any> = {}) => {
      calls.push({ command, args });
      return (await on[command]!(args)) as T;
    },
  });
  const sent = (command: string) => calls.filter((c) => c.command === command).map((c) => c.args);
  return { provider, on, server, clock, calls, sent, storage };
}

const offline: Handler = () => {
  throw "Can't reach Google";
};
const settle = () => new Promise((r) => setTimeout(r, 0));
const ids = (events: CalEvent[]) => events.map((e) => e.eventId).sort();

describe("offline", () => {
  it("shows cached calendars and events to a fresh start without the network", async () => {
    const first = setup();
    await first.provider.listEvents(FROM, TO);

    const second = setup(first.storage);
    second.on.google_calendars = second.on.google_events = offline;
    expect(second.provider.cachedCalendars()).toEqual(CALS);
    expect(second.provider.peekEvents(FROM, TO)).toMatchObject({ complete: true });
    expect(ids(await second.provider.listEvents(FROM, TO))).toEqual(["1", "2"]);
    await settle();
    expect(second.provider.syncStatus()).toMatchObject({ error: "Can't reach Google", syncedAt: 1_000_000 });
  });

  it("never replaces the cache with a fetch made without a calendar list", async () => {
    const s = setup();
    s.on.google_calendars = offline;
    await expect(s.provider.listEvents(FROM, TO)).rejects.toBe("Can't reach Google");
    expect(s.sent("google_events")).toHaveLength(0);
    // back online: the calendar list is fetched first
    s.on.google_calendars = () => CALS;
    expect(ids(await s.provider.listEvents(FROM, TO))).toEqual(["1", "2"]);
    expect(s.sent("google_events")[0]!.calendarIds).toEqual(["a", "b"]);
  });

  it("tries a failing background refresh once, not in a loop", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_events = offline;
    s.clock.now += FRESH_MS;
    let updates = 0;
    // like the app: every update asks for the events again
    s.provider.onUpdate(() => {
      updates++;
      void s.provider.listEvents(FROM, TO);
    });
    await s.provider.listEvents(FROM, TO);
    await settle();
    await settle();
    expect(updates).toBe(1);
    expect(s.sent("google_events")).toHaveLength(2);
  });
});

describe("fetching", () => {
  it("serves fresh data from the cache, but fetches when forced", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    await s.provider.listEvents(FROM, TO);
    expect(s.sent("google_events")).toHaveLength(1);
    s.server.events = [dto("3")];
    expect(ids(await s.provider.listEvents(FROM, TO, true))).toEqual(["3"]);
  });

  it("refreshes events and calendars once they are old, asking only for what changed", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.clock.now += FRESH_MS;
    // what Google answers to updatedMin: the new event, and "1" deleted
    s.server.events = [dto("3"), { id: "1", calendarId: "a", cancelled: true } as never];
    await s.provider.listEvents(FROM, TO);
    await settle();
    expect(s.sent("google_calendars")).toHaveLength(2);
    expect(s.sent("google_events")[1]!.updatedMin).toBe(new Date(1_000_000 - 5 * 60_000).toISOString());
    expect(ids(await s.provider.listEvents(FROM, TO))).toEqual(["2", "3"]);
  });

  it("does a full fetch again after a while", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.clock.now += FULL_MS;
    s.server.events = [dto("3")];
    await s.provider.listEvents(FROM, TO);
    await settle();
    expect(s.sent("google_events")[1]!.updatedMin).toBeUndefined();
    expect(ids(await s.provider.listEvents(FROM, TO))).toEqual(["3"]);
  });

  it("keeps the older events of a calendar that failed, and says so", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.server.events = [dto("3")];
    s.server.failed = [{ calendarId: "b", message: "boom" }];
    expect(ids(await s.provider.listEvents(FROM, TO, true))).toEqual(["2", "3"]);
    expect(s.provider.syncStatus().failed).toEqual(["Beta"]);
    expect(ids(s.provider.peekEvents(FROM, TO).events)).toEqual(["2", "3"]);
  });

  it("does not let an older fetch overwrite a newer one", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    let release!: (v: unknown) => void;
    s.on.google_events = () => new Promise((r) => (release = r));
    const slow = s.provider.listEvents(FROM, TO, true);
    await settle();
    s.on.google_events = () => ({ events: [dto("new")], failed: [] });
    await s.provider.listEvents(FROM, TO, true);
    release({ events: [dto("old")], failed: [] });
    await slow;
    expect(ids(s.provider.peekEvents(FROM, TO).events)).toEqual(["new"]);
  });

  it("drops answers that arrive after signing out", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    let release!: (v: unknown) => void;
    s.on.google_events = () => new Promise((r) => (release = r));
    const slow = s.provider.listEvents(FROM, TO, true);
    await settle();
    await s.provider.auth.signOut();
    release({ events: [dto("1")], failed: [] });
    await slow;
    expect(s.provider.peekEvents(FROM, TO).events).toEqual([]);
    expect(s.storage.getItem("calibre.google.snapshot")).toBeNull();
  });
});

describe("creating", () => {
  const event = { title: "Lab", calendarId: "a", start: new Date(2026, 11, 1, 9), end: new Date(2026, 11, 1, 10), allDay: false };

  it("succeeds even if the refresh afterwards fails, and shows the event", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_events = offline;
    const created = await s.provider.createEvent(event);
    expect(s.provider.peekEvents(FROM, TO).events.map((e) => e.id)).toContain(created.id);
  });

  it("reuses the id when the same event is retried, and not otherwise", async () => {
    const s = setup();
    s.on.google_create = offline;
    await expect(s.provider.createEvent(event)).rejects.toBeTruthy();
    await expect(s.provider.createEvent(event)).rejects.toBeTruthy();
    await expect(s.provider.createEvent({ ...event, title: "Other" })).rejects.toBeTruthy();
    s.on.google_create = ({ args }) => dto(args.id);
    await s.provider.createEvent(event);
    await s.provider.createEvent(event); // a deliberate second copy
    const [a, b, other, retried, copy] = s.sent("google_create").map((x) => x.args.id as string);
    expect(a).toMatch(/^[0-9a-v]{26}$/);
    expect([b, retried]).toEqual([a, a]);
    expect(other).not.toBe(a);
    expect(copy).not.toBe(a);
  });
});

describe("editing", () => {
  const start = new Date("2026-12-01T09:00:00Z");
  const end = new Date("2026-12-01T10:00:00Z");
  const ev: CalEvent = { id: "a:1", eventId: "1", calendarId: "a", title: "1", start, end, allDay: false };
  const times = { start, end, allDay: false, startZone: "Europe/London", endZone: "Europe/London" };
  const src: EditSource = { one: times };
  const patch: EditPatch = { title: "1", calendarId: "a", start, end, allDay: false, timesChanged: false, recurrence: "keep" };
  const series: EditSource = { one: times, series: { ...times, id: "s", rule: { rec: { freq: "weekly", interval: 1 }, exotic: false } } };

  it("sends only the title when only the title changed", async () => {
    const s = setup();
    await s.provider.updateEvent(ev, src, { ...patch, title: "New" }, "one");
    expect(s.sent("google_update")[0]!.args).toMatchObject({ eventId: "1", title: "New", times: null, setRecurrence: false });
  });

  it("keeps the event's time zone when the time changes", async () => {
    const s = setup();
    await s.provider.updateEvent(ev, src, { ...patch, timesChanged: true, start: new Date("2026-12-01T11:00:00Z") }, "one");
    expect(s.sent("google_update")[0]!.args).toMatchObject({
      title: null,
      times: { start: "2026-12-01T11:00:00Z", startTimeZone: "Europe/London", endTimeZone: "Europe/London" },
    });
  });

  it("leaves a series' times alone when renaming all of it", async () => {
    const s = setup();
    await s.provider.updateEvent({ ...ev, recurring: true }, series, { ...patch, title: "New" }, "all");
    expect(s.sent("google_update")[0]!.args).toMatchObject({ eventId: "s", times: null, setRecurrence: false });
  });

  it("sends times along with a new repeat rule", async () => {
    const s = setup();
    await s.provider.updateEvent(ev, src, { ...patch, recurrence: { rec: { freq: "daily", interval: 1 } } }, "one");
    expect(s.sent("google_update")[0]!.args).toMatchObject({ setRecurrence: true, recurrence: "RRULE:FREQ=DAILY", times: { startTimeZone: "Europe/London" } });
  });

  it("only moves when only the calendar changed", async () => {
    const s = setup();
    await s.provider.updateEvent(ev, src, { ...patch, calendarId: "b" }, "one");
    expect(s.sent("google_update")).toHaveLength(0);
    expect(s.sent("google_move")[0]).toEqual({ calendarId: "a", eventId: "1", destination: "b" });
  });
});

describe("deleting", () => {
  it("removes the event even if the refresh afterwards fails", async () => {
    const s = setup();
    const events = await s.provider.listEvents(FROM, TO);
    s.on.google_events = offline;
    await s.provider.deleteEvent(events.find((e) => e.eventId === "1")!, "one");
    expect(ids(s.provider.peekEvents(FROM, TO).events)).toEqual(["2"]);
  });
});

const noNet: Handler = () => {
  throw "OFFLINE: Can't reach Google";
};

describe("changes made offline", () => {
  const event = { title: "Lab", calendarId: "a", start: new Date(2026, 11, 1, 9), end: new Date(2026, 11, 1, 10), allDay: false, location: "Room 2" };

  it("keeps a new event, shows it, and creates it once Google is back", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_create = noNet;
    const local = await s.provider.createEvent(event);
    expect(local.pending).toBe(true);
    expect(s.provider.pendingCount()).toBe(1);
    expect(s.provider.peekEvents(FROM, TO).events.map((e) => e.title)).toContain("Lab");

    s.on.google_create = ({ args }) => dto(args.id, args.calendarId, args.title);
    s.server.events = [dto("1"), dto("2", "b"), dto(local.eventId!, "a", "Lab")];
    await s.provider.listEvents(FROM, TO, true);
    const sent = s.sent("google_create");
    expect(sent.at(-1)!.args).toMatchObject({ id: local.eventId, title: "Lab", location: "Room 2" });
    expect(s.provider.pendingCount()).toBe(0);
    expect(ids(s.provider.peekEvents(FROM, TO).events)).toEqual(["1", "2", local.eventId].sort());
  });

  it("survives a restart", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_delete = noNet;
    await s.provider.deleteEvent(s.provider.peekEvents(FROM, TO).events.find((e) => e.eventId === "1")!, "one");
    const again = setup(s.storage);
    expect(again.provider.pendingCount()).toBe(1);
    expect(ids(again.provider.peekEvents(FROM, TO).events)).toEqual(["2"]);
    await again.provider.listEvents(FROM, TO, true);
    expect(again.sent("google_delete")).toEqual([{ calendarId: "a", eventId: "1" }]);
  });

  it("sends changes in order, and an edit of an unsent event changes what is created", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_create = s.on.google_update = noNet;
    const local = await s.provider.createEvent(event);
    const src = await s.provider.loadForEdit(local);
    await s.provider.updateEvent(local, src, { title: "Lab 2", calendarId: "a", start: event.start, end: event.end, allDay: false, timesChanged: false, recurrence: "keep" }, "one");
    expect(s.provider.pendingCount()).toBe(1);
    expect(s.provider.peekEvents(FROM, TO).events.filter((e) => e.pending).map((e) => e.title)).toEqual(["Lab 2"]);
    s.on.google_create = ({ args }) => dto(args.id, args.calendarId, args.title);
    await s.provider.flush();
    expect(s.sent("google_create").at(-1)!.args.title).toBe("Lab 2");
    expect(s.sent("google_update")).toHaveLength(0);
  });

  it("deleting an unsent event just forgets it", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_create = noNet;
    const local = await s.provider.createEvent(event);
    await s.provider.deleteEvent(local, "one");
    expect(s.provider.pendingCount()).toBe(0);
    expect(s.sent("google_delete")).toHaveLength(0);
    expect(ids(s.provider.peekEvents(FROM, TO).events)).toEqual(["1", "2"]);
  });

  it("drops a queued change Google refuses, and says so once", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_rsvp = noNet;
    const ev = s.provider.peekEvents(FROM, TO).events.find((e) => e.eventId === "1")!;
    await s.provider.respond(ev, "accepted");
    expect(s.provider.peekEvents(FROM, TO).events.find((e) => e.eventId === "1")!.myResponse).toBe("accepted");
    s.on.google_rsvp = () => {
      throw "You are not a guest of this event";
    };
    await s.provider.flush();
    expect(s.provider.pendingCount()).toBe(0);
    expect(s.provider.takeNotices()).toEqual(['Couldn\'t save "1": You are not a guest of this event']);
    expect(s.provider.takeNotices()).toEqual([]);
  });

  it("edits offline from what is cached", async () => {
    const s = setup();
    await s.provider.listEvents(FROM, TO);
    s.on.google_event_detail = noNet;
    const ev = s.provider.peekEvents(FROM, TO).events.find((e) => e.eventId === "1")!;
    expect(await s.provider.loadForEdit(ev)).toEqual({ one: { start: ev.start, end: ev.end, allDay: false } });
  });

  it("shows other errors as they are, without queueing", async () => {
    const s = setup();
    s.on.google_delete = () => {
      throw "Google didn't allow that";
    };
    await expect(s.provider.deleteEvent({ id: "a:1", eventId: "1", calendarId: "a", title: "x", start: FROM, end: TO, allDay: false }, "one")).rejects.toBe("Google didn't allow that");
    expect(s.provider.pendingCount()).toBe(0);
  });
});

describe("details", () => {
  it("sends location, notes, color, free/busy and reminders, and reads them back", async () => {
    const s = setup();
    await s.provider.createEvent({ title: "T", calendarId: "a", start: FROM, end: TO, allDay: true, location: "Here", description: "Notes", colorId: "5", transparent: true, reminders: [10] });
    expect(s.sent("google_create")[0]!.args).toMatchObject({ location: "Here", description: "Notes", colorId: "5", transparent: true, reminders: [10] });
    const start = new Date("2026-12-01T09:00:00Z");
    const ev: CalEvent = { id: "a:1", eventId: "1", calendarId: "a", title: "1", start, end: start, allDay: false };
    await s.provider.updateEvent(ev, { one: { start, end: start, allDay: false } }, { title: "1", calendarId: "a", start, end: start, allDay: false, timesChanged: false, recurrence: "keep", extras: { reminders: null, colorId: null } }, "one");
    expect(s.sent("google_update")[0]!.args).toMatchObject({ title: null, times: null, useDefaultReminders: true, colorId: "" });
  });
});
