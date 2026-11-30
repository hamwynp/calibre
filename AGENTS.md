# AGENTS.md — calibre

**Read this first.** It is the map of the repo: where things live, how data flows, what not to
break, and how to work without burning context. Open `docs/ARCHITECTURE.md` only when a task needs
the deeper contracts. User-facing docs: `README.md`, `docs/PLAN.md`, `docs/GOOGLE_SETUP.md`.

## What this is

calibre is a keyboard-first Google Calendar desktop app: **Tauri 2 (Rust shell) + TypeScript/Vite,
no UI framework**. Week, day, month and list views; event create/edit/delete including recurrence;
Google Calendar sync; Taskwarrior tasks; Shamsi (Jalali) dates; localStorage for settings, drafts
and the offline cache.

- Frontend entry: `src/main.ts`. Markup/id contract: `index.html`. All styles: `src/styles.css`.
- Provider seam: `CalendarProvider` in `src/types.ts`. The app uses `DemoProvider` (`src/demo.ts`)
  in a plain browser and `GoogleProvider` (`src/google.ts`) inside Tauri (`inTauri()` in `tasks.ts`).
- Rust commands are registered in `src-tauri/src/lib.rs`. `google.rs` owns OAuth + Calendar REST,
  `tasks.rs` shells out to Taskwarrior.

## Commands

| What | Command |
| --- | --- |
| Install deps | `npm ci` |
| Typecheck (fast — run after every edit) | `npm run typecheck` |
| Typecheck + Rust check | `npm run check` |
| Frontend build | `npm run build` |
| UI in a browser (demo data, no Google) | `npm run dev` → http://localhost:1420 |
| Desktop app (Google, Taskwarrior) | `npm run tauri dev` |
| Release binary / installers | `scripts/build.sh` / `scripts/build.sh --bundle` |
| Refresh the code graph (no LLM cost) | `graphify update .` |

There are **no unit tests**. CI (`.github/workflows/release.yml`) runs `npx tsc --noEmit` and builds
Linux/macOS/Windows. `npm run typecheck` is the gate; `npm run check` when Rust changed.

## Architecture in one screen

```
index.html  (all element ids / overlays)
    │
src/main.ts  app state: view, anchor date, events, tasks, calendars, Tab cursor,
    │        hidden calendars, settings. Owns keyboard, load(), render(), refreshAll().
    ├── grid.ts ── layout.ts ── nav.ts        week/day time grid, lanes, Tab order
    ├── month.ts                              month cells + event chips
    ├── list.ts                               upcoming list (dismiss + undo)
    ├── sidebar.ts / picker.ts                mini month, calendar visibility
    ├── form.ts                               add / edit / duplicate + draft
    ├── help.ts / settings.ts / confirm.ts / contextmenu.ts
    ├── store.ts                              localStorage persistence
    ├── tasks.ts                              Taskwarrior + priority balls
    └── google.ts | demo.ts                   CalendarProvider implementations
              │ invoke()
        src-tauri/src/lib.rs → google.rs / tasks.rs
```

Data flow: `main.ts` calls `provider.listCalendars()` / `provider.listEvents(range)` and renders the
current view. A mutation (form, context menu, delete confirm) goes through the provider, then
`load("keep")` re-fetches and re-renders. Google data is fetched in Rust; demo data lives in
localStorage.

## File map

