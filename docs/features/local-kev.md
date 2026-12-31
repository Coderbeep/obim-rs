# Local Kev in Obim

The [Suggestions settings](../editor.md#selection-actions-and-suggested-tags) work without a model. Turn on Kev for help recognizing indirect commitments and finding tags whose names do not appear in the note.

## Install and manage Kev

On Apple silicon with macOS 14 or later, open **Settings → Suggestions** and choose **Download and enable**. Allow 2–3 GB of downloads and 6 GB of free disk space. Obim handles the Python runtime, MLX libraries and model files. You can keep editing and reopen Settings to see progress. Cancel stops the transfer and discards incomplete files. Closing the Settings panel leaves the download running.

The first startup includes a test decision using a fixed example. When setup succeeds, Obim enables Kev and displays its status. If both selection actions and tag suggestions are off, turn on the one you want. The worker starts with Obim while enabled and a suggestion type is active. Switching off **Use local Kev** stops it and preserves the installation.

- **Update** installs the compatible version specified by this release of Obim. It also migrates installations made by the older setup script. Obim can reuse existing model files after checking their hashes. A cancelled or failed update keeps the prior installation. Updating preserves the on/off preference.
- **Retry** restarts a worker that failed to start. **Repair** replaces an incomplete installation. **Reinstall** refreshes a current installation. If a download fails, check your connection and free space, then retry it.
- **Remove** turns off Kev and deletes Obim’s private model and runtime files after confirmation. It leaves notes, tags, shared Hugging Face caches and any old source checkout alone. For an older installation, Obim removes the generated virtual environment.

### Files and connections

The app carries the installer, release metadata and inference bridge. It downloads [uv](https://github.com/astral-sh/uv/releases/tag/0.12.5) and [Kev 1.0](https://github.com/jaredpalmer/kev/tree/6b719c3c3f367295f6ef336f4f751cf5ff970abc) over HTTPS, checks both archives, then uses a private Python and the frozen wheel dependencies. It verifies the [Kev adapter](https://huggingface.co/jaredpalmer/kev-0.8b) and [base model](https://huggingface.co/Qwen/Qwen3.5-0.8B-Base) against [pinned checksums](../../src/standalone/decisions/weights.txt). Installation runs in a separate directory under `~/Library/Application Support/Obim/Kev`. The active version changes only after a successful offline probe. Setup uses no note content.

The editor launches a private subprocess and exchanges questions through a local socket pair. The worker opens no listening port. Runtime downloads, model telemetry and Kev’s prefix cache are disabled. The model stays warm until disabled or Obim quits.

If Kev is absent, advanced users can explicitly connect to a [separately started local server](https://github.com/jaredpalmer/kev#run-it-locally) on `127.0.0.1:8009`. Only enable this option for a server you trust. A failed, missing or removed private runtime never grants that permission.

## How a suggestion is chosen

- First the editor checks whether the selection can be changed safely. It only offers whole-line formatting on whole lines. Each formatting suggestion is prepared on a private copy of the editor session. Obim parses the result in context, checks list markers and nesting or renders the proposed formula, then previews the exact transaction. Before applying it, Obim checks the note, workspace, selection and revision again.
- Clear signals such as a formula, an attributed quotation, or a checklist take the fast path. For an ambiguous short selection, both of Kev’s task questions must agree before it can become a task suggestion. The first asks about future action, the other about a to-do or reminder. Neither can create a task.
- The tag picker takes its vocabulary from indexed workspace values. It excludes tags already present, matches words and phrases in the saved title and body, then lets Kev add at most one related topic. Only the filename stem can contribute a title. Empty bodies stay quiet. Model replies map to candidate indices. No generated name can enter the picker. A late answer can add a badge without displacing a row you are using.
- Warming up, overlapping requests and unavailable inference leave the normal controls usable. The worker has a 900 ms response timeout. A broken connection is discarded before another request can use it. Changing a selection or switching documents discards obsolete results.

## Verify installation

Run `scripts/iterate.sh --coordinator kev-install-check` on a supported Mac with internet access to perform a real download, offline restart, selection and tag inference, update and removal. The check uses a temporary application directory and synthetic notes. It simulates an older release receipt before installing the current version again. The standard test suite skips this download.

## Reproduce the comparison

Run `scripts/iterate.sh --coordinator kev-bench` after setup. This opt-in check uses synthetic fixtures, never a personal workspace. The regular test suite skips it. It compares three policies on the same Mac, with the same eligible actions and tag vocabularies.

1. **Rules** runs the current built-in rules with the model disabled.
2. **Direct** uses the original independent yes/no model questions with a 0.70 cutoff and no rule ranking.
3. **Assisted** is the behavior of **Use local Kev** in this version.

A correct selection puts an accepted action first, or offers nothing for a negative example. A correct tag set contains all and only the expected tags, regardless of order. Tag precision counts correct suggestions among those offered. Recall counts expected tags found. These are small, subjective examples, so they show trade-offs for these cases without estimating accuracy across all notes.

Timing covers a ranking call, including any worker communication. It excludes Markdown parsing, loading the model, drawing the controls and the 220 ms selection or 100 ms tag-picker delay. Medians and 95th percentiles include three runs of every case. The check fails if a repeated result changes or an unavailable model would skew the measurements. It also opens both controls in virtual windows, clicks the suggestions, checks the task title and undoes the tag. Screenshots go to `artifacts/kev`.

The [first set](../../src/standalone/decisions/examples.json) helped refine quote, title and procedure detection. The separate [held-out set](../../src/standalone/decisions/holdout.json) was kept unseen until those changes were complete.

## Current regression check

The same 16 selections and 12 tag cases now exercise the revised ranking. This is a repeat test on known examples. The synthetic tagging cases have no filenames. A separate picker check uses a literal title match and an inferred topic, then accepts and undoes the inferred tag.

| Ranking | First action correct | Action median / p95 | Exact tag sets | Tag median / p95 | Correct tags / offered | Expected tags found |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Rules | 14/16 | 0.023 / 0.175 ms | 3/12 | 0.090 / 0.158 ms | 5/5 | 5/21 |
| Direct | 8/16 | 39.6 / 45.2 ms | 6/12 | 53.5 / 69.1 ms | 17/20 | 17/21 |
| Assisted | 16/16 | 0.053 / 30.1 ms | 7/12 | 42.7 / 61.5 ms | 13/14 | 13/21 |

The assisted version stayed quiet on all seven negative cases. Limiting Kev to one inferred tag reduced unrelated suggestions. It also missed some valid second and third topics when the note used none of the tag names. The picker still shows the other available tags.

## Earlier measurements on an M5 Pro with 24 GB of memory

The tables below record the original release, before the list preview, inline math and single inferred tag limit. The earlier policy allowed multiple inferred tags.

The first evaluation on the held-out examples used the 0.8B model in bfloat16 on MLX, with prefix caching disabled. Startup including the warm-up question took 11.18 seconds in the background test runner. The rules work during startup.

| Ranking | First action correct | Action median / p95 | Exact tag sets | Tag median / p95 | Correct tags / offered | Expected tags found |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Rules | 12/16 | 0.008 / 0.029 ms | 3/12 | 0.13 / 0.23 ms | 5/5 | 5/21 |
| Direct | 8/16 | 41.8 / 58.1 ms | 6/12 | 58.0 / 91.2 ms | 17/20 | 17/21 |
| Assisted | 14/16 | 0.028 / 34.0 ms | 9/12 | 47.4 / 66.8 ms | 20/23 | 20/21 |

All four negative selections stayed quiet with each policy. Both model paths inferred a shopping tag for an ambiguous sentence about fit. The assisted version identified an indirect Polish commitment and found both photography and travel in a separate UI exercise. It also suggested swimming for a French running note, and put the checklist ahead of numbering for a four-step photography procedure. A user still decides which actions or tags to apply.

### Rerun after reviewing the errors

Obim now accepts grouped mathematical subscripts and superscripts and requires a higher score for topics inferred from a short note. The results below are a regression check on the **same examples**. Use the first table above for the blind comparison.

| Ranking | First action correct | Action median / p95 | Exact tag sets | Tag median / p95 | Correct tags / offered | Expected tags found |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Rules | 13/16 | 0.008 / 0.027 ms | 3/12 | 0.12 / 0.19 ms | 5/5 | 5/21 |
| Direct | 8/16 | 42.4 / 48.0 ms | 6/12 | 58.9 / 74.8 ms | 17/20 | 17/21 |
| Assisted | 15/16 | 0.030 / 34.4 ms | 10/12 | 46.0 / 63.3 ms | 20/22 | 20/21 |

The assisted version stayed quiet on all seven negative cases. It still put the checklist ahead of numbering in one case. It suggested swimming instead of interval training for a running note and added home renovation to a note about moving. The same predictions repeated three times in the completed run.

The final run took 11.69 seconds to start the model and complete its warm-up question under the low-priority test driver. A standalone warm-up outside the driver took 2.45 seconds. One earlier attempt stopped when inference became unavailable and the editor fell back to rules. Those partial timings are excluded. After the measured runs the benchmark now deliberately disconnects its own worker, checks the fallback and cooldown, simulates expiry of the cooldown, and verifies that the next worker answers successfully offline.
