import "./styles.css";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { CalEvent, Calendar, CalendarProvider, EditSource, Task } from "./types";
import { addDays, addMonths, fmtWhen, hoursOf, monthName, rollover, setHour24, startOfDay, weekStartOf, weekTitle, DAYS, sameDay, type View } from "./dates";
import { hourPx, renderGrid, resetZoom, stepZoom, stripHeight } from "./grid";
import { renderSidebar } from "./sidebar";
import { createPicker } from "./picker";
import { createSignIn } from "./signin";
import { monthCells, renderMonth } from "./month";
import { buildRows, LIST_DAYS, renderList, type ListRow } from "./list";
import { DemoProvider } from "./demo";
import { GoogleProvider } from "./google";
import { asTaskEvent, inTauri, loadTasks } from "./tasks";
import { jalaliMonthLabel } from "./jalali";
import { createSettings } from "./settings";
import { loadCollapsed, loadDismissed, loadHiddenCalendars, loadSettings, loadSidebarShown, saveCollapsed, saveDismissed, saveHiddenCalendars, saveSettings, saveSidebarShown } from "./store";
import { initForm, loadLastCal, saveLastCal } from "./form";
import { createQuickAdd, createSearch } from "./palette";
import { startDesktop } from "./desktop";
import { createHelp } from "./help";
import { menuOpen, showMenu } from "./contextmenu";
import { navItems, navKey, type NavItem } from "./nav";
import { createConfirm } from "./confirm";
import { createGoto } from "./goto";
import { clockOf, dragging, lengthOf } from "./dragcreate";
import { applyTheme } from "./theme";
import { $, keyOf } from "./ui";
import { eventColor } from "./colors";
import { closeDetails, detailsOpen, showDetails } from "./details";

const provider: CalendarProvider = inTauri() ? new GoogleProvider() : new DemoProvider();

let view: View = "week";
/** The date being looked at: week = the week containing it, day = that day, month = the selected day. */
let anchor = startOfDay(new Date());
let events: CalEvent[] = [];
/** Pending tasks (finished ones are never loaded: they just disappear). */
let tasks: Task[] = [];
let calendars: Calendar[] = [];
let syncing = 0;
/** What a slow action is doing right now ("Deleting…"), shown in the header. */
let busy = "";
/** Events being added or saved behind a closed form, oldest first. */
const saves: { label: string }[] = [];
/** Waiting for events the cache doesn't have. */
let loading = false;
/** The day the app thinks it is, to notice midnight passing. */
let lastToday = startOfDay(new Date());

// list view state (same model as the dashboard: one cursor, multi-select, dismiss + undo)
let dismissed = loadDismissed();
let undoStack: string[][] = [];
let cursor = 0;
let selected = new Set<string>();
let rows: ListRow[] = [];

// keyboard cursor over events (Tab) in the week / day / month views: key of the current stop, see nav.ts
let kcur: string | null = null;
// the day cursor (week / month) only shows once it has been moved; Esc hides it
let dayShown = false;

// which calendars are shown, sidebar state
let hidden = loadHiddenCalendars();
let collapsed = loadCollapsed();
let sidebarShown = loadSidebarShown();
let settings = loadSettings();
setHour24(settings.hour24);
applyTheme(settings.theme);
let miniMonth = new Date(anchor.getFullYear(), anchor.getMonth(), 1);
let lastAnchorMonth = `${anchor.getFullYear()}-${anchor.getMonth()}`;

const scroller = $<HTMLDivElement>("scroll");
const colorOf = (ev: CalEvent): string => eventColor(ev, calendars);
const today = (): Date => startOfDay(new Date());

// ---------- errors / sign-in ----------
const msgOf = (e: unknown): string => (e instanceof Error ? e.message : String(e));

let noticeTimer = 0;
/** A short-lived message in the header (click it to dismiss). */
function notify(message: string): void {
  const box = $("calerr");
  box.textContent = "⚠ " + message;
  box.hidden = false;
  clearTimeout(noticeTimer);
  noticeTimer = window.setTimeout(() => (box.hidden = true), 10_000);
}
$("calerr").addEventListener("click", () => ($("calerr").hidden = true));

/** The sign-in card was offered (or declined) for the current failure: don't keep reopening it. */
let signInPrompted = false;

/** Errors starting with "SIGN_IN:" open the sign-in card; everything else shows in the header. */
function showError(e: unknown): void {
  const m = msgOf(e);
  if (m.startsWith("SIGN_IN: ")) {
    signInPrompted = true;
    if (!signin.isOpen()) signin.open(m);
    return;
  }
  notify(m);
}

/** A background sync can find the sign-in expired: offer to sign in again, once. */
function promptSignIn(): void {
  const error = provider.syncStatus?.().error;
  if (!error?.startsWith("SIGN_IN: ")) {
    if (!error) signInPrompted = false;
  } else if (!signInPrompted && !modalOpen()) showError(error);
}