| File | Responsibility | Touch it when |
| --- | --- | --- |
| `src/main.ts` | App state, keyboard handling, view switching, load/render orchestration | Keys, views, wiring modules |
| `src/types.ts` | Domain types + `CalendarProvider` interface | Changing a contract |
| `src/dates.ts` | Local-date helpers and form input parsing | Date math, input formats |
| `src/recurrence.ts` | `RRULE` ⇄ `Recurrence`, occurrence expansion | Repeat rules |
| `src/grid.ts` | Shared week/day time grid, zoom | Time-grid layout |
| `src/layout.ts` | All-day strip, overlap lanes, task placement | Event placement |
| `src/month.ts` | 42-cell month grid, chips, "+N more" | Month view |
| `src/list.ts` | Upcoming list rows + cursor | List view |
| `src/sidebar.ts` | Mini month, "My calendars", sign-out | Sidebar |
| `src/picker.ts` | `v` calendar picker | Picker |
| `src/form.ts` | Add/edit/duplicate form, draft, validation | Form fields/flow |
| `src/confirm.ts` | Delete confirmation (one vs whole series) | Confirm dialog |
| `src/settings.ts` | `Ctrl+I` settings panel | Settings UI |
| `src/help.ts` | `Ctrl+/` shortcut sheet | Keyboard help |
| `src/contextmenu.ts` | Right-click event menu | Menu actions |
| `src/nav.ts` | Tab cursor order and identity keys | Cursor behavior |
| `src/store.ts` | localStorage keys, settings/dismissed/hidden | Persisted state |
| `src/tasks.ts` | `task export`, demo tasks, priority balls | Tasks |
| `src/jalali.ts` | Gregorian → Jalali conversion | Shamsi dates |
| `src/google.ts` | `GoogleProvider`, window cache, `invoke` wrappers | Google client behavior |
| `src/demo.ts` | `DemoProvider` for browser/offline | Demo data |
| `src/ui.ts` | `$` / `el` DOM helpers | Rarely |
| `index.html` | Every element id and overlay | Adding/renaming UI elements |
| `src/styles.css` | All styles + `:root` CSS variables | Visuals |
| `src-tauri/src/google.rs` | OAuth loopback/PKCE, Calendar REST commands | Sync/auth |
| `src-tauri/src/tasks.rs` | `tasks_pending` command | Taskwarrior |
| `src-tauri/src/lib.rs` | Tauri builder + command registry | New Rust command |
| `src-tauri/tauri.conf.json` | Window, build hooks, bundle | App config |

Biggest files: `src-tauri/src/google.rs` (~720 lines), `src/main.ts` (~580), `src/form.ts` (~450).
Read the relevant function, not the whole file.

## Invariants and gotchas

- **Dates are local wall-clock.** `fmtKey` is local `YYYY-MM-DD`; `new Date("2026-...")` would parse
  UTC and shift days. Use `dates.ts` helpers. All-day `end` is **exclusive** (the day after).
- **Google returns expanded occurrences.** `GoogleProvider` caches a padded window (±45 days),
  serves slices, refreshes in the background after 2 minutes, and keeps a localStorage snapshot.
  `DemoProvider` expands recurrence itself via `occurrenceStarts` (the first occurrence is always
  included).
- **Two identities per event.** `CalEvent.id` is unique (`calendarId:eventId`; demo occurrences are
  `base@timestamp`). `eventId` is Google's id; `seriesId` is the series. `navKey` identifies an
  event *on a day* for the Tab cursor. List dismissal uses `eventKey` (date/time/title based).
- **Recurrence is lossy by design.** `ParsedRule.exotic` marks rules calibre cannot display. Never
  re-send a rule that was not actually changed — that drops Google's skipped occurrences. Editing
  one occurrence of a series cannot change its repeat rule.
- **`d` is overloaded:** day/week toggle outside the list; dismiss in the list. `x` deletes the
  selected event outside the list, dismisses in the list. `Delete` always deletes. Keep `help.ts`
  in sync with `main.ts`.
- **Keyboard handlers:** overlays (`form`, `picker`, `signin`, `settings`, `confirm`, `menu`) handle
  their own keys and stop propagation. The global handler ignores keys while one is open. `Ctrl+/`
  and `Ctrl+I` are capture-phase so they work inside inputs. WebKitGTK reports Shift+Tab as
  `key === "Unidentified"` / `code === "Tab"`; test with `e.code`.
- **Read-only calendars** (`writable: false`) cannot be edited or deleted; duplicating into a
  writable calendar is allowed. Google only lists calendars that are selected and not hidden.
- **No framework, no virtual DOM.** Render functions rebuild DOM containers with
  `replaceChildren`; event handlers are attached per render. Keep that pattern.
- **`tsc` is strict** with `noUnusedLocals` / `noUnusedParameters`. Use `import type` for types.
- **Desktop-only paths** (Google, Taskwarrior, OAuth) cannot be verified in `npm run dev`; say so
  instead of claiming they were tested.

