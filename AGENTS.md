# GiliGili

GiliGili is a Bilibili client written in Rust. Desktop uses NSH for business UI, backed by the project's GPUI fork. Android, Android TV, iOS, and tvOS share the same NSH components.

## Working Principles

* Do not add code comments or write or modify documentation unless explicitly requested.
* Trace the user's task from entry point to visible result. Check the symptom and proposed cause independently against current code.
* Fix the underlying cause. Check other callers, screens, and platforms for the same issue. Fix confirmed cases in scope and leave unrelated behavior alone.
* Simplify flows, improve defaults, and reuse capabilities before adding settings, pages, or abstractions. Prefer mature, maintained libraries that reduce complexity. Keep the focus on browsing and watching.
* During migrations, preserve required behavior, connect replacements to real user flows and data, and retire superseded paths. Verify intentional fallbacks.
* Explain architectural trade-offs and flag regressions before expanding a migration. Disclose limitations, new technical debt, and unverified assumptions.

## Architecture

* **Shared core.** Define business rules and state transitions once, independent of GPUI and NSH. Keep application rules such as account routing and downloads in `app-core`, playback rules in `media-core`, and danmaku algorithms in `danmaku-core`. Keep API requests and DTO mapping in `adapter` and persistence in `storage`. Views call application services. Page layout must never determine account selection.
* **Platform capabilities.** Share contracts and state machines. Reuse implementations such as `media-mpv` when behavior, ownership, and lifecycle match. Keep native video output, system media integration, and credential protection behind platform adapters.
* **Form factors.** Share presentation rules and layout algorithms in `ui-model`, independent of either framework. Reuse controls and design tokens. Let page composition, navigation, focus, and back behavior vary with the interaction model.

Compose desktop services in `giligili` and navigation in `app-ui`. Keep feature views and tasks out of `ui-core` and `ui-kit`. Compose mobile services in `mobile-client` and views in `ui/nsh`. Keep shared NSH widgets independent of either app.

## NSH UI Unification

* NSH is the single source of truth for cross-platform business UI. Keep complete reusable components in `ui/nsh/widgets`. Extract existing implementations from `ui/nsh` first.
* Render shared components directly through the NSH GPUI Backend. Limit `ui/gpui` to desktop hosting, service and event wiring, and capabilities that require native integration. Extend the Backend first when a shared component needs missing functionality.
* Adapt layout and interaction through shared policies and platform capabilities. Keep native extensions scoped to the specific capability they provide.
* Migrate complete component families. A migration is complete when the affected platforms use the same NSH implementation and the superseded business UI has been removed.
* The project is experimental. Discard intermediate implementations without maintaining compatibility paths. Preserve desktop visuals, interactions, functionality, and platform capabilities. Verify parity with real account data before retiring the original UI.

## Cross-Platform Alignment

* Follow the user's reference, defaulting to GPUI desktop for tablets and TV. Trace complete tasks in the reference UI and source, including defaults, secondary actions, gestures, conditional controls, recovery, and return navigation.
* Build tablet and TV pages from the same reusable NSH controls as desktop. Extend existing controls first.
* Check framework implementations before introducing workarounds. Prefer public extension points and keep necessary patches minimal and testable.
* Verify the full scope, including untouched behavior. Compare screenshots with equivalent data across window sizes and repeat tasks with each platform's inputs. Distinguish deliberate differences, unresolved gaps, and unverified cases.

## State and Performance

* Express valid states with types. Define defaults once. Validate identifiers, pagination, and timestamps at boundaries. Distinguish invalid input, malformed responses, request failures, access restrictions, and valid empty results.
* Give results, pagination, and selection one owner. Cancel obsolete reads and reject late results. Isolate caches and in-flight requests by account and request parameters. Manage writes and playback independently of view lifetimes.
* When relying on GPUI task cancellation, apply results synchronously after the final foreground `await`. Blocking work may still finish.
* Prioritize playback and user actions over prefetching. Keep blocking work off UI threads. Bound queues, concurrency, and caches. Log operation context without credentials, signed URLs, or response bodies.
* Do work in proportion to visible content. Virtualize growing lists, isolate frequent playback and danmaku updates, and stop unnecessary redraws and polling when idle or hidden. Keep mobile video frames in the native playback path.

## UI Design

* Use OS and device identity for defaults. Determine feature availability from explicit capabilities. Centralize NSH adaptation in `UiContext` and reusable controls.
* Fit layouts to usable container space after insets and sidebars. Keep frequent phone actions within thumb reach. Use side-by-side panes when both fit. Scale text and controls for viewing distance.
* Adapt interactions to the active input while supporting mixed input. Keep actions discoverable without hover and reachable by remote on TV. Distinguish hover, focus, and selection.
* Preserve the current item, playback position, and selection across resizing, rotation, and input changes. Back closes the innermost surface first. Restore focus and scroll by content identity.
* Prioritize video and artwork. Keep the compact macOS and Zed influence, shared theme, Iconoir icons, small radii, and subtle dividers. Reserve solid accent fills for primary actions.
* Use familiar controls. Keep frequent actions visible, filters near content, and settings grouped by task. Explain consequences and omit obvious instructions.
* Anchor popovers to their triggers and restore focus on dismissal. Preview changes during drags. Respect reduced motion. Show routine feedback inline without shifting layout.

## Verification

* Passing automated checks is necessary but insufficient. Independently assess the change, verify risks the checks miss, and disclose remaining gaps.
* Match verification to risk. During development, use the fastest focused test that detects the failure and reuse build artifacts. Expand coverage to affected consumers and integration boundaries as needed.
* Run full suites, clean builds, or repeat packaging only when they answer a specific question that cheaper checks or existing results cannot resolve.
* Test observable behavior and stable rules. For regressions, confirm the test fails before the fix and passes afterward under the same conditions when possible.
* Trace defaults and overrides to the actual request, playback engine, or rendered result. Check affected workspaces, feature flags, and fallbacks that could mask failures. Make the result easy to try.
* For packaging issues, run the built artifact in the affected environment. For playback changes, check relevant transitions such as backgrounding, surface recreation, fallback, and exit.
* Measure before optimizing. Compare the same workload under the same conditions. Distinguish estimates, builds, simulator results, and device measurements. Verify zero-copy claims through decoding, buffer sharing, and composition on hardware.

## Local Development

* Root Cargo checks omit the mobile workspaces and standalone widget tests. Use `scripts/mobile/dev` for Linux host and Android checks and `scripts/mobile/tvos` for Apple targets. Preserve the isolated `.mobile/` environment.
* The OnePlus Ace 3 is available for device testing without further approval. Android instrumentation is emulator-only.
