# Phase 6: Canvas

This is the largest phase. `Canvas.svelte` is 760 lines and `board.svelte.ts` holds the board state. It needs phase 4 (ElevenLabs).

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Model picker for a card | `Models.svelte` opened with `onpick` picks a model for one card without changing the chat's model (`Canvas.svelte:595`) | Let the composer's model picker (`composer/picker.rs`) open in a pick mode that returns the model instead of selecting it. Moved here from phase 1 |
| Canvas sessions | Sessions are `chat` or `canvas`. Canvas sessions open on the Canvas page (`App.svelte`, `sessionKind`) | Create and open canvas sessions, and switch between their canvas and conversation |
| Board | Cards you can move, joined to a parent card; saved per session (`canvas_store`, `canvas_load`) | A board view with the same cards, saved through the same calls |
| Card kinds | Video, image, speech, frames, storyboard, preview, questions | Each kind as its own view |
| Engine events | `storyboard`, `video_preview`, `analyze_video` and `text_to_speech` open or fill cards (`canvasEvent`) | Handle the same events in canvas sessions only |
| References and styles | `canvas_read_reference`, `canvas_save_reference`, `canvas_styles` | The same, with pickers for reference files |
| Preview | `canvas_preview`, the HyperFrames preview server | Show the preview card. Use the phase 5 pane if it can show a page |
| Video engine | Download engine button, `video_engine_status`, `video_engine_install` | The same button and progress |

## What it looks like

The canvas is a page of its own that replaces the chat area for canvas sessions. Cards sit on a board you can pan. A card joined to a parent has a curved line from the parent's right edge to its own left edge, with a small dot at each end.

```
                                                                  [ New + ]
 ┌ [video] Video ⌄ ───────────── x ┐        ┌ [layout] Storyboard · 6 scenes ⟳ x ┐
 │ Describe the video               │●──────●│ 1  scene text…            ⟳  x      │
 │                                  │        │ 2  scene text…            ⟳  x      │
 │ [img] ref.png x                  │        │                   [✓ Make video]   │
 │ style ⌄   qwen3.7-max ⌄   [Write script] (↑) │ └────────────────────────────────────┘
 └──────────────────────────────────┘
```

Board:
- Top right, a primary `New +` button that adds a card.
- If the video engine isn't installed, that button is replaced by `[download] Download engine` with grey `Needed once for video. About 250 MB.` under it. While downloading it shows a spinner and the step with its percent, for example `Downloading Chrome 42%`.
- Empty board: grey `Click New at the top right to add a card.`

Every card has an `x` at its top right that removes it. Each kind has its own header with a 14 px icon:

| Card | Header | Body and buttons |
|---|---|---|
| Video, Image, Text to speech | A menu that switches the kind: `video` Video, `image` Image, `mic` Text to speech | A text box with the placeholder `Describe the video`, `Describe the image` or `Type the text to read aloud`. Reference chips under it (12 px `image`/`video` icon, name, `x`). A style picker, a model picker (opens the phase 1 picker in pick mode), then `Write script` (video without a script yet) and the round send button. While it runs, a `■ Stop` button |
| Frames | `image` Frames · title | A row of frame thumbnails. Clicking one toggles whether it's used as a style reference, and an unused one is dimmed |
| The agent has a question | `message-square` | Each question with its options as pill buttons plus `Other…`, then `Skip` and `✓ Confirm` |
| Storyboard | `layout` + title + `⟳` redo all | Numbered scenes, each with `⟳` redo and `x` remove, then `✓ Make video` |
| Video preview | `play` Video preview + `⟳` reload | The preview player, then links `Add the voiceover` and `Fix the timing` when they apply, a follow-up box with mode pills, and `download Render` (`Render again` once rendered) with `Open` for the finished file |
| Text to speech, script | `mic` Text to speech + `⟳` redo script | The script text, then `✓ Confirm script` (`Confirmed` once locked) and voice and model pickers from phase 4. When ElevenLabs isn't connected: `Connect ElevenLabs to make audio. Open Connectors` |

Under every card, a grey status line when there is one, with `Continue` after it when the run stopped part way.

Copy the exact labels and tooltips from `Canvas.svelte`. The ones above are taken from it.

## Done when

- A video can be made from start to finish in GPUI: script, voice, storyboard, preview and render.
- After phase 6, the Svelte desktop app has nothing GPUI lacks, and the plan to retire it can start.
