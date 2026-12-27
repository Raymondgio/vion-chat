# Plan and status

Updated: 2026-12-26

## Goal
Open raymondgio.github.io/vion-chat on a phone, log in, and chat with the AI model on the laptop at home (Qwen for now).

## Done
- [x] Server: login, folders with instructions, chats, streaming, stop, edit, retry
- [x] UI: folder sidebar, phone drawer, dark mode, search, install as app (PWA)
- [x] Upload: images, PDF, Word (.docx), Excel (.xlsx), PowerPoint (.pptx), text files
- [x] Model picker (every chat model in LM Studio)
- [x] Tests: server tests, browser check on phone and desktop sizes with a fake model

## Live since 2026-12-26
- [x] Installed in C:\vion-chat, starts at Windows login; login created
- [x] Public address on (Tailscale Funnel, port 8787 only); GitHub Pages serves `/docs`
- [x] Checked over the internet: login, streamed chat, wrong-password lock, other sites refused
- [x] Real model: 30-page document in about 12 s, image about 1 s
- [ ] Owner: log in and send one message from the phone on mobile data
- [ ] Owner: change the password (Account menu)
- [ ] Check that everything comes back after a laptop restart

Turn the public address off: `tailscale funnel --https=443 off`

## Limits
- The laptop must be on, online and logged in to Windows.
- Scanned PDFs (images only) are not read. Upload a photo or screenshot of the page instead.
- No web search.
- On the laptop itself use http://localhost:8787; the github.io page works on other devices only.

## Refine plan (built 2026-12-26, waiting for the check on the laptop and the phone)

| # | Item | State |
| --- | --- | --- |
| 1 | Change password in the Account menu | Built |
| 2 | Daily backup, and one before each update, to `C:\vion-chat-backup`; copies older than 7 days are deleted | Built. Restart test deferred by the owner |
| 3 | Scanned PDFs sent as page images, 10 pages per file | Built |
| 4 | Line in the chat where the model stops remembering | Built |
| 5 | Copy button on code, download an answer as Word or Markdown | Built |

Laptop settings:
- Done: logging of chat contents in the LM Studio server log is off.
- The model leaves VRAM 30 minutes after the last chat (the owner's choice; `ttlSeconds` in `data/config.json`).

Added 2026-12-26 (owner chose all six): reference files per folder (text only, 100,000 characters), editable
prompt library, centred message box on an empty chat (wide screens), short model name by the message box,
clear Think on/off with a hint, one language style (Indonesian with English terms).

Added 2026-12-26:
- Six UX improvements: prompt library, folder files, and the other screen refinements Ray picked.
- The model leaves VRAM 30 minutes after the last chat.
- Context panel: share of the model context in use, boxes per category, a per-answer chart (Added or Total) and token lists.
- Separate accounts (own chats, folders, prompts and skills), added with `add-user`.
- Skills: auto (a short extra request picks one from names and descriptions; a name in the message skips it), always, or off.
  The picked skill is appended to the newest user message, so the earlier chat stays cacheable.
- Under each answer: total time, tokens per second while writing, and token count.

- Excel: values of all sheets with row numbers and column letters, dates and percentages as shown, up to about 40,000 tokens.
  PowerPoint: text, tables, chart numbers and speaker notes per slide. Pictures inside slides are not read.

Next ideas, in order: a warning when the GPU is off, a backup outside the laptop, web search.

Checked on the laptop with the real model (2026-12-26, `tools/real-model.mjs`): skill picking right in all test messages after one
round of tuning, folder files used, about 65 tokens per second, picking adds under half a second. The model leaves only
about 0.5 GB of the 12 GB VRAM free at 64K context.

Later, only if missed in daily use: web search, voice input.

## Working on this repo
- One agent at a time. Start with `git pull`, end with commit and push.
- Pushing to `main` publishes `docs/` to the live site within minutes. Test on http://localhost:8787 first.
- A server change is built by GitHub Actions; then run `server\install.ps1` to update the laptop. A UI change needs `sh build-ui.sh` and a push.
