# GiliGili

GiliGili is a Bilibili desktop client built with Rust and GPUI.

* Do not write comments, and do not write or modify documentation during execution.
* Do not preserve backward compatibility: deprecate obsolete paths directly without adding compatibility layers, fallback logic, or data migration plans.
* Build the system in layered iterations: establish a minimal end-to-end working version first, then iteratively add features on top of a stable, working baseline.
* Keep components modular and strictly separate business responsibility boundaries.
* Prefer mature, actively maintained third-party libraries when they reduce overall complexity and improve system stability, and clone them into `3rd/` for reference.
* Design the architecture with long-term evolution in mind, rejecting stopgap workarounds intended only to get by temporarily and be refactored or replaced later.

## UI Design

* Build a compact desktop UI inspired by macOS and Zed. Use the sidebar for app-wide navigation and the unified toolbar for view tabs, global search, and page actions. Keep filters with their content. Let grids reflow with the window and keep reading and settings columns at a readable width.
* Give video and artwork visual priority. Group related content with alignment, spacing, subtle surface differences, and thin dividers. Use small corner radii, the shared theme, and Iconoir icons. Reserve solid accent fills for primary actions. Use soft tints for selection and make hover and keyboard focus visually distinct.
* Choose GPUI Kit controls by function and reuse them across pages. Keep frequent actions visible near their content and group secondary actions in menus. Remove duplicate controls and repeated copy. Give icon-only actions tooltips. Show feedback where the user acts and keep the layout steady.
* Group settings by task and put common options first. When space allows, align labels and short explanations on the left and controls on the right. Show when changes take effect, with one note for settings that share the same timing.
* Anchor popovers to their trigger and keep them reachable by pointer and keyboard. Close them with Escape and return keyboard focus to the trigger. Show the result as the user drags. Use brief motion to clarify a change and respect reduced-motion preferences.
* Start from the running app. Preserve useful interactions and refine a representative screen before reusing its controls on related screens. Compare visual changes with screenshots taken under the same conditions. Verify real entry points across window widths and themes with the relevant keyboard, mouse, or trackpad input.

## Coding Style

* Composition is better than inheritance
* Type-driven design; eliminate implicit conventions.
* Single source of truth; disallow magic values across layers.
* Cohesive state; name things directly after their responsibilities.
* Manage result snapshots, pagination positions, and selected items under a single state owner. Have loading state hold a replaceable fetch task, and reuse a loading state type only after confirming request replacement and result retention rules match.
* When relying on GPUI `Task` cancellation to prevent stale result backfills, perform synchronous backfill in foreground tasks after the final `await`. Background work that has already entered a blocking call may still finish. Manage write, subscription, and download queues according to their own lifecycles.
* Validate and convert page numbers, cursors, identifiers, and timestamps at input and protocol boundaries. Express GPUI-independent application rules in `app-core`, manage controls and tasks in `app-ui`, and map external protocols in `adapter`.
* Distinguish between invalid input, malformed responses, failed requests, and normal empty results, letting the UI decide prompts and retry entry points. Log operation context and safe-to-expose error sources for diagnostics while excluding credentials and response bodies.
* Multiple agents may develop in parallel. If creating a workspace is explicitly required, merge it back into the main workspace promptly once implementation is complete.

## Architecture

DDD Bounded Context + Clean Architecture

1. **The UI does not access the network directly.** All business operations go through the application layer.
2. **Domain/business models do not depend on platform API DTOs.** Map them through the Adapter layer.
3. **Business logic does not depend on GPUI.**
4. **Complex subsystems such as media, downloads, and accounts own their own state machines.**

| Crate | Responsibilities |
| --- | --- |
| `app-core` | Use cases, business rules, application state, interface abstractions, task scheduling |
| `app-ui` | GPUI views/pages, components, interactions, navigation |
| `adapter` | Bilibili protocol, requests, authentication, DTOs, response mapping, screen casting, HTTP streaming |
| `media-core` | Playback state, danmaku timeline, subtitles, and other media logic |
| `media-mpv` | libmpv FFI, rendering backends, and player adaptation |
| `storage` | Database, caching, persistence, migrations, backups, and WebDAV |
| `platform` | System tray, windows, WebView, deep links, system media controls |
