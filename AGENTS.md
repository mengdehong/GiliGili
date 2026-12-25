# GiliGili

GiliGili is a Bilibili client built with Rust. Desktop uses GPUI. Android, Android TV, iOS and tvOS share NSH controls in `ui/nsh/widgets`.

## Working Principles

* Do not add code comments or write or modify documentation unless explicitly requested.
* Identify the user's intended outcome and trace the current behavior before changing it. Consider removing complexity, improving defaults, or reusing an existing capability before adding a setting, page, or abstraction.
* Fix the underlying cause. Check other callers and entry points that share the same mechanism. Fix confirmed instances within scope and leave unrelated code alone.
* Share implementations when behavior, lifecycle, and invariants match. Keep feature-specific decisions with their owners. Prefer mature, actively maintained libraries when they reduce complexity.
* When changing a platform's implementation, check whether the same mechanism exists on other platforms. Preserve platform-specific capabilities when moving shared behavior into `shared/`.
* When changes affect architectural boundaries, infrastructure, or long-term maintenance costs, proactively explain the trade-offs to the user.
* When completing a task, disclose any newly introduced technical debt and unverified assumptions.

## Architecture

* Keep application rules in `app-core`, playback rules in `media-core`, danmaku rules in `danmaku-core`, and shared presentation logic in `ui-model`. Keep all four independent of GPUI and NSH. Let playback, downloads, and accounts own their state transitions.
* On desktop, wire concrete services, storage, playback backends, and UI in `giligili`. Compose features and app-wide navigation in `app-ui`. Keep feature views and GPUI tasks in their owning UI crates. Put shared UI state and services in `ui-core` and reusable controls in `ui-kit`. Keep both independent of feature crates and `app-ui`.
* On mobile, compose services and background work in `apps/mobile/client`, native overlay routines in `apps/mobile/overlay`, and NSH views in `ui/nsh`. Let the Android host (`apps/android`) and the shared Apple host for iOS and tvOS (`apps/tvos`) handle platform input, lifecycle, media playback, and presentation.
* Keep workspace dependency resolution independent across the root desktop workspace, `apps/mobile`, `apps/mobile/mpv`, and `ui/nsh/widgets` while sharing source in `shared/`. Desktop builds should not require NSH or mobile SDKs. Keep GPUI out of mobile builds and keep `libmpv` out of `apps/mobile`; share the `media-mpv` engine between `apps/desktop/media-mpv` and the separate `apps/mobile/mpv` workspace. Keep native video output in the platform hosts.
* All UI crates call application interfaces for business operations. Keep network requests and SQL out of views. Map external API DTOs in `adapter` and keep them out of application and domain models. Put persistence in `storage`.
* Check the pinned NSH implementation, tests, and examples before working around framework behavior. Prefer public extension points. Reproduce framework defects independently and keep any necessary patches small and testable.

## State and Data Integrity

* Use types to express valid states and give shared defaults and constants a single source of truth. Validate and convert page numbers, cursors, identifiers, and timestamps at input and protocol boundaries.
* Keep result snapshots, pagination positions, and selection under one owner. Cancel superseded reads and reject late results. Reuse loading state types only when request replacement and result retention rules match.
* When relying on GPUI `Task` cancellation to prevent stale results, apply results synchronously in the foreground task after its final `await`. Blocking background work may still finish. Manage writes, subscriptions, downloads, and playback sessions according to their own lifecycles.
* Distinguish invalid input, malformed responses, failed requests, access restrictions, and valid empty results. Let the UI decide prompts and retry actions. Log operation context and safe error sources. Exclude credentials, signed URLs, and response bodies.

## UI Design

* Prioritize video and artwork. Use the shared design tokens and themes from `ui-model`, Iconoir icons, small radii, subtle surfaces, and thin dividers. Reserve solid accent fills for primary actions. Use soft selection tints and distinct hover and keyboard focus states.
* Build a compact desktop UI inspired by macOS and Zed. Use the sidebar for app-wide navigation and the unified toolbar for view tabs, global search, and page actions. Keep filters with their content. Let grids reflow and constrain reading and settings widths.
* On mobile, use `UiContext` from `ui/nsh/src/policy.rs` to adapt navigation, layout, and controls to the available window, viewing distance, and active input. Reuse the NSH tokens and controls in `ui/nsh/widgets` across mobile and TV.
* On phones, keep frequent actions within thumb reach and leave room for video in landscape. On tablets, let users browse related content or read comments alongside playback. Preserve the current item, position, and selection through rotation and split-screen changes.
* On TV, make text legible at a distance and focus easy to follow. Keep every action reachable with the platform's remote. Back closes the innermost surface first and restores focus and scroll position by content identity.
* Reuse GPUI Kit controls by function. Keep frequent actions visible, group secondary actions in menus, and give icon-only actions tooltips where a pointer is available. Remove copy that repeats labels. Explain consequences, scope, and timing when they affect decisions.
* Group settings by task, common options first. Align labels on the left and controls on the right when space allows. Use in-page detail views for complex settings. When another page owns a capability, show a summary and link to it.
* Anchor popovers to their triggers and keep them reachable by pointer and keyboard. Escape closes the popover and restores trigger focus. Preview changes while dragging. Keep motion brief and respect reduced-motion preferences.
* Show routine feedback inline without shifting layout. Reserve global notifications for critical errors, blocking conditions, and asynchronous results requiring attention.

## Performance

* Keep per-frame work proportional to visible content. Virtualize growing lists and grids. Isolate high-frequency playback and danmaku updates from stable views. Keep video frames in the native playback path on mobile.
* Keep blocking I/O, decoding, and expensive computation off the UI and layout threads. Bound concurrency, queues, and cache growth. Prioritize visible content and user interactions over prefetching.

## Verification

* Use the fastest test that can detect the failure. During development, focus on the behavior being changed. Exercise integration boundaries in their real runtime environment when lower-level tests cannot establish correctness.
* Cover representative states, transitions, and failure modes. For regressions, verify that the test fails before the fix and passes afterward under the same conditions whenever possible.
* Trace affected settings and account options through persistence and application decisions to the actual request, playback operation, or rendered result. Check default values and any existing user overrides.
* For complex visual or interaction changes, run the application where possible. Exercise the affected input methods and inspect screenshots of representative states. Check relevant edge cases such as long text, empty results, narrow windows, and focus restoration.
* Check affected callers across all relevant workspaces (desktop, `apps/mobile`, `apps/mobile/mpv`, and `ui/nsh/widgets`) when changing shared behavior. For playback lifecycle changes, exercise the relevant transitions, including focus loss, backgrounding, surface recreation, and exit.
* Identify the bottleneck before optimizing. Compare measurements under the same conditions. Distinguish builds, simulator observations, and physical device results. Verify zero-copy claims across decoding, buffer sharing, and composition on hardware.

## Local Development

* Use `scripts/mobile/dev` (Linux x86_64 host, covering Android and mobile host checks) and `scripts/mobile/tvos` (Apple Silicon macOS host, covering tvOS and iOS via `GILIGILI_APPLE_PLATFORM=ios|tvos`) with the isolated `.mobile/` toolchain, app IDs, and data directories.
* Commit source and all affected lockfiles (`Cargo.lock`, `apps/mobile/Cargo.lock`, `apps/mobile/mpv/Cargo.lock`). Exclude secrets, signed URLs, response bodies, user data, and build artifacts. Do not push or publish.
