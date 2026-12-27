# Connect an agent to Obim

Open the workspace you want to share. In **Settings → Obim MCP**, choose **Permissions** under **Workspace** while access is off.

| Permission | What a client with the token can do |
| --- | --- |
| Tasks only (default) | Read and change tasks, create projects and check Reminders sync. |
| Read only | Search and read Markdown notes, see the active selection and read tasks, projects and sync status. |
| Full access | Use all 13 tools, including creation and editing of notes and tasks. |

All modes can read unsaved drafts within their scope. An update saves the matching draft along with the agent’s changes. If you want to review the agent’s suggestions first, choose **Read only**.

## Add to Codex

1. Under **Clients**, choose **Add to Codex**. Check the workspace, permissions and destination file in the prompt, then confirm. This also turns on **Agent access** if needed.
2. Keep Obim open and restart Codex to load the connection. Ask Codex to list your open tasks due this week. The Obim MCP page shows the time, tool and outcome of the latest request.

Obim adds `[mcp_servers.obim]` to [Codex’s user configuration](https://developers.openai.com/codex/mcp/) at `~/.codex/config.toml`. If Obim was launched with an absolute `CODEX_HOME`, it uses that folder instead. When an earlier Obim entry matches the local server, Obim updates just the token and keeps your tool rules. A conflicting or disabled server, invalid TOML or a symbolic link blocks setup. Review the file or use manual setup below. A failed installation revokes access if this action just enabled it.

**Turn off Agent access** to revoke the token or change permissions. A workspace switch or quitting Obim also ends access. The old entry stays in Codex but its token no longer works. Choose **Add to Codex** again for a new grant. To remove the entry completely, use `codex mcp remove obim` in the same profile.

## Manual setup and other clients

Turn on **Agent access**, check the folder and choose **Enable access**. Under **Clients → Manual setup**, select **JSON** for clients that use an `mcpServers` block or **TOML** for Codex, then choose **Copy**. With the row selected, use Left or Right to switch formats and Return to copy. Replace the previous Obim entry in the client’s settings, then reconnect. Repeat for each new grant.

The server runs inside Obim at `http://127.0.0.1:47823/mcp`. Keep the configuration private and out of version control. Any client with the token has the selected permissions and can forward results to its model provider.

## Work with notes

| Tool | When to use it |
| --- | --- |
| `get_workspace` | Get the local date, daily note path, creation folders, active Markdown path and primary selection. No note is created. |
| `list_notes` | Browse Markdown paths and draft flags, optionally under a relative `folder`. |
| `search_notes` | Search paths and text for a literal `query`, ignoring case. Content hits include an excerpt and the first match offset. |
| `get_note` | Read a note with frontmatter and its complete source version. Check `isTask` before editing. |
| `create_note` | Supply `path` and `content`. Obim creates missing folders and refuses to replace an existing file. |
| `update_note` | Supply `path`, `expectedVersion` and one of `edits`, `append` or `content`. |

For example, ask the agent to find the launch checklist and mark the venue as booked. After `search_notes` and `get_note`, the agent can send this to `update_note` with the returned version.

```json
{
  "path": "Events/Launch.md",
  "expectedVersion": "<note.version>",
  "edits": [
    { "oldText": "- [ ] Book venue", "newText": "- [x] Book venue" }
  ]
}
```

Each of up to 32 replacements must match exactly once in the original text. Overlapping ranges fail together. `append` adds literal text, including any needed line breaks. `content` replaces the entire file. A successful edit of an open note can be undone in Obim. Save after Undo to restore the previous text on disk.

Use workspace-relative `.md` or `.markdown` paths. Hidden components and symbolic links are excluded. Note contents are limited to 2 MiB of UTF-8. List and search return up to 25 results by default, at most 100. Pass `nextAfter` as `after` until null, even after an empty page. A partial result indicates some paths or text could not be checked. For long notes, pass `nextOffset` as `offset` to `get_note`. The default page is 16,000 characters, the maximum 64,000. Offsets count Unicode scalar values from zero. The end of a selection is exclusive. Check that the version remains the same across pages.

## Work with tasks and Apple Reminders

Obim syncs tasks with **one connected list**. Each project maps to a section. Inbox means no section. For an Apple reminder, first check `get_reminders_status` and set `requireReminders` to true on the write. This refuses a local-only change when the connection is unavailable, paused or needs review. For setup, use [Apple Reminders](tasks.md#apple-reminders).

| Tool | When to use it |
| --- | --- |
| `get_reminders_status` | Check the local connection, sync and note-sharing switches, pending work, last sync and problems. |
| `list_projects`, `create_project` | Find a section or create a project with `name`. Reusing an existing name returns that project. |
| `list_tasks` | Combine `query`, `project`, `tag`, `status`, `stage`, `blocked`, `undated`, `dueFrom` and `dueThrough`. Date bounds are inclusive. Pass `nextOffset` as `offset`. Default limit 50, maximum 200. |
| `get_task` | Read the Markdown body, editable fields, current version and local pairing state of a task. |
| `create_task` | Create a task with a unique `requestId`, `title` and optional fields. |
| `update_task` | Use a version from `list_tasks` or `get_task` and send only the fields you want to change. |

For a weekly review, ask for open tasks without a deadline or blocker. The agent can call `list_tasks` with the following filters. It can also review stalled work with `{"status":"open","blocked":true}`. Both queries include hidden projects and ignore Board filters.

```json
{ "status": "open", "undated": true, "blocked": false }
```

Omit either flag to include both possibilities. Use `undated: false` for dated tasks. Date bounds already exclude undated work, so combining them with `undated: true` returns an error. Task summaries include `blockedBy`, `needsRepair`, `blocked` and `ready`. As in Agenda’s Ready view, `blocked: false` excludes tasks with invalid metadata. To find those tasks, omit `blocked` and look for `needsRepair: true`. A text query searches the reason as well as the title, project, tags, preview and checklist.

The read-only `taskId` is the note’s optional link identity. Each entry in `dependencies` has a `taskId`, a `status` and, for an unambiguous target, a workspace-relative `path`. Status can be `open`, `done`, `cancelled`, `invalid`, `missing` or `ambiguous`. Only `done` satisfies the dependency. The app resolves tasks across the workspace before applying the query’s project and date filters.

Use `status: "open"` with `blocked: false` for actionable work. The `ready` field checks the blockers and metadata independently of the task’s own lifecycle. A prerequisite can change that result without changing the dependent note’s `version`. Read again to refresh it. Create and remove task links on the board. The task tools reject changes to `taskId` or `dependencies`.

To create a reminder in Inbox, use `create_task`.

```json
{
  "requestId": "launch-venue-call-01",
  "requireReminders": true,
  "title": "Call the venue",
  "body": "Confirm the start time. See [[Launch]].",
  "blockedBy": "Waiting for the room plan",
  "dueDate": "2027-01-11",
  "priority": "high",
  "tags": ["launch"]
}
```

To move it to the Events section and reschedule it, use `update_task` with the current path and version.

```json
{
  "path": "Tasks/Call the venue.md",
  "expectedVersion": "<task.version>",
  "requireReminders": true,
  "changes": { "project": "Events", "dueDate": "2027-01-12", "blockedBy": null }
}
```

Set `status` to `done` to complete a task or `open` to reopen it. The separate `stage` field accepts `backlog`, `doing` and `review`. Set `dueDate`, `priority` or `blockedBy` to null to clear it. Omitted fields survive an update.

`blockedBy` is one line of up to 500 characters. It records a reason or reference in `task-blocked-by` in the Markdown header. Blank text also clears it. Clearing the text leaves linked tasks in place. A blocker stays in place through completion, reopening and changes from Apple. It is visible to task-only agents and stays out of Reminders. Put a link to a design note, issue or pull request in the body to keep context with the task. A body update replaces the full task body. **Sync notes** shares the body, including links, with Reminders.

A successful write confirms a local save. Check the returned `reminders` object or call `get_reminders_status` again.

| What the client sees | What it means |
| --- | --- |
| `syncEnabled: false` | The change stays local while sync is off. `connected: true` means the list is still paired and paused. |
| `waiting: true` or `syncing: true` | Sync is queued, waiting for drafts or running. Keep the existing task. |
| `needsAttention: true` | Review Settings → Integrations → Apple Reminders for conflicts, missing sections or interrupted changes. This takes precedence over an earlier sync time. |
| `task.reminder.state: "paired"` and `matchesLastSync: true` from `get_task` | The entire Markdown revision matches the last local checkpoint. This does not check iCloud. |

Pairing can change the file version. Read the task again before editing it. Agents cannot grant Apple permissions, change the connected list or delete notes or reminders through these tools.

## Recover after a conflict or timeout

- On `stale_version`, read the current source, reconsider the intended change and use its new version. Resolve conflicting drafts or pending attachments in Obim.
- After an interrupted `create_note`, read the exact destination before retrying. For other edits, check whether the intended change is already present.
- Retry `create_task` with the same `requestId` and identical arguments. Obim stores a receipt on this Mac for this workspace. Open editors on the same Mac check the saved history under a shared lock before reserving an ID. A busy or unreadable history stops the write. A completed receipt follows checked saves, renames, folder moves and link repairs made in Files. A replay returns the current task with `reused: true`, even if sync has since paused. It never submits another creation.
- An external move, replacement, inaccessible destination or incomplete receipt can prevent a replay. Check `list_tasks` before starting a new request. Removing local receipt history removes duplicate protection.
- If the reply from Apple is lost, the local task still exists. In **Settings → Integrations → Apple Reminders**, choose **Review reminder…** and select the existing reminder. If the list only contains unrelated items, **Create a separate reminder…** asks for confirmation. A save can stop after creating the item but before setting its section or tags. Link that item to keep the Obim project and tags. If an indistinguishable item is actually unrelated, rename it in Apple Reminders first. Obim checks the list and saved task again before sending anything.