/** The header line: what is happening, or how fresh the events are. */
function renderStatus(): void {
  const s = provider.syncStatus?.();
  const when = s?.syncedAt ? fmtWhen(new Date(s.syncedAt), new Date()) : "";
  let text = "";
  let kind = "";
  if (busy || saves.length || syncing > 0) [text, kind] = [busy || saves[0]?.label || "Syncing…", " busy"];
  else if (s?.error?.startsWith("SIGN_IN: ")) [text, kind] = ["⚠ Not signed in - press r to sign in", " err"];
  else if (s?.error) [text, kind] = [`⚠ ${s.error}` + (when ? ` · showing events from ${when}` : ""), " err"];
  else if (s?.failed.length) [text, kind] = [`⚠ Couldn't load ${s.failed.join(", ")}`, " err"];
  else if (when) text = "Updated " + when;
  const box = $("sync");
  box.textContent = box.title = text;
  box.className = "sync" + kind;
  $("loading").hidden = !(loading && syncing > 0 && !events.length);
}

/** Show a save in the header until the returned function is called. */
function saving(label: string): () => void {
  const entry = { label };
  saves.push(entry);
  renderStatus();
  return () => {
    saves.splice(saves.indexOf(entry), 1);
    renderStatus();
  };
}

const signin = createSignIn({
  signIn: async () => provider.auth?.signIn(),
  cancel: async () => provider.auth?.cancelSignIn(),
  onDone: () => void refreshAll(),
});

let confirmSignOut = false;
let confirmTimer = 0;
function signOutClicked(): void {
  if (!confirmSignOut) {
    confirmSignOut = true;
    clearTimeout(confirmTimer);
    confirmTimer = window.setTimeout(() => {
      confirmSignOut = false;
      render("keep");
    }, 3000);
    render("keep");
    return;
  }
  confirmSignOut = false;
  clearTimeout(confirmTimer);
  provider.auth?.signOut().then(() => {
    loadSeq++; // drop events still on their way for the old account
    events = [];
    calendars = [];
    render("keep");
    signInPrompted = true;
    signin.open("You're signed out. Sign in again to see your calendar.");
  }, showError);
}

// ---------- what range does each view need? ----------
const weekStart = (): Date => weekStartOf(anchor, settings.weekStart);

function weekDays(): Date[] {
  const first = weekStart();
  return Array.from({ length: 7 }, (_, i) => addDays(first, i));
}

function range(): { from: Date; to: Date } {
  if (view === "week") return { from: weekStart(), to: addDays(weekStart(), 7) };
  if (view === "day") return { from: anchor, to: addDays(anchor, 1) };
  if (view === "month") {
    const c = monthCells(anchor, settings.weekStart);
    return { from: c[0]!, to: addDays(c[41]!, 1) };
  }
  return { from: today(), to: addDays(today(), LIST_DAYS + 1) };
}

/** How far (in the view's own unit) the anchor is from now: shown in the header pill. */
function offsetLabel(): string {
  const t = today();
  let n = 0;
  let unit = "w";
  if (view === "week") n = Math.round((weekStart().getTime() - weekStartOf(t, settings.weekStart).getTime()) / (7 * 86_400_000));
  else if (view === "day") {
    n = Math.round((anchor.getTime() - t.getTime()) / 86_400_000);
    unit = "d";
  } else if (view === "month") {
    n = (anchor.getFullYear() - t.getFullYear()) * 12 + anchor.getMonth() - t.getMonth();
    unit = "mo";
  }
  return n === 0 ? "" : `${n > 0 ? "+" : ""}${n}${unit}`;
}

/** Shamsi month name(s) and year the visible range covers. */
function subtitleFor(): string {
  if (view === "month") return jalaliMonthLabel(new Date(anchor.getFullYear(), anchor.getMonth(), 1), new Date(anchor.getFullYear(), anchor.getMonth() + 1, 0), true);
  if (view === "week") return jalaliMonthLabel(weekStart(), addDays(weekStart(), 6), true);
  if (view === "day") return jalaliMonthLabel(anchor, anchor, true);
  return "";
}

function titleFor(): string {
  if (view === "week") return weekTitle(weekStart());
  if (view === "day") return `${DAYS[anchor.getDay()]}, ${monthName(anchor.getMonth())} ${anchor.getDate()}, ${anchor.getFullYear()}`;
  if (view === "month") return `${monthName(anchor.getMonth())} ${anchor.getFullYear()}`;
  return "Upcoming";
}

// ---------- rendering ----------
/** Events of the shown calendars, with the synced copies of tasks dropped or crossed out. */
function visibleEvents(): CalEvent[] {
  const mirror = calendars.find((c) => c.name === "Tasks" && c.writable)?.id;
  return events.filter((e) => !hidden.has(e.calendarId)).flatMap((e) => asTaskEvent(e, mirror, tasks) ?? []);
}

type ScrollMode = "keep" | "top" | "now";

