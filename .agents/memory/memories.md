# Hibiscus — Memory

Project memories for agents working on this repo. Instructions live in `AGENTS.md`;
this file holds facts, decisions and traps. Rewrite entries when they change —
don't stack "update:" bullets.

## Competitor note: "OpenBot"

The name resolves to at least six unrelated projects, so never answer an
"openbot" question without saying which one. The Hibiscus-shaped one is
`nightly-labs/openbot` (openbot.run) — an Electron + SolidJS desktop workspace
that orchestrates OTHER vendors' agents (Codex App Server over stdio JSONL,
Claude Agent SDK, ACP agents, pinned provider CLIs under its own
provider-runtimes store). It is licensed PolyForm Noncommercial 1.0.0, which its
own guide states is not OSI-approved, and it sells commercial licenses — so read
it for product ideas, never port or vendor its code. The MIT-licensed lookalike
is `CopilotKit/OpenBot`, an embeddable in-product assistant, a different market.
[2026-12-09]

### OpenBot's web search (read from `main` source, not marketing)

`openbot.web_search` is NOT its own index or a paid search API: `AgentService.#searchWeb`
spins up a side Codex thread in `"webSearch"` mode on the user's local Codex sign-in and
OpenAI does the searching, returning a short answer plus source URLs. Design points worth
copying as ideas (not code): the tool is withheld from the 13 providers that search natively
(`OWN_WEB_SEARCH_PROVIDERS` in `agent/tool-catalog.ts`); the side session forces reasoning
effort `low` and strips permission/env/collaboration/skill prompt text; the schema is one
trimmed `query` string whose description says "one question per call" and redirects page
reading to `openbot_browser`; the call is raced against the abort signal; failures map to
distinct messages (needs Codex sign-in, busy/no spare client, did not finish). Their own
bench found ~13,500 input tokens and 9.5-12 s per search vs 4-6 s inline, so provider-native
search stays. Third-party search (Brave/Exa/Tavily/You/SearchAtlas) is a separate MCP-connector
plugin path with the API key as one env var. [2026-12-09]

### OpenBot's auto posting (routines), read from `main` source

