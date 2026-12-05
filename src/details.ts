import type { Attendee, CalEvent, Calendar, Response } from "./types";
import { addDays, DAYS, fmtTime, monthShort, sameDay } from "./dates";
import { el, keyOf } from "./ui";

export interface DetailsActions {
  edit: (ev: CalEvent) => void;
  duplicate: (ev: CalEvent) => void;
  remove: (ev: CalEvent) => void;
  respond: (ev: CalEvent, r: Exclude<Response, "needsAction">) => void;
  /** Open a link in the browser. */
  open: (url: string) => void;
}

const dayLabel = (d: Date): string => `${DAYS[d.getDay()]}, ${monthShort(d.getMonth())} ${d.getDate()}`;

/** "Wed, Dec 2 · 3pm – 4pm", "Fri, Dec 4 – Sun, Dec 6", "Thu, Dec 3 · All day". */
export function whenText(ev: CalEvent): string {
  if (ev.allDay) {
    const last = addDays(ev.end, -1);
    return sameDay(ev.start, last) || last < ev.start ? `${dayLabel(ev.start)} · All day` : `${dayLabel(ev.start)} – ${dayLabel(last)}`;
  }
  if (sameDay(ev.start, ev.end) || (ev.end.getHours() === 0 && ev.end.getMinutes() === 0 && sameDay(ev.start, addDays(ev.end, -1))))
    return `${dayLabel(ev.start)} · ${fmtTime(ev.start)} – ${fmtTime(ev.end)}`;
  return `${dayLabel(ev.start)}, ${fmtTime(ev.start)} – ${dayLabel(ev.end)}, ${fmtTime(ev.end)}`;
}

/** 10 -> "10 minutes", 60 -> "1 hour", 1440 -> "1 day", 0 -> "At the start". */
export function reminderText(min: number): string {
  if (min === 0) return "At the start";
  const unit = min % 10080 === 0 ? ["week", min / 10080] : min % 1440 === 0 ? ["day", min / 1440] : min % 60 === 0 ? ["hour", min / 60] : ["minute", min];
  const [u, n] = unit as [string, number];
  return `${n} ${u}${n === 1 ? "" : "s"} before`;
}

const RESPONSE: Record<Response, [string, string]> = {
  accepted: ["✓", "yes"],
  declined: ["✕", "no"],
  tentative: ["?", "maybe"],
  needsAction: ["·", "awaiting"],
};

function guestsBlock(guests: Attendee[]): HTMLElement {
  const box = el("div", "dt-guests");
  const counts = (["accepted", "tentative", "declined", "needsAction"] as Response[])
    .map((r) => [r, guests.filter((g) => g.response === r).length] as const)
    .filter(([, n]) => n > 0)
    .map(([r, n]) => `${n} ${RESPONSE[r][1]}`);
  box.append(el("div", "dt-sum", `${guests.length} guest${guests.length === 1 ? "" : "s"} · ${counts.join(", ")}`));
  for (const g of guests.slice(0, 12)) {
    const row = el("div", "dt-guest r-" + g.response);
    row.append(el("i", "", RESPONSE[g.response][0]), el("span", "", (g.name || g.email) + (g.self ? " (you)" : "")));
    if (g.organizer) row.append(el("small", "", "organizer"));
    row.title = g.email;
    box.append(row);
  }
  if (guests.length > 12) box.append(el("div", "dt-sum", `and ${guests.length - 12} more`));
  return box;
}

let current: { box: HTMLElement; stop: AbortController } | null = null;

export const detailsOpen = (): boolean => current !== null;

export function closeDetails(): void {
  if (!current) return;
  current.stop.abort();
  current.box.remove();
  current = null;
}

/**
 * The event card shown when you click an event (or press Space / o on the selected one): time,
 * calendar, place, video call, reminders, notes and guests, your answer, and the actions.
 * Keys: e edit, y duplicate, x delete, j join the call, g open in Google, a / n / m answer yes / no / maybe.
 */
