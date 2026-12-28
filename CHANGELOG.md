# Changelog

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
