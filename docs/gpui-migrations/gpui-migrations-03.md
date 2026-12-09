# Phase 3: app info, privacy and WSL

| Feature | Svelte desktop | To do in GPUI |
|---|---|---|
| Update banner | `UpdateBanner.svelte`: says when a newer version is out and links to it | The same banner, using the same update check |
| About | `About.svelte`: app version and links | An About section in Settings |
| Privacy | `Privacy.svelte`: the training opt-out (`training_denied`, `set_training_denied`) | A Privacy section in Settings with the same switch, saved through the same engine call |
| WSL (Windows) | Connect to WSL, pick a distro when there's more than one, open the distro's home folder (`wsl_connect`, `wsl_distros`, `wsl_home`, `App.svelte` title bar) | The same controls in the GPUI title bar or project picker, Windows only |

## Done when

- Settings in GPUI has About and Privacy.
- A Windows build can open a project inside WSL.
