# Changelog

## 0.1.14 Nightly – encode comparison and frame-rate control

- Compare 5, 10, 30 or 60-second sample encodes from a selected clip or the virtual timeline playhead. Compare actual encoded size, bitrate, elapsed time, rough projected full output size and source data savings plus side-by-side playback or decoded stills.
- New projects keep the original nominal frame rate by default; existing projects preserve their previous 60 fps default. Choose supported output rates explicitly, with encoder capability checks.
- View released but not yet installed changelog entries, refresh the newest notes, and use explicit What's new and Update available buttons.
- Preview subtitles scale with the displayed video rectangle, including fullscreen and letterbox bars.
- Detect numbered camera-angle filename groups without a separator before loop (including letter suffixes).
- Subtitles may continue across natural clip boundaries; retain timing in preview, sample and final export. Intentional trims and the final timeline end still clip cues, and simultaneous cues retain both texts.
- Optional JPEG/PNG cover art is embedded as an MP4 attachment and saved with the project and its SHA-256. The video timeline is unchanged.
- Optional off/light/medium denoising; compare changes to fine detail and projected filesize with sample encodes, including a same-rate, same-geometry decoded midpoint difference overlay.

## 0.1.13 Nightly – live encode estimates and styled subtitle burn-in

- Encode progress now shows wall-clock elapsed time, approximate remaining time, bytes written and estimated final filesize after enough progress. Final output size is measured from the completed file; estimates remain approximate and change with the content.
- Optionally burn a selected subtitle language into the video using the export's trimmed/repeated subtitle timing, with configurable font family, relative size and text color plus a black outline. The preview approximates the chosen style; font availability and the final FFmpeg/libass render can differ. The burned language is omitted from soft tracks to avoid duplicated captions; other languages remain selectable. Off by default.

## 0.1.12 Nightly – subtitle previews and track defaults

- Render attached SRT subtitles directly in the video preview, including source trims, repeats and timeline seeks. Choose a language or Off; English is preferred when available. Subtitle preview does not burn subtitles into the source or output.
- Keep each subtitle language together across imported clips and put the English output track first, including language metadata overrides. When audio is tagged Japanese, mark the English subtitle track default, not forced; other tracks remain selectable.
- Repeat detected consecutive camera-angle loops as ordered groups (A, B, C, A, B, C) on request, reset loops, and remove selected timeline entries without touching source files.
- Subtitle validation identifies the exact SRT file, clip, cue and invalid timestamp range instead of a generic timing error.
- Fullscreen shows only the player and captions, not the rest of the editing workspace.

## 0.1.11 Nightly – non-destructive clip trimming (#2)

- Open Clip details or right-click Trim clip to set a source start/end in seconds with millisecond precision, capture either point from the preview, or reset the full source. Original media paths, hashes and source duration remain unchanged.
- Trimmed ranges drive effective clip and project duration, repeat playback, chapter sections and the merged timeline; preview seeks into the retained source range and stops or advances at its end.
- Export applies retained video/audio ranges, retimes overlapping soft-subtitle cues, and preserves the selected language/encoder settings. The untrimmed path remains unchanged. Trimmed export detects the configured FFmpeg’s supported filter-graph file syntax (including the Shipwright-managed 9.1 download and older compatible builds), and currently supports up to 64 clip occurrences including repeats, with a Windows command-length safety check. Scalable trim export for larger projects is a follow-up.

## 0.1.10 Nightly – compact timeline controls and clearer NVIDIA presets

- Put playback, named loops, elapsed/total time and clip details on one compact timeline toolbar; remove the duplicate total and shorten the chapter legend. Controls wrap when space is limited.
- Label NVIDIA NVENC P1–P7 by speed and quality; preserve the same underlying preset values and saved settings.

## 0.1.9 Nightly – adjustable preview and merged timeline

