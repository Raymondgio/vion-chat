# Plan and status

Updated: 2026-12-26

## Goal
Open raymondgio.github.io/vion-chat on a phone, log in, and chat with the AI model on the laptop at home (Qwen for now).

## Done
- [x] Server: login, folders with instructions, chats, streaming, stop, edit, retry
- [x] UI: folder sidebar, phone drawer, dark mode, search, install as app (PWA)
- [x] Upload: images, PDF, Word (.docx), text files
- [x] Model picker (every chat model in LM Studio)
- [x] Tests: server tests, browser check on phone and desktop sizes with a fake model

## Live since 2026-12-26
- [x] Installed in C:\vion-chat, starts at Windows login; login created
- [x] Public address on (Tailscale Funnel, port 8787 only); GitHub Pages serves `/docs`
- [x] Checked over the internet: login, streamed chat, wrong-password lock, other sites refused
- [x] Real model: 30-page document in about 12 s, image about 1 s
- [ ] Owner: log in and send one message from the phone on mobile data
- [ ] Owner: change the password (see "Lupa password" in README)
- [ ] Check that everything comes back after a laptop restart

Turn the public address off: `tailscale funnel --https=443 off`

## Limits
- The laptop must be on, online and logged in to Windows.
- Scanned PDFs (images only) are not read. Upload a photo or screenshot of the page instead.
- No web search.
- On the laptop itself use http://localhost:8787; the github.io page works on other devices only.

## Refine plan (proposed 2026-12-26, one item per session, in this order)

| # | Item | Why | Done when |
| --- | --- | --- | --- |
| 1 | Change password in the Account menu | The first password was shared in a chat; today a change needs a manual reset | Old password is refused, other devices are logged out |
| 2 | Restart test and daily backup of `data/vion-chat.db` | One disk failure loses every chat | After a restart the phone can chat; 7 daily copies exist outside `data/` |
| 3 | Scanned PDFs: send pages as images | Main use is document review, and scans are refused today | A 5-page scan is read; clear page limit in the UI |
| 4 | Notice when old messages no longer fit | The oldest messages are dropped silently when the context is full | The chat says from where the model still remembers |
| 5 | Copy button on code blocks, download an answer as Word or Markdown | Reuse of review results | Works on the phone |

Small laptop settings, any time:
- Turn off logging of chat contents in the LM Studio server log.
- Shorten how long the model stays in VRAM (about 9.6 GB, up to 1 hour after the last chat) if it gets in the way of other apps.

Later, only if missed in daily use: web search, voice input.

## Working on this repo
- One agent at a time. Start with `git pull`, end with commit and push.
- Pushing to `main` publishes `docs/` to the live site within minutes. Test on http://localhost:8787 first.
- After a change in `server/`, run `server\install.ps1` to restart it. A change in `docs/` needs no restart.