Three separate surfaces, don't conflate them: **routines** post into a channel/thread,
**workflow nodes** post to Telegram/Slack/Discord (`reply|post|react`), and **external
social** (X, LinkedIn, Instagram, TikTok) is only the Postiz/trypost MCP plugins. A routine
run posts an ordinary message from a synthetic actor `routine:<id>` named after the routine
(`recipientAgentId: null`, `operationId: channel-routine-run:<runId>`, `origin.kind =
"routine"`), under `Effect.uninterruptible`, and withdraws it if the routine was deleted
mid-flight — so automation reuses the message pipeline instead of bypassing it. Scheduling is
a `nextRunAt` re-check before firing (no double-fire), missed occurrences collapse to one
skipped record, overlap is skipped while a live run exists, and `resumePendingRuns` replays
after restart by idempotency key. The anti-spam layer is the part worth stealing as an idea:
scheduled/script/webhook runs are "quiet", the model gets `routine_no_update` ("Write no text
before or with it; OpenBot sends no notification") plus `[[no-update]]`, and filler prose and
work notes get retyped or dropped; a `checkScript` can print `{"wakeAgent": false}` to skip
the turn before any model call. Guard rails: minimum 3-minute interval, `PERSON_ONLY` blocks
create/update/delete/pause/cancel from inside a routine run, `limitPolicy wait|skip` for
provider usage limits, `missedPolicy skip|run-once`. Approval auto-grant is not exposed — the
policy setter's type only accepts `autoApprove: false`. [2026-12-09]

## Facts
- GPUI desktop work: worktree /private/tmp/hibiscus-gpui-desktop, branch
  codex/gpui-desktop. Run with `desktop/gpui/dev.sh` (rebuilds, kills only this
  dev bundle, relaunches HibiWorkspace.app).
- Model/effort picker: desktop/gpui/src/composer/picker.rs — 272px panel, 240px
  track centred, 224×24 row of equal flex_1 segment cells, white pill painted
  inside cells, 32px round knob with drop shadow riding the pill edge, eased
  glide between levels.
- Working indicator lives with the active Hibi reply. Before text arrives,
  the flower and phase appear on a Hibi line in the transcript. During streaming
  they sit beside the reply label. The chat title stays in the window header.
  The indicator uses the theme colour,
  click = stop. Phases: Thinking… / Working… / Reading… / Editing… /
  Searching… / Running command… / Browsing… / Waiting….
- GPUI desktop uses GPUI Kit 0.13.0 with its matching gpui-pre 0.3.16
  snapshot and Rust 1.100.1. Use Kit TextView for live and saved reply
  Markdown, including lists and inline formatting. The transcript keeps its
  own two-axis scroll container for wide and tall tables.
- That stack is an UNCOMMITTED backend swap. At HEAD `desktop/gpui` is still on
  Zed's own `gpui =0.2.2` + `gpui-component =0.5.1` plus a `[patch.crates-io]`
  block pulling gpui from longbridge/gpui-component rev 9b965b68; the working
  tree switches the dep to `package = "gpui-pre"` and drops the patch, crossing
  17 gpui-component releases (0.5.1 -> 0.13.0). gpui-pre 0.3.16 is a snapshot of
  Zed commit 344bcda (2026-12-06), republished by Longbridge, not Zed.
  `desktop/gpui/rust-toolchain.toml` carries the 1.100.1 pin but is untracked;
  core CI pins 1.99.1 and local default stable is 1.93.1, so core
  `clippy -D warnings` was proven on an older compiler than CI uses.
  RESOLVED: `runtime_shaders` was NOT dropped. It moved one level down into the
  Apple platform crate and is forwarded upward
  (`gpui-pre-apple` -> `gpui-pre-macos` -> `gpui-pre-platform` -> Kit/component).
  `gpui-pre-apple/build.rs` compiles `shaders.metallib` at build time when the
  feature is OFF, and stitches `shaders.metal` into the binary when ON;
  `metal_renderer.rs` picks `newLibraryWithData_error` vs
  `newLibraryWithSource_options_error` on that same cfg. Our `target/debug`
  contains `stitched_shaders.metal` and no `.metallib`, so this workspace built
  with runtime shaders ON. No code change is needed for the swap.
- GPUI Kit 0.12.0 -> 0.13.0 is 99 commits (#4236..#4409). The ones that touch
  this app: text #4370 stops carrying a TextView's shaped text across frames
  under gpui-pre (fixes wrong-width wrapping in `uniform_list`, ~26ms -> 16ms
  scroll), text #4397 hit-tests a TextView against its Markdown source, text
  #4307 stops a panic when a wrap lands inside a multi-byte character, markdown
  #4263 marks inline code/kbd/link/ins/var HTML tags, table #4308 adds
  `Table::id` so sibling tables keep separate element ids, theme #4298 stops
  capping selection.background alpha at 0.3, text #4393 numbers Markdown
  footnotes. Do NOT cite Kit commit titles from memory; re-read the saved
  compare JSON.
- GPUI uses one Hibi reply label per turn. Leading tools sit below that label
  and before the first reply text, while tools between text stay in order.
  Only consecutive calls share a summary. Use right and down chevrons.
  Live and saved chats share the rows for targets, duration, output and diffs.
- Session rename/delete live in a per-row `⋯` popover menu in BOTH session
  lists (sidebar recent chats and the project Sessions page), via the shared
  `Workspace::session_menu_button`.

## Decisions
- 2026-12-08: Project memories live in `.agents/memory/memories.md`, pointed to
  by a "Project memory" section in `AGENTS.md` (option B: instructions and
  memories in separate files). Entries are rewritten in place, never appended
  as "update:" bullets.
- 2026-12-08: Activity indicator uses the TUI's exact spinner (FLOWERS
  ✿❀✾❁, 320ms tick) but colours come from `cx.theme().colors.accent`, not the
  TUI's hardcoded brand pink — desktop follows the GPUI theme.
- 2026-12-08: Open-menu state keyed by `(list, row index)`, not chat path —
  the same chat appears in two lists and a path key opened both menus at once.

## Traps
- 2026-12-08 — the memory-location argument. Owner said "update the projects
  memories." I drafted into `.pi/memory.md` because a global skill defines that
  convention, then offered the memo system and other outside locations. Owner:
  "did i asked you to use memo system? did i asked you to read memory from
  outside of the projects?" The lesson:
  - The owner's words set the scope. "Project memories" meant inside this
    project — full stop. Don't import conventions, tools or locations the
    owner didn't name in this conversation.
  - When a loaded skill or global convention suggests a location the owner
    didn't ask for, that's a suggestion to ASK, not a licence to draft there.
  - One clarifying question ("where in the project?") would have cost less
    than three rounds of pushback.
- 2026-12-08 — GPUI slider saga, the argument itself. What the owner said vs
  what I did:
  - "Make the slider smooth and accurate" → meant the pill's horizontal
    spacing vs the mockup; I rebuilt thumb width math and animation instead.
  - "This is the new build" → I twice insisted the screenshots were stale.
    The owner's eyes on the live app beat my assumptions about my code. Never
    argue a user observation away; re-verify my assumptions against the code.
  - "The issue is not about fat, it's the full width, left right spacing" →
    I had spent two rounds on the vertical fill ratio. Check WHICH AXIS or
    property the complaint is about before touching anything.
  - "Add the fucking dot" → I added a grey segment dot; they meant the
    slider's knob/handle. When a term is ambiguous mid-frustration, confirm
    the referent in one line before coding.
- 2026-12-08 — the `⋯` menu: two failed first fixes, one root habit.
  - First fix targeted `project_sessions()` (the Sessions PAGE) while the
    owner was looking at the sidebar recent-chats rows — a different code
    path in `Workspace::render()`. Same data, two renderers; fixing one list
    is not fixing "sessions". Wire shared UI into EVERY list that renders the
    concept, and when the owner says "I don't see X", first confirm which
    view they're actually in.
  - The centering fix failed because I assumed a container problem (added
    fixed widths, flex-none, items_center — already correct). The real bug
    was inside the button: `…` (U+2026) renders on the text baseline, so no
    container centring moves it. Use `⋯` (U+22EF, midline ellipsis) for icon
    dots.
  - Shared lesson: both misses came from fixing what I ASSUMED instead of
    verifying what the owner was looking at — the same misread pattern as the
    slider saga. Diagnose before prescribing.
- 2026-12-08 — gpui-component Popover `.content()` re-runs on EVERY render
  (docs say so). Creating an entity inside it (`cx.entity()`) allocates fresh
  state per repaint and causes a flicker loop — that was the model-list
  flicker. Drive `open` from view state and dismiss by clearing that state.
- 2026-12-08 — gpui 0.2.2 sizing: `h_full`/`w_full`/`relative()` percentages
  inside a padded container resolve against the border box; the padding inset
  is ignored and children overflow flush. Use explicit px sizes in fixed,
  centred boxes (mx_auto / items_center / justify_center) instead of
  padding + percentages.
- 2026-12-08 — gpui API: div `.tooltip()` needs a closure returning
  `Entity<Tooltip>` (Button's takes a string); `Option<Div>` needs
  `.children()` not `.child()`; `ElementId` only accepts `(&str, usize)` pairs,
  so fold multi-part ids into one number.
- 2026-12-08 — Launch the native dev desktop with `sh desktop/gpui/dev.sh`
  from the REPO ROOT of the `codex/gpui-desktop` worktree
  (`/private/tmp/hibiscus-gpui-desktop`), never from `desktop/gpui`. With no
  argument dev.sh opens `$PWD` as the project, so launching from the crate dir
  lists a bogus "gpui" project with stray chats in the sidebar. The native GPUI
  desktop only exists on that worktree branch, not on `dev`.
- 2026-12-08 — Nested scroll in gpui: every scroll container under the pointer  moves on the same wheel event (bubble phase, no stop_propagation), so an
  inline box inside the transcript drags the chat with it. Fix: the box tracks
  a ScrollHandle and `.on_scroll` stops propagation only while it still has
  room that way (`transcript::scroll_box`). The handle MUST persist across
  redraws (use_keyed_state): GPUI stores a tracked box's offset IN the handle,
  so a fresh handle per render resets the box to the top. A box's own scroll
  handler runs before its on_scroll listener, so read offset minus the event
  delta to see whether the box actually moved.
- 2026-12-09 — gpui keys: an action binding is resolved BEFORE any `on_key_down`
  listener, so an ancestor listener cannot override a widget's own key. The
  input binds `tab` to IndentInline in context `Input`. To take Tab only while a
  suggestion shows, add a more specific binding with a context predicate
  (`HibiComposer && compact_suggested`) and put that flag in the view's
  `key_context` while it applies. `HibiComposer > Input && compact_suggested`
  and `Input && compact_suggested` both failed to match; the plain ancestor
  context plus predicate worked. A bound key is consumed even when no view
  handles the action, so never bind a key globally just to handle it sometimes.
- 2026-12-09 — RESOLVED: reasoning prose painted ungated during live runs. Cause:
  `chat_run::message_text` concatenated the `text` field of every content block,
  and thinking blocks carry their prose in `text` too; at message_end
  `finish_assistant` replaces the streamed reply with that string, so reasoning
  entered the chat as reply text exactly when the phase left "Thinking…". Fix:
  filter to `type == "text"`; regression test
  `finished_message_text_never_carries_reasoning_into_the_reply`. Diagnosed from
  two screenshots at different run phases, not from code reading. The earlier
  queued/steered resets were unrelated guesses; see lesson.md #12-#14.
