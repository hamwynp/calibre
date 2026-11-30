import type { Calendar } from "./types";
import { addDays, monthName, sameDay, startOfDay, weekDayNames, weekStartOf, type WeekStart } from "./dates";
import { jalaliMonthLabel, jalaliOf } from "./jalali";
import { $, el } from "./ui";

export interface SideCtx {
  /** The date the main view is showing. */
  anchor: Date;
  /** Which main view is showing (the selected-day circle is hidden for month and list). */
  view: "week" | "day" | "month" | "list";
  /** The month the mini calendar shows (browsable on its own). */
  mini: Date;
  now: Date;
  shamsi: boolean;
  weekStart: WeekStart;
  calendars: Calendar[];
  hidden: Set<string>;
  collapsed: Set<string>;
  onPickDate: (d: Date) => void;
  onMiniStep: (delta: number) => void;
  onToggleCalendar: (id: string) => void;
  onToggleSection: (name: string) => void;
  /** Present when the provider has a sign-in: shows "Sign out" at the bottom. */
  onSignOut?: () => void;
  /** Label for the footer, e.g. "Google Calendar". */
  accountLabel?: string;
  /** True while a sign-out confirmation is pending. */
  confirmSignOut?: boolean;
}

const CHECK = '<svg viewBox="0 0 12 12"><path d="M2.5 6.2l2.4 2.4 4.6-5"/></svg>';

/** The colored checkbox used in the sidebar and the calendar picker. */
export function calBox(color: string, on: boolean): HTMLElement {
  const b = el("span", "box");
  b.style.borderColor = color;
  if (on) {
    b.style.background = color;
    b.innerHTML = CHECK;
  }
  return b;
}

function sectionHead(ctx: SideCtx, name: string, label: string): HTMLElement {
  const h = el("div", "sec-head");
  h.append(el("i", "", ctx.collapsed.has(name) ? "▸" : "▾"), el("b", "", label));
  h.addEventListener("click", () => ctx.onToggleSection(name));
  return h;
}

/** Left strip: small month calendar and "My calendars" with what's shown. */
export function renderSidebar(ctx: SideCtx): void {
  const root = $<HTMLElement>("side");

  // ---- mini month ----
  const head = el("div", "mini-head");
  const prev = el("button", "", "‹");
  const next = el("button", "", "›");
  prev.title = "Previous month";
  next.title = "Next month";
  prev.addEventListener("click", () => ctx.onMiniStep(-1));
  next.addEventListener("click", () => ctx.onMiniStep(1));
  const title = el("b", "", `${monthName(ctx.mini.getMonth())} ${ctx.mini.getFullYear()}`);
  if (ctx.shamsi) {
    const last = new Date(ctx.mini.getFullYear(), ctx.mini.getMonth() + 1, 0);
    title.append(el("small", "", jalaliMonthLabel(ctx.mini, last)));
  }
  head.append(title, prev, next);

  const grid = el("div", "mini");
  for (const d of weekDayNames(ctx.weekStart)) grid.append(el("div", "dow", d[0]));
  const start = weekStartOf(new Date(ctx.mini.getFullYear(), ctx.mini.getMonth(), 1), ctx.weekStart);
  const aDay = startOfDay(ctx.anchor);
  for (let i = 0; i < 42; i++) {
    const d = addDays(start, i);
    let cls = "d";
    if (d.getMonth() !== ctx.mini.getMonth()) cls += " out";
    if (sameDay(d, ctx.now)) cls += " today";
    else if (ctx.view !== "list" && ctx.view !== "month" && sameDay(d, aDay)) cls += " sel";
    const cell = el("div", cls);
    cell.append(el("span", "", String(d.getDate())));
    if (ctx.shamsi) cell.append(el("sup", "", String(jalaliOf(d)[2])));
    cell.addEventListener("click", () => ctx.onPickDate(d));
    grid.append(cell);
  }
  const mini = el("div");
  mini.append(head, grid);

  // ---- my calendars ----
  const mine = el("div");
  mine.append(sectionHead(ctx, "calendars", "My calendars"));
  if (!ctx.collapsed.has("calendars")) {
    const body = el("div", "sec-body");
    if (!ctx.calendars.length) body.append(el("div", "sec-note", "No calendars loaded"));
    for (const c of ctx.calendars) {
      const on = !ctx.hidden.has(c.id);
      const row = el("div", "cal-row" + (on ? "" : " off"));
      row.title = on ? "Hide " + c.name : "Show " + c.name;
      row.append(calBox(c.color, on), el("span", "n", c.name));
      row.addEventListener("click", () => ctx.onToggleCalendar(c.id));
      body.append(row);
    }
    mine.append(body);
  }

  const nodes: HTMLElement[] = [mini, mine];
  if (ctx.onSignOut) {
    const foot = el("div", "side-foot");
    const out = el("button", ctx.confirmSignOut ? "confirm" : "", ctx.confirmSignOut ? "Click again to sign out" : "Sign out");
    out.addEventListener("click", ctx.onSignOut);
    foot.append(el("span", "", ctx.accountLabel ?? ""), out);
    nodes.push(foot);
  }
  root.replaceChildren(...nodes);
}
