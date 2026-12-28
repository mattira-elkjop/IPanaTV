# Backlog

Ideas for IPanaTV that are not built yet. Roughly in the suggested order within each group.
Everything must keep to the rules in `CLAUDE.md`: private, light, and with nothing else to install.

## Everyday use
- **Playback speed, and picture shape or zoom**
- **Sound and subtitle delay**, when they are out of step with the picture
- **Skip intro** (being built): a button, never skipping by itself. Uses only the stream being watched, because many providers allow one connection. Chapter marks that name the intro come first, and are all that films have. Otherwise by sound:
  - VLC's own level meter (`audiobargraph_a`, to be added to `tools/vlc-files.txt`) reports the peak of every sound frame and passes the sound on unchanged. Switch it on for series only, by setting `audio-filter` on the player and on its sound output through `Core`, and read `audiobargraph_v-i_values` on the libvlc object. It gives nothing when sound is passed through to a receiver
  - The levels of an episode's opening minutes are compared with those of the last one. A stretch of 15 seconds to 2.5 minutes that both share is the intro. Where it ends is only known when both have been heard, so the button comes from the third episode of a season
  - Measured with real music and speech in different codings, volumes and places: found in 112 of 112 pairs, and no false find in 152 pairs without a shared intro. The end was mostly right within 2 seconds, but up to 15 early and 5 late, which needs work
- **TV guide grid**: channels down the side, time across the top
- **Descriptions**: one line about the programme, film or episode in the list, and a few more when it is highlighted, before it is played. The TV guide file often holds them for channels, but `data.rs` skips them. Keep them on the disk, not in memory. For films and episodes an Xtream server can be asked (`get_vod_info`, and `get_series` with `get_series_info`): only about the title the user rests on, and keep the answer encrypted
- **Search the TV guide** across all channels, with an optional reminder
- **Catch-up**: play programmes that have already aired. First check that the provider keeps recordings (`tv_archive` / `catchup`)
- **Mini player**: a small video window that stays on top
- **Record live TV**, also planned from the guide with some minutes before and after: may use a second connection if something else is watched meanwhile
- **Start with the last channel**, as a choice
- **Pause and rewind live TV** from a buffer on disk, as a choice. Normally a channel goes on at the live moment after a pause
- **Several channels at once**: needs as many connections as channels, which many providers do not allow

## Channels and playlists
- **Series from the provider's own lists** (Xtream), where it has them: seasons, episodes and often descriptions, instead of reading everything out of the titles. First check that the lists are complete and tidier than the playlist. The same source tells real dates of adding
- **Tidy channel names**: leave out beginnings such as "SE:" and endings such as "| FHD"
- **Own categories**, and copying channels into them
- **TV guide per channel**: choose the right one by hand, and shift its times if they are off
- **Volume per channel**, for those that are louder than others
- **Numbers for channels**, to type one and go there
- **Hide new categories** that the provider adds
- **Stream details**: resolution, frames per second and speed
- **Dark and light colours**, and the size of the text

## Only if asked for
These would send something to an outside service, or fit a TV better than a computer:
- Subtitles from OpenSubtitles (sends the title, and needs an account)
- Watch history in Trakt (sends everything that is watched)
- Matching the screen's refresh rate to the video
- Stalker portals, an external player, and changing the User-Agent

## Privacy and moving to another computer
- **Backup file with a password**: playlists, favourites, categories and watch history
- **PIN lock** for chosen categories or the whole app
- **Private mode**: watch without adding to the history
- **Licences of the Rust libraries** in the package, as one file

## Other devices
Possible ports, not decided:
- **Android**: phones and tablets, Android TV / Google TV, and Chromecasts that run Google TV. Older Chromecasts only receive a stream sent by another device
- **Tizen**: Samsung TVs

To think through first:
- The app is one Windows program today. `data.rs`, `media.rs`, `accounts.rs` and most of `net.rs` and `store.rs` hold no Windows interface and could become a shared core. The window, `vlc.rs` and `secret.rs` would be made anew for each system
- Android has libVLC and Media3 (ExoPlayer) as engines, and its Keystore in place of Windows' DPAPI
- Tizen TV apps are web apps that use Samsung's own player (AVPlay), so the core would have to run as WebAssembly or be written again. Installing outside Samsung's store needs developer mode on the TV
- A TV needs an interface for a remote control: large, and with a clear focus
- The design is to be as alike as possible on every device: the same sections, rows, colours and way of choosing (first highlight, then play). Differences only where a device needs them
- On a TV and a phone, films and series are browsed without a small video beside them, and play in full screen. Memory is the tight part there, and many providers allow only one connection
- Windows' own fonts for icons and numbers are not on Android or Tizen, so the app needs icons of its own
- Moving history and favourites between devices without a server of our own: see the backup file above
