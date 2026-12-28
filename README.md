# Shipwright

**Video Assembly & Compression**

A local-first desktop tool for arranging existing clips into an archival video. Shipwright is part of The Nautilus Society.

## Try the Nightly

On Windows, extract the signed portable ZIP into a writable folder, then run Shipwright.exe. Preserve the `portable` marker and `Shipwright-data` folder. Installed builds are also available. Portable Windows x64 copies never invoke MSI: after verification, in-place updates stage the signed EXE and wait for the helper to verify the live parent and staged signature before closing Shipwright. The helper then holds the original process handle, waits for exit, retries temporary image/file locks within a bounded budget, preserves the previous executable and restarts. Each attempt retains its own `Shipwright-data/portable-update-*/attempt.log` and `attempt-result.txt`, including failed attempts; a later update does not erase this record. The original app remains open if the helper never becomes ready. Installed editions use the Tauri updater. Older portable builds without the in-place updater need one manual ZIP replacement. An update from 0.1.8 to 0.1.9 still runs the older helper; the readiness handshake takes effect on subsequent updates from 0.1.9. Right-click the version badge to check, left-click for release notes. Private repositories need an authorized distribution endpoint.

1. Shipwright checks FFmpeg and FFprobe on startup; media tools are under Settings. Both must be installed; libx265 is the default CPU encoder. NVIDIA NVENC, AMD AMF and Intel Quick Sync are offered only if the selected FFmpeg actually initializes that encoder and produces a valid synthetic HEVC Main10 60 fps file. On Windows x64, choose **Download FFmpeg + FFprobe** to install a pinned, SHA-256-verified Gyan FFmpeg 9.1 build into Shipwright-data/tools (no admin or PATH changes). Managed executable paths are relative to the app data folder, so moving a portable installation retains its tools. Other platforms can use their package manager, or select existing executables. No media is uploaded.
2. Import a title folder or its upscaled subfolder, choose individual video files, or drop files into the window. The app prefers a uniquely recognized export folder and flags ambiguous files and unmatched subtitles.
3. Review grouped project video metadata for mismatches, clip order in list or grid view, move clips to the top or enter their exact order number, double-click clip names to rename; Ctrl+F filters filenames, Ctrl/Shift-click selects multiple clips for bulk repeats. Play the timeline, drag blocks, set repeats or named chapters, and choose subtitle languages. Preview directly from the original file; unsupported browsers can prepare a temporary local proxy.
4. Save a small `.shipwright.json` project. Portable projects and settings are kept in the local data folder by default; export or import JSON anytime. Open Project starts in the projects folder; Saved & recent projects discovers existing saved projects automatically. The original media paths are references, not copies. Saving records each video and subtitle’s SHA-256; unchanged files reuse their stored digest, and missing files with a saved hash retain their identity for future relinking.
5. Optional: detect consistent black padding across all clips and explicitly apply a crop. If samples disagree, no automatic crop is proposed.
6. Prepare the encode job in a new output folder. Start it in Shipwright or run the generated PowerShell script / use the JSON FFmpeg arguments independently. The final output is HEVC Main10 60fps MP4, with configurable CPU CRF or encoder-specific NVENC CQ, AMF CQP and Intel ICQ quality/preset settings, plus soft language-tagged subtitles and chapters. The app reports progress and checks output stream metadata. Encoder checks use synthetic local footage only and may be retried in Encode settings; a saved unavailable encoder must be explicitly replaced, never silently switched to CPU. Hardware support depends on the current drivers, FFmpeg build and default device; a small successful probe does not guarantee support for every source resolution.

The timeline uses a cached small thumbnail for each source, generated on demand; cached thumbnails survive reopening the program. Original media is never overwritten or removed. Incompatible source stream layouts are rejected explicitly rather than silently losing streams or corrupting timing. After encoding, review playback before moving to archival storage.

## Development

Rust + Tauri v2, TypeScript/Vite. `npm ci`, `npm run tauri -- icon icon.svg`, then `npm run tauri -- dev`. Use `cargo test --manifest-path src-tauri/Cargo.toml` for native and synthetic generated-media validation. No personal media or project data belongs in the repo. See [release configuration](scripts/README.md).

Nightly is the active development channel; Stable is not published until reviewed.

## License

Copyright (C) 2026 CuddleBear. Shipwright is licensed under the GNU General Public License, version 3 only ([GPL-3.0-only](LICENSE)). Source and build instructions are available in this repository at each tagged release. FFmpeg is a separate downloaded or user-installed program; see [third-party notices](THIRD_PARTY_NOTICES.md).
