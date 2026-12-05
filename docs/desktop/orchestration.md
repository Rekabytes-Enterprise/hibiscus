# Orchestration page (draft)

Status: **idea, not started.** Nothing here is built. This page records the
design so far, so the build can start from it.

Back to the [desktop plan](README.md).

## The idea

One model plans a task and hands its parts to other models: one reads the
code, one writes it, one checks it. You set up that team once, and it runs on
its own page in the app, apart from normal chats.

## Decisions so far

- **Chat stays as it is.** The model picker under the chat composer is for
  chatting and normal coding with one model. It is never the orchestrator and
  never its default. Changing it never changes the team.
- **The team is set once, in Settings.** The orchestrator and each role's
  model live in one Settings section and apply to every orchestration run.
  There are no per-session copies and no overrides.
- **Orchestration has its own page**, like Canvas, with its own sidebar entry.
  That page has no model picker. Because each page shows only its own model,
  the chat model and the orchestrator can never look like they conflict.
- **You pick per task.** Plain chat or coding goes to the chat page. A bigger
  job you want the team on goes to the Orchestration page.

## Roles

| Role | Does | Tools |
|---|---|---|
| Orchestrator | Plans the task, hands out steps, sums up the result | `delegate`, `goal`, read-only tools |
| Explorer | Reads and searches the code, reports what it found | `read`, `grep`, `glob`, `session_search` |
| Coder | Writes and edits code, runs commands and tests | `read`, `grep`, `glob`, `write`, `edit`, `bash` |
| Reviewer | Checks the Coder's work and reports problems | `read`, `grep`, `glob`, `bash` (no edits) |

A role set to **None** means the orchestrator does that part itself.

A cheap or local model fits the Explorer well, because exploring reads many
files and uses the most tokens. For example, a local model served on the home
network with Add local AI.

## Settings section

```
Orchestration
  Orchestrator   [ GPT Sol 6.2      ▾ ]   plans and hands out work
  Coder          [ Kimi K3          ▾ ]   writes and edits code
  Explorer       [ ornith (local)   ▾ ]   reads and searches, can't edit
  Reviewer       [ GPT Sol 6.2      ▾ ]   checks the work, can't edit
                 [ None ] on a role means the orchestrator does that part itself
```

Each dropdown lists the same models as the chat model picker. Each role may
later get its own reasoning level beside its model.

## The page

```
┌──────────────┬──────────────────────────────────────────────┬─────────────────────┐
│ + New chat   │  Orchestration                               │  Team               │
│ Canvas       │                                              │                     │
│ Orchestration│  ┌────────────────────────────────────────┐  │  Orchestrator       │
│              │  │ Team: GPT Sol 6.2 leads                │  │  GPT Sol 6.2        │
│ ── Runs ──   │  │ Coder Kimi K3 · Explorer ornith ·      │  │  ● planning         │
│ Login page   │  │ Reviewer GPT Sol 6.2     Change in ⚙   │  │                     │
│ Fix tests    │  └────────────────────────────────────────┘  │  Explorer           │
│              │                                              │  ornith (local)     │
│              │  You                                         │  ✓ done · 41s       │
│              │  Build the login page with email + password  │                     │
│              │                                              │  Coder              │
│              │  Orchestrator · GPT Sol 6.2                  │  Kimi K3            │
│              │  Plan                                        │  ● writing code     │
│              │   1. Find how auth works now   → Explorer ✓  │                     │
│              │   2. Write the login form      → Coder   ●   │  Reviewer           │
│              │   3. Check it                  → Reviewer ○  │  GPT Sol 6.2        │
│              │                                              │  ○ waiting          │
│              │  ▸ Explorer · ornith          ✓ 41s          │                     │
│              │    Found auth in src/auth.ts, no login yet   │  ─────────────────  │
│              │                                              │  Tokens             │
│              │  ▾ Coder · Kimi K3            ● 1m 12s       │  Orchestrator  8K   │
│              │    Edited src/Login.svelte                   │  Explorer     52K   │
│              │    Edited src/auth.ts                        │  Coder        31K   │
│              │    Running npm test…                [Stop]   │  Reviewer      —    │
│              │                                              │                     │
│              │  ┌────────────────────────────────────────┐  │                     │
│              │  │ Describe the task…                     │  │                     │
│              │  │                                  [ ↑ ] │  │                     │
│              │  └────────────────────────────────────────┘  │                     │
└──────────────┴──────────────────────────────────────────────┴─────────────────────┘

● working   ✓ done   ○ waiting
```

Where you see which model does what:

1. **Team line** above the conversation, in place of a model picker.
   Read-only. "Change in ⚙" opens the Orchestration section of Settings.
2. **The plan.** The orchestrator's first reply is a numbered plan. Each step
   names the role it went to, such as `→ Coder`, with its status.
3. **One block per handoff**, headed with the role and its model
   (`Coder · Kimi K3`), status and time. Open, it shows what that model did:
   files edited, commands run, its report. A running block has Stop.
4. **Team panel** on the right: each role, its model, what it is doing now,
   and tokens per role at the bottom, so you can see where the cost went.
5. **Runs** in the sidebar under Orchestration, kept apart from chats. You
   can open an old run and continue it, like a chat session.

## How it would run

- The orchestrator is a normal agent loop on its model, with one extra tool:
  `delegate { role, task }`.
- `delegate` starts a sub-agent: a separate agent loop on that role's model,
  with that role's tools, a short role prompt and the task as its first
  message. It does not see the orchestrator's conversation, only the task.
- When the sub-agent settles, its final message goes back to the
  orchestrator as the tool result. The orchestrator's context only holds
  results, not every file the sub-agent read.
- The engine sends events for each sub-agent (start, tool calls, output,
  settle, token usage), tagged with the role, so the page can draw the
  handoff blocks and the Team panel live.
- A run is saved like a session, with each sub-agent's messages stored next
  to it, so an old run opens with its blocks intact.

## Limits to decide

- **Depth:** sub-agents cannot delegate. Only the orchestrator has `delegate`.
- **At once:** how many sub-agents may run in parallel. Start with one at a
  time, which is simpler and keeps two Coders off the same files.
- **Steps:** each sub-agent gets its own step limit, separate from the
  orchestrator's.
- **Stop:** stopping the run stops the orchestrator and any running
  sub-agent. Stop on one block stops only that sub-agent, and the
  orchestrator gets "stopped by the user" as its result.
- **Background:** a run keeps going when you switch pages or sessions, like a
  chat turn does today.

## Open questions

- Should the Orchestration page reuse the chat view's components (messages,
  tool rows, composer) with a different header, or have its own? Reusing
  them is less code.
- Does a run work in one folder, like a chat session, or can it span several?
- What happens when a role's provider is down: stop the run, or let the
  orchestrator do that step itself?
- Should the CLI and TUI get orchestration too, or is it desktop-only at
  first?

## Build order

1. Engine: roles in `config.json`, the `delegate` tool, sub-agent loops and
   their events, with tests on a local HTTP fixture.
2. Settings: the Orchestration section.
3. The page: team line, plan, handoff blocks, composer without a picker.
4. Team panel with live status and tokens per role.
5. Runs in the sidebar, saved and reopened.
