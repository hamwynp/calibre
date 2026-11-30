# Graph Report - obtainable-guppy-39d7a773  (2026-11-30)

## Corpus Check
- 39 files · ~21,084 words
- Verdict: corpus is large enough that graph structure adds value.

## Summary
- 440 nodes · 1073 edges · 20 communities (18 shown, 2 thin omitted)
- Extraction: 99% EXTRACTED · 1% INFERRED · 0% AMBIGUOUS · INFERRED: 9 edges (avg confidence: 0.6)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `4f5eaf4c`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- CalEvent
- main.ts
- google.rs
- grid.ts
- form.ts
- tauri.conf.json
- package.json
- calibre
- compilerOptions
- sidebar.ts
- default.json
- help.ts
- tasks_pending
- build.sh
- install-local.sh

## God Nodes (most connected - your core abstractions)
1. `CalEvent` - 31 edges
2. `addDays()` - 28 edges
3. `render()` - 27 edges
4. `startOfDay()` - 24 edges
5. `GoogleState` - 18 edges
6. `fmtKey()` - 17 edges
7. `el()` - 17 edges
8. `renderMonth()` - 16 edges
9. `GoogleProvider` - 15 edges
10. `CalendarProvider` - 15 edges

## Surprising Connections (you probably didn't know these)
- `untilText()` --calls--> `fmtKey()`  [EXTRACTED]
  src/form.ts → src/dates.ts
- `eventMenu()` --calls--> `showMenu()`  [EXTRACTED]
  src/main.ts → src/contextmenu.ts
- `pickDate()` --calls--> `startOfDay()`  [EXTRACTED]
  src/main.ts → src/dates.ts
- `setView()` --calls--> `startOfDay()`  [EXTRACTED]
  src/main.ts → src/dates.ts
- `today()` --calls--> `startOfDay()`  [EXTRACTED]
  src/main.ts → src/dates.ts

## Import Cycles
- None detected.

## Communities (20 total, 2 thin omitted)

### Community 0 - "CalEvent"
Cohesion: 0.08
Nodes (21): RFC-3339, DemoProvider, CalDto, DetailDto, EventDto, GoogleProvider, parse(), toEvent() (+13 more)

### Community 1 - "main.ts"
Cohesion: 0.05
Nodes (71): anchor, calendars, collapsed, colorOf(), confirm, cursorEvent(), dismissed, dismissSelectionOrCursor() (+63 more)

### Community 2 - "google.rs"
Cohesion: 0.12
Nodes (58): AppHandle, Client, Error, Instant, Mutex, Path, PathBuf, Response (+50 more)

### Community 3 - "grid.ts"
Cohesion: 0.10
Nodes (47): fmtKey(), fmtTime(), hoursOf(), pad2(), sameDay(), startOfDay(), fmtLen(), localStamp() (+39 more)

### Community 4 - "form.ts"
Cohesion: 0.07
Nodes (40): RFC-5545, addDays(), DAYS, mondayOf(), monthName(), MONTHS, monthShort(), parseDate() (+32 more)

### Community 5 - "tauri.conf.json"
Cohesion: 0.08
Nodes (23): icons/128x128@2x.png, icons/128x128.png, icons/32x32.png, icons/icon.icns, icons/icon.ico, app, security, windows (+15 more)

### Community 6 - "package.json"
Cohesion: 0.09
Nodes (22): dependencies, @tauri-apps/api, @tauri-apps/plugin-opener, devDependencies, @tauri-apps/cli, typescript, vite, license (+14 more)

### Community 7 - "calibre"
Cohesion: 0.11
Nodes (16): Create a client (about 5 minutes), Give it to calibre, Google sign-in setup, Official builds, Done since v0.1, Later, Open decisions, Plan (+8 more)

### Community 8 - "compilerOptions"
Cohesion: 0.10
Nodes (19): DOM, ES2020, src, compilerOptions, allowImportingTsExtensions, isolatedModules, lib, module (+11 more)

### Community 9 - "sidebar.ts"
Cohesion: 0.17
Nodes (17): createConfirm(), closeMenu(), MenuItem, menuOpen(), showMenu(), jalaliMonthLabel(), jalaliOf(), PERSIAN_MONTHS (+9 more)

### Community 10 - "default.json"
Cohesion: 0.22
Nodes (8): core:default, main, opener:default, description, identifier, permissions, $schema, windows

### Community 11 - "help.ts"
Cohesion: 0.25
Nodes (8): build(), COMMON, createHelp(), EVENT_KEYS, HELP, HelpContext, Row, Section

### Community 12 - "tasks_pending"
Cohesion: 0.50
Nodes (3): Result, String, tasks_pending()

## Knowledge Gaps
- **119 isolated node(s):** `name`, `private`, `version`, `type`, `dev` (+114 more)
  These have ≤1 connection - possible missing edges or undocumented components.
- **2 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `CalEvent` connect `CalEvent` to `main.ts`, `grid.ts`, `form.ts`?**
  _High betweenness centrality (0.029) - this node is a cross-community bridge._
- **Why does `CalendarProvider` connect `CalEvent` to `main.ts`, `form.ts`?**
  _High betweenness centrality (0.021) - this node is a cross-community bridge._
- **Why does `GoogleProvider` connect `CalEvent` to `sidebar.ts`, `main.ts`?**
  _High betweenness centrality (0.014) - this node is a cross-community bridge._
- **Are the 3 inferred relationships involving `render()` (e.g. with `colorOf()` and `eventMenu()`) actually correct?**
  _`render()` has 3 INFERRED edges - model-reasoned connections that need verification._
- **What connects `name`, `private`, `version` to the rest of the system?**
  _119 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `CalEvent` be split into smaller, more focused modules?**
  _Cohesion score 0.07767722473604827 - nodes in this community are weakly interconnected._
- **Should `main.ts` be split into smaller, more focused modules?**
  _Cohesion score 0.051228070175438595 - nodes in this community are weakly interconnected._