export function showDetails(ev: CalEvent, cal: Calendar | undefined, color: string, anchor: DOMRect | null, act: DetailsActions): void {
  closeDetails();
  const writable = !!cal?.writable;
  const box = el("div", "pop");
  box.setAttribute("role", "dialog");
  box.style.setProperty("--ev", color);

  const head = el("div", "dt-head");
  head.append(el("i", "dt-swatch"), el("h3", "", ev.title || "(no title)"));
  box.append(head);

  const line = (icon: string, text: string | HTMLElement, cls = ""): HTMLElement => {
    const row = el("div", "dt-row " + cls);
    row.append(el("span", "dt-ic", icon), typeof text === "string" ? el("span", "", text) : text);
    box.append(row);
    return row;
  };

  const tags = [ev.recurring ? "Repeats" : "", ev.transparent ? "Free" : "", ev.pending ? "Waiting to sync" : ""].filter(Boolean).join(" · ");
  line("◷", whenText(ev) + (tags ? ` · ${tags}` : ""));
  line("●", (cal?.name ?? "Calendar") + (writable ? "" : " (read-only)"), "dt-cal");

  if (ev.location) {
    const a = el("a", "", ev.location);
    a.href = "#";
    a.title = "Open in maps";
    a.addEventListener("click", (e) => (e.preventDefault(), act.open("https://www.google.com/maps/search/?api=1&query=" + encodeURIComponent(ev.location!))));
    line("⌖", a);
  }

  const buttons: HTMLButtonElement[] = [];
  const button = (label: string, key: string, run: () => void, cls = ""): HTMLButtonElement => {
    const b = el("button", "pb " + cls);
    b.type = "button";
    b.append(label);
    if (key) b.append(el("kbd", "", key));
    b.addEventListener("click", () => {
      closeDetails();
      run();
    });
    buttons.push(b);
    return b;
  };

  if (ev.meetUrl) {
    const join = button("Join video call", "j", () => act.open(ev.meetUrl!), "primary");
    const row = el("div", "dt-join");
    row.append(join, el("small", "", ev.meetUrl.replace(/^https?:\/\//, "")));
    box.append(row);
  }

  const reminders = ev.reminders ?? cal?.defaultReminders ?? [];
  if (reminders.length) line("◔", reminders.map(reminderText).join(", "));

  if (ev.description) {
    const notes = el("div", "dt-notes");
    // descriptions from Google may be HTML: show the text only
    notes.textContent = new DOMParser().parseFromString(ev.description.replace(/<br\s*\/?>/gi, "\n"), "text/html").body.textContent ?? "";
    box.append(notes);
  }

  if (ev.attendees?.length) box.append(guestsBlock(ev.attendees));

  if (ev.myResponse) {
    const row = el("div", "dt-rsvp");
    row.append(el("span", "", "Going?"));
    const answers: [Exclude<Response, "needsAction">, string, string][] = [
      ["accepted", "Yes", "a"],
      ["declined", "No", "n"],
      ["tentative", "Maybe", "m"],
    ];
    for (const [r, label, key] of answers) row.append(button(label, key, () => act.respond(ev, r), ev.myResponse === r ? "on" : ""));
    box.append(row);
  }

  const foot = el("div", "dt-foot");
  if (writable) foot.append(button("Edit", "e", () => act.edit(ev)));
  foot.append(button("Duplicate", "y", () => act.duplicate(ev)));
  if (writable) foot.append(button("Delete", "x", () => act.remove(ev), "danger"));
  if (ev.htmlLink) foot.append(button("Google", "g", () => act.open(ev.htmlLink!)));
  box.append(foot);

  document.body.append(box);
  place(box, anchor);

  const stop = new AbortController();
  const opts = { capture: true, signal: stop.signal };
  document.addEventListener(
    "mousedown",
    (e) => {
      if (box.contains(e.target as Node)) return;
      closeDetails();
      // a click that only closes the card must not start dragging out a new event underneath
      if (e.button === 0 && !(e.target as HTMLElement).closest?.(".ev, .chip, .mev, .lr")) (e.preventDefault(), e.stopPropagation());
    },
    opts,
  );
  window.addEventListener("resize", closeDetails, { signal: stop.signal });
  window.addEventListener("blur", () => {}, { signal: stop.signal });
  document.addEventListener(
    "keydown",
    (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const k = keyOf(e);
      const press = (label: string) => buttons.find((b) => b.querySelector("kbd")?.textContent === label)?.click();
      if (k === "Escape" || k === " " || k === "o") closeDetails();
      else if (k === "e" && writable) press("e");
      else if (k === "y") press("y");
      else if ((k === "x" || k === "Delete") && writable) press("x");
      else if (k === "j" && ev.meetUrl) press("j");
      else if (k === "g" && ev.htmlLink) press("g");
      else if ((k === "a" || k === "n" || k === "m") && ev.myResponse) press(k);
      else if (k === "Enter" && writable) press("e");
      else if (k !== "Tab") return;
      if (k === "Tab") return; // let Tab move between the buttons
      e.preventDefault();
      e.stopPropagation();
    },
    opts,
  );
  current = { box, stop };
}

/** Next to the event (right, else left, else below), always inside the window. */
function place(box: HTMLElement, a: DOMRect | null): void {
  const r = box.getBoundingClientRect();
  const W = window.innerWidth;
  const H = window.innerHeight;
  let x: number;
  let y: number;
  if (!a) {
    x = (W - r.width) / 2;
    y = (H - r.height) / 3;
  } else if (a.right + 10 + r.width < W) {
    x = a.right + 10;
    y = a.top;
  } else if (a.left - 10 - r.width > 0) {
    x = a.left - 10 - r.width;
    y = a.top;
  } else {
    x = a.left;
    y = a.bottom + 8;
  }
  box.style.left = Math.max(8, Math.min(x, W - r.width - 8)) + "px";
  box.style.top = Math.max(8, Math.min(y, H - r.height - 8)) + "px";
}
