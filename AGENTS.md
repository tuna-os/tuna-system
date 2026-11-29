# AGENTS.md: agent guide for tuna-os/tuna-system

TunaOS System is one point-and-click app for the image version, updates, rollback
and disk protection. It is the same on every desktop. The user never needs a
terminal. [`README.md`](README.md) says what the app does today and how it works.

The canonical agent rules for the tuna-os organization are in the
[AGENTS.md of tuna-os/tunaOS](https://github.com/tuna-os/tunaOS/blob/main/AGENTS.md).
Read it first. This file keeps only what is specific to this repository.

## Build and test

Run `just check` before every commit. CI runs the same recipe. `just screenshots`
draws every page headless. `just demo` opens the app against the scripted test
helper.

## Keep docs and the website up to date

A change that alters what the app does, a page, a screen or its availability is
not done until the docs say so. Update them in the same PR. Or open a linked PR at
once and name it in the first PR.

| Fact | Where |
|---|---|
| What the app does today, how it works, files for an image | `README.md` |
| Status and priorities | `ROADMAP.md` |
| Pictures of the pages | `docs/screenshots/`. Take them again from the CI `screenshots` artifact. |
| Design and reasons | `docs/SYSTEM-GUI.md` in tuna-os/tunaOS |
| Website pages and the install guide | tuna-os/docs |

When a page changes, replace its picture. Never leave a picture that shows an old
screen. Open each new picture and look at it first. State the CI run id of the
pictures in the README.

`ROADMAP.md` and `docs/SYSTEM-GUI.md` say that no image ships the app yet. Change
both, and the README, on the day an image ships it.

## Rules

- A claim counts only with a run id. Mark each unproven item as unproven. Use
  "proven", "unproven" and "not run".
- Every text for the user uses plain words. It names no terminal command.
- A publish (a Flatpak, a release or an image) needs the owner's explicit OK for
  each request.
- Never bypass a check. Never force-push. Merge through the merge queue.
- Do not touch secrets, environments, signature keys or package visibility.
- Never post to another organization. Write the draft for the owner.
- Never raise `.ste-budget`. It is 0 here. Run `ste-lint.mjs` on your prose.
- A test must not pin the text of a sentence.
- The fish emoji (Noto Emoji) is the app icon.
