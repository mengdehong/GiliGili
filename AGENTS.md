# GiliGili

GiliGili is a Bilibili desktop client built with Rust and GPUI.

* Do not write comments, and do not write or modify documentation during execution.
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
* Start from the running app. Preserve useful interactions and refine a representative screen before reusing its controls on related screens. 
* For changes that affect UI appearance or interaction, verify the affected entry point in the running app under representative conditions.Ccheck additional window widths, themes, or input methods only when relevant to the change. Skip validation of trivial items that have already been repeatedly verified.
* Feedback Hierarchy: Keep feedback local and minimize disruption. Routine operation outcomes and expected state changes should use inline feedback rather than global toasts. Reserve global notifications for critical errors, blocking conditions, and asynchronous results requiring user attention.

## Coding Style

* Composition is better than inheritance
* Type-driven design; eliminate implicit conventions.
* Single source of truth; disallow magic values across layers.
* Cohesive state; name things directly after their responsibilities.
* Manage result snapshots, pagination positions, and selected items under a single state owner. Have loading state hold a replaceable fetch task, and reuse a loading state type only after confirming request replacement and result retention rules match.
* When relying on GPUI `Task` cancellation to prevent stale result backfills, perform synchronous backfill in foreground tasks after the final `await`. Background work that has already entered a blocking call may still finish. Manage write, subscription, and download queues according to their own lifecycles.
* Validate and convert page numbers, cursors, identifiers, and timestamps at input and protocol boundaries. Express GPUI-independent application rules in `app-core`, manage controls and tasks in `app-ui`, and map external protocols in `adapter`.
* Distinguish between invalid input, malformed responses, failed requests, and normal empty results, letting the UI decide prompts and retry entry points. Log operation context and safe-to-expose error sources for diagnostics while excluding credentials and response bodies.
* Multiple agents may work in parallel in the repository.

## Architecture

GiliGili uses DDD bounded contexts and Clean Architecture.

* Call application-layer interfaces for business operations. Do not make network requests from `app-ui`.
* Map external API DTOs in `adapter`. Keep them out of domain and application models.
* Keep business rules independent of GPUI.
* Let playback, downloads, and accounts own their state transitions. Run GPUI tasks and update views in `app-ui`.

| Crate | Responsibilities |
| --- | --- |
| `giligili` | Application entry point that wires the adapter, storage, playback backend, and UI |
| `app-core` | Use cases, business rules, application state, service and repository interfaces, account sessions, and download scheduling |
| `app-ui` | GPUI views, controls, interactions, navigation, and tasks. Opens external links in the system browser. |
| `adapter` | Bilibili requests and authentication, external DTO mapping, casting and its HTTP relay, offline media transfers, and release metadata and downloads |
| `media-core` | Playback interfaces and state, media sources, playlists, the danmaku clock, and subtitle formatting |
| `media-mpv` | libmpv integration, media stream loading, and software and GPU frame rendering |
| `video-frame` | Cross-platform video frame types and native shared frame handles |
| `storage` | Database, caching, persistence, migrations, backups, and WebDAV |
| `platform` | Desktop windows, the system tray, deep links, system media controls, Linux desktop notifications, and update installation |
