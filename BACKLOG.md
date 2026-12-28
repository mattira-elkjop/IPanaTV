# Backlog

Ideas for IPanaTV that are not built yet. Roughly in the suggested order within each group.
Everything must keep to the rules in `CLAUDE.md`: private, light, and with nothing else to install.

## Everyday use
- **Previous channel and channel keys**: switch channels in full screen with the keyboard, and jump back to the last one
- **Remember the audio language**, as is already done for subtitles
- **Playback speed, picture shape or zoom, and sleep timer** (also "at the end of this episode")
- **Sound and subtitle delay**, when they are out of step with the picture
- **Play the next episode by itself** when one ends, as a choice
- **Mark as watched or not**: an episode, everything before it, a season or a whole series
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
