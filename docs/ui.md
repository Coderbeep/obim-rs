# Obim native UI

[`obim_native_editor::ui`](../src/ui/mod.rs) is a Rust module for building GPUI surfaces. Enable `ui` for controls alone or `markdown-editor` for the full editor. A separate application can use the module without the Markdown renderer, workspace, macOS adapters or app binary. For editing without GPUI, depend directly on [`obim-core`](features/shared-core.md).

The [component catalog](../tests/ui_catalog.rs) tests the public controls and icons. Its `ui-catalog` feature adds the macOS test renderer and builds independently of the Markdown editor. It renders in virtual windows without opening a folder, a document or a desktop window.

| Regular window · light | Compact window · dark |
| --- | --- |
| [![Controls with saved preferences](images/ui-light.png)](images/ui-light.png) | [![Controls with unsaved changes](images/ui-dark.png)](images/ui-dark.png) |

[Browse the icon masks and their Rust names](images/icons.png). The index uses [the registry](../src/ui/icons.rs) directly, including language icons, sidebar states and the two layers of the PDF symbol.

## How the module fits together

1. **Resolve the window.** The host reads its appearance, scale and motion preferences. Pass a `Palette` through a render pass. Use `p.document()` for rich text or `p.on_inset()` for controls on a surface already painted with `p.hover`. The host refreshes the window after a preference changes.
2. **Build the view.** Layout, icons, metrics and theme supply the shared values. Controls combine those values with a stable element ID, accessible name and current state. Larger components compose these controls into menus, search surfaces, date pickers and overlays. Their GPUI elements compose with the host's own children and listeners.
3. **Handle input.** A host routes pointer and keyboard input to the same eligible command, verifies the active document or target and updates its model. It owns focus restoration. Menus track their active path and selection, scrollbars track drag and fade state, and image viewports track pan and scale.
4. **Preserve boundaries.** The shared module uses GPUI, AccessKit and portable date and string helpers. The app supplies [locale-aware filename folding](../src/standalone/filename.rs), [motion preferences](../src/standalone/chrome/mod.rs) and platform services. File access, providers, editing history and persistence have no place in a component.

Existing imports of `obim_native_editor::{context_menu, icons, zoom}` remain valid. The editor also re-exports `surface::{VerticalScrollbar, ImageViewport}`. Both paths use the same Rust types and zoom state. New callers should use `ui`.

## Writing and sidebar controls

