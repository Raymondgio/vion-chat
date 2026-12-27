# VION Chat: context for coding agents (OpenCode, Claude Code)

Read `PLAN.md` for status and next steps, `README.md` for setup.

## What it is
A small web chat (one owner, extra accounts possible), used daily from a phone, to a model running in LM Studio on the owner's Windows laptop.
The model is Qwen for now but may change, so the app is named VION Chat and never names a model in its texts.
It is a separate project from the owner's older VION repo.
Main use: upload images and documents for review or assessment. UX reference: Claude and ChatGPT.
Reply to the owner in Indonesian with English technical terms, short and simple.

## Decisions (do not change without asking)
- No Hermes and no agent tools: the server only chats. It must never run commands or read files on the laptop.
- The owner opens only the github.io address. Tailscale Funnel is the hidden link to the laptop.
- Chats stay in SQLite on the laptop (`data/`), never in Git or on GitHub Pages.
- LM Studio stays on localhost. Only this server talks to it.
- Server and UI are written in Rust (owner's choice, to keep it light). The only JavaScript left is `docs/pdf.js`
  with pdf.js in `docs/vendor/`, a two-line loader (`docs/app.js`), `sw.js` and `config.js`.
- GitHub Pages has no build step, so the built UI (`docs/pkg/`) is committed. No npm dependencies.
- The model is picked in the app from what LM Studio offers; the choice is saved in `data/`.
- Think is off by default (`reasoning_effort: "none"`): with it on, this model can spend 2000+ tokens before answering.
- Look: "Jakarta Blue", chosen by the owner: cobalt accent, Plus Jakarta Sans only (`docs/fonts/`, OFL). Keep text contrast above 4.5:1.
- Files are read in the browser: documents become text, images become JPEG up to 1600 px, and a scanned PDF
  becomes up to 10 page images.

## Code map
- `server-rs/src/`: `http.rs` routes and login, `model.rs` LM Studio and context, `db.rs` SQLite and backup, `skills.rs` skills and how one is picked.
- `ui-rs/src/`: `lib.rs` the whole UI, `files.rs` attachments, `markdown.rs`, `docx.rs` (read and write), `office.rs` (reads Excel and PowerPoint), `dom.rs`.
- `build-ui.sh`: builds `ui-rs/` into `docs/pkg/`. `docs/style.css`: colors are variables at the top.
- `docs/config.js`: public server address, written by `server/publish.ps1`.
- `test/server.test.mjs`: server tests with a fake LM Studio. `tools/real-model.mjs`: skill picking and speed with the real model, on the laptop only. `cargo test` in `ui-rs/`: UI safety tests.

## Rules
- Every route needs a session unless it has `open: true`. Password setup works only from the laptop.
- Model output goes through `markdown::render`, which shows raw HTML as text; use `set_text_content` for everything else.
- An answer keeps generating when the phone disconnects; the UI reconnects through `/stream`.
- The repo is public: no passwords, tokens, chats or personal data in commits.
- Build the server, then run `npm test` after a server change. Run `sh build-ui.sh` after a UI change, and check the UI at 390 px and 1280 px wide.
