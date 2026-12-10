# GPUI desktop migration

The plan for moving everything in the Svelte desktop app (`desktop/src`) to the native GPUI app (`desktop/gpui`). Each phase is one file and can ship on its own. The phases run in order, because later ones build on earlier ones. Canvas needs the ElevenLabs connector, for example.

Status: **phase 1 is built (steps 1A to 1D). Phase 2 is split into steps 2A to 2F, ready to build.** Later phases are drafts.

| Phase | File | What it covers |
|---|---|---|
| 1 | [gpui-migrations-01.md](gpui-migrations-01.md) | Paste attachments and background runs, in steps 1A to 1D |
| 2 | [gpui-migrations-02.md](gpui-migrations-02.md) | Small chat and app features, in steps 2A to 2F |
| 3 | [gpui-migrations-03.md](gpui-migrations-03.md) | App info, privacy and WSL |
| 4 | [gpui-migrations-04.md](gpui-migrations-04.md) | Connectors: ElevenLabs |
| 5 | [gpui-migrations-05.md](gpui-migrations-05.md) | Browser pane |
| 6 | [gpui-migrations-06.md](gpui-migrations-06.md) | Canvas |

Already in GPUI, so not in any phase:
- chat with streaming, tool rows, markdown and tables
- the queue and Send now
- the model and thinking picker
- attachments and PDFs
- `ask_user` questions
- providers: ChatGPT plan, API keys, Local AI with detection
- the Rooxcode account
- the session list, rename and delete
- git changes and diffs
- the Tasks and Details panels
- the pixel avatar

GPUI also has two things the Svelte app doesn't: session search and a memory scope for each project.

The comparison behind this plan came from reading both codebases. Neither app was run for it.
