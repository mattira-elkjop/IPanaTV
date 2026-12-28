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
- **Search the TV guide** across all channels, with an optional reminder
- **Catch-up**: play programmes that have already aired. First check that the provider keeps recordings (`tv_archive` / `catchup`)
- **Mini player**: a small video window that stays on top
- **Record live TV**, also planned from the guide with some minutes before and after: may use a second connection if something else is watched meanwhile
- **Start with the last channel**, as a choice
- **Pause and rewind live TV** from a buffer on disk, as a choice. Normally a channel goes on at the live moment after a pause
- **Several channels at once**: needs as many connections as channels, which many providers do not allow

## Channels and playlists
- **More from the provider's own series lists** (Xtream). The list of all series has only their names. The episodes are asked for one series at a time, so sorting everything by it would take thousands of requests. It is used for series without a name now. It could also put a series right when it is opened, give an Xtream login its series when the provider has no playlist file (there are none then), and tell real dates of adding
- **Tidy channel names**: leave out beginnings such as "SE:" and endings such as "| FHD"
- **Own categories**, and copying channels into them
- **TV guide per channel**: choose the right one by hand, and shift its times if they are off
- **Volume per channel**, for those that are louder than others
- **Numbers for channels**, to type one and go there
- **Hide new categories** that the provider adds
- **Stream details**: resolution, frames per second and speed
- **The size of the text**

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
Possible ports, not decided. Android has a plan:
- **Android**: first of all what plugs into a TV and can install an Android app: Chromecast with Google TV, Google TV Streamer, Nvidia Shield, and boxes and sticks with Android. Then phones and tablets
- **Tizen**: Samsung TVs

### Plan for Android
One repository with a shared core in Rust and two front ends: the Windows app as it is, and one in Kotlin for TV and phone. What is added to one app comes to the other too, wherever the system allows it.

Which devices:
- Meant to work: Android TV and Google TV devices, plain Android boxes, and Amazon's sticks that run Fire OS. Android 8 or later is proposed as the oldest, to be decided at the trial
- Cannot work: older Chromecasts, which only receive a stream sent by another device, and Amazon's sticks that run Vega OS, which is not Android: Fire TV Stick 4K Select, Stick HD (2026) and Stick 4K (2026), and by Amazon's word all sticks after them
- Uncertain: boxes from a TV operator, which may allow only the operator's choice of apps. Fire OS also blocks some apps that Amazon links to piracy
- Fire OS and many plain boxes have no Google services, so the app must not need them

In this order:
1. **Shared core**: split the app into the core and the Windows part, with Windows working exactly as before. Useful even without Android
2. **Trial on real devices**, above all the slowest, such as a Chromecast with Google TV: a small APK that opens a playlist and plays a channel, to settle speed, memory and the engine before any screens are made
3. **TV screens** for a remote control, then the phone layout
4. **Moving history and favourites** between devices with the backup file above

Keeping the two apps in step:
- Decisions belong in the core: what plays next, where to resume, sorting, filters, history. The front ends only draw and pass on what was pressed
- The core owns the list of actions (`Act` in `main.rs` today), so that a new action stops both apps from building until each one handles it. UniFFI makes the Kotlin side of the core
- A list of features marks each as both, PC only or Android only, with the reason. Add a rule about it to `CLAUDE.md` when the work begins
- GitHub Actions builds both from the same commit, and makes a release only when both succeed
- Probably PC only: video beside the lists, the mini player as a window, updates without a question. Probably Android only: moving by remote control, picture-in-picture, "Continue watching" on the TV's home screen (gives titles to the system's launcher, so off by default or not at all)

What a trial showed:
- About a third of the code has neither Windows nor window parts: `accounts.rs`, `data.rs`, `finder.rs`, `guide.rs`, `info.rs`, `media.rs`, `net.rs`, `order.rs`, `shows.rs` and `store.rs`. With `look.rs`, `icons.rs`, `images.rs` and the first half of `series.rs` it compiles for 64-bit and 32-bit Android. Not yet run on a device
- Changes that it needs: rustls in place of `native-tls`, another `secret.rs`, `series.rs` split from its dialog, and `THEMES` out of `look.rs`, because `store.rs` uses both. The folders for saved files and downloads come from Windows too

To remember:
- The APK needs 32-bit ARM (`armeabi-v7a`) as well as 64-bit: Chromecast with Google TV and Google TV Streamer are reported to run 32-bit Android. Make one APK for each, and one with both for those who do not know which they have
- Engine: begin with libVLC, so that odd streams behave as on Windows. Version 3.7.8 adds about 21 MB to a 32-bit APK and 24 MB to a 64-bit one. Compare with Media3, which should be lighter but depends more on what the device can decode
- **Signing key**: updates install only over an app signed with the same key. If it is lost, the app has to be uninstalled, which deletes the watch history. Keep a copy offline from the first day, and never commit it
- **Developer verification**: Google extends it to apps from outside its store worldwide in 2027. Even the free account (up to 50 devices) needs a legal name and address, which has to be weighed against staying unnamed. Installing with ADB is exempt. Outside the store it covers only phones and tablets for now. See <https://developer.android.com/developer-verification>
- All in Rust with egui on Android was considered: closest to one app, but its keyboard on Android is unreliable ([issue](https://github.com/emilk/egui/issues/5590)) and a TV needs a layout of its own anyway

### To think through first
- The window, `vlc.rs`, `secret.rs`, `overlay.rs` and `update.rs` are made anew for each system. Android has its Keystore in place of Windows' DPAPI
- Tizen TV apps are web apps that use Samsung's own player (AVPlay), so the core would have to run as WebAssembly or be written again. Installing outside Samsung's store needs developer mode on the TV
- A TV needs an interface for a remote control: large, and with a clear focus
- The design is to be as alike as possible on every device: the same sections, rows, colours and way of choosing (first highlight, then play). Differences only where a device needs them
- On a TV and a phone, films and series are browsed without a small video beside them, and play in full screen. Memory is the tight part there, and many providers allow only one connection
- The app draws its own icons (`icons.rs`) and works out its colours from two (`look.rs`), so both can be taken along. The text font is still the one of Windows
- It has to be quick on a slow TV: only the rows on screen are drawn, nothing moves by itself, covers are kept small, and descriptions stay on the disk
- Moving history and favourites between devices without a server of our own: see the backup file above