- Drag the clip-order splitter or the preview’s lower edge to resize independently; keyboard arrow controls and saved sizes are supported.
- Replace the player’s separate scrubber with the single merged elapsed/total timeline, including chapter sections and repeat dividers.
- Preview audio starts muted by default, and the saved project retains its explicit mute preference.
- Close ordinary settings, changelog and clip details dialogs by clicking outside or pressing Escape; progress and save-confirmation dialogs stay protected.
- HEVC hardware encoding for NVIDIA NVENC, AMD AMF and Intel Quick Sync: only show encoders that pass a real synthetic Main10 test on the configured FFmpeg/device. CPU libx265 remains the default, with independent quality controls and presets for each encoder.
- Set video and audio language, independent soft-subtitle track languages, and optional video title/hardcoded subtitle language in Encode settings. Existing projects preserve their original language handling.
- Close Shipwright for a portable update only after the helper verifies the live parent and signed staged executable, then wait on the original process handle and retry temporary file locks. Keep a separate diagnostic log and result for each attempt. Updating from 0.1.8 to 0.1.9 still uses the old 0.1.8 helper once; the handshake applies to later updates from 0.1.9.
- Publish verified Windows and Linux Nightly downloads without waiting for macOS. If Mac packages arrive later, attach them to the same release without rolling back the updater feed. Stable releases still require all platforms.

## 0.1.8 Nightly – reliable release publishing

- Build Windows, Linux and macOS in parallel but publish through a single release writer. Merge all platform entries into one updater manifest, verify signed artifact bytes and version-bound names, and reject missing or duplicate assets before publication.
- This is a release-pipeline fix and the next signed portable update target for testing the in-place 0.1.7 updater.

## 0.1.7 Nightly – signed portable updates and changelog

- Left-click the installed version badge to open the complete release history; right-click to check for updates. Show installed/newer builds and filter from the installed release.
- Windows x64 portable updates download the exact version-bound, independently signed EXE, stage it beside the portable installation, then wait for the previous process to exit before replacing it. Keep the previous executable for rollback, never invoke MSI, and preserve Shipwright-data.
- Save changed projects before restarting and never interrupt running encodes.
- Backfilled release notes and populate future signed release feeds with the current human-readable changelog.

## Nightly – compact assembly workspace

- Compact two-pane workspace with height-capped preview, horizontal timeline, full-height independent clip board, and separate clip details/encode dialogs. Grid cards no longer display unnecessary arrow controls.
- Rename inline by double-clicking a clip name or via the context menu, and edit its order number to insert at an exact position. Right-click either board or timeline for common clip actions.
- Live filename filter (Ctrl+F), Ctrl/Shift multi-selection, select visible and bulk repeat counts; filtering leaves the timeline unchanged.
- GPL-3.0 project license and visible version/channel badge; license included in portable packaging.

## Nightly – portable settings and project library

- Store bundled media-tool paths relative to Shipwright data, migrate previous absolute managed paths, preserve external mappings, and resolve from the current data directory for every import, preview, crop and encode.
- Open Project starts in the project folder and the project picker lists all local saved projects as well as recent external files.

## Nightly – first-run media import

- Check media tools at startup; clearly flag missing executables and display import progress and errors beside the timeline. Detect tools on PATH or beside the portable app, and match sibling executables when chosen.
- Import individual or multiple video files through the picker or native file drop. Report skipped files.
- Move any clip to the top, drag-reorder timeline and order list, show cached thumbnails in both, and switch between list and grid.
- Windows x64 can download its own pinned and SHA-256-verified FFmpeg/FFprobe, verify libx265 and retain the tools in the portable data directory. Media tools are under Settings.
- Project-wide grouped video metadata reveals mixed resolution, codec, nominal frame rate and pixel format at a glance.
- Fix window-close permission, with Save, Discard and Cancel for unsaved changes, preserving active-job safety.

## Nightly – stable media identities

- Save SHA-256 references for every source video and attached subtitle, with streamed hashing, progress, cancellation and cached identities for unchanged files. Existing projects gain hashes on the next successful save; previously identified missing files retain their reference for later relinking.

## Nightly – portable and editing improvements

- Windows portable ZIP and independently signed executable and ZIP; portable webview state, cached thumbnails and projects reside in Shipwright-data.
- Import nested upscaled folders, pair original and exported subtitle copies, flag unmatched tracks.
- Lazy persistent small thumbnails, original-source playback with optional temporary H.264 preview for unsupported decoders, timeline playhead and repeat playback.
- Sample all clips for consistent black padding; apply the suggested crop explicitly.
- Run and cancel one prepared FFmpeg job with progress and logs. Project JSON stays independent of media; recent projects are available.

## 0.1 – initial prototype

- Local project import and save/reopen.
- Reorderable timeline, per-clip repeats, direct playback where the system decoder supports it.
- Subtitle pairing and language selection, retimed captions and chapter timestamps.
- Export a non-destructive FFmpeg job for compatible source streams.
- Stable/nightly build and signed update configuration; no unsigned releases.