function render(mode: ScrollMode): void {
  if (mode !== "keep") closeDetails();
  renderStatus();
  if (dragging()) return; // redrawing would cut off the drag
  const now = new Date();
  const shown = visibleEvents();
  const grid = view === "week" || view === "day";
  $("dayhead").hidden = !grid;
  scroller.hidden = !grid;
  $("monthview").hidden = view !== "month";
  $("listview").hidden = view !== "list";
  $("title").textContent = titleFor();
  $("navbtns").hidden = view === "list";
  for (const b of document.querySelectorAll<HTMLButtonElement>("#views .tb")) b.classList.toggle("on", b.dataset.view === view);
  $("subtitle").textContent = settings.shamsi ? subtitleFor() : "";
  const off = offsetLabel();
  const pill = $("weekhint");
  pill.hidden = off === "";
  pill.textContent = off;

  // sidebar: the mini calendar follows the main view's month unless you browsed it yourself
  const am = `${anchor.getFullYear()}-${anchor.getMonth()}`;
  if (am !== lastAnchorMonth) {
    lastAnchorMonth = am;
    miniMonth = new Date(anchor.getFullYear(), anchor.getMonth(), 1);
  }
  $("side").hidden = !sidebarShown;
  if (sidebarShown)
    renderSidebar({
      anchor,
      view,
      mini: miniMonth,
      now,
      shamsi: settings.shamsi,
      weekStart: settings.weekStart,
      calendars,
      hidden,
      collapsed,
      onPickDate: pickDate,
      onMiniStep: (d) => {
        miniMonth = new Date(miniMonth.getFullYear(), miniMonth.getMonth() + d, 1);
        render("keep");
      },
      onToggleCalendar: toggleCalendar,
      onSignOut: provider.auth ? signOutClicked : undefined,
      accountLabel: provider.name,
      confirmSignOut,
      onToggleSection: (name) => {
        if (collapsed.has(name)) collapsed.delete(name);
        else collapsed.add(name);
        saveCollapsed(collapsed);
        render("keep");
      },
    });
  picker.refresh();

  if (grid) {
    const keepTop = scroller.scrollTop;
    const days = view === "week" ? weekDays() : [anchor];
    const stripH = renderGrid({
      days,
      events: shown,
      tasks,
      colorOf,
      now,
      shamsi: settings.shamsi,
      hour24: settings.hour24,
      viewHeight: scroller.clientHeight,
      onShowDay: view === "week" ? (d) => setView("day", d) : undefined,
      canEdit: (ev) => !isReadOnly(ev),
      onMoveEvent: (ev, start, end) => void moveEvent(ev, start, end),
      cursor: kcur,
      picked: view === "week" && dayShown && !kcur ? anchor : undefined,
      onEventMenu: eventMenu,
      onEventOpen: openEvent,
      onCreateTimed: (day, slot) => form.openSlot({ date: day, start: clockOf(slot.start), len: lengthOf(slot.len) }),
      onCreateAllDay: (first, last) => form.openSlot({ date: first, start: "", len: String(Math.round((last.getTime() - first.getTime()) / 86_400_000) + 1) }),
    });
    // the scroll area may have a scrollbar the header doesn't: keep the columns lined up
    $("dayhead").style.paddingRight = scroller.offsetWidth - scroller.clientWidth + "px";
    if (mode === "top") scroller.scrollTop = 0;
    else if (mode === "now") scroller.scrollTop = Math.max(0, stripH + hoursOf(now) * hourPx() - scroller.clientHeight / 2);
    else scroller.scrollTop = keepTop;
  } else if (view === "month") {
    renderMonth({ anchor, events: shown, tasks, colorOf, now, shamsi: settings.shamsi, weekStart: settings.weekStart, showPicked: dayShown, cursor: kcur, onEventMenu: eventMenu, onEventOpen: openEvent, onPick: (d) => setView("day", d) });
  } else {
    rows = buildRows(shown, tasks, dismissed, now, colorOf, "var(--accent)");
    cursor = Math.max(0, Math.min(cursor, rows.length - 1));
    renderList({ rows, cursor, selected, tasks, now, onClick: (i) => ((cursor = i), render("keep")), onOpen: (ev) => details(ev, document.querySelector(".lr.cur")), onMenu: eventMenu });
  }
}

/** Does the visible range contain today? (then we centre on "now", otherwise show 12am) */
function showsToday(): boolean {
  const r = range();
  const t = today();
  return r.from <= t && t < r.to;
}

/** Take the provider's latest calendar list (it may have been refreshed along with events). */
function syncCalendars(): void {
  const cached = provider.cachedCalendars();
  if (cached.length) calendars = cached;
}

let loadSeq = 0;
/** Show a range: what's cached at once, then the provider's answer. */
async function load(mode: ScrollMode, force = false): Promise<void> {
  const seq = ++loadSeq;
  syncing++;
  const r = range();
  const peek = provider.peekEvents?.(r.from, r.to);
  if (peek) events = peek.events;
  loading = !peek?.complete;
  // with everything cached the view can be placed right away (and is then left alone)
  render(peek?.complete ? mode : "keep");
  try {
    const evs = await provider.listEvents(r.from, r.to, force);
    if (seq === loadSeq) events = evs; // else a newer navigation superseded this one
  } catch (e) {
    // a provider with a sync status shows the reason in the header; sign-in needs the card
    if (seq === loadSeq && (!provider.syncStatus || msgOf(e).startsWith("SIGN_IN: "))) showError(e);
  } finally {
    syncing--;
  }
  syncCalendars();
  render(seq === loadSeq && !peek?.complete ? mode : "keep");
  desktop.refresh();
}

