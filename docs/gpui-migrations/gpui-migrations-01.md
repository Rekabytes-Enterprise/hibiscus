# Phase 1: finish the partial features

GPUI already has each of these, but only part of it. Finishing them first gives GPUI everyday chat parity before any new screens are built.

| Feature | Svelte desktop | GPUI today | To do |
|---|---|---|---|
| `/compact` | Typing `/` suggests `/compact`; picking it fills `/compact ` (`Composer.svelte`, `suggestCompact`) | `/compact` works when typed in full (`chat_run.rs`) | Show the suggestion while the text is a prefix of `/compact`, and fill it in with Tab, Enter or a click |
| Paste into the composer | Pasted images and PDFs become attachments (`Composer.svelte`, `onpaste`). Other pastes stay text | File picker only (`attachments.rs`). Paste is text only | Read clipboard images and files on paste and attach them through the same path as the file picker |
| Background runs | Switching sessions keeps the old run going (`park_project`), and its events arrive through `engine-background` until you open it again. `close_project` closes the folder | Not confirmed. Check whether switching chats stops the running turn | Keep a running session's engine alive when you switch away, show it as running in the sidebar, and replay its events when you open it again. Add closing a project |
| Model list | Full list with a tab per provider and search (`Models.svelte`). Also used to pick a model for something else without changing the chat's model (`onpick`) | Picker in the composer (`composer/picker.rs`) | Add provider tabs and search to the picker. Let it be opened to pick a model for another setting, which later phases need |

## Done when

- Each row works the same as in the Svelte app.
- Each has a test next to the code, as the existing GPUI files do.
- The Svelte app doesn't change.
