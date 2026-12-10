# Step 1C: keep runs going when you switch chats

Commit message: `feat(desktop): keep GPUI runs going when you switch chats`

Needs: step 1B (`ActiveChat.session`). Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md).

## What the Svelte app does

`desktop/src/App.svelte`, `open()` near line 588, and `desktop/src-tauri/src/main.rs`, `park_project` and `open_project`:
- Opening another chat while a turn runs parks the run. It keeps going and its events are kept (`bg.park`, `bg.receive`).
- At most 3 runs are parked (`MAX_PARKED`). One more gives the error "3 sessions are already working in the background. Wait for one to finish, or stop this one first." and the switch doesn't happen.
- Opening a parked chat again brings the run back with its live conversation (`bg.take`), and it carries on in view.
- When a parked run settles, the session list reloads (`loadSessions`).

## What GPUI does today

`open`, `new_chat` and `show_standalone` in `desktop/gpui/src/workspace.rs` return early while `self.active.is_some()`, so you can't leave a running chat. Each run is its own thread with its own engine (`send`, the `hibi-chat` thread), and its events arrive through one receive loop that writes into `workspace.active`.

## What to build

Files: `desktop/gpui/src/workspace.rs`, plus one new file `desktop/gpui/src/workspace/runs.rs`.

1. **Run ids.** Add `id: u64` to `ActiveChat`, taken from a counter on `Workspace`. The receive loop in `send` captures its run's id.
2. **A small run store**, in `workspace/runs.rs`, with no GPUI types in it so it can be unit tested:
   ```rust
   pub(super) const MAX_BACKGROUND: usize = 3;
   pub(super) struct Runs<T> { pub shown: Option<T>, background: Vec<T> }
   ```
   with these methods. Take the run's id and session through a small trait or closures, whichever reads simpler:
   - `park(&mut self) -> Result<(), String>`: moves `shown` into `background`. Errors with the Tauri text above (use `MAX_BACKGROUND` in it) when 3 are already there, or with "Wait until the chat has started." when the shown run has no session yet. Leaves `shown` in place on error.
   - `take(&mut self, session: &Path) -> Option<T>`: removes and returns the background run for that session.
   - `get_mut(&mut self, id) -> Option<(&mut T, bool)>`: finds a run by id in `shown` or `background`. The bool says whether it's shown.
   - `remove(&mut self, id) -> Option<(T, bool)>`: the same, but removes it.
   - `working(&self) -> impl Iterator<Item = &Path>`: the sessions of every run, shown or not. Step 1D uses this.

   Replace `active: Option<ActiveChat>` with `runs: Runs<ActiveChat>`. Every `self.active` read becomes `self.runs.shown`. Grep for `active` in `workspace.rs` and `workspace/*.rs` and change every use, not just the ones in `send`.
3. **Leaving a running chat.** In `open`, `new_chat` and `show_standalone`, where they now return early on `self.active.is_some()`: call `runs.park()` instead. On error, show the message as the composer notice and stop. On success:
   - clear `self.activity`
   - call `composer.finished(None, ..)` so the composer leaves its running state but keeps the draft
   - carry on with the open or new chat as normal.
   `choosing_project` and the other early returns stay as they are.
4. **Opening a working chat.** When parking, move `self.selected` into the run (`ActiveChat.view`), and reload the chat list so a parked new chat gets its sidebar row. In `open(path)`: if `runs.take(&path)` returns a run, make it `runs.shown`, put its saved `view` back as `self.selected`, restart the activity spinner (`begin_activity`) and call `composer.started`. Don't reload the chat from disk: the engine has already saved the prompt and finished steps there, and the live transcript would show them a second time.
5. **Routing events.** In the receive loop, replace `let Some(active) = &mut workspace.active` with `runs.get_mut(id)`. Updates that change the run (`Text`, `User`, `AssistantDone`, `ToolStarted`, `ToolDone`, `Queue`, `Thinking`, `Session`) always go to that run. Updates that change the screen (`Accepted`'s composer call, `QueueReply`, `Notice`, `Rejected`, `AccountLimit`, `Waiting`, `Compacting`, activity phase, scrolling) only apply when the run is shown.
6. **Finishing.** On `Update::Finished`, `runs.remove(id)`:
   - Shown: run the current `finish` as it is.
   - Background: replace `self.chats` with the new list when the run's folder is the open folder, and keep `self.selected` and the composer untouched. If the run failed, keep the error in a `HashMap<PathBuf, String>` on `Workspace` and show it as the composer notice the next time that chat opens, then remove it.
7. **Stop.** `Action::Stop` stops only `runs.shown`.

Don't add a sidebar indicator here. That's step 1D.

## What it looks like

Draw only what each screen holds right after the action. No new panels, badges or banners in this step.

**1. A run is going in chat A, and you click chat B.** Chat B opens as it does today: its saved messages and an idle composer with its own model. Chat A's reply keeps streaming where nobody sees it. The sidebar looks the same as before (the spinner comes in 1D).

```
 Chats                 │  Chat B
  Chat A               │  ...chat B's saved messages...
 > Chat B              │
                       │ ┌──────────────────────────────────────────┐
                       │ │ Message Hibi…                            │
                       │ │ +                     qwen3.7-max  Off (↑)│
                       │ └──────────────────────────────────────────┘
```

**2. Three runs are already in the background, and you click a fourth chat.** You stay on the running chat. The composer's notice line, the one that already shows errors above the box, says:

```
 3 sessions are already working in the background. Wait for one to finish, or stop this one first.
 ┌──────────────────────────────────────────┐
 │ Message Hibi…                            │
 │ +              qwen3.7-max  Off  ■  (↳)  │
 └──────────────────────────────────────────┘
```

The run on screen keeps going. Its Stop button (■) and queue button (↳) stay as they were.

**3. A new chat that hasn't got its session file yet, and you click away.** Same place, the notice says `Wait until the chat has started.` and nothing switches.

**4. You open chat A again while it's still working.** It looks exactly like a chat you never left: the saved messages, then the live reply streaming under them, the activity line ("Working…" with the flower spinner) and the composer in its running state with ■ and ↳.

**5. Chat A failed in the background, and you open it.** The chat shows as saved, and the composer's notice line shows the run's error text, the same way a failed run on screen shows it today.

## Tests

In `workspace/runs.rs`, `#[cfg(test)]`, using a tiny test struct with an id and an optional session:
- `park_moves_the_shown_run_to_the_background`
- `park_refuses_a_fourth_run_and_keeps_it_shown`, which also checks the error text
- `park_refuses_a_run_without_a_session`
- `take_brings_back_only_the_matching_session`
- `get_mut_and_remove_find_shown_and_background_runs_and_report_which`
- `working_lists_shown_and_background_sessions`

## Done when

- With a run going, clicking another chat or New chat opens it, and the first run keeps going.
- A fourth parked run is refused with the Tauri app's text, and you stay on the running chat.
- Opening a working chat shows its live reply as it streams, and Stop stops it.
- A background run that finishes refreshes the chat list and doesn't change the chat on screen.
- A background run that fails shows its error the next time you open that chat.
- Nothing reads or writes `workspace.active` any more.
