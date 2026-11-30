# calibre

An open-source, keyboard-first Google Calendar app that runs on any OS.

> Status: early prototype. Week, day, month and list views, Google Calendar sync, an add-event form with recurring events, and Taskwarrior tasks (see [docs/PLAN.md](docs/PLAN.md)).

## Goals

- **Fast and keyboard-driven**: vim-style keys (`h`/`l` week, `j`/`k` scroll, `a` add, `t` today).
- **Google Calendar sync**: read and write events, across all your calendars
  (Exams, University, Birthdays, ...).
- **Tasks alongside events**: all-day items and dated tasks stack at the top of the week.
- **Looks good**: clean, macOS-inspired, crisp at any display scale.
- **Cross-platform**: Linux, macOS, Windows.
- **Offline-friendly**: cache events, keep drafts, and sync when Google is reachable
  (works behind a VPN-only network).
- **Open source** (MIT).

## Origin

This grows out of a Quickshell calendar widget (week grid, add-event form with a
calendar picker, draft saving). Its behaviour is the reference for v0.1.

## Run it

Requires Node 22.12+, Rust 1.88+, and [Tauri's system dependencies](https://tauri.app/start/prerequisites/).

```sh
npm install
npm run tauri dev     # desktop app
npm run dev           # just the UI in a browser (http://127.0.0.1:1420)
```

Checks (CI runs the same):

```sh
npm test              # frontend tests (Vitest)
npm run build         # type-check and build the UI (the Rust build needs it)
cd src-tauri && cargo clippy --all-targets -- -D warnings && cargo test
```

Click an event (week, day, month or list view; or press `e`, or right-click) to edit it: title, date, time, length, calendar and how often it repeats. Picking another calendar moves the event (a repeating event moves as a whole). For a repeating event you choose whether the change is for just that one or the whole series. New events always start as "Does not repeat" on the calendar you last added to.

In the week and day views, click an empty slot to add an event there, or drag to set its length.
Clicking an empty all-day cell, or dragging across several, adds an all-day event. This leaves your
saved draft alone.

In the week, day and month views `Tab` / `Shift+Tab` walks a cursor through the events in reading order (day by day, all-day first). With an event selected: `e` edits it, `y` duplicates it (opens the add form filled with a copy of its details), `x` or `Delete` deletes it after asking (for a repeating event: this one or the whole series), and `Esc` clears the selection. The same three are in the right-click menu; `d` always just switches to the day view.

`g` goes to a date (`2026-12-08`, `12-08`, `15`, `+30`, `-7`, `tomorrow`). Press `Ctrl+/` in the app for the keyboard shortcuts of the current screen, and `Ctrl+I` for settings: theme (dark, light, system), first day of the week (Saturday, Sunday or Monday), 24-hour clock, Shamsi dates and the sidebar.

## Stack

Tauri 2 (Rust shell) + TypeScript UI (Vite, no framework). Google Calendar sync will
be implemented in the Rust side behind the `CalendarProvider` interface (`src/types.ts`);
the UI currently runs on `DemoProvider` (`src/demo.ts`).

## Google sync

calibre has its own **Sign in with Google** (a browser opens, you approve, done). It needs an OAuth
client; see [docs/GOOGLE_SETUP.md](docs/GOOGLE_SETUP.md) (about five minutes, one time). The sign-in
is stored in calibre's data folder (`google-token.json`, owner-only) and the app talks to the Google
Calendar API directly. Without Tauri (for example in a plain browser during development) the app
shows demo data instead.

Events refresh on their own (every couple of minutes and when the window is focused); `r` fetches
right away. Calendars and the last events fetched are cached, so the app opens at once and still
shows them offline. The header says when they were fetched, or why a sync failed.

If Google is blocked on your network, turn your VPN on.

## Views and keys

| View | Key | Notes |
| --- | --- | --- |
| Week | `w` (default) | `h`/`l` week, `t` today, `j`/`k` scroll, `J`/`K` bottom/top, `-`/`=` zoom, `0` reset zoom |
| Day | `d` | `h`/`l` day; `w` or `d` again returns to the week. With an event selected, `d` opens its day |
| Month | `m` | `h`/`l` month, arrows (or `H`/`L`, `j`/`k`) select a day, `Enter` opens it, event chips with their times ("+N more" when a day is full), Shamsi day numbers, task priority balls, click a day to open it, click an event to edit it |
| List | `s` | `j`/`k` move, `Space` select, `x`/`d` dismiss, `u` undo, `Enter` open in Google Calendar |

`v` opens the calendar picker: every calendar with its color, and you choose which ones are shown
(`Space` toggles, `a` shows all). The left sidebar (`b` hides it) has a small month calendar and
"My calendars" with a checkbox per calendar.

`a` adds an event (with calendar picker, repeat rules and a saved draft), `r` refreshes, and
`Ctrl+/` shows the shortcuts for the current screen. Pending [Taskwarrior](https://taskwarrior.org)
tasks (if `task` is installed) show up in the all-day strip, on the grid, and as balls in the month.
