# IPanaTV

A light Windows IPTV player in Rust: egui for the window, libVLC (loaded from `vlc\` next to the exe) for playback.

## Rules from the owner
- Privacy comes first. Playlists, links and logins go only to the user's own provider, never anywhere else. No telemetry, no third-party services without asking.
- Everything saved locally is encrypted (`secret.rs`). Never print or commit a playlist, link or login. Tests use made-up data.
- Keep the app as light as possible: few dependencies, small files, little memory. Playlists can have 300,000 titles.
- Films and episodes resume where they stopped. Live channels always start at the live moment, also after a pause.
- The video plays beside the lists, and can go full screen.
- Everything needed for playback is bundled, so nothing has to be installed on another PC.

## Commands
- Windows: `cargo test`, `cargo build --profile quick` (fast, for trying changes), `tools\package.ps1` (release folder and zip in `dist\`).
- To run a build, `vlc\` must be next to the exe: `tools\get-vlc.ps1 -To <folder of the exe>`. Set `IPANATV_DATA` to a folder of its own to keep test data apart from real settings.
- Linux and cloud sessions: `cargo check --target x86_64-pc-windows-gnu` (and `build`). The app and its tests need Windows; GitHub Actions runs the tests and makes the package (`.github/workflows/build.yml`).

## Code
- `main.rs` window, lists, details, downloads · `player_page.rs` video, controls, resume · `vlc.rs` libVLC on its own thread
- `playlists.rs` playlist dialog · `accounts.rs` M3U and Xtream logins · `net.rs` fetching and downloads · `data.rs` playlist and guide parsing
- `images.rs` covers and logos · `store.rs` settings, history, downloads · `secret.rs` encryption · `tests.rs`
- VLC draws in its own child window that covers anything egui paints there, so pop-ups must not overlap the video.
- `icon.o` holds the exe's icon and version; `icon.rc` says how to make it again.
