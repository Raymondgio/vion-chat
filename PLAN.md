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

## To go live
- [x] Real Qwen model checked in LM Studio: text and images work, about 90 tokens per second
- [ ] Install on the laptop
- [ ] Create the login on the laptop
- [ ] Owner: install Tailscale and sign in, then run `server/publish.ps1`
- [ ] Owner: turn on GitHub Pages (`main`, `/docs`)
- [ ] Test from the phone on mobile data

## Limits
- The laptop must be on, online and logged in to Windows.
- Scanned PDFs (images only) are not read. Upload a photo or screenshot of the page instead.
- No web search.

## Ideas, not agreed yet
- Read scanned PDFs by sending their pages as images
- Web search
- Backup of `data/vion-chat.db`
