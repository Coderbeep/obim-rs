# Shared calendar system

Completed · 2026-12-28 · Related [task system](shared-tasks.md) and
[calendar guide](../tasks.md#task-calendar)

## Purpose and scope

Obim displays external events alongside tasks and daily notes. The shared
library handles event and scheduling rules for a single connection. Other
hosts can use `obim-calendar` without EventKit, a Swift helper, GPUI or
an Obim workspace.

Apple Calendar stays the shipping backend. This work preserves its opt-in
flow, existing settings and recovery data. Adding another live account,
authorization UI, background sync or an iOS client is outside this step.

## Invariants and ownership

- The provider owns event data, authorization and conditional writes. The
  host supplies an instance per connection, a clock, time zone rules and
  durable storage. The library owns date ranges, validation, occurrence
  grouping, draft edits and write planning. Tasks keep their own due dates.
- Opening a view never requests permission. Removing access clears event
  data. Hidden calendars stay hidden even if a provider returns extra rows.
  An unavailable destination requires an explicit replacement.
- A stale result cannot authorize changes to another occurrence or account.
  Changes require the version seen when the editor opened. A lost write
  acknowledgement needs review. A create must never be retried automatically.
- The Mac host owns view state, background work, watch lifetimes, file
  identity checks, settings, time history and creation receipts. The
  EventKit helper owns platform permission prompts and final write checks.

## Acceptance

- [x] The library builds and tests independently without a UI, an OS
  calendar, a native clock or access to personal data.
- [x] A non-Apple test provider exercises scoped IDs, opaque revisions,
  read-only access, paging, cancellation and authorization changes.
- [x] Timed and all-day events retain their civil boundaries, duration,
  daylight saving choices and exact unchanged times. Changes preserve
  unedited fields and fail safely on stale or uncertain results.
- [x] The Mac host uses the shared contract. Existing desktop and helper
  behavior, recovery, virtual UI and signed packaging checks pass.

## D-001 · A typed provider boundary · 2026-12-28 · Active

The original editor used the EventKit request and reply schema for every
operation. The Mac adapter now keeps that schema private. The shared API
uses typed operations and explicit capabilities. A feed can remain read-only and
omit live change notifications. Keep stable connection identities separate
from calendar and event IDs. Revisit multi-account presentation when a
second backend is selected.

## D-002 · Host time zone rules · 2026-12-28 · Active

Use the host's time zone database so the Mac editor and its EventKit
helper agree on skipped and repeated local times. Keep arithmetic and
validation portable. Inject deterministic zone rules for tests. A future
host can supply its own database through the same interface.

## D-003 · Bounded reads and conditional writes · 2026-12-28 · Active

The Mac helper returns a full window. Other providers may use pages and
opaque revisions. Read until the cursor ends, checking authorization and
cancellation on each page. Publish only complete results. Keep the
provider locator and revision opaque to the library. Every writable adapter
must enforce the original revision at the source. A provider with no such
guarantee can offer a read-only feed.

## D-004 · Connection-scoped storage · 2026-12-28 · Active

Use the original `apple-calendar` key for existing Mac data. For other
connections derive a filename-safe key from the stable local connection
ID. Keep calendar preferences, previous times for all-day events and
pending creates separate even when two services use the same event IDs.
Hold a per-connection lock while claiming and confirming a create. A
second window cannot clear the notice or race the duplicate check.

## Adding a provider

Start with the [runnable agenda example](../../crates/obim-calendar/src/lib.rs).
The [in-memory provider tests](../../crates/obim-calendar/tests/provider.rs)
exercise the contract with opaque versions, paging, revocation and failures.
The [Apple adapter](../../src/standalone/calendar/apple.rs) shows how the Mac
host translates the same calls to its [helper](../../src/standalone/calendar/apple-calendar.swift).

1. Implement [`Provider`](../../crates/obim-calendar/src/provider.rs) for
   one connection. Use a stable local ID, distinct across accounts. Keep
   credentials, URLs and permission prompts inside the adapter. Assign the
   connection ID locally when decoding an event. Calendar IDs must be
   unique within the connection. Use `source_id` for account boundaries
   inside a catalog. Treat capabilities as cheap local metadata.
2. Start with `catalog` and `events`. Defaults allow read-only access.
   Run [`read`](../../crates/obim-calendar/src/read.rs) off the UI thread.
   A missing range reads just the catalog. An absent calendar selection
   includes new calendars. An empty selection suppresses events. Only an
   explicit Connect action may set `connect`. Stop when the host cancels
   the read. Check the request identity again before publishing the result.
3. Return every occurrence overlapping the half-open UTC window. Expand
   recurring events at the provider. Keep all-day dates civil with an
   exclusive end. The selected display zone sets the query boundaries and
   groups timed events. Repeated series IDs are distinguished by start,
   calendar and connection. Report access on each page. The current bounds
   are 500 calendars, 10,000 events and 100 pages per read. An invalid
   cursor, revocation or page failure discards partial results.
4. Opt in separately to details, creation, updates, deletion and change
   notifications. A feed can display the selected summary. An editable
   detail must identify the exact occurrence, account and stable item,
   include a matching interval and supply a version. The provider owns
   the locator bytes and revision format. If the service cannot enforce
   a version precondition, leave updates and deletion disabled.
5. Supply [`Zone`](../../crates/obim-calendar/src/time.rs) and the current
   UTC instant. A draft retains exact instants even though its fields
   display minutes. Wall times in gaps are invalid. Repeated minutes
   require an explicit choice.
6. Build a [write plan](../../crates/obim-calendar/src/write.rs) from the
   current catalog, preferences, draft and original detail. Revalidate
   the host's ownership before dispatch. For creates, persist a unique
   attempt first using `CreateJournal`. Reuse that token as a service
   idempotency key if supported. Return `Failure::before` only for a
   known rejection. A lost response or unverifiable save is uncertain.
   Keep the claim for review and never retry it automatically.
7. For live updates, call the notification callback to invalidate the
   current agenda. Dropping the subscription must stop delivery. The host
   owns refresh scheduling, network timeouts, user-facing provider labels
   and links to account settings.

## Data and recovery

On Mac, `apple-calendar.json` retains the enabled, editing, calendar
visibility, default calendar and month dot settings. A missing visibility
list means all calendars and an empty one means none. Existing
`apple-calendar/create-attempts/` receipts and `apple-calendar-time-*`
records are readable in place. The helper validates the EventKit reference
and revision before updating or deleting. An Apple event can change its ID
on a move or reschedule. A title-only edit must confirm the same occurrence.
The shared library checks the returned destination, title and interval.
An all-day event is identified by its civil dates even when the native
lookup instant differs from the normalized start of its day.

## Validation

- `calendar` passed 23 checks in isolation. Five
  [civil time tests](../../crates/obim-calendar/tests/civil_time.rs) cover
  month boundaries, daylight saving changes, overnight events and all-day
  spans. Seventeen [provider tests](../../crates/obim-calendar/tests/provider.rs)
  cover capabilities, paging, identity, conflicts and recovery. The
  read-only example runs as a documentation test.
- `test standalone::calendar::` passed all 26 checks. The simulated helper
  exercises opt-in, revocation, agenda controls and edits. The
  [Mac tests](../../src/standalone/calendar/tests.rs) also check existing
  settings, pending receipts, simultaneous windows, account separation and
  the original EventKit lookup instant for all-day events.
- `core` passed 92 checks with minimal features and 107 with all features.
  `workspace` passed 35 and `tasks` passed 54. All four shared libraries
  passed their desktop dependency checks.
- `drivers` passed with temporary fixtures. `check-app` passed for the
  packaged feature set. `ui-lib` passed its headless check and all 12 UI
  tests.
- `lint` passed with warnings denied. `verify` passed 1,476 tests. The
  two Quick Open timing benchmarks were ignored by design. All nine
  `ui all` checks passed, including opt-in, revocation, draft recovery,
  destination selection, creation and editing in the simulated Calendar UI.
- The final Mac package built once. The CLI, Apple Calendar and Reminders
  helper checks passed. The bundled app passed strict ad-hoc signature
  and property list checks. Its executable UUID matched the release
  binary. All 707 recorded verification inputs were unchanged.

The Mac integration checks use simulated data and temporary folders.
They never request access to a personal calendar. The desktop currently
selects a single Apple connection. Additional services require their own
adapter, provider-specific settings and any required sign-in flow. Mobile
hosts still need bindings, native UI and storage.