/**
 * Refresh without any fuss: the provider fetches only if its cache is getting old, and the view
 * is redrawn only if something actually changed.
 */
async function quietRefresh(): Promise<void> {
  if (syncing > 0) return;
  const seq = loadSeq;
  const shownNow = (): string => JSON.stringify([events, calendars]);
  const before = shownNow();
  try {
    const r = range();
    const evs = await provider.listEvents(r.from, r.to);
    if (seq !== loadSeq) return;
    events = evs;
  } catch {
    /* the header shows why */
  }
  syncCalendars();
  promptSignIn();
  if (shownNow() !== before) render("keep");
  else renderStatus();
}

function modeForNav(): ScrollMode {
  return (view === "week" || view === "day") && showsToday() ? "now" : "top";
}

// ---------- navigation ----------
function step(dir: -1 | 1): void {
  kcur = null;
  if (view === "week") {
    // like the month: the same weekday stays selected, and the current week selects today
    const next = addDays(anchor, 7 * dir);
    anchor = sameDay(weekStartOf(next, settings.weekStart), weekStartOf(today(), settings.weekStart)) ? today() : next;
  }
  else if (view === "day") anchor = addDays(anchor, dir);
  else if (view === "month") {
    // keep the same day selected; coming back to the current month selects today
    const next = addMonths(anchor, dir);
    anchor = next.getFullYear() === today().getFullYear() && next.getMonth() === today().getMonth() ? today() : next;
  } else return;
  void load(modeForNav());
}

/** Week / month view: move the selected day, turning the page when it leaves the week / month. */
function moveDay(n: number): void {
  const next = addDays(cursorStop()?.day ?? anchor, n);
  kcur = null;
  dayShown = true;
  const samePage = view === "week" ? sameDay(weekStartOf(next, settings.weekStart), weekStart()) : next.getMonth() === anchor.getMonth();
  anchor = next;
  if (samePage) render("keep");
  else void load(view === "week" ? "keep" : "top");
}

function goToday(): void {
  kcur = null;
  dayShown = false;
  anchor = today();
  if (view === "list") cursor = 0;
  void load("now");
}

function setView(v: View, date?: Date): void {
  kcur = null;
  dayShown = false;
  if (date) anchor = startOfDay(date);
  view = v;
  if (v === "list") {
    cursor = 0;
    selected = new Set();
  }
  void load(modeForNav());
}

// ---------- calendars shown / sidebar ----------
function toggleCalendar(id: string): void {
  if (hidden.has(id)) hidden.delete(id);
  else hidden.add(id);
  saveHiddenCalendars(hidden);
  render("keep");
}

/** A day was picked (mini calendar, go to date): show it in the current view (list -> week). */
function pickDate(d: Date): void {
  kcur = null;
  dayShown = false;
  anchor = startOfDay(d);
  if (view === "list") view = "week";
  void load(modeForNav());
}

// ---------- zoom (week / day) ----------
/** Zoom the time grid, keeping the hour at the middle of the view where it is. */
function zoom(dir: 1 | -1 | 0): void {
  if (view !== "week" && view !== "day") return;
  const centerHour = (scroller.scrollTop + scroller.clientHeight / 2 - stripHeight()) / hourPx();
  if (!(dir === 0 ? resetZoom() : stepZoom(dir))) return;
  render("keep");
  scroller.scrollTop = Math.max(0, stripHeight() + centerHour * hourPx() - scroller.clientHeight / 2);
}

// ---------- list actions ----------
function dismissSelectionOrCursor(): void {
  const keys = selected.size ? [...selected] : rows[cursor] && !rows[cursor]!.taskOnly ? [rows[cursor]!.key] : [];
  if (!keys.length) return;
  for (const k of keys) dismissed.add(k);
  undoStack.push(keys);
  saveDismissed(dismissed);
  selected = new Set();
  render("keep");
}

function undoDismiss(): void {
  const keys = undoStack.pop();
  if (!keys) return;
  for (const k of keys) dismissed.delete(k);
  saveDismissed(dismissed);
  render("keep");
}

function openRowInGoogle(): void {
  const r = rows[cursor];
  if (!r) return;
  const url = `https://calendar.google.com/calendar/u/0/r/day/${r.date.getFullYear()}/${r.date.getMonth() + 1}/${r.date.getDate()}`;
  if (inTauri()) void openUrl(url);
  else window.open(url, "_blank");
}

