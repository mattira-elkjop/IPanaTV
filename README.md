# IPanaTV

A light IPTV player for Windows 10 and 11 (64-bit). The VLC engine is included, so nothing else needs to be installed.

- M3U links and files, Xtream logins and TV guides (EPG); several playlists side by side
- Channels, films and series with logos and covers, categories and fast search
- The video plays beside the lists, or in full screen
- Continue watching: films and episodes resume where you stopped, live channels are always live
- Subtitles and audio tracks, also from your own subtitle files
- Downloads that continue after an interruption

## Privacy
Links and logins are encrypted on your computer and are sent only to your own provider. Covers and logos come from the image servers named in your playlist; you can turn them off under **Playlists…**. Nothing else is sent anywhere.

## Install
Unpack `IPanaTV-<version>.zip` anywhere and start `IPanaTV.exe`. Keep the `vlc` folder next to it.

## Keys
| Key | |
|---|---|
| ↑ ↓, Enter | Choose and play |
| Space | Pause |
| ← → | Back 10 s, forward 30 s |
| F or double-click | Full screen |
| ↑ ↓ in full screen | Volume |
| Esc | Leave full screen, stop |

## Build
Install [Rust](https://rustup.rs), then run `tools\package.ps1`.

IPanaTV uses [VLC](https://www.videolan.org/vlc/) by VideoLAN; its licence is in `vlc\COPYING.txt`.
