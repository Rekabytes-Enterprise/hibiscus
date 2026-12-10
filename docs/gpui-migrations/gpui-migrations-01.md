# Phase 1: finish the partial features

GPUI already has each of these, but only part of it. Finishing them gives GPUI everyday chat parity before any new screens are built.

## Status (checked against the code on 2026-12-10)

| Feature | Status | Where |
|---|---|---|
| `/compact` suggestion | Done. `/` offers `/compact`, and Tab, Enter or a click fills `/compact `. Tested in `composer.rs` (`tab_completes_the_offered_command_and_enter_still_sends`) | Nothing left |
| Model list tabs and search | Done. The picker has provider chips and a search field (`composer/picker.rs`, `picker_provider`, `picker_search`) | Nothing left |
| Model picker for another setting (`onpick`) | Not done. Only Canvas uses it in Svelte (`Canvas.svelte:595`) | Moved to phase 6 |
| Close project (`close_project`) | Not done. Svelte only calls it before an update restart (`App.svelte:1171`) | Moved to phase 3, with the update banner |
| Paste images and PDFs | Not done. Paste is text only | [Step 1A](gpui-migrations-01a-paste.md) |
| Background runs | Not done. `open`, `new_chat` and `show_standalone` in `workspace.rs` return early while `self.active` is set, so you can't leave a running chat | [Step 1B](gpui-migrations-01b-run-session-path.md), [1C](gpui-migrations-01c-background-runs.md), [1D](gpui-migrations-01d-sidebar-working.md) |

## Steps

Each step is one commit. 1A and 1A-2 don't depend on the other steps. 1B, 1C and 1D build on each other and go in that order.

| Step | File | Commit message | Needs |
|---|---|---|---|
| 1A | [gpui-migrations-01a-paste.md](gpui-migrations-01a-paste.md) | `feat(desktop): attach pasted images and PDFs in GPUI` | nothing |
| 1A-2 | [gpui-migrations-01a-paste.md](gpui-migrations-01a-paste.md#step-1a-2-what-it-looks-like) | `feat(desktop): show image thumbnails and PDF chips in the GPUI composer` | 1A |
| 1B | [gpui-migrations-01b-run-session-path.md](gpui-migrations-01b-run-session-path.md) | `feat(desktop): report the session file when a GPUI run starts` | nothing |
| 1C | [gpui-migrations-01c-background-runs.md](gpui-migrations-01c-background-runs.md) | `feat(desktop): keep GPUI runs going when you switch chats` | 1B |
| 1D | [gpui-migrations-01d-sidebar-working.md](gpui-migrations-01d-sidebar-working.md) | `feat(desktop): show working chats in the GPUI sidebar` | 1C |

## Rules for whoever implements a step

- Work on branch `codex/gpui-desktop` in this repository. Do one step per commit and don't mix steps.
- Use the exact commit message from the table. Add a body only when it explains something the diff can't.
- Change only the files the step names. If the step needs another file, say why in the commit body.
- Don't touch the Svelte app (`desktop/src`), the Tauri app (`desktop/src-tauri`) or the engine (`src/`) unless the step says to.
- Every step file has a "What it looks like" section. Build the screen to match it: the same text, icons, order and states. If the mockup and the Svelte source disagree, follow the Svelte source and say so in the commit body.
- Every step adds the tests it lists, next to the code, as the existing GPUI files do (`#[cfg(test)] mod tests`).
- CI checks GPUI on macOS with these commands, run from `desktop/gpui`:
  ```bash
  cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked
  ```
  Run them before you commit if your machine can build GPUI. If it can't, say so in the commit body.
- Don't push, open a PR, bump a version or write release notes. The reviewer does that.
- Read `AGENTS.md` and `.agents/memory/lesson.md` first. Lesson 1 matters here: never run a global search-and-replace across `composer.rs` key bindings.

## How each step gets reviewed

The reviewer checks out the commit and compares it with the step file:
1. The commit message matches the table.
2. The diff touches only the listed files.
3. Every item under "Done when" holds, and each listed test exists and tests what it says.
4. The CI commands pass.

A step that fails any of these goes back with the failing item named.

## Done when

- Steps 1A to 1D are committed and reviewed.
- Paste and background runs work the same as in the Svelte app.
- The Svelte app doesn't change.