function toggleSelect(): void {
  const r = rows[cursor];
  if (!r) return;
  if (selected.has(r.key)) selected.delete(r.key);
  else selected.add(r.key);
  cursor = Math.min(rows.length - 1, cursor + 1);
  render("keep");
}

// ---------- calendar picker (v), form, help ----------
const picker = createPicker({
  calendars: () => calendars,
  hidden: () => hidden,
  onToggle: toggleCalendar,
  onShowAll: () => {
    hidden = new Set();
    saveHiddenCalendars(hidden);
    render("keep");
  },
});

const form = initForm({
  provider,
  calendars: () => calendars.filter((c) => c.writable),
  defaultDate: () => {
    if (view === "list") return today();
    return cursorStop()?.day ?? anchor;
  },
  onCreated: () => void load("keep"),
  saving,
  canReopen: () => !modalOpen(),
  notify,
});

const settingsPanel = createSettings({
  get: () => settings,
  set: (patch) => {
    const weekMoved = patch.weekStart !== undefined && patch.weekStart !== settings.weekStart;
    settings = { ...settings, ...patch };
    saveSettings(settings);
    setHour24(settings.hour24);
    applyTheme(settings.theme);
    desktop.settingsChanged();
    if (weekMoved) void load("keep");
    else render("keep");
  },
  sidebar: () => sidebarShown,
  toggleSidebar: () => {
    sidebarShown = !sidebarShown;
    saveSidebarShown(sidebarShown);
    render("keep");
  },
});

const goto = createGoto({ viewing: () => anchor, go: pickDate });

// ---------- search (/) and quick add (A) ----------
const search = createSearch({
  cached: () => provider.cachedEvents?.() ?? events,
  remote: provider.search ? (q) => provider.search!(q) : undefined,
  hidden: () => hidden,
  calendars: () => calendars,
  colorOf: (ev) => colorOf(ev),
  go: (ev) => void goToEvent(ev),
});

/** Show an event's day (in the current view; the list goes to the week), select it and open its card. */
async function goToEvent(ev: CalEvent): Promise<void> {
  anchor = startOfDay(ev.start < today() && ev.end > today() ? today() : ev.start);
  if (view === "list") view = "week";
  kcur = navKey(ev, anchor);
  await load("keep");
  const el = document.querySelector(".kcur");
  el?.scrollIntoView({ block: "center" });
  details(ev, el);
}

const quick = createQuickAdd({
  calendars: () => calendars.filter((c) => c.writable),
  defaultCalendar: () => {
    const w = calendars.filter((c) => c.writable);
    return w.find((c) => c.id === loadLastCal()) ?? w[0];
  },
  create: async (ev) => {
    await provider.createEvent(ev);
    saveLastCal(ev.calendarId);
    await load("keep");
  },
  saving,
  canReopen: () => !modalOpen(),
  notify,
});

// ---------- header buttons (the same as H / t / L, d / w / m / s and a) ----------
for (const b of document.querySelectorAll<HTMLButtonElement>("#app .top .tb")) {
  b.addEventListener("mousedown", (e) => e.preventDefault()); // keep the keyboard where it was
}
$("nav-prev").addEventListener("click", () => step(-1));
$("nav-next").addEventListener("click", () => step(1));
$("nav-today").addEventListener("click", goToday);
$("add-btn").addEventListener("click", () => form.open());
for (const b of document.querySelectorAll<HTMLButtonElement>("#views .tb")) {
  b.addEventListener("click", () => setView(b.dataset.view as View));
}

// ---------- Tab cursor, edit / duplicate / delete ----------
const confirm = createConfirm();

function visibleDays(): Date[] {
  if (view === "week") return weekDays();
  if (view === "day") return [anchor];
  if (view === "month") return monthCells(anchor, settings.weekStart);
  return [];
}
const stops = (): NavItem[] => navItems(visibleEvents(), visibleDays());
const cursorStop = (): NavItem | null => (kcur ? (stops().find((s) => s.key === kcur) ?? null) : null);

/** The event the keyboard is on: the Tab cursor, or the highlighted row in the list view. */
function cursorEvent(): CalEvent | null {
  if (view === "list") return rows[cursor]?.ev ?? null;
  return cursorStop()?.ev ?? null;
}

/** Tab / Shift+Tab: next / previous event in reading order, wrapping around. */
function moveCursor(dir: 1 | -1): void {
  const all = stops();
  if (!all.length) return;
  const i = all.findIndex((s) => s.key === kcur);
  let next = i < 0 ? (dir === 1 ? 0 : all.length - 1) : (i + dir + all.length) % all.length;
  // from the day cursor: Tab starts at that day's first event (or the next one after it),
  // Shift+Tab at its last (or the one before)
  if (i < 0 && dayShown) {
    const t = anchor.getTime();
    const from = dir === 1 ? all.findIndex((s) => s.day.getTime() >= t) : all.filter((s) => s.day.getTime() <= t).length - 1;
    if (from >= 0) next = from;
  }
  kcur = all[next]!.key;
  render("keep");
  document.querySelector(".kcur")?.scrollIntoView({ block: "nearest", inline: "nearest" });
}

