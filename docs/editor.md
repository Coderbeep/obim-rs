# Editor and workspace

[Getting started](../README.md#build-and-run) · [Shortcuts](#everyday-controls) · [Markdown](#reading-and-editing-markdown) · [PDFs](#reading-pdfs) · [Templates](#knap-templates) · [Recovery](#draft-recovery)

Open **Obim Editor**. The first launch starts with an unsaved welcome note. Later launches restore the last workspace with its tabs and [local drafts](#draft-recovery). Use `--demo` to reopen the welcome note. Click a word in **Saturn’s rings** to see how its markers appear. Move to another paragraph, click a task, change a table cell, then use **⌘Z**. **⌃⌘/** shows the exact Markdown behind the page.

## Workspace controls

The shortcuts below use the default bindings. Press **⇧⌘P** or **⌃⇧P**, or click Commands in the status bar. The header identifies the current file. With an empty query, headings organize actions by purpose. Arrow keys stop at the ends. Page Up and Page Down move five actions, skipping headings. Search by command, shortcut or keyword. For example, type `h2` and press Return to turn the selected line into a second-level heading. Disabled rows stay visible. Use ↑, ↓, Tab, ⇧Tab, Home, End or Page Up and Page Down to navigate. Escape returns to the previous control. Editing the search field leaves the note and its selection intact.

An empty command search puts up to six recently used actions first. Only commands available in the current view move to the top. Typing a query searches the full catalog. Matches stand out in the label and description. Click **×** to restore the groups without closing the palette. **Clear recent commands** resets the list on this Mac. The list stores action IDs and excludes destructive actions, note content, file paths and search terms.

- **⌘P** or **⌃P** switches to Quick Open. **⇧⌘P** or **⌃⇧P** returns to Commands. Both panels open at the same top edge. From Move to folder, click Back or press Escape to return to the original command search. Backspace in an empty query does the same.
- **⌘/** or **⇧⌘/** toggles a floating shortcut card while you work. Choose **Search all shortcuts** for the searchable reference. Search for a binding with symbols such as `⇧⌘P` or words such as `cmd shift p`. A full shortcut matches the current keys, including alternate bindings. **⌃⌘/** toggles Markdown source.
- In Commands or shortcut help, click the pencil on a customizable row or press **⌥Return** to edit its shortcuts. Done or Escape returns to the same search. Return in shortcut help leaves the note alone. Search for **Edit Commands shortcut** to change the palette’s own keys. Search for **Unassigned** in shortcut help to restore a removed binding.
- With the caret in a rendered table cell, search for `table` to see row, column, sort and alignment commands. On the Task Board, **Find tasks** searches the board. **Autosave settings** takes you to the current choice without turning it on.
- [**Import article**](#import-a-paper) copies local PDFs or downloads a public PDF by DOI or arXiv identifier. Keep a version suffix to request that edition. Escape cancels a download and preserves the identifier for retry.
- **Export as PDF** opens [options and a first-page preview](#working-with-files) for an existing Markdown note. Export uses the live draft without saving the note or printing its YAML header.
- **File → Create Workspace Backup** saves workspace drafts and copies working files to a folder you choose outside the workspace. The copy includes hidden workspace metadata and excludes repository history. Symbolic links and special files stop the copy. A second backup keeps the existing copy intact.
- To reveal a scrollbar, scroll or move the pointer to the right edge of an area with more content than fits. Drag the thumb, click the track to move a page or click an arrow for a smaller step. The scrollbar stays visible under the pointer and fades after one idle second. Files, Outline and the note scroll independently.
- The status bar shows the active file’s save state. Click a conflict to review it or an unavailable file to retry. The file type appears immediately, including JSON. The word count follows the current draft. Hover over it for character and line counts. All three use the macOS grouping separator. Word counts omit Markdown properties, fenced code, task markers and link destinations. Character counts include markup and use UTF-16 units. Counts pause above 10 MiB. Narrow windows keep the save state and command button.
- **View → Swap Sidebar Sides** moves Files to the right and the inspector to the left. Tab and pane order stay in place. The app remembers this choice.
- **F7** focuses the tab bar. Use ← or →, Home or End to select a tab. Tab and ⇧Tab move between pane headers. **⇧F10** opens the menu. Return or Escape goes back to the editor.
- **F8** selects a divider. F8, Tab and ⇧Tab cycle the visible dividers. Each arrow moves the divider 10 px in that direction. Home and End take it to its limits. Return balances the neighboring editors or restores the sidebar width. Escape ends resizing.
- **View → Zoom In / Zoom Out / Reset Zoom** scale the workspace from 50% to 200% in 10% steps (default 100%). Defaults are **⌘=**, **⌘⇧+** or **⌘+** for Zoom In, **⌘−** for Zoom Out and **⌘0** for Reset Zoom. Settings has the same controls with left/right stepping. Changes save in local preferences and read Obim’s `config.json` `zoomFactor` as a fallback. When a PDF has shortcut focus, those keys adjust PDF content zoom instead and leave workspace zoom unchanged. Page, Find and comment fields keep focus and drafts through both kinds of zoom.

### Settings and shortcuts

Click the gear below Files or press **⌘,** for Settings. Choose a section or use **⌥↑** and **⌥↓**. Narrow windows put the section list above the page. Scroll it horizontally to reach other sections.

Type a control name, topic or keyboard shortcut in the search field. For example, zoom finds the Zoom control in Appearance and the matching keyboard shortcuts. Use ↑ or ↓ and Return to activate a result. **⌘F** selects the query so you can replace it. Click × to clear it and return to the page, or choose another section directly. With no matches, Return does nothing.

Click a switch, choice or action button to change a preference. Clicking the description or the space between controls leaves the setting and keyboard selection alone. In a narrow window, choices move below their labels. Switches stay beside their labels. Use ↑ and ↓ to select a control with the keyboard.

**Appearance** groups theme and zoom under Display. Use Layout to move Files to the opposite side, show or hide the macOS window controls, or choose which panes stay visible in focus mode. Search for `zen` to find the focus layout. Return cycles a choice. With an empty search, ← and → also change the selected choice. Changing the focus layout takes effect immediately if focus mode is active.

**Integrations** contains [Apple Calendar](tasks.md#task-calendar) and [Apple Reminders](tasks.md#apple-reminders). The two permissions are independent. If the selected option disappears after a refresh, select a control again with the arrow keys before pressing Return.

In **Workspace**, use **Reveal** to show the current folder in Finder or **Switch folder** to choose another. **Open** selects a recent workspace. The trash icon removes that shortcut and leaves its files on disk.

Use Daily notes or New tasks to pick separate creation folders. The File menu and Commands open the corresponding Workspace picker. If some folders could not be listed, choose **Choose another folder…** to use the system picker. Search folders matches words anywhere in a path, including the owning PDF. Choose **Workspace root** to create files directly in the workspace. A real folder called Workspace root appears as **./Workspace root**. Click a row, or use ↑ and ↓ then Return. Escape returns to Settings with the original search intact. If a folder changes or a preference cannot be saved, the previous selection stays in effect.

The Zoom row in Appearance shows the scale as a percentage. Use − and + to adjust it between 50% and 200%, or Reset to return to 100%. Theme, sidebar placement, focus layout, workspace zoom and shortcuts are stored on this Mac. The daily notes folder belongs to the selected workspace.

Choose Shortcuts. Its search field matches command names, descriptions, groups and keys. Try **Editor**, **⌘B** or **Unassigned**. Use ↑ and ↓ to select a command and Return to edit its first binding. Tab and Shift-Tab move between the individual controls.

1. Click a key to change it or **+** to add another. Press the new combination. Escape, Tab or switching windows ends recording without saving. A conflict keeps the old binding and lets you try again.
2. Click **×** beside a key to remove it. **Reset** restores one command. **Reset all to defaults** also resets commands hidden by your search. At narrow widths, use the reset icon beside the field.
3. **Quick reference** sits after the command groups. Shift-Tab from the search field reaches **Show shortcut card**.

In Settings results, Commands and Help, select a command to use the individual shortcut editor.

1. Click the existing shortcut or **Add shortcut** and press the new keys. Escape or Tab cancels recording. A conflict leaves the old keys in place.
2. Select a shortcut and press Delete or click **Remove** to unassign it. **Reset to default** restores that command’s original shortcut if it is available.
3. Click **Done** or press Escape to return to the same settings search. The changes already apply to open notes, menus, Commands and shortcut help.

Each of the 15 editable commands accepts up to eight shortcuts. They cover New Note, Search Files, Commands, Shortcut Help, Close Tab, Focus Mode, Reopen Tab, Zoom In, Zoom Out, Reset Zoom, Find, Bold, Italic, Inline Code and Insert Link. The primary shortcut appears first. Changing one key leaves the other active shortcuts in place. If you have already assigned **⌃P** or **⌃⇧P** to another command, that assignment takes precedence. Use a function key or include Command, Control or Option. Standard editing, reserved system combinations and other native bindings are protected. The other menu commands have fixed keys.

### Selection actions and suggested tags

Select a passage in an editable Markdown note and pause. Up to two buttons appear in the right margin when there’s room. Hover for the action name. Open a formatting suggestion to preview the proposed Markdown. Choose **Apply** or press Return to accept. Escape or **Cancel** leaves the selection unchanged. **⌘Z** undoes an accepted rewrite in one step.

- Select “Send the observation log by Friday” in a workspace note and click **New task from selection**. A short, single-line selection becomes the editable title. Review it before saving. Including the source passage and note link in the task body remains a separate choice.
- Select complete lines and choose **Format as list**. Switch between **Bullets**, **Numbered** and **Checklist** with the buttons or arrow keys. The preview preserves nesting and shows only formats that pass validation. Numbering can continue a preceding sequence. Obim hides the numbered option if it would renumber later items. Existing list markers, blank rows and ambiguous indentation can suppress the suggestion.
- Select an expression within a sentence for **Inline math**, or a complete equation for **Display equation**. Obim previews both the rendered formula and its Markdown. It can convert plain scripts and operators such as `x² ≤ 4` to TeX. Separate lines of plain math expressions stay on separate rows. If rendering fails, Obim withholds the edit.
- You can also preview a quotation or link. After you accept a link, choose a destination. [Extracting a linked note](#extract-a-linked-note) opens a separate dialog.
- To try [suggested tags](#note-properties), open **Add tag** in the Properties inspector or **+** in the note’s tags field. Obim can mark up to three existing workspace tags as **Suggested** and move them to the top. Tags already on the note are excluded. Click a suggestion or use the arrow keys and Return. You can still type a new tag yourself.

Choose **Settings → Suggestions** to turn either feature off. These preferences apply across workspaces on this Mac. Built-in rules recognize formatting patterns, names and common task phrases. They match tag words and phrases in the saved note title and the first 12,000 characters of the body, preserving the spelling in the workspace. Empty notes get no suggestions. A late answer won’t move the row under your pointer or override a typed filter or keyboard choice.

**Use local Kev** starts off. On an Apple Silicon Mac with [uv](https://docs.astral.sh/uv/) installed, run [`scripts/setup-kev.sh`](../scripts/setup-kev.sh) once from the repository. It installs [Kev 0.8B](https://github.com/jaredpalmer/kev/tree/kev-1.0) in `~/Library/Application Support/Obim/Kev`, downloads the model into the Hugging Face cache and verifies an offline start. Reopen Obim and turn on **Use local Kev**. The first launch may take several seconds. Settings shows the model’s readiness or the time it took to answer the last request.

Obim runs this installation privately on the Mac. It starts with the editor when enabled, opens no network port and exits when you turn it off or quit. If you have **no managed installation**, the same switch uses an [independently started Kev server](https://github.com/jaredpalmer/kev#run-it-locally) at `http://127.0.0.1:8009/v1/systemone`. Only enable that option with a server you trust.

- Clear actions such as lists, equations and explicit to-dos use the built-in rules immediately after the selection settles. Kev checks short, ambiguous passages for commitments, including ones phrased indirectly. Code blocks, YAML and protected inline syntax can suppress actions.
- Kev can add one related tag after literal matches. It sees up to 32 remaining candidates from the workspace. The excerpt includes the saved filename without its extension or folder, unless the first heading already repeats it. For long notes Obim uses the first 4,096 and last 1,024 bytes of the combined title and scanned body. This can include unsaved edits. YAML is excluded.
- When the model is warming up, busy or unavailable, the built-in rules and the complete tag list still work. No suggestion changes the note until you accept it.

See the [local comparison and reproduction steps](features/local-kev.md) for example results and limits.

### Autosave

**Autosave** starts on unless you previously saved an Off preference. Choose **Settings → Workspace → Autosave** to change it. An unreadable preference leaves saving manual. Each existing Markdown, plain-text or JSON file inside the current workspace saves two seconds after your last edit, or after ten seconds of continuous typing. The timer starts with an edit. Turning the setting off cancels pending saves.

Split views share a single save. A read-only pane can stay open while another pane saves edits to the same note automatically. An inactive tab can save without taking focus. A workspace switch or quit tries pending saves before asking about remaining drafts. **⌘S** still saves immediately. A file operation, text composition or attachment import can delay a save.

Untitled drafts, missing files, notes outside the workspace and PDF comments require your attention. Autosave never creates a missing note. If a save fails, the draft stays open. Check the footer for **Save failed**, **File unavailable** or **Save conflict** and use [Review or Save As](#external-changes).

### Switching workspaces

Click the workspace name above Files for up to six recent workspaces. Removing an entry leaves its files, tabs and drafts intact. Choose **Switch workspace…** or **⌥⌘O** for another folder. Each workspace restores its own tabs, splits, history and draft positions.

If notes have unsaved edits, choose **Keep Drafts and Switch** to store them locally or **Cancel** to stay. **⌘S** explicitly writes a note to disk. A failed checkpoint, a replaced recent folder or an edit arriving during a switch leaves the current workspace open.

**Open Folder…** (**⇧⌘O**) browses another folder with the current notes still open. With an untouched initial editor it can restore a saved session. If the folder already has a layout that would be replaced, **Switch Workspace** restores that layout and **Use Current Tabs** replaces it. **File → Recover Drafts** can open other saved drafts.

### Focus mode

Press **⇧⌘F**. Choose **View → Focus Layout** to enter either layout and remember the choice.

- Focus All Panes keeps tabs, splits and dividers visible.
- Focus Active Pane centers the current editor with room for a 640 px text column. Switching to another pane exits this layout.

Move to the Files, inspector or bottom edge for a temporary overlay. These panels leave the column widths unchanged. Use **Exit focus** in the bottom bar, **⇧⌘F** or two quick presses of Escape. Find, composition, selections and open dialogs handle Escape first. Relaunching always starts with the normal layout.

### Daily notes

Choose **File → Daily Notes → Open Today’s Note** or search Commands for `today`. The app uses your local day and a direct child named `YYYY-MM-DD.md`. The default location is the workspace root. Choose **Daily Notes Folder…** in the same menu to use an existing subfolder or return to the root. This preference belongs to the native workspace.

An empty day opens in a normal tab. The arrows beside the date visit neighboring days in that tab. Browsing, saving the workspace, and restarting leave the day unwritten. Click **Create daily note** or press Return in the empty view to create an empty Markdown file. If another app creates the file, the editor opens that version. If creation fails, the date stays open with a reason. Click the button again to retry. Creation and discovery keep the same history entry. The heading and ISO week stay outside the authored text.

Use **Undo** within eight seconds to remove a newly created daily note while it is still untouched. A change to the file, a replacement or a conflicting draft prevents removal. Browse dates and due tasks in **View → Calendar**. [Calendar settings](tasks.md#task-calendar) control optional Apple events and editing.

### Review past daily notes

Choose **File → Daily Notes → Review Daily Notes…** for the previous seven local dates, newest first, in your daily notes folder. Today and missing days are omitted. Type a phrase, or click the period to switch to 30 days or all past days. **Tab** opens the same choices. Use ↑, ↓ and Return. With the query empty, browse older days using the page arrows or **Page Down** and **Page Up**. Typing searches the whole period. **Escape** closes the choices first, then the search. Return on an entry visits the match or the start of the body. **⌥⌘←** goes Back.

### Extract a linked note

Select a passage in an editable workspace note. Right-click the selection, press **⇧F10** or open the Edit menu. Choose Extract selection to note…, give it a name and confirm. Escape keeps the selection and creates nothing. You can also search Commands for `extract`.

The new Markdown file sits beside its source so relative paths still work. It contains a link back followed by the exact selection. The original draft gets a link to the new file. Matching note names get a number, including names used by wiki links in other folders. Choose **Open** on the confirmation to start at the extracted text. Use **⌥Return** in Extract to create and open in one step. In the source tab, **⌘Z** restores the original passage and selection. The new note stays on disk, including after you close the original without saving.

Select one body passage up to 256 KiB. Keep complete links, images, local headings and their reference definitions together. Save newly attached images first. Extraction leaves YAML, code and unfinished links alone when a working replacement cannot be made. If publication succeeds but the original changes before replacement, check the named file. The original text is kept.

## Knap templates

Press **⌃⌘N**, choose a template and click the preview title to name your note. **Create note** opens it in a new tab. To keep part of a note as a quote, select the passage first, press **⌥⌘K** and choose **Reading notes**. Choose **Replace selection** or open the selected row’s **…** menu and choose **Use in new note**. **⌘Z** reverses an insertion in one step.

| Where you start | What to do |
| --- | --- |
| An editable Markdown note | **Edit → Insert Template** or **⌥⌘K** inserts at the caret or replaces one selection. |
| A workspace | **File → New Note from Template** or **⌃⌘N** opens the picker. Tab moves between search and the name field. Leave the name empty to use the template’s name. The new tab uses the usual Files destination. An occupied filename gets a number. |
| A passage in a workspace PDF | **⌃⌘N** or **New reading note…** in Commands starts with a [quoted passage and checked source](#write-from-a-passage). Review the name and companion folder before creating the file. |
| An empty day | **From template…** or **⇧Return** previews the selected date. Return creates the note in your daily folder. Escape leaves it unwritten. If another app creates the file first, Obim opens it unchanged. |
| A note with checkboxes | **Task review** summarizes open and completed items from the draft. It produces a snapshot without duplicating live checkboxes. |
| A JSON document or selected JSON array | **JSON list** converts an array to Markdown. A custom template can iterate through records with `{% for item in data %}`. |

Search for `knap` in **⇧⌘P** to find both commands. Change the bindings in Settings. Your existing shortcuts take precedence over template defaults. Search by template name, description or folder. Choose **Show more** to see all matches. In a narrow window click the template name above the preview to open the list. Return there selects a template and returns to the preview.

Use **⌘F** to search, ↑ and ↓ to browse, and Page Up and Page Down to scroll the preview. From the preview press Return to apply or Escape to cancel. The preview never loads linked files. Obim shortens the preview after 160 lines, 12 KB or a line longer than 2 KB. Applying it uses the complete Markdown. Later edits to the template leave earlier notes alone.

### Inspect a template

Choose **Rendered** for the formatted note or **Raw JSON** for the values Knap receives. The JSON includes the current selection and document properties. A selected JSON value or the contents of a JSON document appear under `data`. **Copy JSON** copies the entire input, even when the preview is shortened. Press **⌥1** for the rendered note, **⌥2** for JSON or **⌥3** to return to the template while editing.

With a PDF passage, Raw JSON contains the literal `selection`, the workspace-relative `file.path`, `file.name` and `file.folder`. `pdf.page` is the one-based page number. Use `{{ pdf.quote }}`, a blank line and `{{ pdf.reference }}` to include the escaped Markdown blockquote and the source. The **Reading notes** template includes both values by default. A custom template controls which fields to include. Check the preview before creating it. Text such as `1.00` stays text. No author, date, DOI or bibliography is inferred from a PDF. The ordinary template date is the note date.

### Make a template

Choose **New template** to start with a title. Use **Edit template** or **⌥Return** to change the selected template in place. **Insert variable** adds a Knap expression at the cursor. Return starts a new line. The note updates beside the editor. Expand the editor to use one pane at a time. Narrow windows automatically show **Template**, **Rendered** and **Raw JSON** in tabs.

- **Save a copy** creates an editable workspace template from a built-in starter. Choose **Duplicate template** in a workspace template’s **…** menu to keep the original.
- **Save changes** checks the original file before updating it. **Update draft** applies one undoable change when the template is already open in another tab. The normal save settings for that tab still apply.
- Press **⌘S** to save. Escape leaves the editor. If there are unsaved changes, choose **Keep editing** or **Discard changes** in the footer.
- Choose **Change icon** in the **…** menu to override a template’s icon on this Mac. Choose **Default** to restore it.

New templates are saved as `.knap.md` files at the workspace root. Obim also finds templates in folders visible to Quick Open. Without a workspace you can edit a starter for one insertion. Use **⌘Return** to confirm the action shown in the editor. **⌘S** only saves workspace templates. Opening a template from Files starts in Markdown source mode. Use **Preview template** in the status bar or **⌃⌘N** to try unsaved edits. A template with a `type: task` header stays off the Task Board. A regular Markdown note created from it joins the board like any other task note.

For example, save this as `Reading log.knap.md` and run it from a book note with an `author` property.

```markdown
## {{ date | date:"MMMM D, YYYY" }}
{% if properties.author %}From {{ properties.author }}{% endif %}
{% if selection %}{{ selection | blockquote }}{% endif %}
```

| Variable | Value at the time the picker opens |
| --- | --- |
| `date`, `weekday`, `time` | Local YYYY-MM-DD, English weekday and 24-hour HH:mm. Creating a missing daily note uses its calendar date. |
| `title`, `new_note` | Current filename stem on insert, requested title on creation, or the daily date. `new_note` is true for both creation flows. |
| `file.name`, `file.path`, `file.folder` | Source note name with extension, workspace-relative path and parent. No absolute host path is supplied. |
| `selection`, `properties` | Selected source text and supported typed frontmatter fields in the current draft. |
| `tasks`, `tasks_truncated` | Up to 100 checklist items or 64 KiB of task text. Each has `text` and `completed`. Check the flag for an incomplete or unavailable Markdown index. |
| `data` | Parsed JSON selection or, with no selection, the current JSON document. Missing or invalid JSON gives null. |

Templates, selections and JSON inputs each have a 256 KiB limit. Oversized selections disable insertion. Oversized inputs are omitted when creating a note. Preview reports Knap diagnostics and blocks empty or invalid output. If the note or selection changes, reopen the picker to use the new draft.

### Rendering and verification

[The native adapter](../src/standalone/knap.rs) runs [Knap 0.6.0](https://knap.md/api) in a separate, time-limited JavaScriptCore process. The renderer receives only template text and JSON data. It has no host callbacks, DOM, clipboard, filesystem or network API. The host enables the standard filters with regex disabled. The renderer limits output to 524,288 UTF-16 code units, nesting to 48 levels, operations to 50,000 and elapsed time to two seconds. Neither Node.js nor package installation is needed to use templates.

[The picker](../src/standalone/chrome/commands/templates.rs) reuses the workspace catalog, reads only the selected source and ignores superseded work. It checks the workspace, editor, document, revision and selection again before applying a result. Insertion uses the editor’s normal paste history and line endings. New files are staged and published exclusively. Daily notes created with content never receive the blank-note deletion shortcut.

To update the pinned renderer, review both upstream releases, change the integrity values in [the vendor script](../scripts/vendor-knap.py), then run it with the Knap and Day.js npm archives. Commit the generated gzip and both license texts. Run the coordinator’s `test template` filter for the renderer and workflow tests. Use `ui explorer` to check the file browser and `ui inspector` to exercise the picker, real renderer and daily-note buttons.

## Working with files

**⌘P** or Files opens a resource in a workspace tab. The [file associations](../crates/obim-core/src/file_type/extensions.rs) match the installed desktop editor. A file can be editable even when it does not participate in Markdown search. Images and external files have read-only tabs. Files outside supported formats can be revealed in Finder or handed to their default application.

- Open an image to fit, zoom, pan or view it full screen. Right-click or press **⇧F10** for image actions, including Show in Finder and Open in default app. Escape dismisses the menu before the expanded viewer. Copy uses the displayed bitmap. Save a copy preserves the original encoded bytes and refuses to replace an existing file.
- The JSON toolbar and tree show validation, line navigation, collapsible objects, arrays, **Format** and **Minify**. Both commands change whitespace only and are undoable. The result is discarded if the document changes while it is being prepared. JSON-based extensions such as GeoJSON and JSON-LD share this editor. JSONC and JSON5 use plain text.
- A text file over 10 MiB opens as a read-only preview of the first 2 MiB. The preview cannot become a draft or overwrite the full source. Quick Open can still find the path and leading Markdown field names.
- **Export as PDF** offers A4 or Letter, orientation, columns, spacing, margins, theme, scale and an optional title. The first-page preview uses the export renderer. Text and table cells remain selectable. Supported local images, staged images and formulas render from the draft. Remote images use their text alternatives. Choose a destination to save, then use **Open** on the temporary confirmation.

## Workspace tabs

Each pane has a toolbar above its note. A blue underline marks the focused pane when two or more are visible. Click anywhere in a note to focus it and place the caret in the same click. The inspector follows that note. Press **⌘T** to open a blank tab after the active note. Each view keeps its scroll position, selections, Undo and Redo history, source mode and read-only setting. An amber dot marks unsaved work, including PDF comments. An outline marks a conflict. An error indicator flags a failed save or unavailable file. Hover over any tab for its path and status. **⌘S** saves the active note.

| Action | How to do it |
| --- | --- |
| Open a separate tab | Drop a file on the tab strip or use middle-click. In Files, Option-click, **⌥Return** and **Open in new tab** also open a fresh view. In Quick Open use **⌘Return** or **⌃Return**. Option-click or **⌥Return** in Quick Open prefers an existing view and opens a new tab for an unopened file. |
| Back and Forward | Use the arrows below the tabs, **⌥⌘←** and **⌥⌘→**, or the View menu. |
| Location and file actions | Click a parent to reveal it in Files. Click the title of a workspace Markdown note or press **F2** to rename. Press Return to commit or Escape to cancel. Right-click a note tab or open its options menu. The Copy submenu offers the file, its absolute path and its workspace-relative path. File actions and **Export as PDF** use the targeted file or draft, even when another document or Task Board has focus. PDF file options include opening the file in the default app. |
| Switch notes | Press a tab to activate it, use **⌃Tab** and **⌃⇧Tab**, or select from All tabs. When two files share a title, the tabs and the menu show their folders. Opening a note already in another tab selects its live draft. Each pane lists its own tabs. The compact strip lists all panes. |
| Reorder | Drag the title between tabs. Hold at the end of a long row to scroll. A completed reorder selects the dragged tab. Escape or switching windows cancels the drag and restores focus. |
| Split the editor | Start with two tabs. Drag one below the toolbar to the left or right edge of the editor. Release when the edge shows an outline. A gap at a divider also accepts a new pane. A blocked split leaves the layout unchanged. To use the menu, select a tab, click the pane’s chevron and choose **Split left** or **Split right**. |
| View one note twice | Press **⌘\\** or choose **File → Open in New Pane**. You can also choose **Open in new pane** from the pane’s chevron menu or right-click a note in Files, Bookmarks or Recent. Hold Option and drag a tab to a side, divider or another pane. Dragging an open note from Files to an editor edge also keeps the original view. |
| Move a tab | To move the selected tab to a neighboring pane, use the pane’s chevron menu. Drop a dragged tab at the insertion line to choose a position. Drop onto the editor or over the header controls to append, even in the current pane. Moving the last tab out removes the empty pane. Dragging a lone tab to a divider moves its whole pane across that divider. Two views can share one pane. Each PDF view keeps its own draft comment. |
| Resize | Drag a vertical divider, double-click to balance the two adjacent panes or press Escape to cancel a resize. If there is too little room to split, widen the window or hide a sidebar. |
| Close | Click **×**, press and release the middle button on the same tab, or press **⌘W**. After a pointer close, the remaining tabs keep their width until you move away or the layout changes. Right-click a tab and choose Close tab to close just that tab. Closing the last note leaves a blank editor. The board has its own icon tab after you visit it. |
| Reopen a closed tab | Choose **Reopen closed tab** from the pane’s chevron menu or press **⇧⌘T** or **⌥⇧⌘T**. The window remembers up to 20 closed entries, including Task Board. Switching away from the board keeps it open. A reopened file returns to its original pane when available, otherwise to the active pane. An unsuccessful read leaves the entry available for retry. A reopened file replaces the automatic blank tab only if untouched. If a sibling is open, the new tab uses its live draft. Otherwise Obim reads the saved file or restores an empty calendar day. The tab remembers selection, scroll position, view mode and navigation history. Discarded edits and Undo history stay out of this list. Use **⌃⇧⌘T** to insert a Markdown table. |

Two panes can show different parts of the same note. An edit above the other pane’s viewport moves its selections and top line with the text. Undo and Redo apply to edits made in the current view. Save, Save As, file moves and the unsaved indicator apply to the whole note. Closing one view leaves the others open. Moving a tab into a pane already showing that note keeps the dragged view.

An ordinary click in Files or Return in Quick Open selects an existing view, preferring the active pane. Otherwise it replaces the active tab, except when opening a [PDF beside a draft](#reading-pdfs). New file tabs go at the end of their pane. A blank untitled tab opens beside the current tab. In All panes focus mode, the All tabs menu stays available. **Open in new tab** creates a separate view of the live document, even in the same pane. Back or Forward can also return to a note now open in a neighboring tab. The two tabs then share the same live document. Save As refuses a path used by another document.

Replacing or closing the last view of a modified note offers Save, Cancel and Discard. Closing several tabs asks once per affected document. Cancelling leaves the tabs open, even those marked for discard earlier in that operation. Completed saves still stand.

Two panes keep independent headers in 129 logical pixels of editor space. Three need 194. At the smallest widths the active tab shows its icon and Close button. Use All tabs for hidden navigation, inspector and Task Board actions. Repeated titles show the relative path on a second line in that menu. Moving the only tab in a pane can reuse that pane’s space. Below 64 logical pixels per pane plus dividers, the window temporarily combines the tab rows and shows the focused editor. Widen it to see the same panes again. The Task Board fills the available page. Returning to a note restores the layout and note inspector.

### Back and Forward

Open a few notes in the same tab, then press **⌥⌘←** to go back. **⌥⌘→** goes forward. Hover over the arrows to see the next filename. Each pane controls its selected tab. Clicking an arrow in another pane focuses that pane. **⌘[** and **⌘]** still change indentation.

- Each successful visit remembers the note path, reading position, selections and mode. If you were editing YAML, Back, a new split and session restore keep the header visible at your selection. A different in-place open after going back starts a new branch. Switching tabs, splitting, opening a new tab or cancelling a prompt leaves earlier visits intact. A moved tab takes its history with it.
- Leaving the last view of unsaved text asks for a decision. A failed read keeps the current note and the pending visit. If you type or open another file in that tab before a read finishes, your newer action wins. Switching to another tab lets the first one finish in the background.
- Returning to an open note uses its current edits and the visiting tab’s position. A closed file is read from disk. Files moves update remembered paths, and trashing an item removes those visits.
- The [history](../src/standalone/tabs/session/history.rs) stores up to 100 visits in each direction per tab. Session restore checks the paths again and skips unsafe or missing destinations. If the layout exceeds 2 MiB, the writer drops older visits from the saved copy first. Editing Undo and Redo remain local to each live view.

### Restoring a workspace

Quit with **⌘Q** and reopen the app. A normal launch restores the last available folder. Passing a folder opens its saved layout. If you have no folder open, the default launch can also resume files opened directly in the app. A file argument, `--demo` or `--empty` starts a separate session. Use [Open Folder or Switch Workspace](#switching-workspaces) to choose which layout to keep. Editing or opening a note during startup takes priority over a pending restore.

The [native session](../src/standalone/tabs/session.rs) remembers tab order, Back and Forward history, pane widths, the selected note in each pane, the focused pane, board visibility, view mode, read-only state, selections and the top visible source line. A new window reads the current files from disk. If a passage moved while the app was closed, the reader uses [short fingerprints](../src/standalone/tabs/session/anchors.rs) of saved text around the caret and viewport to find it again. Without a match, it clamps the old positions to valid boundaries in the current text.

The app updates a versioned preferences file under `~/Library/Application Support/Obim Editor/Explorer/` after workspace changes, on folder switches and on exit. Folder records use relative paths. For notes outside the folder, the app checks the original parent directory’s identity before reopening. The reader accepts up to 512 views and reads up to 128 MiB of Markdown and text files from disk. It skips missing, unmarked duplicate, hidden, invalid and symlinked paths. It restores up to 64 selections per view, keeping only the primary selection above that limit. Passage matching covers files up to 2 MiB and up to eight ranges, falling back to the primary range above eight. It uses the file length change and nearby lines at the old column. The Electron session stays separate.

### Draft recovery

When quitting with unsaved edits, choose **Keep Draft** to write the latest changes to local recovery storage. Decide once per document, even with multiple views. **Save** writes the note, **Discard** drops the edits and **Cancel** keeps the window open. Wait for any file import or text composition to finish before choosing Keep Draft. If the checkpoint fails, the document stays open.

A normal restart reopens recovered drafts in place, including untitled notes and their referenced staged attachments. **File → Recover Drafts** finds remaining drafts across workspaces, including direct file and demo launches. If the note is already open, its recovered copy gets a separate tab and needs Save As. Undo history and recently closed tabs last only for the current window.

- **Recovered draft** means the saved file still matches the original version or the draft never had a file. Save from either pane. Untitled notes ask for a location.
- **File changed on disk** means the file changed since editing began. Choose **Save As…** to give your draft another name or [review both versions](#external-changes). A missing or redirected file returns as a separate copy.
- The [background writer](../src/standalone/tabs/session/persist.rs) samples changes after 350 ms and groups further changes while busy. An abrupt stop can lose edits since the last completed write. Recovery writes stay separate from the note and its attachments. [Autosave](#autosave) writes the working note only when enabled.
- The [recovery folder](../src/standalone/tabs/session/journal.rs) is `~/Library/Application Support/Obim Editor/Explorer/Recovery/`. Each modified document has one checksummed file containing the original text, draft text and referenced pending imports. These files are private to the local account and unencrypted. Saving or discarding retires the copy. Workspace preferences only hold an identifier for the draft.
- The saved text, draft text and attachment batch each have a 128 MiB limit. A recovery pass reads up to two maximum-size records’ worth of data in total. Unreadable records remain on disk. Save large drafts explicitly.

### External changes

If another program saves a note, the [file monitor](../src/standalone/external.rs) refreshes every open view, including hidden tabs. You can also press **⌘R**. Switching back to the app checks all open notes. Files outside the chosen folder are checked every two seconds.

- A clean note follows disk. If you edited different lines, Obim [merges them](../crates/obim-workspace/src/external.rs) and leaves the merged draft available to save with **⌘S** or Autosave. Selections, scroll positions and local Undo follow the text. An outside change does not add an Undo step. A Save that beats the notification checks the file and retries a safe merge once.
- When the same lines change, Obim keeps your draft and shows **File changed on disk**. Ambiguous insertions, large changes and merges that could break task metadata may also need review.
- If the original is missing, redirected or unreadable, your last text stays open. Use **Retry** after restoring the file or **Save As…** to save elsewhere. Saving never silently recreates a missing original. After a successful Save As, linked views follow the new filename.
- Matching Markdown still needs Save when a referenced imported attachment has yet to reach disk.

Click **Review** or press **⌘S** on a conflict. The comparison shows the two versions as selectable text. Both sides scroll independently. The headers identify invisible differences such as line endings, tabs and spaces. Narrow windows stack the panes. Use the arrows in the header or press **←** and **→** with the dialog focused to step through changes. Tab and Shift-Tab cycle between the text and decisions. Select or copy text and use **⌘F** in either pane.

| Decision | Result |
| --- | --- |
| Decide later or Escape | Keep both versions and return to your draft. |
| Save a copy | Save your edits next to the original as **Name — conflict copy.md**. A number avoids collisions. The original views follow their saved passages in the reviewed file, and the copy opens in another tab at your position. |
| Use disk version | Confirm to discard your edits in every view of the note. This clears their edit history. |
| Keep my edits | Confirm to replace the reviewed file with your edits. Your local edit history remains available. |

The editor checks that neither the draft nor the reviewed disk version has changed before applying your choice. If another change arrives, compare the latest text first.

## Import a paper

Open **Commands** with **⇧⌘P** and choose **Import article**. Select local PDFs for an offline copy, or enter a DOI, arXiv identifier or supported resolver URL. Only use the download option for public identifiers you want to send to the provider. Obim sends no note, selection or PDF contents to find a paper. A download checks public HTTPS responses. Provider links can be missing or inaccessible. Choose **Open article page** when offered, or import your own copy.

Keep `v2` in `arXiv:2501.12345v2` to request that revision. Removing it asks for the latest. A failed pinned request offers that version’s abstract page. Cancel download or Escape stops a pending request and keeps the query. A second Escape returns to the previous search.

Files go into the workspace root. Obim compares the proposed filename and its numbered copies byte for byte. Obim reuses one exact match. If several copies match, choose the one you want in Files. They can have different companion notes. A different revision or a copy with annotations gets its own filename. Renamed or moved files outside this set can still be imported again. Choose **Open PDF** on a single-file notification. With the keyboard, press **⇧⌘P** and choose **Open imported PDF** while that notification is available. The command shows the filename. A batch retry can reuse the files that already succeeded.

If the PDF changes before it opens, Obim warns you. Check the version in Files. If a reader tab offers **Retry**, choose it only if you want to open the current version.

**If you use Zotero**, [export a copy with embedded annotations](https://www.zotero.org/support/kb/annotations_in_database) using **File → Export PDF…** in the library or **Save As…** in the reader. Choose that file in **Import article**. A direct copy of the original attachment leaves Zotero’s database annotations behind. Keep using [Quick Copy](https://www.zotero.org/support/creating_bibliographies) for the formatted citation. Paste it alongside the passage link for readers who also need publication details.

## Reading PDFs

Click a PDF in Files, Bookmarks, Recent, or Quick Open. **⌘O** and `obim-editor path.pdf` also work. Choose **Notes** on a grouped row to browse its companion folder. With Files focused, Space toggles the group and Return opens the PDF. Middle-click or hold Option while opening to keep the current tab.

A PDF tab has its own annotation controls. Markdown commands and ⌘S cannot change the PDF. Obim focuses a matching open file first. Otherwise a normal open replaces a clean tab and puts it in Back history. Opening a PDF from an unsaved draft keeps the draft open. Drag a tab to the side or use **Open in New Pane** to read and write side by side. Each reader remembers its page, scroll anchor, zoom, spread and open panel across restarts and when you reopen a closed tab. You can leave Outline open in one pane and Highlights in another. In a narrow pane, Outline overlays the page and closes when you choose a heading. Highlights stays above the page so both the list and the selected passage remain visible.

| Action | How |
| --- | --- |
| Move through the document | Scroll, press Space or ⇧Space, use ↑ or ↓, or drag the scrollbar. Hold Option or the middle mouse button and drag to pan. Page Up, Page Down, ← and → step by page. Home and End go to the ends. |
| Jump | Click the page number or run **Go to page** from Commands. Type a number and press Return. Use the outline or an internal link. Web links open only on a click. |
| Zoom | Pinch or hold ⌘ or Control while scrolling. Use ⌘+ and ⌘−, ⌘0 for fit width and ⌘1 for actual size. The focused page also accepts +, =, − and 0 without Command. The view menu also offers fit page and odd or even spreads. Workspace zoom scales the reader surface with the workspace chrome; the PDF toolbar stays fixed at 42 px and PDF content zoom stays independent. Page, Find and comment fields keep focus and drafts through PDF zoom shortcuts and workspace zoom changes. |
| Find text | Press **⌘F** in the PDF. Press it again to close Find. Find searches embedded text in page order. It handles case, spacing, accents, ligatures, dash variants and words split by a hyphen at a line break. A literal match is still included. An empty query keeps the bar compact. Use Return or ⌘G for the next match, Shift for the previous one and Escape to dismiss. The count stops at 2,000. Quick Open searches PDF filenames, while PDF Find searches inside a document. |
| Copy | Select text by dragging, double-click a word or triple-click a line. ⌘A selects the current page. Press ⌘C to copy when the PDF permits copying. |
| Link from a note | Right-click a page in the workspace and choose Copy page reference. Paste the result, for example `[[Night sky.pdf#page=2\|Night sky, p. 2]]`. Names with wiki delimiters or a literal # use escaped Markdown. A passage link reveals its text or highlight in blue. |

Press **⇧⌘P** and type `pdf` to see reader commands in the active tab. Keyboard shortcuts are available through **⇧⌘/**. Commands include **Copy page reference**, **Toggle PDF outline** when available and all view settings. A remapped workspace shortcut takes precedence over local zoom. The Find shortcut follows your current settings.

Rendered references show a small PDF icon. Click the icon or the label to follow it. Move the caret into the reference to edit the source. Search, copy and Undo use the original Markdown. A literal `%20` in a wiki filename stays distinct from a space. Markdown destinations decode escapes once. In a workspace, `Paper.pdf#page=2` means the PDF at the root. Use `./Paper.pdf#page=2` for a sibling or `../Paper.pdf#page=2` for the parent folder. A missing root PDF never opens an unrelated sibling. Clicks, citation previews and file moves use the same path rules.

### Write from a passage

![Reading a PDF alongside a linked note](images/reading.png)

1. Drag over a passage on one page of a workspace PDF, or click a saved highlight. Check that the selected words are the ones you intend to use.
2. Press **⌃⌘N** or choose **New reading note…** in Commands (**⇧⌘P**). Check the preview, edit the title and press Return to create a Markdown note in `Report.pdf.notes` beside `Report.pdf`. Escape closes the preview and restores the selection without creating a file. Press Escape again to clear the selection. The PDF and clipboard stay unchanged.
3. Replace the prompts under **My take** and **Limitations** with your interpretation and what the evidence cannot establish. To compare sources, put the claim in one draft. Use **⇧⌘C** or **Copy quote with reference** in Commands in each reader, then paste into the draft. Each paste is one undoable edit. This also works [side by side](images/reading.png). Plain **⌘C** still copies just the text.
4. Open either citation to check the selected occurrence. The label includes the folder and page so identically named papers stay distinct. Use **⌥⌘←** to go back in the same tab. If the source opened in another tab or pane, select the draft tab to pick up at the same caret.
5. **Highlights** lists citing notes, including live untitled drafts. Click a note to select the citation. Use Files to rename or move the PDF with its companion. Automatic source labels follow the move. Edited labels are preserved.

A quote adds `obim-quote` to the usual page and selection link. Before jumping or painting a mark Obim checks the PDF edition, page text and range locally. Ordinary Obim highlight and comment saves keep the link usable. If a replacement or rewrite prevents verification, the reader stays in place. Use **Find in PDF** to look for the quoted words, compare the edition, then deliberately recapture or restore the original. The quotation in Markdown remains editable. The check covers the source location. It cannot verify later changes to your prose. A fresh **Copy reference** link and earlier page, selection and annotation links use ordinary locators without an edition check. If you follow a checked quotation and copy that reference again, its check travels with it.

An untitled draft belongs to the workspace where you began writing. Its PDF links and backlinks stay there even if you carry the tab into another workspace. Save the draft to assign a file path. On a shared range, **Multiple highlights** means the note cites words covered by several marks. Open the quotation to see those words. Choose a specific mark to inspect its comment.

A quote needs permission to copy, a continuous range and matching text layers. Password-protected PDFs have no passage mapping. Use a page reference for those files. If the selection crosses a column or includes unmapped text, try a shorter range. A scan without text can still be cited by page. Check line-end hyphens against the rendered page. Use your reference manager for bibliographic citations and add them separately from the local passage link.

### Passages and highlights

1. Drag over text on one page. Click **Copy reference** to paste a link into a workspace note. This only copies a link. **⌘C** still copies the selected text and works across pages. Open the link to reveal the selected words or a specific embedded highlight. If an ordinary selection or highlight target has disappeared, use Retry or Stay on the linked page.
2. Select text or click the linked range. Choose yellow, green, blue, purple or red to save a highlight immediately. Click a saved highlight to change it. The arrows below the swatches cycle through overlapping marks.
3. Click the pencil to add or edit a comment. While the field is open, color changes wait for **Save** or **⌘Return**. Clear the field and save to remove the comment. **Cancel** or Escape discards the pending changes. A comment draft follows a PDF renamed or moved through Files. Closing its view, quitting or switching workspaces asks before discarding it. Cancel the prompt to keep editing. Save or cancel the comment before replacing its tab or moving the PDF to Trash. PDF comments are separate from recoverable Markdown drafts.
4. Drag either blue handle to change the passage. Release to save. With the highlight selected, **⌥←** and **⌥→** move its end one glyph. Add Shift to move its start. The handles require a single continuous text range.
5. Choose **Highlights** in the toolbar or **Toggle highlights** in Commands. The list includes stored highlights and passages cited from Markdown. Select a row to return to a mark or use its copy icon. Highlights stays open when you choose a mark, a quotation or a citing note. Close it with the × button or toggle **Highlights** again. Click a citing note to go back to the link. In narrow panes, a scrollable list above the page keeps the text and annotation controls in view. Amber ranges come from notes and stay visible with the panel closed. Removing a citation leaves stored PDF highlights alone. In split view, hover over a reference to outline its passage on the visible page without moving either pane.

If you rename the PDF in Files while another tab is active, following an updated link keeps the unfinished comment with its reader. After an interruption, each reader reopens its last checkpointed comment with its pending color. **Recovered comment** lets you continue editing and explicitly save to the original PDF. If the PDF changed or the passage can’t be verified, copy the text before closing the field. If the PDF is missing or unsafe to open, the text returns as an untitled copy. **File → Recover Drafts** can open otherwise unclaimed comments as untitled text.

The [local recovery journal](../src/standalone/tabs/session/journal.rs) stores these drafts in private, unencrypted files on this Mac. The workspace session holds only a draft ID. Unsaved text stays out of the PDF and workspace files. Edits since the last completed checkpoint can be lost. Saving, cancelling the field or confirming a discard retires the recovery copy.

A selection link like `[[Paper.pdf#page=2&selection=0,0,1,5|Paper, p. 2]]` uses PDF.js text item indexes and UTF-16 offsets. An annotation link like `[[Paper.pdf#page=2&annotation=13R|Paper, p. 2]]` uses the PDF object's identifier. When an imported highlight has no such ID, Copy tries its text range, then its page. Editing that mark gives it a portable ID. A locked highlight still permits reference copying.

Matching citation geometry is measured for every cited page on the serial PDF worker, including pages outside the viewport, so the Highlights list and amber overlays stay grouped as you scroll. Offscreen embedded marks are read by the worker without filling the visible page cache. Only cited pages trigger background work; changing a draft or replacing the PDF discards results from an older request.

Edits append a PDF revision and replace the file after checking the original version and bytes. Other open views adopt the change while keeping their own positions. These revisions can retain prior comment text. Clearing a comment does not redact its history. If the version changes under an open comment, copy the draft before closing the field and reopening the highlight.

### Companion notes

From an open PDF, use **… → Add note**. A new numbered Markdown note opens in a neighboring tab with its title selected for renaming. Press Escape to keep the generated name. Keep notes under `name.pdf.notes` beside `name.pdf`. Hover a companion tab for the parent preview. Click the card to return to an existing reader or open an adjacent one. From the keyboard, focus tabs with **F7**, press **↓** and then **Return**. Escape dismisses the card. Renames and moves follow the PDF and companion group.

When the PDF changes, the reader prepares the new page in the background. A failed replacement leaves the last readable version on screen with Retry. A successful replacement updates the open views and searches the new text again. Search strings, selected text, rendered images and PDF bytes stay out of workspace state.

### Reader limits

The [reader](../src/standalone/pdf/reader.rs) admits regular local PDFs up to 256 MiB and 20,000 pages. For a protected file, enter its password in the masked reader prompt. PDFKit checks it against the current file. The reader does not store passwords in the workspace or session. A parked or evicted protected reader can ask again. Protected files support navigation and permitted search and selection. Annotation editing, extracted highlight lists and PDF.js passage geometry are unavailable for those files. Scans without embedded text have no OCR. Edits require a writable file with a single hard link. Signed, encrypted and damaged PDFs can be refused even when pages render. Text and highlight edits are confined to one page per action. There is no annotation Undo, freehand drawing or standalone sticky note tool. The [worker](../src/standalone/pdf/worker.rs) serializes PDFKit calls and retains up to four documents within a 256 MiB combined source and retained PDF.js snapshot budget. When over budget it releases idle text sessions before evicting older books; a single large active document can temporarily exceed the budget by its snapshot. Page bitmaps use a 32-image, 112 MiB cache target, with visible pages taking priority. Individual renders are limited to about six million pixels and 4,096 pixels on either side. Native parser memory and GPU textures are separate. A parked tab releases its native document when no other reader or preview needs it.

The [shared PDF reader](features/shared-pdf.md) handles layout, search ranges, passages, citations and highlight revisions. The [Mac backend](../src/standalone/pdf/engine.rs) renders with PDFKit and runs [PDF.js text extraction](../src/standalone/pdf/text/bridge.rs) on demand. Each book reuses one JavaScriptCore session and recycles its parsed PDF.js document after 64 distinct page requests. The [text cache](../crates/obim-pdf/src/document.rs) holds up to 16 pages or 100,000 glyphs and skips oversized pages. Very large text layers, missing mappings, ambiguous IDs and malformed ranges can fall back to a page. Parsed PDF.js state, JavaScriptCore overhead and the text cache are not covered by a hard memory cap. While the PDF is visible, [citation scanning](../crates/obim-search/src/citations.rs) checks Markdown files up to 10 MiB. The estimated citation index budget is 64 MiB. Each reader keeps up to 32 MiB of [selection geometry](../crates/obim-pdf/src/citations.rs) and paints up to 4,000 quadrilaterals per page. When geometry reaches its limit, the panel still lists the links. Open note text takes priority over saved text. Selection geometry is measured off the UI thread for cited pages. Scrolling reuses quotes and discards stale results. With an unchanged folder index, editing a draft reuses the other notes’ matches.

<a id="note-details"></a>

## Note properties

The filename or daily heading, disclosure and note text scroll together. Press **F2** while editing the body of a saved workspace note to bring its title back into view for renaming. Escape cancels a rename. Narrow columns show values under their field names and hide the tag preview when there is too little space.

In Markdown preview, each tag appears in a separate pill below the filename. Click the tags to open **Properties**. A count shows how many more tags are available when space is limited. The summary also shows the status when present. With the Properties widget open, the summary leaves those values in the sidebar. Click the summary to expand or collapse it without changing your selection. **Add properties** focuses the first field name. You can also type `---` on an empty first line to create an empty header or press **↑** from the first visual line to enter Properties.

- Click a name to rename it or a value to edit it in place. Click or right-click the icon beside a name for the field menu. Three horizontal lines indicate text. Choose **Field type** or press **→** to see the type choices. Use **←** or **Escape** to return to the menu. **Delete field** removes the property. With a row selected, use **F2** to rename and **⇧F10** for the menu. Changes that would lose information ask before resetting the value. The `type` key stays in YAML.
- For a saved workspace note, choose **Find notes** in the field menu or click the magnifier beside an inspector property. **⌥Return** in the field menu or on a selected header or inspector row does the same. Quick Open searches the current workspace using the accepted value, including unsaved edits. A single value is selected automatically. For a list with several different items, choose one from the filter or keep **Any value** to match just the key.
- Click the filter or press **Tab**, then use ↑, ↓ and Return. The field name is exact. Text values match across case and Unicode normalization. A checkbox, a number, a date and quoted text keep their distinct types. With an empty query, use the page arrows or **Page Up** and **Page Down** to browse the whole set. Type to narrow by filename or phrase across all pages. Choose a result to see its matching passage or YAML field. Click the filter’s × or press Backspace in an empty query to search all files. **Escape** returns to the property.
- To add a field, choose a suggested name or type a name and press Return or Tab. The value editor opens immediately. To choose a type before or after entering a name, click the icon beside the name or press **⌥↓** in the name field. Dates open the calendar, priorities open the list, and checkboxes start unchecked. Click the name or press Shift-Tab to revise it. The draft keeps your value when the type stays the same.
- Use ↑ and ↓ to select suggestions and Return to accept. Return uses your own text when no suggestion is selected. Escape dismisses suggestions before cancelling the input. Press Return to save a value, including an empty field or a default. Leaving a new field saves a changed first value and discards an untouched default. One Undo removes the field and its first value together.
- Click **+** and press Return to add a list item. Commas and brackets inside an item are literal. Click a tag to edit it. Its × removes just that occurrence. Use ← at the start of the Add input to select a tag. Move between tags with ← and →. Delete removes a selected tag and restores the unsent text. In an empty Add input, Backspace removes the last item.
- Toggle checkboxes with Space or a click. In a number field, ↑ and ↓ adjust the draft by one. In the priority picker, choose high, medium or low. Escape closes the list and Space reopens it.
- Edit dates as `YYYY-MM-DD` or click the numbered calendar beside the value to open the date picker. Click again to close it. While editing, **⌥↓** also opens it. Arrow keys move by day or week, Page Up and Page Down by month. Click a day to set a date.
- For a timestamp, choose a day and press Tab to edit the clock. Return or **Apply** saves the day and time together, including midnight. Fractional seconds and the original UTC offset are preserved. Escape dismisses the picker without applying its changes.
- When validation fails, correct the highlighted field or press Escape to cancel. The active input handles clipboard commands and Undo. After adding an item, ⌘Z in the fresh empty input undoes that addition. Each accepted change updates all panes showing that note. Undo belongs to the pane that applied it. Save the note to write changes to disk.

The fields line up with the note as you resize the pane. In narrow panes, hover over the Properties and YAML icons to see their labels. If you leave Properties expanded on a saved note, it opens again when you return through Back or Forward, reopen the tab or restart the app. The note must still have a supported header with a field besides `type`.

Switch tabs or panes and return to resume an unfinished field. Each view retains its own draft in memory. An intervening document change blocks stale edits. If Quick Open or the inspector reveals a matching YAML field, choose **Done** to return to the unfinished form. Closing or replacing the view, switching workspaces or quitting discards its unfinished input. The folder index suggests field names and values, with open notes taking precedence over saved copies. Saved board projects appear in task project suggestions as soon as the folder opens. Suggestions can be incomplete while indexing or after the 8 MiB property budget is reached.

Expand Properties and choose **Edit YAML** to edit the header directly. **Done** keeps a selection in the body or restores your previous selection, mapped through the edits. **⌃⌘/** shows the whole Markdown source. Invalid YAML, duplicate keys, anchors, explicit tags, multiline values and nested objects stay visible as source. Structured editing is limited to headers up to 256 KiB and notes within the preview size limits.

## File explorer

Choose **File → Open Folder…** (⇧⌘O) or click Open Folder…. Click the folder name to open the [workspace menu](#switching-workspaces). A directory argument or `--folder <directory>` opens that folder. File paths, `--demo` and `--empty` start with the sidebar hidden.

- Toggle the sidebar with **⌥⌘E** or the top rail button. The folders button or **⌃⌘E** focuses Files. Escape returns to the editor. Drag the inner edge to resize from 220 to 520 px, drag farther toward the rail to hide, or double-click to return to 300 px. If the headers no longer fit side by side, the window shows the focused pane.
- Click a folder to expand it or click a file to open it. Arrow keys move between rows and enter or leave folders. Page Up and Page Down move by the visible list height. Home and End jump to the first and last rows. Shift extends a selection and ⌘-click toggles membership. Return activates a row. The sort menu orders by name or type in either direction and can expand or collapse all folders. Folders come first. Hover a row for its relative path. A PDF with a nonempty `.pdf.notes` companion has a separate **Notes** button to expand the group.
- Hover or click the **+ next to Files** for a new note or folder at the root. Right-click a folder for the same actions inside it. **⌘N** and **⇧⌘N** use the selected folder or selected file’s parent when Files has focus. Otherwise they use the root. New Note creates a numbered `.md` file and selects its title in a new tab. Press Return or Tab to rename it. Escape keeps the generated file and name. New Folder waits for Return in Files. Escape cancels the folder. A name conflict keeps the field open. An empty folder also has a first-note button.
- **⌥⌘N** always starts an untitled draft. **⌘N** does the same without an open folder. **⌘S** opens the save dialog in the chosen root for untitled notes. A new folder leaves your draft in place. Replacing the last view of a modified note offers Save, Cancel and Discard. Cancelling the save prompt leaves the current draft open and creates no file. Failed or obsolete reads keep the current editor, even if a different file took the target’s name during a save prompt. Changing the root preserves every open document, its attachment directory and its undo history.
- Right-click a file or press **⇧F10** in Files to add or remove a bookmark. Right-clicking within a selection keeps the group. Right-clicking outside it selects just the clicked row. The menu acts on the selection in tree order. Delete or ⌘Backspace asks before moving entries to Trash. The + and − in Bookmarks toggle the current file. Recent lists up to 100 distinct notes and PDFs, newest first. Opening a shortcut preserves tree selection and scroll. Click section headings to collapse them. Drag the boundary above an expanded section to resize it, or double-click to restore the default proportions.
- Press **⌘P** or **⌃P** for Quick Open. Start typing a title or path. The search box stays at the same height as Commands as results arrive. Existing shortcut assignments take precedence over the Control shortcuts. Typing updates names and highlights as soon as the catalog is ready. You can open a filename match while **Searching contents** is visible. A file selected on this page stays selected if its rank changes and it still appears in the final list. Select **×** to clear the query and return to Recent with the same filters. A text match has a separate line below the folder path. Windows wider than 760 logical pixels show how the file matched. In smaller windows, hover over a result to see that detail. Once ready, two results can narrow to one in a single update. At three UTF-16 units, content search looks in Markdown notes up to 10 MiB each, including unsaved edits in every open note under the current root. While typing, Tab cycles through All, Notes, Images and PDFs. Shift-Tab goes in reverse. In Recent you can also Tab to **Hide completed tasks**. Space or Return activates the focused control. Arrow keys stop at either end of the list. Page Up and Page Down move five results. Choose **PDFs** to filter Recent or search by filename and path. Use **⌘F** in the reader to search within the PDF. If the text also matches, the excerpt appears with **Title + contents** or **Path + contents**. Return opens the selected resource in the workspace. Unsupported formats have an external open action. While Quick Open checks note text, the previous results stay visible when there are no new filename matches. This also applies to property and daily searches. Previous rows ignore clicks. If you press Return or an arrow key while typing, it applies to the new search. Escape restores focus.

  Try words from different parts of a path, such as **sky notes** for a note in a Sky folder. Quick Open ranks each word against both title and path. When the text scan finishes, direct filename matches come first. Repeated matches in a short note generally outrank a single mention in a long one. Fuzzy filenames follow the text matches. Highlights follow the visible results. The count appears when the text scan finishes.

  A body result selects the matching text. Return visits it in the requesting tab even when another pane has its own view of the same draft. Use **⌥⌘←** and **⌥⌘→** for Back and Forward between files. **⌘Return** opens a new view. **⌥Return** prefers an existing one.

  Quick Open prefers an excerpt from the note body when the same words also occur in its properties. If only a hidden property matches, choose the **YAML** result to reveal the matching source. Choose **Done** to return to preview. In ordinary Quick Open a direct filename or path match opens the note normally. In property and daily searches a matching passage takes priority after the text scan finishes. Quick Open and Find both treat Greek Σ, σ and ς as the same letter in case-insensitive searches.

  Check **Hide completed tasks** or press **⌃⇧H** in Quick Open. Each workspace remembers this choice across launches. A new search starts in All with an empty query. The checkbox uses the status of the current draft, including a recovered one. It hides done tasks and keeps cancelled tasks visible. Files and Quick Open recognize task notes up to 2 MiB, the same limit as the Task Board. Larger notes remain eligible for text search up to 10 MiB.

- Press **F2** on a selected item to rename. Return confirms. The editor keeps the extension. A conflicting name leaves the field open. Right-click for Move to folder…, or drag a selection to a folder or the Files heading. Hover over a folder to expand it. Escape cancels. A move can add a number to avoid replacing another item.
- Right-click a PDF for Add note, use **⌘N** on the selected PDF, or drag Markdown notes onto it. Obim stores notes next to the PDF under `name.pdf.notes`. Moving, renaming or trashing the PDF includes that directory.
- In Files, **⌘A** selects visible rows, **⌘C** copies a selection for pasting within the folder, **⌘V** pastes and **⌘D** duplicates. The Copy submenu can copy absolute or relative paths as text. Drop files or folders from Finder into Files or paste a file or image. Pasting plain path text cannot import a file. Copies receive a number on collision. Each modified note in the selection offers Save and Copy or Cancel before copying starts.
- **⌘Backspace** asks for confirmation before moving the selection to macOS Trash. Cancel is the default. A dirty document removed this way stays open as an untitled draft. There is no permanent deletion fallback.
- The [watcher](../src/standalone/explorer/watch.rs) coalesces macOS filesystem changes and refreshes the root, expanded directories, bookmarks and recent paths, including while hidden. Window activation and **⌘R** also refresh. If a subscription cannot be established, the explorer polls every four seconds. Open notes follow the [external change rules](#external-changes).

[Bookmarks](../src/standalone/explorer/directory/bookmarks.rs) use Obim’s `.obim/bookmarks.json` with folder-relative file paths. Browsing alone creates no metadata in that folder. A missing target disappears from the list while its bookmark remains on disk. A successful edit publishes the entire list by atomic rename and preserves unrelated records. [Recent and layout](../src/standalone/explorer/state.rs) are stored separately under `~/Library/Application Support/Obim Editor/Explorer/`. The sidebar remembers its width, visibility and sort order. Section sizes, expanded branches, collapsed headings and Recent are specific to the folder. Startup skips a missing or replaced folder. The Electron session, tabs and draft recovery files stay untouched.

The [reader](../src/standalone/explorer/directory.rs) uses rustix to walk relative paths through open directory handles, refusing symlinks below the chosen root. It skips dot directories, special files and `.DS_Store`, keeps regular dotfiles and ignores Git exclusion rules. The [tree](../src/standalone/explorer/tree.rs) loads one level at a time and uses GPUI’s virtual list. A background read can commit only for the current request and unchanged document revision. The folder and the document have separate lifetimes. [Link resolution](../src/standalone/explorer/resources.rs) can request a separate background walk of the folder.

[Quick Open](features/shared-search.md) starts [indexing](../src/standalone/explorer/search/index.rs) when the app restores or opens a folder, even with Files hidden. A low-priority worker publishes the filename catalog, then adds a [trigram filter](../crates/obim-search/src/trigrams.rs) and task status for each eligible note. It yields after 64 notes or 1 MiB of input. The [search worker](../crates/obim-search/src/engine.rs) checks candidates and unindexed notes directly. For queries of at least three UTF-16 code units, [ranking](../crates/obim-search/src/relevance.rs) counts overlapping phrase matches and uses the title and source lengths in Unicode trigrams. A title hit counts eight times as much as a source hit. The best 30 ranked matches compete with direct and fuzzy filename hits. Late matches can reach the first page. The search keeps counts for each match and a page of excerpts. Only a later source hit promoted onto that page may need an additional excerpt read. The worker ranks available filenames right away. When it lacks a catalog it waits 65 ms to combine edits before reading the folder. A new filename preview uses the weighted filename order. While checking content, Quick Open keeps the last results in place if there are no filename hits or a visible passage still matches. These rows wait for the new ranking before accepting input. A search that takes longer than 150 ms shows progress. After the text check, direct filenames come first, followed by content matches and weaker filename matches. The same worker returns filenames first, then starts checking content 90 ms after the last edit or as soon as the names are available if that takes longer. Navigation or Return before the first row can skip the wait. A new query cancels the old request. Refresh rechecks metadata and reuses unchanged entries. If a folder changes while you navigate, the new search keeps your keystrokes. When a selected result disappears or is replaced before Return takes effect, choose again. Only the current folder has an index. Filters share 32 MiB and the index retains no note text on disk or in memory.

[Renames and moves](../src/standalone/explorer/directory/operations.rs) update open notes, tree selection, bookmarks, Recent, task pins and manual task order. Obim checks Markdown references in the folder and [updates recognized links](../crates/obim-workspace/src/links/moves.rs) to and from moved paths. If a new filename would redirect an existing link or make it ambiguous, Obim qualifies the path to keep the original destination. It adjusts each file’s saved text and unsaved draft separately. You can undo the link changes in each affected tab. Undo leaves the file at its new location. External renames appear in Files without retargeting the open note.

[Picker and save tests](../src/standalone/explorer/tests.rs) · [Offscreen interaction checks](../src/standalone/explorer/check.rs)

## Note inspector

![Backlinks to a field note with the surrounding text from each source](images/backlinks.png)

Click the inspector button at the edge of the workspace toolbar (right by default) or press **⌥⌘I** while viewing a note. **⌃⌘I** opens the inspector and focuses its tabs. Both commands are on the View menu. The inspector starts closed. On the Task Board, empty days and PDFs, the inspector button opens Calendar. Returning to a note restores its widget groups and draft.

| Tab | How to use it |
| --- | --- |
| Outline | Click a heading to jump there. The current section follows the caret. Hover for the line number. Fold a branch with its chevron or use the control at the top to fold or expand all headings. |
| Checklist | Click the label to jump or the checkbox to edit the marker. Long labels wrap. Guides and counts follow nested tasks even when ordinary list items intervene. An edit preserves your selections, supports ⌘Z and stays in the draft until you save. |
| Links | Choose **Outgoing** to see links in this note, or **Backlinks** for passages that link here. For an outgoing link, click the text to reveal its source line. Use the arrow or **⌥Return** to open the destination. A missing section stays in the inspector with an explanation. Explicit email and telephone links open in their system apps. Reading the list makes no network requests. |
| Properties | Click **Add tag**, **Set status** or a saved value. Use **+** for another tag. Tab and Shift-Tab move between editable tags and status. Press Return or click the checkmark to save. Escape dismisses suggestions before cancelling an edit. Space edits a tag or status. Use ↑ and ↓ to move between rows. Click a property name or press Return on a saved row to jump to its source. |
| Calendar | Select a date to see open tasks across the workspace. Double-click a day to open the daily note. **+ Task** starts a task due that day. [Calendar controls](tasks.md#task-calendar) also work alongside the Task Board. |

Choose **View → Show Backlinks** to open [incoming links](images/backlinks.png) directly. **B** switches directions while Links has focus. The buttons and the split divider stay in place. Switching to Outgoing clears the filter. Returning to Backlinks reuses the list when the note and its sources are unchanged. Each mention shows its source, line, surrounding text and any folder or heading. When you switch notes or type in the filter, the previous list holds its place briefly while the new results load. Only current results can open a source. With Backlinks selected, use the magnifier or **/** to filter backlinks by path, heading or excerpt. **Tab** keeps the results and moves focus to the list. **Escape** clears and closes the filter. Click a result or use ↑, ↓ and Return to select the original link. **⌥Return** or Option-click opens a new tab. An edited destination stays open in its own tab so a visit cannot discard the draft. A jump dismisses a compact overlay and keeps a docked inspector open.

Backlinks count explicit links in other Markdown notes in this workspace, including links in live drafts. A heading fragment belongs to its file even if the heading has changed. Ambiguous wiki names need a folder or an explicit relative link. Text inside code, comments, YAML, Knap templates and image embeds does not count. A warning indicates that some sources could not be checked. Refresh Files after resolving the problem.

Drag a widget by its icon or name. A vertical line in a group’s header shows where it will land. Drag to the lower edge of a panel, the top of the stack or a divider for a horizontal line and a new group. A single-widget group moves as a unit. Drag its last widget into a different header to merge groups. Press Escape to cancel. Drag a divider to give one group more space or double-click to balance the two adjacent heights.

With the inspector focused, **⌃⇧↑** and **⌃⇧↓** split the selected widget above or below, or move a single-widget group. **⌃⇧←** and **⌃⇧→** reorder widgets and move them into an adjacent group at an edge. Use **Tab** and **⇧Tab** across groups. Arrow keys move between header tabs or between dates when Calendar has focus. **↓** enters the list. Use the arrow keys, Home and End to move, Return to jump and **⌥Return** to open a link. Space folds a branch or checks an item. Escape returns focus to the editor.

Drag the inspector’s inner edge to resize it. Drag toward the outside edge past the minimum width to hide it, or double-click the edge to restore 320 px. With the inspector focused, **⌥←** and **⌥→** change width in 20 px steps between 220 and 520 px. **⌥0** resets it. Below 960 px the inspector hides automatically. Open it again to keep using it in a narrow window. When there is too little space beside the note, the panel overlays it and dismisses on a jump or Escape.

The native host remembers explicit visibility, preferred width, group order, relative heights, the selected widget in each group and the last focused widget in `~/Library/Application Support/Obim Editor/Explorer/inspector.json`. Resizing the window or switching to the board leaves these preferences alone. No note content is stored there.

The [inspector](../src/standalone/inspector/mod.rs) shares the editor’s Markdown snapshot in preview and source mode. [Rows](../src/standalone/inspector/model.rs) are built on demand for the visible widgets and the [view](../src/standalone/inspector/view.rs) draws the visible range. The host checks the editor, revision and tab before acting. Plain text and large notes retain the editor’s fallback.

## Tasks

Choose **View → Task Board** (⌥⌘T) for project columns. The project tabs share a row with Sort, Filter and inline search when space allows. Choose **View → Calendar** or press **C** on the board to see [open tasks by day in the sidebar](tasks.md#task-calendar). Click a column’s **+** for an inline draft. Press **N** for Backlog, **F2** to edit a card, or **S** to add a subtask. Click a paused draft to resume it. With the board focused, **⇧N** opens Drafts when you have paused edits. **⌃⌘T** opens a separate form over the current view. From Calendar, use **+ Task** to supply its selected day as the due date. Right-click a task or press **⇧F10** for task options. Expand the subtask count to check an item or jump to its line. See [the task guide](tasks.md) for the file format, keyboard controls and safeguards.

## Everyday controls

| Action | Key or gesture |
| --- | --- |
| Commands, keyboard shortcuts, focus mode | ⇧⌘P, ⌘/ or ⇧⌘/, ⇧⌘F |
| Switch workspace, open folder with current tabs | ⌥⌘O, ⇧⌘O |
| Focus tabs, resize panes and sidebars | F7, F8 |
| Back, forward, rename current Markdown file | ⌥⌘←, ⌥⌘→, F2 |
| New tab, next, previous, close | ⌘T, ⌃Tab, ⌃⇧Tab, ⌘W |
| New tab from Files, new view from Quick Open, reopen a closed file | ⌥Return, ⌘Return or ⌃Return, ⇧⌘T |
| Toggle or focus the note inspector | ⌥⌘I, ⌃⌘I |
| Task Board, new task | ⌥⌘T, ⌃⌘T |
| [Context menu](menus.md) | Right-click, Control-click or ⇧F10 |
| New note, new folder, untitled draft | ⌘N, ⇧⌘N, ⌥⌘N |
| Open, save, save as | ⌘O, ⌘S, ⇧⌘S |
| Source, read only, theme | ⌃⌘/, ⌃⌘R, View → System / Light / Dark |
| Undo and redo | ⌘Z, ⇧⌘Z |
| Add or remove a caret, add a range | ⌘-click, ⌘-drag |
| Add a word or a line | ⌘-double-click, ⌘-triple-click |
| Select the word, add the next occurrence | ⌘D, then repeat ⌘D |
| Select all occurrences | ⇧⌘L |
| Add a selection above or below | ⌃⌥↑ or ⌃⌥↓ |
| Keep only the primary selection | Escape in the editor |
| Find, next, previous, return to note | ⌘F, Return or ⌘G, ⇧Return or ⇧⌘G, Escape |
| Bold, italic, inline code, link | ⌘B, ⌘I, ⌘E, ⌘K |
| Heading level, fold section | ⌘1 through ⌘6, click the chevron |
| Back or Forward in this tab | ⌥⌘← or ⌥⌘→ |
| Previous or next heading | ⌥⌘↑ or ⌥⌘↓ |
| Numbered list, bullet list, task list | ⇧⌘7, ⇧⌘8, ⇧⌘9 |
| Continue a list, leave an empty item, soft break | Return, Return on an empty item, ⇧Return |
| Nest or promote a list item | Tab or ⇧Tab |
| Check a task | Click its box or use ⇧⌘Return on the line |
| Quote, divider, code block | ⌥⌘Q, ⇧⌘−, ⇧⌘E |
| Copy code without fences | Click Copy or use ⌥⌘C inside the block |
| Insert equation or image | ⇧⌘M or ⇧⌘I |
| Insert a table | ⌃⇧⌘T |
| Move between cells, move down, insert a row | Tab or ⇧Tab, Return, ⌘Return |
| Soft break in a cell, select cell text | ⇧Return, ⌘A |
| Reorder a row or column | Drag the dots on its left or above it. Escape cancels |
| Pan across a wide table | Drag the scrollbar, scroll horizontally or use Shift with the wheel |
| Workspace zoom in, out, reset | ⌘= / ⌘⇧+ / ⌘+, ⌘−, ⌘0 (PDF content zoom when a PDF has focus) |
| Add or remove rows and columns, change alignment | Table menu with a cell selected |
| Follow a web, heading, local note or PDF link | Click its rendered label or ⌘-click the source label or target |
| Show or refresh file and section suggestions | Type inside the destination or press ⌃Space. Use ↑ / ↓, Return or Tab, and Escape |
| Image controls | Click to view. Right-click for source, copy, reload, change path and remove |
| Fit, actual size, zoom, pan | F or 0, 1, + / −, drag or arrow keys. Pinch or use ⌘ / Control with the wheel |
| Copy an image, select its source, close | ⌘C, Return or E, Escape in the viewer |
| Paste a web URL over text or an HTML, CSV or TSV table | ⌘V in the body. ⇧⌘V pastes plain text |
| Insert files at the pointer | [Drag from Files or Finder](#dropping-files). Paste images with ⌘V |
| Insert a blank line, delete a line | ⌘Return, ⇧⌘K |
| Move or duplicate lines | ⌥↑ or ⌥↓, add Shift to duplicate |
| Reach preview controls or show options | F6 then Tab, Return or Space, ⇧F10 for options |
| Select multiple cells | Drag or extend at cell edges with Shift and arrow keys |
| Plain text | Open a .txt file or choose View → Plain Text |

The file adapter checks for unsaved changes before replacing the last view or quitting through the app controls. Saves write a temporary file beside the destination, compare the current file to the last saved text and rename the new file into place. If the file changed during editing, Save can retry a safe merge once or open [Review](#external-changes). A missing or unreadable original keeps the draft open for Retry or Save As. The compare and rename are separate operations. File permissions and symlink targets are handled, but other filesystem metadata and hard links may change. Save explicitly to update the file. [Draft recovery](#draft-recovery) keeps a separate local copy.

## Reading and editing Markdown

In preview, click the chevron beside a heading to fold or expand its section. Nested quotes use indentation. Each quote or callout shares one background across its lines. Click a task checkbox to mark it complete or reopen it.

Fenced code has a language label, a Copy button and line numbers in the margin. The label and line numbers stay out of copied code. Put the caret inside inline code or a link to see its Markdown. Padding and the outgoing link symbol take up space in preview only.

Press **⌘F** to search the note. Press **Return** to advance or **⇧Return** to go back. **Escape** returns focus to the note.

## Links and images

When editing a link destination, press **⌃Space** to open the picker. Type `#` alone in a link destination to search this note’s headings. The section list shows each heading’s level and source line. Duplicate headings get distinct anchors. If a workspace wiki link shows no matches, keep typing to refine it or press **Escape**. Selecting a result changes the destination in one undo step. Surrounding content, aliases, sizes, titles, angle brackets and table escaping are preserved. An unfinished wiki link receives its closing brackets.

With a workspace open, the [workspace picker](../src/surface/rich/resources/workspace.rs) ranks up to 30 file matches. A heading query prefers an open note’s current draft, then checks the validated path on disk. Use a folder-qualified path for duplicate names. Standalone link completion scans up to 1,024 entries in each of the saved note’s directory, its `attachments/` folder and one explicitly typed subfolder. A section query can inspect up to eight matching local notes in the background, at most 512 KiB per note and 2 MiB in total. Headings in the open file come from the current buffer. Reserved filename characters can prevent section completion. Hover a missing or ambiguous link for details. Follow a link to another note using the usual Save, Cancel or Discard prompt. The destination is checked again after the prompt. With a folder open, following a link or loading an image can also reach a sibling directory within that folder. Completion remains local to the note.

`![[track.svg|320]]` requests a maximum width. `![Track|320x180](track.svg)` fits the image inside that box. Both preserve the aspect ratio. Click the preview to open the viewer. The viewer uses the original image size independently of the inline width. A PNG copy contains the selected bitmap, including its alpha channel. If a thumbnail needs a second decode, the editor compares the original file’s hash before it displays or copies the larger image. Use **Reload image** after an external change.

Wiki embeds recognize PNG, JPEG, GIF, WebP, BMP, AVIF, SVG and ICO. A standard Markdown image can embed a local TIFF. Pasting converts it to PNG. Opening the TIFF file itself uses the external-file view. The file picker filters results for the syntax being edited.

## Equations and diagrams

Click an equation to select its content. The live result is centered below the closing `$$` at every width. In a paragraph or table, the live result appears below the text. Single-dollar math stays inline. Click a Mermaid diagram to edit the first body line. Moving out renders it again. The same source rows remain in the scrolling list throughout, including while a worker renders a diagram.

The [layout](../src/surface/rich/row/preview.rs) measures wrapped source before reserving space. Blocks above 24 lines, 1,536 source bytes or 760 measured pixels keep visible source with a compact preview. Inline measurement checks up to 16 combinations of visible objects per paragraph. Very dense paragraphs and changes to the text itself can still reflow.

The [typesetter](../src/surface/rich/objects.rs) accepts at most 8,192 UTF-16 units with additional command, group and pixel limits. The [Mermaid worker](../src/surface/rich/diagram.rs) checks fence length, line count, graph complexity and SVG size before rasterizing. Whole TeX labels in flowchart boxes and arrows use the same local math renderer. Malformed or oversized formulas appear as plain text in their own labels. Long error labels are shortened in the diagram and preserved in the source. Directives, external image URLs and active diagram links are disabled. Failed previews leave the source available for editing.

## Dropping files

Drag a single file from Files, Bookmarks or Recent to a pane header or the middle of a viewer to open another tab there. Use a side edge or divider to open a new pane. Files and tabs share the same split targets. Even narrow panes retain a central target. Dropping inside editable Markdown inserts a link in the editor under the pointer.

Open a Markdown note and drag to the blue caret. The caret follows the pointer in preview and source. Hold near an edge to scroll. Escape cancels. Release to insert without replacing selected text. **⌘Z** undoes a whole drop, including multiple files.

| Drag from | Drop in a note | Drop in Files |
| --- | --- | --- |
| Files | Reference the selected files in tree order. Supported images render inline. | Move the selection or attach notes to a PDF. |
| Bookmarks or Recent | Insert a link to that one file. | Leave the original in place. |
| Finder | Stage attachments and insert their Markdown at the pointer. | Copy into the target folder or attach notes to a PDF. |

- A workspace link keeps the relative path and uses the filename stem as its label. An image in a nested note uses a leading `/` to resolve from the selected root, even if a different image has the same local name. A grouped PDF links to the PDF itself. Save the note in the open folder to keep workspace links available. An untitled note initially resolves dropped references from that root.
- A Finder drop reads local files in the background. Images become embeds. Other files, including PDFs, become links with a readable name and a content hash in the destination. The editor keeps the selection and tracks the insertion point through intervening edits. An edit that removes the target cancels the import. Save before opening a new attachment from its link. The app opens notes, text, supported images and PDFs. Other formats remain ordinary Markdown references.
- The editor ignores folders in a mixed selection. Use Files to import a folder. A missing, unreadable or damaged image, a symbolic link or an oversized import aborts the batch. Plain text, read-only notes and active input composition do not accept file drops. Only local files supplied by the operating system are handled as external drops.

## Tables and paste

A short table fits its contents. Column edges stay put when you select a cell or reveal its Markdown. Wider tables use wrapping and horizontal scrolling. Large tables and cells with images or math use the same bounded layout so that loading an image cannot shift the next column.

Click the dots beside a row or above a column to open the options menu. Drag the dots to move a row or a column. Hold near an edge to scroll. The neighbors move aside during the drag. Release to commit one edit. The moved cells stay outlined. Sorting keeps the header in place, uses the first preferred language on macOS and puts 2 before 10 in ascending order.

Drag across cells to select a rectangle. ⌘C copies a Markdown table. ⌘X cuts the contents. Delete clears the selection. On an already empty selection covering entire rows or columns, a second Delete removes them. Use ⌘Z to undo each step. Double-click selects a word in a cell and triple-click selects its line. To select the whole note from a cell, switch to source with ⌃⌘/ and press ⌘A.

- **Links and tables.** ⌘V turns selected words into a link or retargets an existing Markdown link. A single compatible HTML table or explicitly labeled CSV or TSV becomes a Markdown table. Pasting a complete Markdown table into a cell fills the grid from that cell. A smaller table repeats in a larger rectangle. Plain text containing tabs stays text. ⇧⌘V bypasses link conversion, table detection and image import.
- **Images.** Paste from the clipboard or [drop files](#dropping-files) into Markdown. A paste follows the original selection while the files decode. Editing the target can cancel an import. A failed batch leaves the note intact. Multiple images from one paste share an Undo step. The standalone app stages files in memory so an untitled note can show them.
- **Saving.** Save writes each referenced attachment under `attachments/` beside the note, using a name derived from its contents. Identical images share a file. Save As writes those staged files beside the new note during this session. Existing external files are never moved. Undo before the first Save avoids writing the attachment. Undo after Save removes the link and leaves the file. A late save conflict can also leave an attachment on disk. Imported bytes are retained for redo until you close the note.
- **Formats and limits.** PNG, JPEG, GIF, WebP, BMP, ICO and supported AVIF files retain their original bytes. Headerless DIB, TIFF and supported static SVG or SVGZ artwork convert to PNG on import. GIF, APNG and animated WebP previews play while visible. Reduced Motion or animations over 240 frames or the decoded memory limit use a still frame. The limits are 12 MiB and 16 megapixels per image, 32 files and 64 MiB per batch, and 512 distinct attachments or 128 MiB staged per note. The restricted SVG reader accepts up to 512 KiB and four megapixels. Remote images are never fetched.

## Text and code layout

The editor uses Cascadia Mono, Cascadia Code or Menlo in that order for prose, headings, tables, code and source. The filename and controls use the system font. Body text is 15 logical pixels with 1.65 line spacing. Text shaping, painting and pointer hit testing share the same metrics. The fence markers and toolbar occupy the same space, including when the language wraps. Moving the caret keeps blank lines at their normal height.

The insertion point follows the text size. It stays visible while you type, move or compose text, then blinks when idle. Reduce Motion keeps it steady. It disappears when you select a range, leave a field or switch to read-only mode.

## Editing several places

Place the caret inside a repeated word. Press **⌘D** once to select it and again to add the next match. Press **⇧⌘L** to select all matches, including those in table cells. Type to replace them together. **⌘Z** restores the text and selections. Press **→** to leave a caret at each match, then **Escape** to keep just the primary caret.

The commands also appear under **Edit → Selections**. Occurrence matching is case sensitive. Select All Occurrences leaves the selection unchanged if there are more than 1,000 matches. ⌘-click on a link still follows it. Use ⌘-click on ordinary text for extra carets, or hold ⌘ and drag in either direction. A plain click returns to one caret.

Each range reveals its own Markdown. Typing, movement, Shift selection, formatting, line commands, list continuation and Undo work across ranges. Switching between preview, source and plain text keeps the selections. In a table, multiple text carets edit cell contents. Tab moves through existing cells and Return inserts a cell break. Use a single cell or a rectangle for grid actions.

Copy or Cut joins selected text in document order, with a line break between pieces. With only empty carets it takes each occupied line or table cell once. If the pasted text has one line per selection, each selection gets its own line. Otherwise the entire text goes to every range.

## How editing works

1. [Parsing](../crates/obim-core/src/markdown/parse.rs) indexes the immutable rope snapshot by input byte offsets. A snapshot belongs to a document, revision and rope instance. A command given a stale index fails before editing.
2. [Commands](../crates/obim-core/src/markdown/commands.rs) plan one root transaction. Moving ordered items can affect earlier or later siblings. The [list implementation](../crates/obim-core/src/markdown/commands/lists.rs) resolves new list membership on a trial snapshot and includes all marker changes in that transaction.
3. [Projection](../crates/obim-core/src/markdown/presentation.rs) maps source to visible bytes and back, including hidden delimiters, inline objects and [table escapes](../crates/obim-core/src/markdown/table.rs). The mapping stays fixed during a drag. A cell edits a range in the note, so clearing a cell and changing a paragraph use the same Undo stack.
4. [GPUI layout](../src/surface/rich/mod.rs) measures visible rows. [CoreText](../src/surface/core_text.rs) reserves inline object widths. The same shaped rows drive painting, clicks, caret movement, selection and the native text-input adapter. The editor reuses shapes when byte positions shift. A caret move, fold or theme change does not reparse the note.
5. The [workspace library](features/shared-workspace.md) resolves links against the paths supplied by the host. A [move plan](../crates/obim-workspace/src/links/moves.rs) uses both the old and new names, including unchanged files that could shadow a link. The library also tracks [staged attachments](../crates/obim-workspace/src/attachments.rs) and [external edits](../crates/obim-workspace/src/external.rs). The host rechecks paths, open revisions and saved contents before writing.
6. The [standalone adapter](../src/standalone.rs) owns [workspace tabs](../src/standalone/tabs/mod.rs), [pane placement](../src/standalone/tabs/grid.rs), [linked views](../src/standalone/tabs/shared.rs), [restart state](../src/standalone/tabs/session.rs), the optional file explorer and [note inspector](#note-inspector), [task board](tasks.md), [context menus](menus.md) and system prompts. To mount just the editor in another GPUI host, construct `surface::PlainTextEditor::markdown(session, base_directory, window, cx)` inside an entity. Pass `None` to disable local file access, or use `set_note_path` to identify the current note as well as its directory. The [host](../src/standalone/explorer/view/drag.rs) tracks row identities, rechecks the files under the selected folder and sends relative paths to `drop_file_links`. The [editor](../src/surface/rich/file_drop.rs) owns pointer geometry and handles native file drops. The host enables the [AppKit pasteboard reader](../src/surface/rich/paste/macos.rs), treats `importing_files()` as unsaved work and calls `save_attachments` after checking the note for conflicts.
7. [Resource navigation](../src/surface/rich/links.rs) emits `OpenResource` for explicit document and PDF requests. Verify `checked_path()` again after any file prompt. A `PdfHover` event carries the annotation or text range and clears it when hover ends. The standalone [PDF reader](#reading-pdfs) handles explicit local requests, preserving the page fragment.
8. A [selection set](../crates/obim-core/src/selection.rs) holds an ordered group of directional ranges with one primary range for native text input. The [command planner](../crates/obim-core/src/markdown/commands/multi.rs) combines independent changes in the original document coordinates. [Keyboard movement](../src/surface/rich/multiple.rs) tracks each caret’s horizontal position through wrapped text.

## Limits

- The parser rebuilds the index synchronously on each changed revision. Notes over 2 MiB or 40,000 rope lines stay editable as literal text. Ragged tables and grids above 2,500 cells or 2 million padded UTF-16 units use source. Large or unsupported math, image and code-highlighting inputs fall back to readable text. Imports, existing image loads, directory reads and diagram rendering run in the background. Explicit note opens and saves can still block the UI.
- Pane splits are horizontal. The Properties panel edits supported YAML fields. Large JSON documents use bounded structure and highlighting work. Explorer imports can copy regular files and folders. Dropping files into a note creates links or image embeds. Finder attachments are written on Save. Click a rendered web link to open it. Local images resolve within the chosen folder or under a standalone note’s directory. Inline images never fetch remote content. In the Links inspector, click the website thumbnail or press **P** on a selected site to request a bounded preview. Opening a note or following a link does not start a thumbnail request.
- The native app targets macOS on Apple Silicon. The editor supports a subset of Obim’s Markdown dialect. Virtual window tests do not cover all system input methods, VoiceOver or Finder interactions.
- Workspace zoom maps logical geometry through the native layout. Shared utility spacing and the fixed 42 px PDF toolbar do not scale, and list scroll anchors may shift slightly after a zoom change. Offscreen citation matching uses the existing quad-bounds tolerance. PDF.js parsed state, JavaScriptCore overhead and allocator retention are separate from the worker’s source-plus-snapshot budget.
