# Architecture

Deeper contracts than `AGENTS.md`. Read the section your task needs; this file is not required for
every change.

## Runtime modes

| Mode | How | Provider | Tasks |
| --- | --- | --- | --- |
| Browser | `npm run dev` | `DemoProvider` | `demoTasks()` |
| Desktop | `npm run tauri dev` | `GoogleProvider` | `task export` via Rust |

`inTauri()` (`src/tasks.ts`) checks `__TAURI_INTERNALS__`. Both providers implement
`CalendarProvider` (`src/types.ts`), so views never import a provider directly.

## State and render pipeline (`src/main.ts`)

Module-level state:

- `view: "week" | "day" | "month" | "list"`, `anchor: Date` (the date being viewed).
- `events`, `tasks`, `calendars`, `syncing`.
- List view: `dismissed`, `undoStack`, `cursor`, `selected`, `rows`.
- `kcur: string | null` — the Tab-cursor stop (`navKey`).
- `hidden` (calendar ids), `collapsed` (sidebar sections), `sidebarShown`, `settings`, `miniMonth`.

`load(mode)`:

1. `range()` computes the date window for the current view (month = 42 cells; list = 120 days).
2. `provider.listEvents(from, to)`; a `loadSeq` guard drops out-of-order responses.
3. `render(mode)` redraws everything. `mode` is `"keep" | "top" | "now"` and controls scroll.

`render()` filters hidden calendars, updates the header, sidebar and picker, then calls exactly one
of `renderGrid`, `renderMonth`, `renderList`. All rendering is synchronous DOM replacement.

`refreshAll()` reloads calendars + events; `refreshTasks()` is separate (called on launch, on window
focus, and every 5 minutes).

## Provider contract

`CalendarProvider` (`src/types.ts`):

| Method | Notes |
| --- | --- |
| `listCalendars()` | Google filters out hidden/unselected calendars; `writable` = owner/writer. |
| `listEvents(from, to)` | Returns events overlapping the window. Google returns expanded occurrences. |
| `createEvent(NewEvent)` | Repeat rule is converted to an RRULE. |
| `loadForEdit(ev)` | Returns this occurrence + (for a series) the series' first times and rule. |
| `updateEvent(ev, src, patch, scope)` | `scope` is `"one"` or `"all"`; `patch.recurrence: "keep"` means leave the rule alone. |
| `deleteEvent(ev, scope)` | `"one"` = occurrence, `"all"` = series. |
| `onUpdate(cb)` | Google calls it when a background refresh brought new data. |
| `auth` | Optional; present on Google. |

Error convention: an error message starting with `SIGN_IN: ` makes `main.ts` open the sign-in card;
everything else is shown in the header (`#calerr`). Keep that prefix for auth failures.

### GoogleProvider (`src/google.ts`)

- Fetches a padded window (`±45 days`) and serves `listEvents` slices from it.
- After `FRESH_MS` (2 min) a navigation triggers a background refresh; the callback re-renders.
- The window is cached in localStorage (`calibre.google.snapshot`) so the app opens instantly and
  offline. A restored snapshot is treated as stale and refreshed immediately.
- All mutations refetch the full window, because Google may alter series/occurrence ids.
- Moving an event is a separate `google_move` call after the update. A move failure is reported but
  the update is kept (the error says "Saved, but could not move it…").

### DemoProvider (`src/demo.ts`)

- Seeded relative to the current week's Monday; persisted under `calibre.demo.events`.
- Recurring occurrences get `id = baseId@startMs`; `baseOf()` splits on `@`.
- Editing/deleting one occurrence appends its start (ms) to `base.exceptions`; editing also creates a
  standalone event with the new values. Editing "all" mutates the base.
- Deleting "all" removes the base event.

## Data model (`src/types.ts`)

- `CalEvent.start` / `end` are `Date` in local wall-clock. `allDay` events have local-midnight
  bounds and an **exclusive** `end` (the day after the last day).
- `id`: globally unique in the UI (`calendarId:eventId` for Google, `base@start` for demo
  occurrences). `eventId`: Google's event id. `seriesId`: Google's `recurringEventId`.
- `NavItem` / `navKey(ev, day)` identify an event as drawn on a specific day (multi-day events are
  separate stops per day).
- `ParsedRule { rec, exotic }`: `exotic` means the provider rule has parts calibre cannot show
  (e.g. `BYMONTHDAY`, `INTERVAL=3`); keep it unless the user changes the rule.

## Recurrence (`src/recurrence.ts`)

- `occurrenceStarts(rec, start, from, to)` scans day by day (cap ~100 years). The first occurrence
  is always included even if the rule would skip it — that matches how the series was created.
- `toRRule` emits RFC 5545. For timed events, `UNTIL` is converted to the end of that local day in
  UTC; for all-day events it is a plain date.
- `parseRRule` maps back to the small set `REPEAT_OPTIONS`; anything else sets `exotic`.
- `REPEAT_OPTIONS` is shared by the form dropdown and the parser's "can we show this?" check; keep
  them consistent.

## Keyboard dispatch (`src/main.ts`)

Two `keydown` listeners:

1. **Capture phase** handles `Ctrl+/` / `Ctrl+?` (help) and `Ctrl+I` (settings) even inside inputs.
2. **Bubble phase** is the main switch. It returns early when an overlay is open
   (`form`, `picker`, `signin`, `settings`, `menu`, `confirm`), when a modifier is held, or when the
   target is an input/textarea.

