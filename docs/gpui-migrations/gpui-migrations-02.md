# Phase 2: small chat and app features

Each of these is one button, one banner or one handler. None of them needs another phase.

## Status (checked against the code on 2026-12-10)

| Feature | Status | Where |
|---|---|---|
| Rooxcode outage fallback | Not done. A failed run's error shows in the composer's notice banner with no way to switch model | [Step 2A](gpui-migrations-02a-outage-fallback.md) |
| Rooxcode usage notice | Partly done. The banner exists (`composer.rs`, `notice_text`, `notice_banner`) with "Get more usage", but it always says "Rooxcode account limit reached" and never loads which window is full | [Step 2B](gpui-migrations-02b-usage-notice.md) |
| Quit confirmation | Not done. Closing the window quits, and `on_app_quit` stops jobs without asking | [Step 2C](gpui-migrations-02c-quit-confirmation.md) |
| Open file from Details | Partly done. The Outputs section lists files, but a click reveals the file in Finder instead of opening it (`details.rs`, `details_outputs`) | [Step 2D](gpui-migrations-02d-open-outputs.md) |
| Open file from Git changes | Not done. The panel shows the whole diff as one text block with no file headers (`git_changes.rs`, `transcript::diff_block`) | [Step 2E](gpui-migrations-02e-git-file-headers.md) |
| Drag and drop | Not done. The composer has no drop handler. Paste and the `+` button already share `add_attachments` | [Step 2F](gpui-migrations-02f-drop-attachments.md) |

## Steps

Each step is one commit. They don't depend on each other's code, but 2A, 2B and 2F all change `composer.rs`, so build the steps one at a time in this order.

| Step | File | Commit message |
|---|---|---|
| 2A | [gpui-migrations-02a-outage-fallback.md](gpui-migrations-02a-outage-fallback.md) | `feat(desktop): offer another model when Rooxcode is down in GPUI` |
| 2B | [gpui-migrations-02b-usage-notice.md](gpui-migrations-02b-usage-notice.md) | `feat(desktop): show which Rooxcode limit was reached in GPUI` |
| 2C | [gpui-migrations-02c-quit-confirmation.md](gpui-migrations-02c-quit-confirmation.md) | `feat(desktop): ask before quitting GPUI while a run is going` |
| 2D | [gpui-migrations-02d-open-outputs.md](gpui-migrations-02d-open-outputs.md) | `feat(desktop): open output files from GPUI Details` |
| 2E | [gpui-migrations-02e-git-file-headers.md](gpui-migrations-02e-git-file-headers.md) | `feat(desktop): open changed files from GPUI git changes` |
| 2F | [gpui-migrations-02f-drop-attachments.md](gpui-migrations-02f-drop-attachments.md) | `feat(desktop): attach dropped files in the GPUI composer` |

## Rules and review

The rules for whoever implements a step, and how each step gets reviewed, are the same as phase 1. Read them in [gpui-migrations-01.md](gpui-migrations-01.md#rules-for-whoever-implements-a-step) before starting.

## Done when

- Steps 2A to 2F are committed and reviewed.
- Each feature works as in the Svelte app, apart from the differences a step names.
- The Svelte app doesn't change.
