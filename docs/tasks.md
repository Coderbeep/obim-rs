# Tasks in Obim Editor

Open **Obim Editor**, press **⇧⌘O** and choose a folder for your notes and tasks. Press **⌥⌘T** to open the Task Board. Select a project tab to see Backlog, Doing, Review and Done. The board gets an icon tab on first use. Press **C** to open Calendar alongside the board. The [workspace session](editor.md#restoring-a-workspace) remembers whether the board was open and selected. Returning to a note brings back the editor panes. **⌘W** closes its tab. To create your first task, click **+** in a column or press **N** for Backlog.

![A survey project with Doing and Review expanded and Backlog and Done collapsed](images/tasks.png)

## Review across projects

Open Board with **⌥⌘T**. Click **Agenda** in the toolbar or press **⇧A**. This view includes every open task, even in hidden projects or outside the current search. A project tab still shows just its own columns. The sidebar also offers **Day** for Calendar and **Pinned** for open pins, including undated ones.

| Agenda scope | Key while focused | What appears |
| --- | --- | --- |
| All | A | Every open task, including notes that need metadata repair |
| Ready | R | Open tasks without a recorded blocker or metadata errors |
| No date | N | Unscheduled tasks, with blocked work in its own group |
| Blocked | B | Open tasks with a reason, an issue URL or an unmet prerequisite |

Use **Show all** for a longer group. Deadlines come first. Within undated work, high priority comes first, then medium, low and no priority. Ties favor Doing, Review and then Backlog, followed by manual order. Ready follows linked tasks in the workspace. A written reason or URL stays in place until you clear it. Obim cannot tell whether a pull request merged.

- Click a row title or use **↑**, **↓**, **Home**, **End** and **Return** to reveal that card. A temporary board opens over the project pane, expands the target column and makes room for a hidden project without changing project visibility on disk. Compatible filters stay applied. The highlight lasts three seconds.
- Use **Back to …** or press **Escape** on Board to restore the previous project, search, filters, sorting, folds, scroll position and selected file if it still matches. Going through several cards keeps the original return point. Edits stay applied. A menu or focused field handles Escape first. **Keep view** or **K** accepts the new view. A hidden tab remains temporary.
- Open the note directly with **Space** or the arrow beside its row. Click a source link to return to a design note. Switching tabs keeps the board and paused drafts available. **⇧N** opens Drafts. Choose a paused edit to continue in the same field with its selection and Undo history. Closing the board tab drops those in-memory drafts and the temporary review scope. Relaunch uses the original saved board and matching card while a reveal is temporary. Scroll and active form fields are in-memory only.
- **C**, **A** and **P** select Day, Agenda and Pinned when the sidebar is focused. On Board **C** opens Calendar for the selected card. Plain A and B on Board leave it alone.

## Task Calendar

Choose **View → Calendar** or click the calendar icon in the [right sidebar](editor.md#note-inspector). Calendar stays beside the current note. Drag its tab to a panel edge to stack it with Outline. A daily note’s calendar button selects its date. On the board, press **C** for the selected task. The widget remembers the last date you selected in each folder.

- Click a day to see all open tasks due across projects. The number under a date counts those tasks, including pins and unsaved changes. Board filters stay on the board. Click a title to open its task note or use its checkbox to complete it. Compact windows open the widget over the page. See also dark appearance.
- Open task actions with **…** or right-click. With Calendar focused, press **Space** and choose **Tasks** for the selected day’s full keyboard menu. **Edit task** opens the shared form. **Reschedule** changes only the due date. Use the calendar, type **DD-MM-YYYY**, **DDMMYYYY** or **YYYY-MM-DD**, or clear the date. Invalid input stays available for correction. Closing an edited form asks before discarding your draft.
- **Next day** advances an open task by one day. Completion, cancellation, a change to the deadline alone (including clearing it), and a blocker-only edit offer **Undo** for eight seconds. Click it or press **U** with Calendar or Board focused. A later change to the same Markdown prevents a stale reversal. Closing a pinned task removes its pin. Undo restores that pin only if the pin list still matches. For a multi-field edit, reopen the form to correct it.
- Opening a title respects the floating task preference, including when you already have that note open. Close the floating editor to return to the original pane, or open the task in a tab. An untouched temporary view preserves an existing unsaved draft.
- A dot marks an existing daily note. Double-click a date or press **⌥Return** to open that day. If the file is missing, only **Create daily note** writes a file. Click the selected date below the grid or press **Space** for day actions.
- **Add task** or **N** starts an Inbox task for the selected date. With event editing enabled, **Add event** appears when a visible calendar is writable. **New task** remains in the day menu. The connection action requests permission only when clicked. Each list shows up to six items at first. Choose **Show more** to see the next six. Change the date by typing or opening the due date picker. The compact picker uses the same controls. With Due date focused, press **⌥↓** to open it. Arrows move by day or week, Page Up and Page Down change month, and Home jumps to today. Return selects the day for the form. Escape closes the picker without changing the field. Submit the form to apply the edit.
- Calendar’s settings action and commands open Settings → Integrations. If the access check fails, choose Retry to check again. Turn on **Apple Calendar** and choose **Connect Apple Calendar** if access is needed. Merely opening Settings cannot request permission. An enabled connection checks available calendars. With the widget hidden, it skips event reads and live updates.
- Choose Visible calendars. **All calendars, including new ones** follows newly added calendars. Turn it off to start with none and select individual calendars. Month dots represent distinct calendars. Turning off dots keeps the events in the agenda. With no calendars selected, the widget skips event reads and watching. Opening Integrations can still load the calendar list.
- Turn on **Allow event editing** separately. Choose where to save new events. A hidden or unavailable default requires an explicit choice of a visible, writable calendar. A change to the account list cannot move a highlighted choice to another account.
- Open event details from the agenda. A compact event card scrolls inside the window. Click another event to switch directly when the form is clean. Tab and Shift-Tab reach event actions, available destinations, All day, date and time fields, and the footer. Plain Return in a text field keeps editing. Press **⌘Return** or **Ctrl+Return** to save a valid change, or choose **Save** or **Create**. Finish or discard an edit before switching a changed form.
- Press **E** in Calendar to create an event. Right-click an event or press **⇧F10** for event actions. In an open event, use More event actions beside the title or **⌃Delete** to request deletion. The confirmation starts on **Keep editing**. Tab to **Delete event** to confirm. Escape returns to the editor. Recurring and view-only events open as read-only details with a link to Apple Calendar. In the title, **⌥↓** opens the destination chooser. From a date or time field it opens the corresponding picker next to the field. Read-only events show their full range and time zone. Use **↑** and **↓** to adjust a timed event by 15 minutes or an all-day event by a day. Adjusting the start preserves the duration. Press Return to apply a time or Escape to cancel the picker.
- Dates in the event form use **DD-MM-YYYY**. You can paste an ISO date or type eight digits. The time field accepts four digits in 24-hour time. Incomplete and impossible values stay editable. The editor sends valid dates to Apple in ISO format. When the clock repeats an hour, choosing an offset for the start keeps an end time you edited explicitly. Choosing the current offset again keeps the original seconds.
- After an event conflict, choose **Reload current event** or press **⌘R**. Choose **Keep editing** to preserve your draft. Discard and reload reads the latest event without repeating the failed change. Closing a changed event offers Discard changes inside its card.
- A failed detail read can be retried. Losing access hides the agenda and preserves unsaved changes until access returns or you discard them. After an uncertain creation, press **R** for local review or choose **Review unfinished event saves…** in the day menu. Check Apple Calendar before clearing the notice. This review reads local records and leaves the event alone. A preference read error offers a local retry.

## Work with tasks

- On Board, click **+** beside the column name. The draft opens above the cards and inherits that project and stage. **N** on Board starts in Backlog, even when you first have to choose a workspace. Folding a column pauses its draft. Expand it to resume in the same field. An editor already active in another column keeps focus. Scroll horizontally to see other columns. At narrow widths the columns stack.
- Enter a title, then use Tab to reach Tags, Due date and Priority. The four priorities share one stop. Arrow keys move between them, Home chooses High and End clears priority. Tab also reaches Cancel and an enabled Save changes or Add task button. Shift-Tab reverses direction. Return submits and Escape cancels. An open picker handles these keys first.
- **E** or **F2** opens an editor in place of the card. **S** opens a subtask below its parent. After each subtask is saved, the empty field stays under the parent for the next one. Press Escape when finished. Click **+** on another column to switch drafts. Click the preview or the original **+** to resume. Drafts lists paused editors by title and destination, including drafts whose task was deleted. A preview labeled **Unsaved edit** shows pending blocker changes. Agenda uses the task note until you apply the edit. These fields stay in memory while the board tab is open. Closing the tab, switching workspaces or quitting clears them.
- If the project layout cannot be read, use Reveal configuration file to locate the existing `.todo/taskboard.json` in Finder. After fixing it, choose **Reload layout**. Your task draft stays open. Shift-Tab from the title reaches Reload, then Reveal. You can also save the note while leaving the broken layout untouched.
- If the task disappears during an edit, its draft stays in the original column when possible. Use **Copy draft** or **Cancel**. If the project disappears, the draft stays above the results. Saving stays blocked until the same task version or original column returns. A paused edit follows a Files move if the saved text still matches. If renaming a file changed its default task title, copy your card edit instead. A changed note cannot take the edit. After you move a task to Trash from Files, Board or Calendar, its draft stays copy-only even if the filename is reused.
- Choose **New task** from **Actions** (⇧⌘P) or press **⌃⌘T** to open the task form. Start with a title and Return for an undated Inbox task. Tab reaches Tags, Due date, Priority, Project and **More options**. Expand More options for Notes, Stage and **Add blocker**. The heading and actions stay visible when the fields scroll. Calendar’s New task uses the selected day and asks before discarding changes. Save or cancel global capture to resume the same note, project or inline task field.
- With a passage selected, look for **Include selection and note link** or **Include selection** below the title. It starts unchecked. **Tab**, **Space**, **Tab** includes it and focuses Notes. Paste an issue or pull request URL there and press Return. A single HTTP or HTTPS URL becomes a Markdown link. Obim does not fetch it. For a named workspace note, capture can also include a workspace link, with the current heading when available. Without a selection, look under More options for **Link to source note**.
- The task body can include up to 32 KiB of the primary selection as literal text. Checkboxes in that copy stay inert. An untitled note can contribute a passage without inventing a filename. The source and its undo history stay intact. Task agents can read the copied text and link. **Sync notes** can also send them to Reminders. Leave the option unchecked to keep them out of the task. If the source changes or the link could open another file, Obim keeps the form and writes nothing. Check the original or uncheck the option before submitting again.
- To record a dependency, use **Add blocker** in a card editor or under **More options** in the separate form. See [Link tasks](#link-tasks).
- Type a day, month and year or use the calendar button for Today, Tomorrow or Clear. The date field adds the separators for you. Pasting an ISO date also works. A date error stays beside the field until corrected. Saving writes an ISO date to the note.
- In a global or Calendar form, focus Project or Tags and use Space, Return or ↓. Search workspace projects or tags, use ↑ or ↓ and press Return. Selecting a project closes the menu. If the project disappears while you create a task, the form returns to Inbox. Toggle several tags or type a new one and press Return to create it. Escape returns to the trigger. In the inline tag field, **⌥↓** opens the menu. You can also type tags directly. Separate tags with commas and write `\,` for a literal comma.
- A new task goes to the top of its column in manual order. Sorting and pinned tasks still apply. If the filename is taken, the board uses the numbered filename. If another app changes the order during the save, the new note stays saved and the newer order wins.
- When a new task falls outside the current filters or belongs to a hidden project, the board keeps your view in place. Choose **Open task** or press **J** to open the saved note.
- Click a priority to change or remove it. Click a due date or press **D** to choose a day. Browse with arrows and Page Up or Page Down. Return applies the highlighted date. Backspace clears it. **C** shows that day in Calendar without editing the task.
- Drag a card onto the upper or lower half of another card to place it before or after that task. Drop on the column background to append, or on a project tab to move between projects. Clear filters and sort rules to reorder cards manually. Done always shows the most recently closed tasks first.
- Press **E**, **P** or Return while pointing at a card to edit, pin or open it. Click a tag to see the full list and choose which tags to filter by.
- Check a task to complete it. Uncheck it to return to its last active stage. **Cancel task** removes the card from the board and keeps the note. Use **Undo** immediately or open the note in Files and set **task-status** to **open** in Note Details. **Move to Trash** asks for confirmation before moving the entire Markdown file, including its body and subtasks.
- Click the subtask count to expand it. Expanded lists are remembered for this folder. Search temporarily expands subtasks. Collapse a list during search to keep it closed until the query changes. Click a box to toggle it, or click the text to jump to the line. Use the card’s **…** menu to add the first subtask.
- Dates are local calendar days. Board’s **Today + next 7 days** includes today through the same weekday next week, eight dates in total. Agenda shows **Today** separately and groups tomorrow through day seven in **Next 7 days**. **Later** starts on day eight. The view rechecks the Mac’s day at midnight and within a minute of a clock or time-zone change while active. Deadlines stay unchanged.

## Link tasks

1. Edit a card with **E** or **F2**. On a new or unblocked card, choose **Add blocker**. In narrow columns look for the slashed circle at bottom left. From the title press **Tab** four times, then **Space**. Existing blockers are available when you edit the card.
2. Enter a reason or an HTTP or HTTPS URL, select **Link task**, or use both. **Tab** from the reason and **Space** open the task picker. Search by title, project or path. Only eligible open tasks appear, including those in hidden projects. Use the project and filename to distinguish lookalikes. Select with **Return** or a click. Repeat to add another prerequisite.
3. Save with **⌘Return** or the form’s primary button. Escape dismisses the picker first. Cancelling the form leaves the other tasks intact. Hiding the controls keeps your choices. Clear a reason or use the × next to a linked task to remove a blocker.
4. Click the orange line for a single unresolved task. The **…** menu also lists **Blocked by** or **Prerequisites** and the reverse direction, **Blocks** or **Dependent tasks**. An archived or cancelled task opens as a note. **Open blocker link** opens a written URL only when you choose it.
5. On the temporary board, complete the prerequisite with **⌘Return** or its checkbox. Press **Esc** to go back. Once all linked tasks are complete and any written reason is clear, the original task moves from **Blocked** to **Ready** in Agenda. Reopening a prerequisite blocks it again. Its workflow column and deadlines stay as you set them.

A missing, cancelled, ambiguous or invalid prerequisite still blocks the task. Fix the original task or remove its link. The picker rejects a link that would create a dependency loop. You can still complete a blocked card deliberately. There is no automatic completion or change of project.

## Filter the board

Choose **Filter** or press **⇧F**, then choose **Add filter**. Search expands in the toolbar. Combine priority, tags, due dates and the presence or absence of a YAML key with your search. Choose another value on a priority or tag rule to match either value. Click a property to replace it. The original filter stays active until you choose a value for its replacement.

Choose **Due date → Date range…**. Type the dates or use the calendar beside **From** and **Through**. Both dates are included. Leave **Through** blank to match just one day. Choose **Apply dates** to confirm.

Use Tab or the arrow keys to move between controls and Return to choose. Escape goes back or closes the panel. Click × to remove one filter. **Save filter…** keeps a named set for this folder. Choose its name to apply the set or choose it again to clear it. **F** opens quick filters.

## Sort the board

Press **O** or choose **Sort**. Type to find a field and press Return. Choose **Add sort** to break ties with another field. Each field can appear once. For example, put **Priority** first with **High first**, then **Due date** with **Earliest first**. **First Tag** uses the first tag in the note. Created and Modified default to newest first.

Use the arrows on a rule or press **⌥↑** or **⌥↓** to move it. Tab moves between controls. Return chooses the highlighted option. Escape goes back or closes the selector. **Clear sorts** restores the manual order.

Rules apply to open tasks within each board column. Pins stay at the top. Missing values come last in either direction. Tied cards keep their previous manual order. The sidebar’s Agenda retains its own date order. In **Settings → Integrations → Apple Reminders**, set **Hide completed tasks after** to Never, 1 day, 1 week or 30 days. This works even when sync is off. Filters and sorting are saved on this Mac for the current folder and leave your notes and manual order untouched.

## Manage projects

Right-click a project tab, press **G** or click **…** before the project tabs. Each project menu shows its task count. Create a project, change its color, hide its tab or show it again. Open tasks from hidden projects remain available in the sidebar’s Agenda. Drag a configured tab or choose **Move left** or **Move right** to reorder it. Inbox stays first. Pick a color to add a project discovered from task notes to the board settings.

**Rename project** updates the assignment in every matching task, including completed, cancelled and filtered tasks. For a project without an Apple section, **Delete project** asks for confirmation, then removes those assignments so the tasks return to Inbox. The files, pins and manual task order stay in place. **Reset Inbox settings** restores the default color and visibility without changing any notes.

Project edits use the current contents of open notes. Unsaved changes stay in their drafts. The board saves its settings after updating all assignments. If some updates fail, use **G → Review notes** to inspect the remaining files, then **Retry remaining**. **Dismiss** leaves completed edits in place. The retry list lasts until you dismiss it, change folders or quit.

## Apple Reminders

Open **Settings → Integrations → Apple Reminders** and choose **Connect Reminders**. Allow access on this Mac when asked. Find a list by name or account, or create one. Read-only lists and lists reserved by another workspace cannot be selected. Cancelling list creation returns to your search.

**Moving from Obim**

Pause sync in Obim and finish any interrupted changes there. Open the same workspace in Obim Editor and choose the original list. **Use pairings** copies verified task and section links into this app’s private settings. Cancel leaves both connections alone. The transfer keeps the other app’s records intact and starts paused. Keep sync paused in Obim while using Obim Editor. Older connections that use a separate list for each project stay in Obim.

Check the account, list and workspace. Review **Sync notes** before enabling **Apple Reminders** and confirming **Enable sync**. The Reminders indicator appears on the Task Board and task notes. Hover to check progress or click for sync settings. Sync follows saved task and project changes, Apple notifications, workspace opening, app activation and wake. **Sync now** checks immediately. A failed listener can reconnect on activation, wake or **Retry sync**.

A paused connection keeps the list reserved. Pause before disconnecting. Disconnect keeps both copies and retains pairings for the original list. Save or revert drafts before syncing them. When both apps changed the same field, compare the copies and make that field agree.

- Each project maps to a section in the selected list. Inbox represents unsectioned reminders and stays named Inbox. Use distinct section names. Moving tasks and renaming projects updates their Apple counterparts.
- Titles, completion, workflow stage, priority, due day and native tags sync both ways. Apple titles use the leading markers `[Doing]` and `[Review]` for active stages. Keep those literal prefixes out of task titles. Shared notes contain plain Markdown from the body. Turn off note sync to keep bodies separate. The YAML and local `reminders-id` stay in the workspace.
- Deleting a reminder cancels its task and keeps the note. Moving a paired note to Trash in Obim schedules removal of its unchanged reminder. A missing file alone leaves the reminder intact. A confirmed deletion or the verified removal of both copies detaches the old identities. Restoring one of those copies alone cannot recreate the other.
- **Deleting a linked project removes its section and confirmed reminders and moves the matching task notes to Trash.** Close affected notes before confirming. Use Review missing sections to reconnect a restored section with the original project and reminders, or confirm removal. A completed Trash operation stays recorded on retry. Restoring a trashed file stops the pending deletion. Notes whose reminders moved to another synced section or Inbox follow those moves. Obim records the deletion plan before making changes and stops if a task or reminder changes.
- Waiting to sync means a save is queued. Waiting for saved changes means a draft is holding up sync. Save or cancel the affected card or subtask edit, including any you paused in **Drafts**. Save or revert an unsaved note in its editor. A paused connection keeps the local save. A successful sync records a checkpoint on this Mac. Open Settings for conflicts, missing sections or pending work even if an earlier sync time is shown. Calendar access is independent of Reminders.
- After an interrupted export use **Review reminder…** to link the existing reminder. If creation stopped before tags and section were applied, the review indicates when linking will keep the Obim project and tags. Finish review before trashing the task or its parent. If the file was removed externally, restore the original note at its recorded path first.
- Choose **Create a separate reminder…** only if you verified that all existing items are unrelated. An indistinguishable item must be linked or renamed in Apple Reminders first. Confirmation applies to the reviewed list and saved task. If either changes, review again.
- After an interrupted import, check for a moved task in Files before choosing **Retry creation**. Obim checks the reserved ID and filename. If the task exists, restore its original ID and sync again. If the reminder is gone, confirming clears the unfinished import. An unreadable connection file offers **Retry loading Apple Reminders** without asking for access.

The [native helper](../src/standalone/reminders/apple-reminders.swift) uses EventKit and a [private ReminderKit adapter](../src/standalone/reminders/apple-reminders-metadata.m) for section and tag access. Compatibility depends on macOS. Incompatible metadata stops sync. Use a separate list and workspace for testing. Automatic sync requires a valid list owner and readable primary records. Matching titles alone never establish an existing task pairing.

## Agent access

In **Settings → Obim MCP**, choose **Tasks only**, **Read only** or **Full access**, then choose **Add to Codex** and confirm the workspace. Restart Codex to load the connection. For manual setup or other clients, turn on **Agent access**, select **JSON** or **TOML** under **Manual setup** and choose **Copy**. Turning off access, switching workspaces or quitting revokes the token.

The [agent guide](mcp.md) covers note search and edits, filtered task queries, creation retries and moving a reminder to another section. Updates use a version from the latest read and save any matching draft. For an Apple reminder, use `requireReminders` to check the connection before writing. Apple sync follows the local save.

## Task menus

Right-click or Control-click a card in a column. You can also use its **…** button or press **⇧F10** on the selected task. Choose Move to to change projects or Move to stage to change columns. A check marks the current choice. In manual order a menu move puts the card first in its destination. Drop on a card’s top or bottom half to choose a different position.

Use **↑** and **↓** to skip unavailable commands, **→** to open a submenu and **←** to return. **Escape** closes one level. **Tab** dismisses the entire menu. See [context menus](menus.md) for other views.

Use **⇧⌘9** in the editor to start a Markdown task list. Click a checkbox in the note to toggle it, or press **⇧⌘Return** on its line. These edits support Undo and stay in the draft until you save.

## Keyboard shortcuts

| Action | Keys |
| --- | --- |
| Open a folder, show or hide the board | ⇧⌘O, ⌥⌘T |
| New task from anywhere, Backlog draft on Board | ⌃⌘T, N |
| Resume a paused draft with the board focused | ⇧N |
| Focus Calendar or open Agenda from Board | C, ⇧A |
| In Agenda, show All, Ready, No date or Blocked | A, R, N, B |
| In Agenda or Pinned, reveal a card or open its note | Return, Space |
| Return from a reveal or keep the current board view | Escape, K |
| With the sidebar focused, show Day, Agenda or Pinned | C, A, P |
| Previous or next project | [ or ] |
| In Calendar, move by day, week or month | ← or →, ↑ or ↓, Page Up or Page Down |
| In Calendar, select today, view the daily note, add a task | T, ⌥Return or D, N |
| In Calendar, create an event or open event actions | E, ⇧F10 |
| Review an unconfirmed event creation without submitting again | R on the warning |
| In the event form, open the active picker or toggle All day | ⌥↓, ⌃⇧A |
| Open a date picker in Due date, From or Through | ⌥↓ |
| Select a card or move between columns | Arrow keys, Home, End |
| Open the note, show task options | Return or Space, ⇧F10 |
| Complete or reopen, edit, pin, add a subtask | ⌘Return, E or F2, P, S |
| Undo a recent close, deadline change or blocker-only edit | U on Board or in Calendar |
| Show all tags, expand or collapse subtasks | T, ⇧S |
| Move a card up or down in manual order | ⌥↑ or ⌥↓ |
| Search, edit filters, open quick filters | ⌘F or /, ⇧F, F |
| Sort, manage projects | O, G |
| Move between form fields, submit, dismiss | Tab or ⇧Tab, Return, Escape |
| Refresh files and board | ⌘R |

## Files and safeguards

A board task is a Markdown note with `type: task` in its YAML frontmatter. New notes go in `Tasks/`. Duplicate titles get numbered filenames. Editing the title preserves the path. The board also finds task notes in other workspace folders. A checklist in an ordinary note stays local to the note.

- `task-project` defaults to Inbox. `task-title` defaults to the filename stem. The active stages are backlog, doing and review. Lifecycle uses `task-status` with open, done and cancelled. Completing a task records `task-closed` and preserves its stage. Dates use YYYY-MM-DD. A new task has `task-created`. Priority and tags are optional.
- `task-blocked-by` is optional text of up to 500 characters. It survives rescheduling, completion, reopening and Reminders edits. Repair invalid or complex YAML directly. Files, Quick Open, Board and MCP treat `.knap.md` templates as reusable sources even if their headers create tasks. Only the generated task notes enter review.
- A prerequisite gets an `obim-task-id` UUID on first use. The task that depends on it stores a list in `task-depends-on`. Renames, project changes and moves within this workspace keep the link intact. A normal task needs neither key. Properties hides these keys to avoid accidental changes. For a manually duplicated task, remove `obim-task-id` from the copy in **Edit YAML** so the original link resolves uniquely.
- Obim checks the selected versions before assigning IDs. Finish unsaved edits to a prerequisite before linking it. Each note has its own write guard. An interrupted save can leave an unused ID on a prerequisite. Retry with the same draft to reuse that ID. Removing or undoing a link keeps the ID available to other tasks. Reminders sync preserves these local fields. These links are independent of Apple’s reminder identity.
- A valid quoted ISO `task-due` value uses the same date control as an unquoted date. Opening Properties preserves the original spelling.
- In [Properties](editor.md#note-properties), changing an open task to done or cancelled adds today’s closing date. Reopening it or removing its status clears the date. Undo reverses both fields together. If the date has a comment that would be lost, use **Edit YAML**.
- `.todo/taskboard.json` stores projects, colors, hidden flags, pins and task order. Browsing creates no workspace metadata. The device remembers the current view, calendar day, selected project, collapsed columns, filters and sorting per folder. Return or Tab saves a search. Escape clears a restored search. With the board tab retained, the workspace session restores the selected card by path if it is still visible. Invalid board JSON blocks layout changes. Repair task metadata only unwraps unambiguous single-value lists. Fix other YAML issues in the note.
- Rename or move a task or its parent folder in Files to keep pins and manual order with the note. Moving a task to Trash from Files or the board updates its bookmarks and layout. If a move succeeds but the board settings cannot be updated, the app reports the layout error.
- The board reads each open note once, including [recovered drafts](editor.md#draft-recovery) with a path in the chosen folder. Board changes save a clean note. If that save fails, cancelling the form leaves the open note unchanged. A modified note shows the change in every linked pane and stays unsaved until you choose Save. Undo is available in the view that received the edit. Opening a task selects its existing draft when available. Independent changes to different lines can merge. If the result would break task metadata, or the edits overlap, select that note and choose [Review](editor.md#external-changes). Save As keeps a separate copy of the draft.
- If a board edit to an unsaved note would remove a pin or change manual order, the [draft journal](../src/standalone/tabs/session/journal.rs) keeps that change through a restart or workspace switch. Choosing the current folder again also keeps the pending change. Saving the original task applies the change only if its status, stage and project still match. Undoing the board edit, discarding the draft, recovering a conflict or using Save As leaves the layout alone. A newer manual order takes precedence and the app reports the conflict after saving the note. If the pending layout exceeds 6 MiB, recovery keeps the Markdown and attachments and skips the layout change.
- The index reads UTF-8 `.md` and `.markdown` notes up to 2 MiB under the chosen folder, skipping dot directories and symlinks. The board refuses edits that would push the note over this limit. Shorten the note before trying again. Files and Quick Open use this same note limit for task status. The index reuses unchanged entries and checks the full YAML header when filtering completed tasks. Checklists use the same size limit. Large notes remain available through Files.

After the eight-second task action expires, a closed task file has no global Undo. Virtual checks do not exercise VoiceOver or the system Trash.

## Development

The [shared task library](features/shared-tasks.md) works with Markdown notes and the existing board layout. A host supplies workspace paths, note text, the local date and access to storage. The [runnable example](../crates/obim-tasks/src/lib.rs) creates, schedules and completes a task in memory.

The [shared calendar library](features/shared-calendar.md) groups external events by date and prepares creates, updates and deletions. The Mac inspector shows these events alongside task due dates and daily notes. Its [Apple adapter](../src/standalone/calendar/apple.rs) talks to the EventKit helper. Event changes never rewrite Markdown tasks.

[Markdown and field edits](../crates/obim-tasks/src/note/fields.rs) · [Projection and filtering](../crates/obim-tasks/src/board.rs) · [Agenda](../crates/obim-tasks/src/board/agenda.rs) · [Directory access](../src/standalone/explorer/directory/task_files.rs) · [GPUI controls](../src/standalone/tasks/view.rs)

```sh
scripts/iterate.sh tasks
scripts/iterate.sh calendar
scripts/iterate.sh test standalone::calendar::
scripts/iterate.sh test explorer::tests::tasks::
scripts/iterate.sh ui tasks
scripts/iterate.sh ui explorer-watch
node scripts/reference/obim-tasks.cjs /path/to/obim
```

Follow the [shared upgrade workflow](../README.md#lower-load-development-on-macos). The final packaging step already runs the Calendar and Reminders self-tests. The GPUI checks use virtual windows and temporary folders. Use `scripts/iterate.sh ui tasks artifacts/task-check` to save screenshots with Metal. The watcher check needs macOS filesystem notifications. Only the optional interchange check uses an installed Obim checkout.