- Use the shared [field](../src/ui/controls.rs) and editor input for single-line changes. [Caret painting and timing](../src/surface/caret.rs) belong to the editor. Its timer only invalidates the insertion point’s visual state. Do not schedule a blink per row or send document notifications for a blink.
- Use the [editor face](../src/surface/rich/paragraph.rs) for document text and the system font for single-line fields and menus. Match the shaping and painting fonts. For [code and quote blocks](../src/surface/rich/row/blocks.rs), round only the outer corners. Interior rows meet at the laid-out edge, including at fractional zoom.
- [Properties](../src/standalone/properties/inspector_fields.rs) uses the same draft, validation and commit for pointer and keyboard input. Keep the name in place beside the value. A missing key occupies a normal list row and keeps its slot after a save or Undo. The tag add action uses the rest of the line. Reserve space for its text input and buttons only while editing. In a one-line split, the active input and its controls take the whole row. The [note header](../src/standalone/properties/view.rs) and inspector use the same list controls.
- [Calendar](../src/standalone/calendar/view.rs) keeps the action beside the selected day. Show an explanation when access fails. Keep optional help in tooltips and omit empty groups. Use [the virtual checks](#check-a-change) to exercise light, dark and narrow views.
- In [task cards](../src/standalone/tasks/view/card.rs), center the checkbox and blocker icon in the same gutter. Start the title, reason, preview, progress and tags at the same text edge. Keep space for the actual tag overflow count. A card’s whole surface opens its note, while its nested controls dispatch only their own actions.
- [New task](../src/standalone/tasks/view/dialog.rs) keeps its heading and buttons in view and scrolls the focused control into the field area. Keep uncommon controls behind **More options**. **Add blocker** reveals a reason and a task picker on demand. A task visit from Agenda or a linked card uses [a dialog over the board](../src/standalone/tasks/view.rs) with a visible return action. Preserve the inspector and original board state during the visit. Check **Esc** first in a picker, then in the editor, then on the temporary board.

## Use from another crate

Add this dependency to the host’s manifest, adjusting the path to the checkout.

```toml
[dependencies]
obim-native-editor = { path = "../native-editor", default-features = false, features = ["ui"] }
```

`ui::prelude` exposes the pinned `gpui` crate and its traits, `accesskit`, `NaiveDate`, `ActionExt`, `Button` and `Palette`. These imports let a component use compatible types with the single dependency above. A host that declares GPUI or a platform adapter directly should use the same Git source and revision as [Cargo.toml](../Cargo.toml). The host supplies the window. The [checks](#check-a-change) use a virtual macOS renderer.

## Build a view

Resolve the window palette when rendering. Give each control a stable ID and an accessible name. The host supplies the state and the action. Returning ordinary GPUI elements lets a caller add content, a focus handle, a keyboard listener or a measured anchor without an adapter.

```rust
use obim_native_editor::ui::{self, prelude::*};
use gpui::Window;

struct Preferences {
    dark: Option<bool>,
    autosave: bool,
    pending: bool,
}

impl Render for Preferences {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::resolve(self.dark, w.appearance());
        ui::row()
            .gap(ui::zoom::px(8.))
            .child("Autosave")
            .child(
                ui::switch("autosave", "Autosave", self.autosave, true, p)
                    .on_click_if(!self.pending, cx.listener(|view, _, _, cx| {
                        view.autosave = !view.autosave;
                        cx.notify();
                    })),
            )
            .child(
                Button::Outline.action(
                    "reset", "Reset", !self.pending && self.autosave, p,
                    cx.listener(|view, _, _, cx| {
                        view.autosave = false;
                        cx.notify();
                    }),
                ).child("Reset"),
            )
    }
}
```

## Where a change belongs

| Need | Shared implementation | Host example |
|---|---|---|
| Appearance, text, emphasis and sizes | [Palette](../src/ui/theme.rs), [rich document roles](../src/ui/theme/document.rs), [plain source](../src/ui/theme/plain.rs), [metrics](../src/ui/metrics.rs) | [Workspace](../src/standalone/explorer/view/workspace.rs) and [rich text](../src/surface/rich/mod.rs) |
| Row, column, body text, detail text, dot, keycap, tooltip or hit box | [Layout](../src/ui/layout.rs) | [Task Board](../src/standalone/tasks/view.rs) |
| Primary, outline, ghost or destructive action | [Button](../src/ui/controls.rs) | [Article import](../src/standalone/chrome/commands/article/view.rs) |
| Icon-only action or a toolbar with a measured target | [icon_button, icon_action, sidebar_toggle, arrow_button, focus_button and tool_button](../src/ui/controls.rs), [icon catalog](../src/ui/icons.rs) | [Files](../src/standalone/explorer/view/actions.rs), [PDF](../src/standalone/pdf/reader/view.rs) and [JSON](../src/surface/rich/json_tools/toolbar.rs) |
| A control whose status changes while focus stays elsewhere | [live_status](../src/ui/live.rs) preserves the control ID, name and action and announces a changed value politely | [Reminders in the footer](../src/standalone/chrome/status.rs) |
| Independent value or exclusive options | [checkbox, checkbox_row, checkbox_action, switch, compact_switch, segments and segment_action](../src/ui/choices.rs) | [Settings](../src/standalone/chrome/commands/settings/view.rs), [Export](../src/standalone/chrome/commands/export/view.rs), [task fields](../src/standalone/tasks/view/dialog/editor.rs) |
| Editable field or filter | [field_frame, inline_field, labeled_field, picker_button, query_field, field_content and error_message](../src/ui/fields.rs) | [Calendar](../src/standalone/calendar/view/editor.rs) and [folder picker](../src/standalone/chrome/commands/settings/folders.rs) |
| Command dialog, header, scope, results and match highlights | [CommandSurface and search components](../src/ui/search.rs), [reveal_list_item](../src/ui/layout.rs) | [Commands](../src/standalone/chrome/commands/view.rs) and [Quick Open](../src/standalone/explorer/view/picker.rs) |
| Date entry, calendar trigger or keyboard navigation | [Date input](../src/ui/date_input.rs) and [date picker](../src/ui/date_picker.rs) | [Tasks](../src/standalone/tasks/view/dialog.rs) and [Note Details](../src/standalone/properties/calendar.rs) |
| Dialog, modal backdrop, anchored picker or status notice | [Overlay surfaces](../src/ui/overlay.rs) | [Commands](../src/standalone/chrome/commands/view.rs), [Quick Open](../src/standalone/explorer/view/picker.rs), [Undo](../src/standalone/tasks/undo.rs) |
| Typed contextual action, submenu, shortcut or completion | [Menu guide](menus.md) and [context menu](../src/ui/context_menu.rs) | [Editor](../src/surface/rich/popup.rs) and [tabs](../src/standalone/tabs/view.rs) |
| Plain, virtual or uniform scrolling | [VerticalScrollbar and ScrollbarMonitor](../src/ui/scrollbar.rs) | [Document gutter](../src/surface/scrollbar.rs), [menus](../src/ui/context_menu/view.rs) and [inspector](../src/standalone/inspector/view.rs) |
| Fit, actual size, pan and cursor-centered zoom | [ImageViewport](../src/ui/image_viewport.rs) | [Workspace preview](../src/standalone/media/view.rs) and [inline attachments](../src/surface/rich/viewer.rs) |

## Moving an existing native view

Start a migration at the caller. Replace the old presentation code while keeping the same target, stable element IDs, commands, focus handles and layout measurements.

| Existing code | Shared replacement | What stays local |
|---|---|---|
| `standalone::ui` helpers, separate menu and document colors | `ui::Palette`, `ui::metrics` and `ui::icons` | Window preferences, file status and data colors |
| `p.accent` used as a neutral hover, `p.image` for blue, `selected_color(p)` | `p.hover`, `p.accent` and `p.selected` respectively | The feature decides which row is active |
| `control` and manually drawn toolbars | `icon_button`, `icon_action`, `Button` and `tool_button` | [Tab actions](../src/standalone/tabs/header.rs), [pane routing](../src/standalone/tabs/panes.rs) and [footer commands](../src/standalone/chrome/status.rs) |
| Workspace search overlays and `search_text` | `ui::CommandSurface` and `ui::search` | Ranking, the active query editor, locale folding and destination validation |
| Hand-built confirmations, status rows and date fields | `dialog`, `notice`, `date_input` and `date_picker` | [External change resolution](../src/standalone/external/review/view.rs), [daily note creation](../src/standalone/daily/view.rs), task drafts and event writes |
| Provider controls and metadata pickers | `compact_switch`, `checkbox_row`, `segments`, `picker_button` and `dropdown` | [Reminders connection state](../src/standalone/reminders/mod.rs), [Calendar access](../src/standalone/calendar/view/controls.rs) and [field validation](../src/standalone/properties/view.rs) |
| Per-view scroll and preview geometry | `VerticalScrollbar`, `HitBox` and `ImageViewport` | Document row layout, image decoding, PDF page coordinates and annotation hit testing |

A feature can wrap a shared element with its own spacing or a specialized role. For example, the [PDF password prompt](../src/standalone/pdf/reader/password.rs) uses common toolbar actions while the password field retains its native input handler and masking. The [Markdown surface](../src/surface/rich/mod.rs) keeps its own text shaping, table grips and content painting. Native application menus still use [the platform menu adapter](../src/standalone/menus.rs).

## Interaction and layout

- **State flows from the host.** Render the current value, capture the intended target, validate it again on activation, then notify the view. Keep file operations, editing history, authorization, command eligibility and persistence with their owners. See [GPUI views and events](https://gpui.rs/) for the underlying model.
- **Name the action.** A compact caption or icon can stand in for visible text. Keep its accessible name meaningful. A switch keeps its name when it changes value. A radio group has one selected choice. Track the host’s focus handle on the group. Pass unmodified keys to `segment_index` to navigate choices in reading order. Leave other keys for the enclosing form. See [switch semantics](https://www.w3.org/WAI/ARIA/apg/patterns/switch/) and [radio groups](https://www.w3.org/WAI/ARIA/apg/patterns/radio/).
- **Give disabled controls no action.** Use `Button::action`, `icon_action`, `segment_action` or `checkbox_action` for changing eligibility. For a switch or a custom element use `.on_click_if` before adding any other handlers or press styles. These controls omit the Click action and intercept a press inside a clickable parent. Both icon helpers supply a tooltip and buttons own their hover style. Register each once. Pass a separate key equivalent through `aria_keyshortcuts`. Use `focus_button` for controls with a focus handle and `focus_ring` on an active descendant. Both paint over the control without moving its neighbors. Attach `menu_trigger` only when enabled so its popup metadata preserves the disabled state.
- **Keep geometry predictable.** Workspace sizes are logical until converted with `zoom::px`. The workspace factor is shared by windows on the current thread. Notify affected views when it changes. Use `ui::mask` for scaled glyphs and `ui::icons::mask` for fixed-size toolbars. Measured bounds are already in window pixels. Read them through `HitBox` when positioning a popup or drag marker. A fixed-size toolbar can pass `gpui::px` dimensions directly to `tool_button`. PDF page coordinates and the reader's content scale stay with the reader.
- **Share list measurements.** Pass logical viewport dimensions to `CommandSurface::new`. Subtract the query, filters, footer, insets and borders once through `results_height`. Use `search::ranges_with` for a custom folding function and keep matches in original UTF-8 bytes. The two pickers share their anchor as results arrive.
- **Attach scrolling to the owner.** Place `VerticalScrollbar::scroll`, `uniform` or `list` last in the relative frame around its scroll owner. A dedicated gutter can share a `ScrollbarMonitor` with its host to release a drag on focus loss. The PDF reader owns its two-axis page transforms and uses the same thumb colors and fixed-size toolbar controls.
- **Preserve native editing.** A field frame paints its border and background. Mount the existing editor as a child so composition, selection and local undo survive. Use `inline_field` for a text editor with trailing actions. Give it the editor's focus handle so the single focus ring surrounds both the input and its buttons. A date picker emits `Browse` and `Choose` separately. The owner decides when to commit or clear a date.
- **Compose overlays.** A backdrop occludes content. A dialog stops interior presses. The host chooses bounds, scrolling, focus restoration, dismissal and shortcut routing. Use `dropdown` for a measured trailing-edge list. For completion options, give each new draft one `HitBox`. Attach `measure_input()` to the input and pass its handle to `suggestions` in a deferred layer. The input requests a single scroll into view. The menu aligns to its leading edge, flips above when needed and clears when the anchor scrolls out of view. Pass the resolved palette to `ContextMenu::render_with_palette` to retain host colors. Calendar cards retain their clipped trigger and directional arrow. Place notices and manage their lifetime in the feature.
- **Respect motion preferences.** Create [QuickFade](../src/ui/quick_fade.rs) once when a search overlay or property draft opens. Wrap the backdrop or suggestion menu with its owning entity ID. GPUI tests and reduced-motion mode skip the transition. The host can also check the platform preference when opening. Closing releases focus immediately.
- **Extend the smallest shared layer.** Use an existing semantic color or size first. Look in [the mask catalog](../src/ui/icons.rs) before adding artwork. The tree symbols use a different silhouette from toolbar glyphs. Keep domain colors such as task stages and PDF annotations near their owners. Add each SVG once in `src/ui/icons/` and register its Rust name in `masks!`. Use `icons::pdf_icon` for the composed PDF symbol and `icons::Direction` for arrows, disclosure indicators and chevrons.

## Check a change

Follow [the native workflow](../AGENTS.md). Run one command at a time in the same checkout.

```sh
scripts/iterate.sh --coordinator ui-lib
scripts/iterate.sh --coordinator lib ui::
scripts/iterate.sh --coordinator ui catalog /tmp/obim-ui
```

- `ui-lib` checks the default headless core and runs [the public API tests](../tests/ui.rs) with only `ui` enabled.
- `lib ui::` covers menu navigation, search highlighting, date entry, scrollbar geometry, image fit and zoom.
- `ui catalog` renders light and dark themes in regular and compact virtual windows at 50%, 100% and 150% zoom. It checks focus, pointer and keyboard input and detects clipped controls. Supplying an output directory also saves PNGs and checks that every mask paints visible pixels in both themes. The examples above show the 100% captures.

Use `scripts/iterate.sh --coordinator check-app` to type-check the app with its distribution features. For changes to an existing host, also run its [feature check](../README.md#lower-load-development-on-macos). Use `ui all` for the catalog, Files, inspector and tabs, tasks and calendar, Note Details, PDF, editor and file-watcher checks together.
