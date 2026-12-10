# Step 2D: open output files from Details

Commit message: `feat(desktop): open output files from GPUI Details`

Needs: nothing. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md#rules-for-whoever-implements-a-step).

## What the Svelte app does

`desktop/src/lib/Details.svelte` line 134, the Outputs section: each file is a row with a `file-text` icon and the file name, cut short with "…". The tooltip is `Open {path}`. A click calls `openFile(folder, path)` (Tauri `open_file`, `src-tauri/src/main.rs` line 611), which opens the file in its default app. An error shows as a notice.

## What GPUI does today

`desktop/gpui/src/workspace/details.rs`, `details_outputs`: the same rows, but with no icon, the tooltip `Reveal {path}`, and a click that reveals the file in Finder (`cx.reveal_path`). The folder check (`workspace_output`) already matches Tauri's `inside`.

## What to build

File: `desktop/gpui/src/workspace/details.rs`.

1. A click opens the file with `cx.open_with_system(&file)` instead of `cx.reveal_path`. This replaces Reveal, as in the Svelte app.
2. Tooltip `Open {path}`.
3. Put a 16 px `file-text` icon before the name. Use `gpui_component::Icon` with the Lucide `FileText` icon, as the composer's PDF chip does. The name keeps truncating.
4. Keep the existing missing-file notice: `This output is missing or outside the current workspace.`
5. "Show more" and "Show less" stay as they are.

## What it looks like

```
 Outputs
  [file-text] agent.rs
  [file-text] session.rs
  [file-text] a-very-long-output-file-na…
  Show more
```

Hovering a row shows `Open src/engine/agent.rs`. Clicking opens the file in its default app.

## Tests

The path check is the part that can go wrong. In `details.rs`, `#[cfg(test)]`:
- `workspace_output_accepts_only_files_inside_the_folder`: with a temp folder holding `a.txt`, `a.txt` is accepted, `../outside.txt`, a missing file and the folder itself are refused.

## Done when

- Clicking an output opens it in its default app.
- Each row has the file icon and the `Open …` tooltip.
- A missing or outside file shows the notice and opens nothing.