/** Esc: drop the event and day cursors; the hidden day goes back to today if it is on screen. */
function hideCursors(): void {
  kcur = null;
  dayShown = false;
  const t = today();
  const showsNow = view === "week" ? sameDay(weekStartOf(t, settings.weekStart), weekStart()) : view === "month" && t.getFullYear() === anchor.getFullYear() && t.getMonth() === anchor.getMonth();
  if (showsNow) anchor = t;
  render("keep");
}

/** h l / ← →: the selected day (week, month). The day view has none: H / L turn the day. */
function sideways(dir: -1 | 1): void {
  if (view === "week" || view === "month") moveDay(dir);
}

/** j k / ↓ ↑: the row (list), the week (month), scrolling (week, day). */
function vertical(dir: -1 | 1): void {
  if (view === "month") return moveDay(7 * dir);
  if (view !== "list") return void scroller.scrollBy({ top: 60 * dir });
  cursor = Math.max(0, Math.min(rows.length - 1, cursor + dir));
  render("keep");
}

const calendarOf = (ev: CalEvent): Calendar | undefined => calendars.find((c) => c.id === ev.calendarId);
/** Not known to be writable (including while the calendar list is still unknown). */
const isReadOnly = (ev: CalEvent): boolean => !calendarOf(ev)?.writable;
const readOnlyNote = (ev: CalEvent): void => notify(calendarOf(ev) ? "That calendar is read-only" : "Your calendars are still loading - try again in a moment");

/** Fetch what the form needs about an event, then open it. */
async function openWith(ev: CalEvent, show: (ev: CalEvent, src: EditSource) => void): Promise<void> {
  if (busy) return;
  busy = "Opening…";
  renderStatus();
  try {
    const src = await provider.loadForEdit(ev);
    if (!modalOpen()) show(ev, src); // unless something else was opened meanwhile
  } catch (e) {
    showError(e);
  } finally {
    busy = "";
    renderStatus();
  }
}

async function startEdit(ev: CalEvent): Promise<void> {
  if (isReadOnly(ev)) return readOnlyNote(ev);
  await openWith(ev, form.openEdit);
}

/** y: the add form with a copy of the event's details, ready to change. */
async function startDuplicate(ev: CalEvent): Promise<void> {
  await openWith(ev, form.openDuplicate);
}

/** Where the last click landed: the details card opens next to it. */
let lastClicked: Element | null = null;
document.addEventListener("mousedown", (e) => (lastClicked = e.target as Element), true);

/** The details card for an event, next to `anchor` (or the selected event). */
function details(ev: CalEvent, anchor?: Element | null): void {
  const at = (anchor ?? document.querySelector(".kcur, .lr.cur"))?.getBoundingClientRect() ?? null;
  showDetails(ev, calendarOf(ev), colorOf(ev), at, {
    edit: (e) => void startEdit(e),
    duplicate: (e) => void startDuplicate(e),
    remove: (e) => void startDelete(e),
    respond: (e, answer) => {
      if (!provider.respond) return;
      busy = "Saving…";
      renderStatus();
      provider.respond(e, answer).then(
        () => void load("keep"),
        showError,
      ).finally(() => {
        busy = "";
        renderStatus();
      });
    },
    open: (url) => (inTauri() ? void openUrl(url) : void window.open(url, "_blank")),
  });
}

/** A left-click on an event: put the cursor on it and show its details. */
function openEvent(ev: CalEvent, day: Date): void {
  kcur = navKey(ev, startOfDay(day));
  const target = lastClicked?.closest(".ev, .chip, .mev") ?? null;
  render("keep");
  // the click's element was redrawn: find the new one at the same place
  details(ev, document.querySelector(".kcur") ?? target);
}

/** d: ask first; for a repeating event also whether it is this one or the whole series. */
async function startDelete(ev: CalEvent): Promise<void> {
  if (isReadOnly(ev)) return readOnlyNote(ev);
  if (busy) return;
  const scope = await confirm.askDelete(ev.title, !!ev.recurring);
  if (!scope) return;
  const at = kcur ? stops().findIndex((s) => s.key === kcur) : -1;
  busy = "Deleting…";
  renderStatus();
  try {
    await provider.deleteEvent(ev, scope);
  } catch (e) {
    return showError(e);
  } finally {
    busy = "";
    renderStatus();
  }
  await load("keep");
  if (at >= 0) {
    // keep the cursor where it was: on whatever moved up into that spot
    const all = stops();
    kcur = all.length ? all[Math.min(at, all.length - 1)]!.key : null;
    render("keep");
  }
}

