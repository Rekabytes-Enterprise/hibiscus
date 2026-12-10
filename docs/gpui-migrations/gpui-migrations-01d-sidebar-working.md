# Step 1D: show working chats in the sidebar

Commit message: `feat(desktop): show working chats in the GPUI sidebar`

Needs: step 1C (`Runs::working`). Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md).

## What the Svelte app does

`desktop/src/lib/Sidebar.svelte`, near line 183:
- A chat with a running turn, shown or in the background, has a spinner next to its title (`working.includes(s.path)`).
- Its actions button is disabled, with the tooltip "Wait for this session to finish" (line 188).

## What GPUI does today

No chat row shows that it's working. After step 1C, a background run is invisible until you open its chat.

## What to build

Files: `desktop/gpui/src/workspace.rs`, `desktop/gpui/src/workspace/projects.rs`.

GPUI draws a chat row in three places. Change all three. `AGENTS.md` asks for this: "change EVERY renderer of that concept".
- the standalone chat list in `workspace.rs` (the rows built around line 1071)
- the project sidebar chat list in `workspace/projects.rs` (around line 671)
- the session search results in `workspace.rs` (around line 547)

1. Add `fn is_working(&self, path: &Path) -> bool` on `Workspace`, backed by `self.runs.working()`.
2. In each row, when the chat is working, put a spinner after the title. Use the existing `FLOWERS` frames (`workspace.rs`, line 47), the same glyphs as the reply activity indicator. No emoji and no new icon set. Give it the tooltip "Working".
3. Animate it with one timer for all rows: a `working_frame: usize` and a `working_tick: Option<Task<()>>` on `Workspace`. Start the tick when a run starts or is parked, advance the frame every 320 ms (the same speed as `begin_activity`), and stop it when `runs.working()` is empty. Don't start a timer per row.
4. In `session_menu_button`, when the path is working, disable the button and set its tooltip to "Wait for this chat to finish". Rename and delete must not run on a working chat.
5. Nothing else in the row changes: same height, title truncation and click target. The spinner is `flex_none` so a long title still truncates before it.

## What it looks like

The rows keep their height, padding and click area. The only additions are the spinner after the title and the disabled actions button.

Project sidebar, with chat A running in the background, chat B on screen and idle, and chat C idle:

```
 my-project                        ⌄
   Fix the login redirect  ✿     ⋯    <- working: spinner, ⋯ greyed out
   Add dark mode                 ⋯    <- on screen, idle
   Rename the config loader      ⋯    <- idle
```

- `✿` is one `FLOWERS` frame, the same glyph and grey as the reply activity line. It cycles `✿ ❀ ✾ ❁` every 320 ms.
- A long title truncates before the spinner: `Fix the login redirect for users with…  ✿  ⋯`. The spinner never gets pushed out.
- The `⋯` actions button is greyed. Hovering it shows the tooltip `Wait for this chat to finish`. Clicking does nothing.
- Hovering the spinner shows `Working`.

Session search results get the same spinner after the title:

```
 ┌───────────────────────────────────────────┐
 │ login                                     │
 │ > Fix the login redirect  ✿               │
 │   Login page copy                         │
 └───────────────────────────────────────────┘
```

When the run finishes, the spinner disappears and `⋯` works again. No toast or other message appears.

## Tests

In `workspace.rs` or `workspace/projects.rs`, `#[cfg(test)]`:
- If the rows can be drawn in a `#[gpui::test]` (see the scroll tests that use `test-support`), draw the project sidebar with one working chat and one idle chat, and check that only the working one has the spinner and a disabled actions button.
- If drawing the sidebar in a test isn't practical, move the "which glyph, if any, and is the menu enabled" decision into a pure function, for example `fn row_state(working: bool, frame: usize) -> (Option<&'static str>, bool)`, test that, and say in the commit body why the drawn test was skipped.

## Done when

- A running chat, shown or in the background, shows the spinner in the sidebar, the project list and search results.
- The spinner stops when the run finishes.
- Rename and delete are disabled on a working chat, with the tooltip.
- With no runs, there's no timer running.
