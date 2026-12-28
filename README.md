# IPanaTV

A light IPTV player for Windows 10 and 11 (64-bit). The VLC engine is included, so nothing else needs to be installed.

> **IPanaTV is only a player.** It includes no channels, films, playlists or other content, and it is not connected to or working with any IPTV provider. You add your own playlist, from a provider whose content you have the right to watch.

- M3U links and files, Xtream logins and TV guides (EPG); several playlists side by side
- Live TV, movies and series kept apart, with logos and covers, categories and fast search
- Series open into seasons and episodes, and go on with the next one, also by themselves if you want
- Mark episodes, seasons or whole series as watched
- A quiet mark when a series you have watched goes on with new episodes
- Sleep timer
- Sorting by name, what was added last, year and what you watched last
- The video plays beside the lists, or in full screen
- Favourites, and categories in your own order or hidden
- Speed check, other versions of a title, and downloads that start playing as soon as they can be watched without stops
- Continue watching: films and episodes resume where you stopped, live channels are always live
- Subtitles and audio tracks, also from your own subtitle files
- Downloads that continue after an interruption

## Privacy
Links and logins are encrypted on your computer and are sent only to your own provider. Covers and logos come from the image servers named in your playlist; you can turn them off under **Playlists…**. The end of your subscription is asked from your own provider with the login you already use there. To look for a new version the app asks GitHub for the latest release, without sending anything about you; you can turn that off under **Settings…**. Nothing else is sent anywhere.

If you turn on **Look for missing covers** in Settings, the names of titles whose own cover does not load are sent to [TVmaze](https://www.tvmaze.com), or to [TMDB](https://www.themoviedb.org) if you add your own key. It is off until you do. Your playlist, links, logins and history are never sent. This product uses the TMDB API but is not endorsed or certified by TMDB.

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
| Page Up, Page Down | Previous and next channel |
| L | Back to the last channel, and again to return |
| Esc | Leave full screen, stop |
| Backspace | Leave a series |

See [what has changed](CHANGELOG.md) and [what may come](BACKLOG.md).

## Build
Install [Rust](https://rustup.rs), then run `tools\package.ps1`.

## Licence
IPanaTV is open source under the [MIT licence](LICENSE): anyone may use, change and share it, also in a version of their own, as long as the licence text stays with it. Its Rust libraries, listed in `Cargo.lock`, have licences of their own that allow the same. [VLC](https://www.videolan.org/vlc/) by VideoLAN is included unchanged and keeps its own licence, in `vlc\COPYING.txt`.