/** An event was dragged to new times: save them (for a repeating one, ask this one or the series). */
async function moveEvent(ev: CalEvent, start: Date, end: Date): Promise<void> {
  if (busy) return void render("keep");
  busy = "Saving…";
  renderStatus();
  try {
    const src = await provider.loadForEdit(ev);
    let scope: "one" | "all" = "one";
    let s = start;
    let e = end;
    if (src.series) {
      busy = "";
      renderStatus();
      const chosen = await confirm.askMove(ev.title);
      if (!chosen) return void render("keep");
      scope = chosen;
      busy = "Saving…";
      renderStatus();
      if (scope === "all") {
        // the series moves by the same amount; a whole series only changes its time of day here
        if (!sameDay(start, ev.start)) {
          notify("To move a whole series to another day, use Edit (e)");
          return void render("keep");
        }
        const dStart = start.getTime() - ev.start.getTime();
        const dEnd = end.getTime() - ev.end.getTime();
        s = new Date(src.series.start.getTime() + dStart);
        e = new Date(src.series.end.getTime() + dEnd);
      }
    }
    await provider.updateEvent(ev, src, { title: ev.title, calendarId: ev.calendarId, start: s, end: e, allDay: false, timesChanged: true, recurrence: "keep" }, scope);
    kcur = null;
  } catch (err) {
    showError(err);
  } finally {
    busy = "";
    renderStatus();
  }
  await load("keep");
}

function eventMenu(ev: CalEvent, x: number, y: number): void {
  const ro = isReadOnly(ev);
  showMenu(x, y, [
    { label: ro ? "Edit (read-only calendar)" : "Edit event…", disabled: ro, run: () => void startEdit(ev) },
    { label: "Duplicate…", run: () => void startDuplicate(ev) },
    { label: "Delete…", disabled: ro, run: () => void startDelete(ev) },
  ]);
}

/** A dialog or menu has the keyboard. */
const modalOpen = (): boolean => detailsOpen() || search.isOpen() || quick.isOpen() || form.isOpen() || picker.isOpen() || signin.isOpen() || settingsPanel.isOpen() || goto.isOpen() || confirm.isOpen() || menuOpen();

const help = createHelp(() => (form.isOpen() ? "form" : picker.isOpen() ? "calendars" : view));

// Ctrl+/ (or Ctrl+?) toggles the help; Esc closes it first. Capture phase so it works inside inputs too.
document.addEventListener(
  "keydown",
  (e) => {
    const key = keyOf(e);
    if (e.ctrlKey && (key === "i" || key === "I")) {
      if (form.isOpen() || picker.isOpen() || signin.isOpen() || goto.isOpen()) return;
      settingsPanel.toggle();
    } else if (e.ctrlKey && (key === "/" || key === "?")) help.toggle();
    else if (help.isOpen() && e.key === "Escape") help.close();
    else return;
    e.preventDefault();
    e.stopPropagation();
  },
  true,
);

document.addEventListener("keydown", (e) => {
  if (modalOpen() || e.ctrlKey || e.metaKey || e.altKey) return;
  const t = e.target as HTMLElement | null;
  if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA")) return;
  const scrollable = view === "week" || view === "day";
  // WebKitGTK reports Shift+Tab as key "Unidentified" (code "Tab"): go by the physical key
  // and on a non-Latin layout (Persian...) by the key's US letter, so h / l / a... still work
  const k = e.code === "Tab" || e.key === "ISO_Left_Tab" ? "Tab" : keyOf(e);
  switch (k) {
    case "h": case "ArrowLeft": sideways(-1); break;
    case "l": case "ArrowRight": sideways(1); break;
    case "j": case "ArrowDown": vertical(1); break;
    case "k": case "ArrowUp": vertical(-1); break;
    case "H": step(-1); break;
    case "L": step(1); break;
    case "t": goToday(); break;
    case "0": if (scrollable) zoom(0); else goToday(); break;
    case "-": case "_": zoom(-1); break;
    case "=": case "+": zoom(1); break;
    case "J": if (scrollable) scroller.scrollTop = scroller.scrollHeight; break;
    case "K": if (scrollable) scroller.scrollTop = 0; break;
    case " ": {
      if (view === "list") toggleSelect();
      else {
        const ev = cursorEvent();
        if (ev) details(ev);
      }
      break;
    }
    case "x": {
      // list view: hide the row; week / day / month: delete the selected event (asks first)
      if (view === "list") dismissSelectionOrCursor();
      else {
        const ev = cursorEvent();
        if (ev) void startDelete(ev);
      }
      break;
    }
    case "u": if (view === "list") undoDismiss(); break;
    case "Enter": {
      if (t?.tagName === "BUTTON") return; // let it press the button
      if (view === "list") openRowInGoogle();
      else {
        const ev = cursorEvent();
        if (ev) void startEdit(ev);
        else if ((view === "month" || view === "week") && dayShown) setView("day", anchor);
      }
      break;
    }
    case "Tab": if (view === "list") return; moveCursor(e.shiftKey || e.key === "ISO_Left_Tab" ? -1 : 1); break;
    case "Escape": if (!kcur && !dayShown) return; hideCursors(); break;
    case "e": { const ev = cursorEvent(); if (ev) void startEdit(ev); break; }
    case "o": { const ev = cursorEvent(); if (ev) details(ev); break; }
    case "y": { const ev = cursorEvent(); if (ev) void startDuplicate(ev); break; }
    case "Delete": { const ev = cursorEvent(); if (ev) void startDelete(ev); break; }
    case "d": {
      if (view === "list") dismissSelectionOrCursor();
      else if (view === "day") setView("week");
      // the day of the selected event; in the month view otherwise the selected day
      else setView("day", cursorStop()?.day ?? anchor);
      break;
    }
    case "g": goto.open(); break;
    case "m": setView(view === "month" ? "week" : "month"); break;
    case "w": setView("week"); break;
    case "s": setView(view === "list" ? "week" : "list"); break;
    case "v": picker.open(); break;
    case "b": sidebarShown = !sidebarShown; saveSidebarShown(sidebarShown); render("keep"); break;
    case "a": form.open(); break;
    case "A": quick.open(); break;
    case "/": search.open(); break;
    case "r": void refreshAll(); break; // fetches even if the cache looks fresh
    default: return;
  }
  e.preventDefault();
});

