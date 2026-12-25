# VION Chat: context for coding agents (OpenCode, Claude Code)

Read `PLAN.md` for status and next steps, `README.md` for setup.

## What it is
A single-user web chat, used daily from a phone, to a model running in LM Studio on the owner's Windows laptop.
The model is Qwen for now but may change, so the app is named VION Chat and never names a model in its texts.
It is a separate project from the owner's older VION repo.
Main use: upload images and documents for review or assessment. UX reference: Claude and ChatGPT.
Reply to the owner in Indonesian with English technical terms, short and simple.

## Decisions (do not change without asking)
- No Hermes and no agent tools: the server only chats. It must never run commands or read files on the laptop.
- The owner opens only the github.io address. Tailscale Funnel is the hidden link to the laptop.
- Chats stay in SQLite on the laptop (`data/`), never in Git or on GitHub Pages.
- LM Studio stays on localhost. Only this server talks to it.
- No npm dependencies on the server and no build step for the UI. Libraries are files in `docs/vendor/`.
- The model is picked in the app from what LM Studio offers; the choice is saved in `data/`.
- Think is off by default (`reasoning_effort: "none"`): with it on, this model can spend 2000+ tokens before answering.
- Look: "Jakarta Blue", chosen by the owner: cobalt accent, Plus Jakarta Sans only (`docs/fonts/`, OFL). Keep text contrast above 4.5:1.
- Files are read in the browser: documents become text, images become JPEG up to 1600 px, and a scanned PDF
  becomes up to 10 page images.

## Code map
- `server/server.mjs`: everything on the server. Routes are in one `routes` table.
- `docs/app.js`: the whole UI. `docs/style.css`: colors are variables at the top, light and dark.
- `docs/export.js`: makes the .docx download, no library.
- `docs/config.js`: public server address, written by `server/publish.ps1`.
- `test/server.test.mjs`: server tests with a fake LM Studio.

## Rules
- Every route needs a session unless it has `open: true`. Password setup works only from the laptop.
- Model output goes through DOMPurify (`markdown()`); use `textContent` for everything else.
- An answer keeps generating when the phone disconnects; the UI reconnects through `/stream`.
- The repo is public: no passwords, tokens, chats or personal data in commits.
- Run `npm test` after a server change, and check the UI at 390 px and 1280 px wide.
