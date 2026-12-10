# Phase 3: app info, privacy and WSL

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Update banner | `UpdateBanner.svelte`: says when a newer version is out and links to it. Restarting first stops every engine (`close_project`, `App.svelte:1171`) | The same banner, using the same update check. Stop every run, shown and in the background, before the restart. Moved here from phase 1 |
| About | `About.svelte`: app version and links | An About section in Settings |
| Privacy | `Privacy.svelte`: the training opt-out (`training_denied`, `set_training_denied`) | A Privacy section in Settings with the same switch, saved through the same engine call |
| WSL (Windows) | Connect to WSL, pick a distro when there's more than one, open the distro's home folder (`wsl_connect`, `wsl_distros`, `wsl_home`, `App.svelte` title bar) | The same controls in the GPUI title bar or project picker, Windows only |

## What it looks like

### Update banner

One row in the sidebar, directly above the profile button. Not a banner across the window.

```
 Chats
  ...
 ─────────────────────────────────────
  Relaunch to update to 0.4.21  →   ↗  x
 ─────────────────────────────────────
  (avatar) Khairul                   ⌄
```

- The text and `→` are one button that installs and relaunches. While a run is going it's disabled with the tooltip `Wait for the running sessions to finish`.
- `↗` opens the GitHub release page. `x` dismisses this version.
- While installing, the row shows only text, no buttons: `Downloading… 42%`, then `Installing…`.
- If it failed: `Update failed. Try again`, and the row turns red. The tooltip has the error.
Text comes from `status()` in `desktop/src/lib/update.ts`. Copy it exactly.

### About (in Settings)

```
 About
 ┌ Latest release ───────────────┐ ┌ Installed ──────┐ ┌ In this release ─┐
 │ ⚡ Latest release             │ │ v0.4.20         │ │ 7 changes         │
 │ v0.4.21   10 Dec 2026         │ │ [✓ Up to date]  │ │ [4 fixed][3 added]│
 │ [Fixed] • item                │ │ Release notes   │ │ 58 releases in    │
 │         • item                │ │ on GitHub ↗     │ │ total             │
 └───────────────────────────────┘ └─────────────────┘ └───────────────────┘
 Earlier releases
 ┌ v0.4.20   3 Dec 2026 · 5 changes                                   ⌄ ┐
 ┌ v0.4.19   28 Nov 2026 · 2 changes                                  ⌄ ┐
```

Three tiles in a row, then a list of earlier releases that open and close. The data comes from the same changelog the Svelte app reads (`desktop/src/lib/changelog.ts`). When the installed version is older, the pill reads `v0.4.21 is out` instead of `Up to date`.

### Privacy (in Settings)

```
 Privacy
 ┌──────────────────────────────────────────────────────────────┐
 │ Don't let providers train on my prompts                  [ ●]│
 │ OpenRouter only uses providers that don't store or train on  │
 │ your prompts. Some free models may become unavailable.       │
 │ Applies to the terminal app too.                             │
 └──────────────────────────────────────────────────────────────┘
 Privacy Policy
 ...the policy text as markdown...
```

The switch is disabled while saving. A failed save shows the error in red under the box. The policy text is `PRIVACY` from `desktop/src/lib/legal.ts`.

### WSL (Windows only)

A 16 px `terminal` icon button in the title bar, right side, only on Windows and only with a project open:
- One distro: clicking connects. Tooltip `Connect to WSL (Ubuntu)`. When connected the icon is highlighted, with tooltip `WSL: Ubuntu. Click to disconnect`.
- Several distros: clicking opens a menu listing them, plus `Disconnect` when connected.
- A project already inside WSL: the icon is highlighted and not clickable, with tooltip `In WSL: <path>`.

## Done when

- Settings in GPUI has About and Privacy.
- A Windows build can open a project inside WSL.