// ---------- data ----------
async function refreshTasks(): Promise<void> {
  tasks = await loadTasks();
  render("keep");
}

/** Fetch everything again, now. */
async function refreshAll(): Promise<void> {
  signInPrompted = false;
  void refreshTasks();
  syncing++;
  renderStatus();
  try {
    calendars = await provider.listCalendars();
  } catch (e) {
    if (!provider.syncStatus || msgOf(e).startsWith("SIGN_IN: ")) showError(e);
  } finally {
    syncing--;
  }
  await load("keep", true);
}

/** Midnight passed while the app was open: follow along to the new day / week / month. */
function followToday(): boolean {
  const now = today();
  if (sameDay(now, lastToday)) return false;
  const next = rollover(view, anchor, lastToday, now, settings.weekStart);
  lastToday = now;
  const moved = !sameDay(next, anchor);
  if (moved) kcur = null;
  anchor = next;
  void load(moved ? modeForNav() : "keep");
  return true;
}

provider.onUpdate?.(() => void quietRefresh()); // a background refresh finished

// every minute: keep the "now" line moving and pick up changes made elsewhere
setInterval(() => {
  if (followToday()) return;
  if (!form.isOpen()) render("keep");
  void quietRefresh();
}, 60_000);
setInterval(() => void refreshTasks(), 5 * 60_000);
// a window drag fires many resize events per frame: redraw once per frame, not once per event
let resizeQueued = false;
window.addEventListener("resize", () => {
  if (resizeQueued) return;
  resizeQueued = true;
  requestAnimationFrame(() => {
    resizeQueued = false;
    render("keep");
  });
});
window.addEventListener("focus", () => {
  void refreshTasks();
  if (!followToday()) void quietRefresh();
});
window.addEventListener("online", () => void refreshAll());

// Re-centre on "now" a few times right after launch: the window may not have its real size
// yet on the first render. Stops as soon as you scroll or press a key yourself.
let touched = false;
for (const ev of ["wheel", "keydown", "mousedown"]) document.addEventListener(ev, () => (touched = true), { capture: true, once: true });

/** Browser demo only: ?open=search|quick|form|details[&q=text] opens a box (for screenshots and testing). */
function demoOpen(): void {
  if (inTauri()) return;
  const q = new URLSearchParams(location.search);
  const text = q.get("q") ?? "";
  if (q.get("open")) document.documentElement.classList.add("no-anim"); // screenshots catch the first frame
  const type = (id: string) => {
    const input = $<HTMLInputElement>(id);
    input.value = text;
    input.dispatchEvent(new Event("input"));
  };
  switch (q.get("open")) {
    case "search": search.open(); type("search-input"); break;
    case "quick": quick.open(); type("quick-input"); break;
    case "form": form.open(); break;
    case "details": {
      const ev = events.find((e) => e.title.toLowerCase().includes(text.toLowerCase() || "sync"));
      if (ev) openEvent(ev, ev.start);
      break;
    }
  }
}

// Browser demo only: ?view=month&theme=light opens a given view / theme (for screenshots), unsaved.
if (!inTauri()) {
  const q = new URLSearchParams(location.search);
  const v = q.get("view");
  if (v === "week" || v === "day" || v === "month" || v === "list") view = v;
  const th = q.get("theme");
  if (th === "light" || th === "dark") applyTheme(th);
}

const desktop = startDesktop({
  events: () => provider.cachedEvents?.() ?? events,
  calendars: () => calendars,
  hidden: () => hidden,
  settings: () => settings,
  quickAdd: () => {
    closeDetails();
    quick.open();
  },
  notify,
});

void (async () => {
  void refreshTasks();
  calendars = provider.cachedCalendars();
  if (provider.auth && !(await provider.auth.signedIn())) {
    signInPrompted = true;
    signin.open();
    render("now");
    return;
  }
  // draws the cached events first; the network is only waited for when there are none
  void load("now").then(() => demoOpen());
  for (const ms of [60, 250, 700]) setTimeout(() => !touched && !modalOpen() && view === "week" && showsToday() && render("now"), ms);
})();