## Storage keys (localStorage)

`calibre.demo.events`, `calibre.dismissed`, `calibre.hiddenCalendars`, `calibre.sideCollapsed`,
`calibre.sidebar`, `calibre.settings`, `calibre.draft`, `calibre.lastCalendar`,
`calibre.zoom.px`, `calibre.google.snapshot`. Add new keys in `store.ts` (or next to their owner)
and document them here.

## How to make common changes

- **New key:** add a case to the global switch in `src/main.ts`; add a row to `src/help.ts`; update
  `README.md`'s key table if user-facing. If it opens an overlay, handle keys in that module.
- **New view:** extend `View`, `range()`, `titleFor()`, `render()`, `setView()`, `visibleDays()`;
  add a container in `index.html`; style it; add help rows.
- **New setting:** add the field + default to `Settings`/`DEFAULT_SETTINGS` in `store.ts`, an option
  in `settings.ts`, and apply it in `main.ts`'s `render()`.
- **New provider capability:** extend `CalendarProvider` in `types.ts`, implement it in `demo.ts`
  and `google.ts`, add the Rust command, and register it in `lib.rs`.
- **New form field:** add markup in `index.html`, wiring/validation in `form.ts`, and draft/state
  handling. Reuse the `Dropdown` class for keyboard-friendly selects.
- **New Rust command:** implement in `google.rs`/`tasks.rs`, add it to `generate_handler!` in
  `lib.rs`, wrap it with `invoke` in `src/google.ts`, and handle errors (`SIGN_IN: ` prefix opens the
  sign-in card).
- **Event rendering:** placement lives in `layout.ts` (`timedItems` / `stripItems`); drawing lives
  in `grid.ts`, `month.ts`, `list.ts`. Colors come from `colorOf` in `main.ts`.

## Style

- TypeScript: 2 spaces, double quotes, semicolons, `const`/arrow functions, early returns.
- Keep comments short and about *why*, not *what*. Match the surrounding code.
- CSS: one `styles.css`, CSS variables from `:root`, kebab-case classes.
- No new dependencies (npm or Cargo) unless the task requires it and the user agrees. Lockfiles are
  `package-lock.json` and `src-tauri/Cargo.lock` — **never read them**.
- Commits: imperative sentence case, one change each, e.g. `Month view: …`, `Fix Shift+Tab …`.

## Working cheaply (token rules)

- Start from this file. Then open only the files the task names; use `grep`/`rg` with context
  instead of reading a whole file when you know a symbol.
- For "how does X work?" / "what calls Y?" questions, try
  `graphify query "..." --budget 800` first (the graph is committed; if the CLI is not installed,
  fall back to `grep`). Its line numbers can lag behind the code, so trust the live file. Do not
  read `graphify-out/graph.json` or `graph.html` directly.
- Do not scan/read: `package-lock.json`, `src-tauri/Cargo.lock`, `node_modules/`, `dist/`,
  `releases/`, `src-tauri/target/`, `graphify-out/cache/`.
- Prefer `npm run typecheck` over a full build; don't run `npm install`/`cargo build` unless the
  task needs it (deps are locked and usually already present).
- Keep the final report short: what changed, why, how it was verified, anything unverified. Do not
  paste file contents back.
- Only touch what the task needs. Do not reformat, rename or "clean up" unrelated code.

## Verify before you finish

1. `npm run typecheck` (and `npm run check` if Rust changed).
2. For UI changes, run `npm run dev` and exercise the affected flow: week/day/month/list switch,
   Tab cursor, `e`/`y`/`x`, right-click menu, `a` form with a repeat rule, `v` picker, `b` sidebar,
   `Ctrl+I`, `Ctrl+/`.
3. State explicitly what could not be tested (Google sync, OAuth, Taskwarrior, desktop-only keys).
4. `git status` — no `dist/`, `releases/`, `target/`, or graphify cache files in the diff.

## Maintaining this guide

When you add, rename or remove a source file, update the file map and, if you changed structure,
run `graphify update .`. Keep this file under ~250 lines; move detail to `docs/ARCHITECTURE.md`.
