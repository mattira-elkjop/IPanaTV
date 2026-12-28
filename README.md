# IPanaTV

A light IPTV player for Windows 10 and 11 (64-bit). The VLC engine is included, so nothing else needs to be installed.

- M3U links and files, Xtream logins and TV guides (EPG); several playlists side by side
- Live TV, movies and series kept apart, with logos and covers, categories and fast search
- The video plays beside the lists, or in full screen
- Favourites, and categories in your own order or hidden
- Speed check, other versions of a title, and downloads that start playing as soon as they can be watched without stops
- Continue watching: films and episodes resume where you stopped, live channels are always live
- Subtitles and audio tracks, also from your own subtitle files
- Downloads that continue after an interruption

## Privacy
Links and logins are encrypted on your computer and are sent only to your own provider. Covers and logos come from the image servers named in your playlist; you can turn them off under **Playlists…**. The end of your subscription is asked from your own provider with the login you already use there. To look for a new version the app asks GitHub for the latest release, without sending anything about you; you can turn that off under **Settings…**. Nothing else is sent anywhere.

## Install
Download `IPanaTV-<version>.zip` from the [latest release](https://github.com/mattira-elkjop/IPanaTV/releases/latest), unpack it anywhere and start `IPanaTV.exe`. Keep the `vlc` folder next to it.

The app tells when there is a new version and installs it if you want, also automatically after you close it.

### "Windows protected your PC"
Windows shows this the first time you start a downloaded program that has no paid signature. To open it anyway, choose **More info**, then **Run anyway**.

To avoid the message, do this before you unpack the file: right-click the zip file, choose **Properties**, tick **Unblock** and press **OK**.

You can check that the file is the one published here: its SHA-256 checksum is shown next to it on the release page, and `Get-FileHash` in PowerShell gives the one of your copy.

## Keys
| Key | |
|---|---|
| ↑ ↓, Enter | Choose and play |
| Space | Pause |
| S | Add to or remove from favourites |
| ← → | Back 10 s, forward 30 s |
| F or double-click | Full screen |
| ↑ ↓ in full screen | Volume |
| Esc | Leave full screen, stop |

See [what has changed](CHANGELOG.md) and [what may come](BACKLOG.md).

## Build
Install [Rust](https://rustup.rs), then run `tools\package.ps1`.

IPanaTV uses [VLC](https://www.videolan.org/vlc/) by VideoLAN; its licence is in `vlc\COPYING.txt`.
