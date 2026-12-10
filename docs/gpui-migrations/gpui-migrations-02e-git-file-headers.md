# Step 2E: open changed files from Git changes

Commit message: `feat(desktop): open changed files from GPUI git changes`

Needs: nothing. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md#rules-for-whoever-implements-a-step).

## What the Svelte app does

`desktop/src/lib/DiffPane.svelte` line 55: the diff is split into files (`parseDiff` in `desktop/src/lib/diff.ts`). Each file has a header row: the path (cut short, full path as tooltip), the status when it isn't `modified`, `+{added}` in green, `−{removed}` in red, and, unless the file was deleted, a 14 px `arrow-up-right` icon button with tooltip `Open file` that calls `openFile(folder, path)`.

## What GPUI does today

`desktop/gpui/src/workspace/git_changes.rs` shows the first 500 lines of `changes.diff` as one block (`transcript::diff_block`). There are no file headers, so there's nowhere to put an open button.

## What to build

File: `desktop/gpui/src/workspace/git_changes.rs`.

1. **Split the diff into files.** Add a pure function `fn split_files(diff: &str) -> Vec<FileDiff>` with `struct FileDiff { path: String, status: &'static str, added: usize, removed: usize, text: String }`. Port only the header rules from `parseDiff` in `diff.ts`:
   - a file starts at a `diff --git ` line; the path is the `b/` side, quotes removed
   - outside a hunk, `--- /dev/null` or `new file mode` sets `added`; `+++ /dev/null` or `deleted file mode` sets `deleted`; another `+++ b/…` sets the path; `rename to ` sets `renamed` and the path
   - a `@@ -a,b +c,d @@` header opens a hunk of `b` old and `d` new lines (1 when the count is missing). Inside it, `+` and `-` lines count toward `added` and `removed` even when they look like `+++` or `---` headers. That's why `diff.ts` tracks the lines left in the hunk; do the same
   - `text` is that file's lines, to pass to `diff_block`.
   Read `diff.ts` and `diff.test.ts` for the exact rules and copy their cases. Don't port the line numbering or folding.
2. **Keep the 500-line cap.** Apply it across all files together, as today, and keep the existing "truncated" note.
3. **Header row.** Before each file's `diff_block`, draw one row: the path (truncated, tooltip with the full path), the status in grey when it isn't `modified`, `+N` in green (`0xc3efd0`, the diff add colour), `−N` with a U+2212 minus in red (`0xffb0ad`), then the open button at the right end. Leave out the button for deleted files.
4. **Open.** The button resolves the path inside the git folder with the same check as `workspace_output` in `details.rs`, then calls `cx.open_with_system`. Reuse that function: make it `pub(super)` rather than copying it. A failure shows `That file is outside the session folder.` in the composer's notice, the Tauri text.

Folding files open and closed, as Svelte does, isn't part of this step.

## What it looks like

```
 main                                    [base ⌄]  Refresh
 src/engine/agent.rs              +12 −3                     [↗]
 ┌───────────────────────────────────────────────────────────┐
 │ @@ -10,6 +10,9 @@                                          │
 │ +    let x = 1;                                            │
 └───────────────────────────────────────────────────────────┘
 docs/old.md   deleted            +0 −40
 ┌───────────────────────────────────────────────────────────┐
 │ -# Old                                                     │
 └───────────────────────────────────────────────────────────┘
```

- `[↗]` is a 14 px Lucide `ArrowUpRight` icon in a small ghost button, tooltip `Open file`.
- The header row is 12 px text, the path in the normal text colour, the status in grey.
- No button on the deleted file.

## Tests

In `git_changes.rs`, `#[cfg(test)]`:
- `split_files_reads_paths_status_and_counts`: a diff with a modified file, a new file, a deleted file and a rename gives four entries with the right path, status and counts. A `--- a` line inside a hunk counts as a removed line, as in `diff.test.ts`.
- `split_files_of_an_empty_diff_is_empty`.

## Done when

- Each changed file has a header with its path, status and counts.
- Every file that still exists has an open button that opens it in its default app.
- The diff text under each header looks as it does today.
