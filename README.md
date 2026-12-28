# Shipwright

**Video Assembly & Compression**

A local-first desktop tool for arranging existing media clips into an archival video. Shipwright is part of The Nautilus Society.

## MVP

- Import a folder or individual clips; inspect stream metadata and pair subtitle files by normalized filename and language.
- Arrange clips in a timeline, reorder and repeat blocks, add chapter markers and preview the original media.
- Save and reopen a small local project document; media is referenced, never copied into the project or repository.
- Set one output canvas/crop per project. Preserve source aspect ratio by default and distinguish black padding from picture content.
- Export a reproducible FFmpeg job with input order, repeat expansion, chapter metadata and retimed soft subtitles. Validate compatible streams before lossless concatenation; use a single final video encode when conversion is necessary.
- Provide an HEVC Main10 2160p/60fps archival preset with adjustable CRF and audio/container settings for NAS playback. No source overwrite or automatic deletion.

## Implementation

Rust + Tauri desktop shell and a lightweight timeline UI; FFmpeg/ffprobe perform media operations. Keep all source media, project files, temporary render products and credentials on the user's computer. Repository fixtures contain only generated non-personal test content.

Status: initial development, not yet a packaged release.

## License

Copyright (C) 2026 CuddleBear. Shipwright is licensed under the GNU General Public License, version 3 only ([GPL-3.0-only](LICENSE)). See [third-party notices](THIRD_PARTY_NOTICES.md). Nightly builds are developed separately on `feature/testing`; no Stable release has been published yet.
