# Step 1B: report the session file when a run starts

Commit message: `feat(desktop): report the session file when a GPUI run starts`

Needs: nothing. Follow the rules in [gpui-migrations-01.md](gpui-migrations-01.md).

## Why

Step 1C keeps a run going when you open another chat, and has to know which saved session the run belongs to. Today GPUI only learns the session file when the run ends: `chat_run::run` sends `get_state` after the turn and reads `data.sessionFile` (`desktop/gpui/src/chat_run.rs`, near line 488). For a new chat, nothing knows the path while the turn runs.

The Svelte app has the path from the moment the engine opens (`sessionFile` in `App.svelte`) and parks the run under it (`parkProject(sessionFile)`).

## What to build

Files: `desktop/gpui/src/chat_run.rs`, `desktop/gpui/src/workspace.rs`.

1. Add `Update::Session(PathBuf)` to `chat_run::Update`.
2. In `chat_run::run`, after `Engine::start` and before the prompt is sent, call `request(&mut engine, json!({"type":"get_state"}), Duration::from_secs(5))` and read `sessionFile`. If it's a string, send `Update::Session(path)`.
   - A new session may not have a file yet at this point. Check what the engine returns. If `sessionFile` is null before the first prompt, send `get_state` again right after `Update::Accepted` and send `Update::Session` then. Send it once per run, not on every accepted message.
3. Move the `sessionFile` parsing into one function, for example `fn session_file(state: &Value) -> Option<PathBuf>`, and use it both here and in the existing end-of-run lookup. Don't parse it twice in two styles.
4. In `workspace.rs`, add `session: Option<PathBuf>` to `ActiveChat`. Set it to the selected chat's path in `send` (`self.selected`), and overwrite it when `Update::Session` arrives.
5. Don't change anything else in this step. Switching chats stays blocked while a run is active. Step 1C changes that.

## What it looks like

Nothing on screen changes in this step. The chat, the composer and the sidebar look exactly as they do before it. The new path is only data for step 1C.

## Tests

In `chat_run.rs`, `#[cfg(test)]`:
- `session_file_is_read_from_get_state`: `session_file(&json!({"sessionFile":"/a/b.jsonl"}))` gives `Some("/a/b.jsonl")`. `{"sessionFile":null}` and `{}` give `None`.

If the repository's engine test helpers can start a real engine without a provider (see `tests/native_runtime.rs` in the root crate), add a test that a new run sends `Update::Session` before `Update::Finished`. If they can't, write in the commit body that this path has no test and why.

## Done when

- Every run sends `Update::Session` once, with the path of the session it writes to, before the run finishes.
- `ActiveChat.session` holds that path while the run is going.
- The end-of-run lookup uses the same `session_file` function.
- Nothing visible changes in the app.
