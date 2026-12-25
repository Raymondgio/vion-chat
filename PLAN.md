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

## Ideas, not agreed yet
- Read scanned PDFs by sending their pages as images
- Web search
- Backup of `data/vion-chat.db`