Each overlay module attaches its own key handler and calls `preventDefault` + `stopPropagation`, so
the global switch does not see its keys. When adding a key, update `src/help.ts` too.

## Rust side

Commands registered in `src-tauri/src/lib.rs`:

| Command | Args | Returns |
| --- | --- | --- |
| `google_signed_in` | — | `bool` |
| `google_sign_in` | — | `()` (opens the browser) |
| `google_sign_out` | — | `()` |
| `google_calendars` | — | `CalendarDto[]` |
| `google_events` | `timeMin`, `timeMax`, `calendarIds` | `EventDto[]` |
| `google_create` | `args: NewEventArgs` | `EventDto` |
| `google_event_detail` | `calendarId`, `eventId` | `DetailDto` (occurrence + optional series) |
| `google_update` | `args: UpdateEventArgs` | `()` |
| `google_move` | `calendarId`, `eventId`, `destination` | `()` |
| `google_delete` | `calendarId`, `eventId` | `()` (410 counts as success) |
| `tasks_pending` | — | JSON string from `task export` |

Time formats crossing the boundary: all-day `YYYY-MM-DD`; timed events use local
`YYYY-MM-DDTHH:MM:SS` plus an IANA `timeZone` (see `localStamp` in `src/google.ts`). Rust maps them
to Google's `date` / `dateTime` fields.

### OAuth (`src-tauri/src/google.rs`)

- Installed-app flow: loopback listener on `127.0.0.1:<random port>` + PKCE (`S256`) + `state`.
- Client config precedence: `google-client.json` in the app data dir → build-time
  `CALIBRE_GOOGLE_CLIENT_ID` / `_SECRET` → the client stored in an existing token.
- Token file `google-token.json` is written owner-only (`0600` on Unix). Secrets are never in git.
- Access tokens are cached in `GoogleState` with an expiry and refreshed with the refresh token.
- Network failures become "Can't reach Google - is the VPN on?"; auth failures are `SIGN_IN: …`.

## Persistence

| Key | Owner | Contents |
| --- | --- | --- |
| `calibre.demo.events` | `demo.ts` | Demo events incl. recurrence + exceptions |
| `calibre.dismissed` | `store.ts` | List-view dismissed event keys |
| `calibre.hiddenCalendars` | `store.ts` | Calendar ids switched off |
| `calibre.sideCollapsed` | `store.ts` | Folded sidebar sections |
| `calibre.sidebar` | `store.ts` | `"1"` / `"0"` |
| `calibre.settings` | `store.ts` | `{ shamsi }` |
| `calibre.draft` | `form.ts` | Add-event draft fields |
| `calibre.lastCalendar` | `form.ts` | Calendar last added to |
| `calibre.zoom.px` | `grid.ts` | Pixels per hour |
| `calibre.google.snapshot` | `google.ts` | Padded event window for instant/offline start |

## Recipes

**Add a view**

1. Extend `View` in `main.ts`; add it to `range()`, `titleFor()`, `setView()`, `visibleDays()`.
2. Add a container in `index.html`, hide/show it in `render()`, add a renderer module.
3. Add CSS, a key in the main switch, and rows in `help.ts`.

**Add a setting**

1. `Settings` + `DEFAULT_SETTINGS` + `loadSettings`/`saveSettings` in `store.ts`.
2. Option in `settings.ts` (`label`, `hint`, `on`, `toggle`).
3. Apply it in `main.ts` `render()`; persist via the `set` callback.

**Add a provider method**

1. Extend `CalendarProvider` (`types.ts`).
2. Implement in `DemoProvider` and `GoogleProvider`.
3. Add a Rust command in `google.rs` (or `tasks.rs`) and register it in `lib.rs`.
4. Run `npm run check`.

**Add a form field**

1. Markup in `index.html` (keep the `f-` prefix).
2. A `Draft` field, `bind(...)`, fill in `open()`/`openEdit()`/`openDuplicate()`, validate in
   `submit()`, and include it in `NewEvent`/`EditPatch` if it is persisted.
3. Style it; keep keyboard navigation in the ArrowUp/ArrowDown order array.

**Change event placement**

- `layout.ts`: `timedItems` (timed grid + timed tasks), `assignLanes` (overlap columns),
  `stripItems` (all-day strip order).
- `grid.ts` draws them; `month.ts` has its own per-day chip list and `fitChips`; `list.ts` builds
  rows. Colors come from `main.ts` `colorOf`.

## Manual test checklist

- Week: `h`/`l`, `t`, `j`/`k`, `J`/`K`, `-`/`=`, `0`, `d`, `m`, `s`, `v`, `b`, `a`, `r`, `Ctrl+/`.
- Tab cursor: `Tab`/`Shift+Tab` wraps; `e`, `y`, `x`, `Delete`, `Esc` do the right thing; the
  selected chip is never hidden behind "+N more".
- Month: chips + times, Shamsi numbers, priority balls, click a day, right-click edit.
- List: `j`/`k`, `Space`, `x`/`d`, `u`, `Enter`, `e`, `y`, `Delete`.
- Form: add (draft persists and clears), edit one occurrence vs whole series, duplicate, all-day vs
  timed, repeat options + "Until" (`10x` / date), read-only calendar blocked.
- Google (desktop only): sign in/out, create/update/delete/move, recurring series, offline snapshot
  and the "VPN" error.
