# Third-party notices

Shipwright is GPL-3.0-only. This notice does not change the licenses of its dependencies.

- **FFmpeg and FFprobe:** Shipwright launches these as separate executables. On Windows x64 the optional installer downloads the unmodified FFmpeg 9.1 Essentials build directly from [Gyan Doshi's publication](https://github.com/GyanD/codexffmpeg/releases/tag/9.1), verified against the pinned SHA-256. The complete upstream archive is extracted, retaining the upstream license and documentation; FFmpeg and its bundled libraries have their own terms. [Corresponding FFmpeg source commit](https://github.com/FFmpeg/FFmpeg/commit/74e4393595), [FFmpeg legal information](https://ffmpeg.org/legal.html), [build configuration and libraries](https://www.gyan.dev/ffmpeg/builds/). No FFmpeg binaries are embedded in Shipwright releases.
- **Tauri and Tauri plugins:** [Tauri source and licenses](https://github.com/tauri-apps/tauri) and [plugins](https://github.com/tauri-apps/plugins-workspace).
- **Other Rust and JavaScript dependencies:** Declared with their versions in Cargo.toml, package.json and the package lockfile; each dependency retains its own license. The source tag and build instructions accompany each release when the repository is public.

Users may point Shipwright at different independently installed FFmpeg builds. Such builds retain their respective licenses and notices.
