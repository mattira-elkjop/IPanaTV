# Backlog

Ideas for IPanaTV that are not built yet. Roughly in the suggested order within each group.
Everything must keep to the rules in `CLAUDE.md`: private, light, and with nothing else to install.

## Everyday use
- **Search within Live, Movies and Series on TVs too**, as on phones and tablets since 1.25.0. `Tv::find_here` and `Tv::side_with` in the core are ready for it. To solve: where a remote control reaches the field, and typing on the phone
- **Reminders while the app is closed**: now they come only while it is open
- **Recording to cloud drives, and every episode of a series**: see [the plan](#plan-for-recording). Recording at once and planned, to a folder, USB drive or network share, is built

## Samsung TV
Built in 1.23.0: the app (`tizen/`) and its installer in the phone app. Neither has met a real TV yet. In this order:
- **On the owner's TV**: the sign-in and the installing, then the picture, subtitles inside films and episodes (SRT, ASS, PGS, DVB), sound tracks, resuming, changing channels quickly, one connection only, and an update that keeps the history. While something plays, **Technical details** tells all of it, to be photographed
- **The Samsung app updates itself**. Looked into in December 2026; waits for the owner's yes. Three ways:
  - Asking the TV to install the package: not possible. That right (`packagemanager.install`) is only for Samsung's own apps
  - **Recommended: a small starter that never changes, and the app's own files (pages, styles, core) fetched by it.** The app downloads the new files in the background, checks their size, SHA-256 and a signature made with the project's permanent key, keeps them beside the old ones and uses them at the next start. If a new version doesn't come up, the next start takes the one before, and the installed one is always there. The history stays where it is, because it is still the same app. It needs the phone once more to get the starter, then only when `config.xml` changes or the certificate ends. To try on a real TV first: whether it runs scripts that were not in the package
  - The TV's own developer connection, with 127.0.0.1 as the address in developer mode: others have done that. But then the phone can no longer reach the TV, the address has to be typed again, and the keys that sign the app would have to be on the TV
- **The phone tells when the TV has an older version**, with one button that updates it. Good to have anyway, for what the starter can't change
- **The TV key in the encrypted sync**, so that a lost phone doesn't cost the TV its history. `Keys.give` and `Keys.take` are there for it. Until then: **Save the TV key**
- The TV guide along the time, the small picture beside the list, and skipping intros with times learned on other devices, through the sync
- The installer in the app for Windows, for those without an Android phone
- Samsung's public certificate in `android/app/src/main/assets/samsung` ends in June 2029

## When the app is more or less finished
- **Easy to install on every device, from here alone**. No app stores to begin with: their tests and reviews are a lot of work. The README is rewritten for people who have never installed an app by hand:
  - At its top, one link for each device that always gets the newest file: Windows, Android TV, Android phones and tablets, and Samsung and LG TVs if there are versions for them
  - Below, step by step for each device, with pictures: how to get the file onto it, what to allow, what the warnings mean, and how it is updated. Without a keyboard or a computer wherever that is possible
  - GitHub's `releases/latest/download/<name>` always leads to the newest release, but only if the file has the same name in each. Now the version is in the names. Names such as `IPanaTV-Windows.zip` would do, and the installed Windows versions still find their updates by them
  - An address short enough to type with a remote control, or a QR code, for the TV versions
  - Samsung: with a free installer for a phone or a computer, see [the findings](#getting-it-to-people)
  - LG: its developer mode ends after a while and the app is then removed, unless it is renewed in time. How long is told differently, from 50 to 1000 hours. This would have to be said plainly
- **Install on an Android TV from the phone or the PC**, in the same Wi-Fi, the way it is done for Samsung TVs. Then everyone begins with the app on a phone, tablet or PC, and needs no downloader and no typed address on the TV
  - Android's own way (ADB) is what Samsung's comes from, so the connection in the Samsung installer can be used again. No account, no certificate, nothing to renew. It is needed once: later versions install themselves
  - The user turns on developer mode and debugging on the TV once. Older Android TVs and Fire TV sticks listen on port 5555 and ask on the screen. Newer ones, such as Google TV devices, want a pairing code of six digits over an encrypted connection (SPAKE2 and TLS, found by mDNS), which is more work
  - Afterwards the app reminds to turn debugging off again
  - To check first: which devices still listen on 5555, and Amazon's newest sticks, which do not run Android and take no APK
  - It comes after the Samsung installer has worked on a real TV: first in the phone app, then in the one for Windows
  - With only an iPhone it stays with the short address or QR code on the project's page, because a web page can't connect to a TV like this
- **A page of the project, built together with the README**, for people who aren't used to GitHub. On GitHub Pages: free, and nothing else to run or trust
  - One part for each device: Windows, Android TV, phones and tablets, Samsung TV. Each has one download button, which always leads to the newest version, and a few steps with pictures. The page puts the device that opens it first
  - A short address and a QR code, because a TV has no comfortable browser
  - The part for Android TV, here and in the README, lists every way to get the app onto the TV, the easiest first: from the app on a phone, tablet or PC in the same Wi-Fi (once that is built), then the short address or QR code for those who have only an iPhone, then a USB stick. Each says which devices it works for
  - It states that IPanaTV is only a player without any content, and has no cookies, no counting of visitors and nothing from other servers
  - The files come from the releases, so there is one place to publish. It needs files with a name that stays the same, or a small file that tells the newest one
  - The owner has to turn Pages on once in the repository's settings

## Plan for recording
Asked for by the owner: a recording that has been started or scheduled must happen, whatever the device's own settings for sleep, automatic switching off and saving power are.

What it does:
- Records what is playing now, or a programme chosen in the TV guide, with some minutes before and after. Also by channel and time, where there is no guide. Later perhaps every episode of a series
- A list of what is planned, recording and done, with the result of each. A recording is watched like a film, and resumes like one
- The stream is written as it comes, without making it anew: no loss, and hardly any work for the device
- Many providers allow one connection. If something else would need it, the app asks first, and a recording is never stopped without a question. When only the same channel is watched, both use the one stream

Keeping the device awake:
- While recording, and for anything due within 12 to 24 hours: the device is kept from sleeping. The screen may go dark
- Further away, or on a battery: the device may sleep, and is woken shortly before the start. On a battery the app asks before a long recording, and warns if the charge will not last
- Android: a foreground service with a notice, a wake lock and a Wi-Fi lock, an exact alarm of the kind that wakes a sleeping device, an exemption from battery saving that the user is asked for once, and all alarms set again after a restart. Find out which kind of foreground service may run for hours on the newest Android, since some are limited
- Windows: a request to stay awake while recording, and a timer or planned task that wakes the computer. The app must be able to record without its window
- **What no app can prevent**: a plug that is pulled, a TV that cuts the power to a stick in its USB port, a forced shutdown by the maker, or an app that the user stops by force. So the app looks for the known risks when something is scheduled, says so plainly, offers a trial that shows whether the device wakes up, and tells afterwards if something was missed, and why
- A stream that breaks off is tried again until the programme's end, and goes on in the same recording

Where it is written, chosen by the user and possible to change for each recording:
- A folder on the device, or a USB drive or memory card
- A network share (SMB)
- A cloud drive such as Google Drive, in pieces that can go on after a break. This shares its sign-in with the sync
- Addresses and logins of these are kept encrypted on the device only, like the playlist's, and never in the repository

Room, which a stick or a Chromecast has very little of:
- **Written straight to the chosen place**. The device holds only a small buffer, with a fixed limit, for short breaks in the network. Keeping all of it on the device first is only for when there is clearly room
- The size is estimated beforehand from the speed of the stream and the length: two hours at 5 Mbit/s are about 4.5 GB. If that does not fit, the app says so when it is scheduled, checks again before the start, and suggests another place
- Some room is always left free on the device. If the place fills up or is lost anyway, what was recorded stays whole and can be watched, and the app goes on in another place if the user has named one
- Written in parts, so that a power cut costs seconds at most, and so that drives with a limit of 4 GB for a file (FAT32) work

In this order: 1. recording at once to a folder or USB drive (**built**, in `core/src/recorder.rs`), 2. the schedule with waking and warnings (**built**, in `core/src/schedule.rs`. Still to do: trying it on a real Chromecast, stick and PC, and the questions about a battery), 3. network shares (**built**, in `core/src/share.rs` and `core/src/place.rs`), 4. cloud drives. The schedule and the sums of room belong in the core, with tests that interrupt a recording in every way.

## Other devices
Built: Android and Samsung TVs. LG TVs run web apps too, so the screens of `tizen/` might serve them:
- **Android**: first of all what plugs into a TV and can install an Android app: Chromecast with Google TV, Google TV Streamer, Nvidia Shield, and boxes and sticks with Android. Then phones and tablets
- **Phones and tablets**: built, in the same APK as for the TV. Still to do: trying it on real ones, the TV guide along the time on a phone held upright, sound that goes on with the screen off, and buttons in the small window

### Plan for Android
One repository with a shared core in Rust and two front ends: the Windows app as it is, and one in Kotlin for TV and phone. What is added to one app comes to the other too, wherever the system allows it.

Which devices:
- Meant to work: Android TV and Google TV devices, plain Android boxes, and Amazon's sticks that run Fire OS. Android 8 or later is proposed as the oldest, to be decided at the trial
- Cannot work: older Chromecasts, which only receive a stream sent by another device, and Amazon's sticks that run Vega OS, which is not Android: Fire TV Stick 4K Select, Stick HD (2026) and Stick 4K (2026), and by Amazon's word all sticks after them
- Uncertain: boxes from a TV operator, which may allow only the operator's choice of apps. Fire OS also blocks some apps that Amazon links to piracy
- Fire OS and many plain boxes have no Google services, so the app must not need them

In this order:
1. **Shared core**: done, in `core/`. What the lists show and what is written down moved there with `library.rs`, and what a remote control does is in `tv.rs`. The right-click menu on Windows still decides by itself what it offers, and could use the offers of `tv.rs`
2. **Trial on real devices**, above all the slowest, such as a Chromecast with Google TV: a small APK that opens a playlist and plays a channel, to settle speed, memory and the engine before any screens are made
3. **TV screens** for a remote control, then the phone layout. In steps, with a version to try after each:
   - Built: lists and covers, series with all seasons, the menu when OK is held, favourites, watch history, resuming, search, TV guide, descriptions, sorting and filters, names for series without one, settings with the size of everything, categories sorted by the app or by hand, and updates inside the app. The player has the choice of sound and subtitles, skip intro, next episode, sleep timer and the list of channels over the picture
   - Next: decide after longer use whether VLC is worth its size
4. **Moving history and favourites** between devices with the backup file (built)

Keeping the two apps in step:
- Decisions belong in the core: what plays next, where to resume, sorting, filters, history. The front ends only draw and pass on what was pressed
- The core owns the list of actions (`Act` in `main.rs` today), so that a new action stops both apps from building until each one handles it. UniFFI makes the Kotlin side of the core
- A list of features marks each as both, PC only or Android only, with the reason. Add a rule about it to `CLAUDE.md` when the work begins
- GitHub Actions builds both from the same commit, and makes a release only when both succeed
- Probably PC only: video beside the lists, the mini player as a window (built), updates without a question. Probably Android only: moving by remote control, picture-in-picture (built), "Continue watching" on the TV's home screen (gives titles to the system's launcher, so off by default or not at all)

What a trial showed:
- About a third of the code has neither Windows nor window parts: `accounts.rs`, `data.rs`, `finder.rs`, `guide.rs`, `info.rs`, `media.rs`, `net.rs`, `order.rs`, `shows.rs` and `store.rs`. With `look.rs`, `icons.rs`, `images.rs` and the first half of `series.rs` it compiles for 64-bit and 32-bit Android. Not yet run on a device
- Done since: rustls outside Windows, encryption with a key that the system's safe protects (`Keeper` in `secret.rs`, for Android's Keystore), and a folder given by the app. Downloads still need a folder of their own

To remember:
- The APK needs 32-bit ARM (`armeabi-v7a`) as well as 64-bit: Chromecast with Google TV and Google TV Streamer are reported to run 32-bit Android. Make one APK for each, and one with both for those who do not know which they have
- Engine: begin with libVLC, so that odd streams behave as on Windows. Version 3.7.8 adds about 21 MB to a 32-bit APK and 24 MB to a 64-bit one. Compare with Media3, which should be lighter but depends more on what the device can decode
  - Measured on a Chromecast with Google TV (Android 14, 32-bit), live channels, first picture and memory with the lists: HD in H.264 1.0 s and 151 MB with Media3, 1.7 s and 179 MB with libVLC; a small one in H.265 0.6 s and 142 MB against 0.7 s and 161 MB. No pictures lost with either. 288,000 titles were fetched in 8.6 s, and 25,000 listed in 76 ms
  - Films and episodes with Media3 on the same device: 720p in H.264, 4K in H.265 and 4K in Dolby Vision, each with its first picture after 1.1 s and none lost in the first seconds, with 158, 247 and 192 MB
  - So Media3 goes first and libVLC takes over by itself for what it can't play. Whether libVLC is worth its size depends on subtitles, the choice of audio track, Dolby and DTS sound and longer viewing, still to be tried
  - VLC reads all the device's fonts before its first picture and keeps the list. On a slow device that took over 30 seconds after installing, so it gets only the fonts that subtitles need (`fonts` in `Engine.kt`). Chinese, Japanese and Korean subtitles in VLC need the device to be set to one of these languages
  - Nothing of an engine may wait on the thread of the screen, and a stream starts only when the earlier one has closed its connection
- **Signing key**: updates install only over an app signed with the same key. If it is lost, the app has to be uninstalled, which deletes the watch history. One permanent key from the very first APK, also for trials. Never commit it: GitHub Actions gets it as a secret, and the owner keeps a copy offline. Those who download the APK need no key
- **Updates without a store**: like on Windows, from the latest release on GitHub: check in the background, download the APK for this device, compare its checksum, and hand it to Android, which asks before it installs. The user allows the app once to install apps
- **Developer verification**: Google extends it to apps from outside its store worldwide in 2027. Even the free account (up to 50 devices) needs a legal name and address, which has to be weighed against staying unnamed. Installing with ADB is exempt. Outside the store it covers only phones and tablets for now. See <https://developer.android.com/developer-verification>
- All in Rust with egui on Android was considered: closest to one app, but its keyboard on Android is unreliable ([issue](https://github.com/emilk/egui/issues/5590)) and a TV needs a layout of its own anyway

### Findings on Tizen
From Samsung's own pages (<https://developer.samsung.com/smarttv/develop>) and a trial of the core, in December 2026. Nothing has run on a TV.

What it takes:
- A web app: the screens made again, and Samsung's player (AVPlay) instead of VLC. LG's TVs run web apps too, so the screens might serve both
- `data.rs`, `shows.rs`, `order.rs`, `media.rs` and `intro.rs` compile to WebAssembly as they are, over a third of the core. The rest stops at random numbers, and then needs another way for files, network and threads
- A made-up playlist of 300,000 titles was read in about a second on a computer, with up to 133 MB in use, part of it for making the list. A TV is much slower
- WebAssembly works from the models of 2020 (Tizen 5.5). Their web engine is Chromium 69, that of 2026 is 130. Try the oldest first, because Rust builds for newer engines
- Web storage holds only 5 MB, so the playlist and the guide go into files. Everything saved is deleted if the app is uninstalled

What AVPlay can and cannot do:
- Can: choose sound and subtitle tracks, resume, load a subtitle file saved on the TV, move subtitles in time, set the User-Agent, and play MKV, MP4 and TS with AC3 and DD+
- **No DTS sound** on any model from 2019 to 2026, so a film with only that would be silent
- A buffer set in seconds is at least 4, so channels probably change more slowly than with the 0.5 to 2 seconds on Windows
- **Skip intro** by sound is doubtful: AVPlay can report the sound's spectrum, but Samsung has marked that as deprecated since Tizen 2.4
- Speed goes only in whole steps: 1x, 2x, 4x and so on

**Subtitles inside the provider's films and episodes must work**, or there is no point in a Tizen version: the owner has seen many players there fail at it, and some succeed. So this is tried first, before any screens:
- A web page's own video element may not see such subtitles at all. On a TV of 2019 it found none in an MKV where AVPlay found six
- AVPlay hands each line over as text (`onsubtitlechange`), and the app draws it. It works for SRT in MKV, by reports. In an MP4 a TV gave the first line only, and that app now reads the subtitles from the file by itself
- `setSilentSubtitle` differs between TVs, and in Samsung's own text: it can stop the lines from coming. AVPlay may also choose a track by itself, so "off" has to be the app's own decision
- Not known: ASS, picture subtitles (PGS, VobSub), and DVB subtitles and teletext of live channels. Samsung allows for pictures in the same call, but no report shows them working
- Ways out, if AVPlay is not enough: read the subtitles from the file beside it, which may need a second connection that many providers do not allow. Or Samsung's WASM Player, where the app takes the stream apart itself: one connection and every kind of subtitle, but far more work
- The trial: SRT, ASS and PGS in MKV, text in MP4, and a live channel with DVB subtitles, all made up for it. Also on, off, change of track, seeking and pause, on an old and a new TV

#### Getting it to people
Easier than thought at first, by what others do (December 2026, read and not tried):
- **Without the store**: free installers do the hard part. The user turns on developer mode on the TV (Apps, and App Settings at the bottom of it on newer TVs, type 12345), enters the address of the phone or computer, restarts the TV, and presses Install on the phone or computer. The installer finds the TV and makes its certificate, which mostly takes a free Samsung account
  - [Apps2Samsung](https://github.com/Apps2Samsung/Apps2Samsung): Windows, macOS, Linux and Android phones, for TVs from 2015 on. It installs from a catalogue, a file, or a GitHub repository given as a source. Its [catalogue](https://github.com/Apps2Samsung/tizen-community-packages) takes open source apps by a pull request
  - [TV Installer](https://github.com/sunic007/tvinstaller): an Android phone alone, and a reminder before the certificate ends. Small and new
  - [TizenBrew](https://github.com/reisxd/TizenBrew): a host on the TV that loads web apps from the network, which then update by themselves. But the code is fetched anew, outside our control, and updates of the host have broken it. Not the first choice
- So: a `.wgt` in each release, which these installers sign for the TV. Both the catalogue and our own repository as a source would do
- There are two certificates. The **author's** says whose app it is: an update needs the same one as the first version, or the app and its data have to go first. The **distributor's** names the TVs that may install it, and ends after about a year. A new one of these can be made with the author's kept, and then updates install over the old version and the history stays. What an installed app does when it ends is not certain, only that nothing can be installed or updated then
- **Our own installer in the phone app** (decided by the owner): the user signs in to Samsung in the phone's browser, the app asks Samsung for both certificates, signs the `.wgt` and sends it to the TV in the home network. Apps2Samsung was under the MIT licence up to 3.2.1 and shows every step; later versions are under the GPL and can't be copied from here
  - The author's key has to be kept encrypted on the phone and in the encrypted sync, because without it the history on the TV is lost with the next update. A reminder a month before the end, and a new certificate with one tap
  - Each user has a certificate of their own, made by their own phone app. The project has none, and none is ever in the repository
  - It uses a sign-in that Samsung made for its own developer tools, so it can stop working at any time
- On some newer TVs developer mode does not open at first. Resetting Smart Hub, or unplugging the TV for a minute, has helped some
- The app cannot be installed from a USB stick any more
- **Samsung's store**: a new seller can publish only in the United States. Other countries need a partnership, approved by a content manager at Samsung, and each version is reviewed, also a small one. By others' reports 5 to 20 working days each, and an open source player needed about two and a half years to get in. Not the simplest way, and at most a few versions a year
- In this order: 1. a small first version on a real TV, for subtitles, sound and speed, 2. the screens, 3. the installer in the phone app. The installer comes together with the first version, because a TV takes updates only with the certificate of the first install: made by a stranger's installer, it would have to be removed once, with its history

#### Decided by the owner
- The first version already has the final name, IPanaTV, and the final package and app ID, with no "trial" anywhere. They never change, because the TV takes an app with another ID for another app, with other data
- Both apps remind of the certificate a month before it ends: the phone app and the one on the TV. The TV app therefore has to know the date, which the installer writes into it
- It is renewed like the first install: with the phone app as the companion, in the same Wi-Fi, and over the old version
- **The same sync and backups as on Windows and Android**: the same encrypted file in Google Drive, with the same password, for those who turn it on. So the history is on all devices, and comes back even if the TV app had to be removed. The code of `sync.rs` and `secret.rs` has to run there too, or be made again with tests that both read each other's files
- To mind: a version from Samsung's store would be signed by us and not by the user's certificate. Going from one to the other means removing the app once, so the sync has to be on before that

### To think through first
- The window, `vlc.rs`, `secret.rs`, `overlay.rs` and `update.rs` are made anew for each system. Android has its Keystore in place of Windows' DPAPI
- A TV needs an interface for a remote control: large, and with a clear focus
- The design is to be as alike as possible on every device: the same sections, rows, colours and way of choosing (first highlight, then play). Differences only where a device needs them
- With a remote control: larger text, and a highlight that is always easy to find. Holding OK opens one menu at the left, on every screen: at the top what the right click offers on Windows for the highlighted title (favourite, watched, name and join, download), and below it the sections and the settings, so that these are never more than two steps away. A short OK chooses as ever
- A series has all its seasons in one list, with the seasons beside it, as on Windows
- On a TV and a phone, films and series are browsed without a small video beside them, and play in full screen. Memory is the tight part there, and many providers allow only one connection
- The app draws its own icons (`icons.rs`) and works out its colours from two (`look.rs`), so both can be taken along. The text font is still the one of Windows
- It has to be quick on a slow TV: only the rows on screen are drawn, nothing moves by itself, covers are kept small, and descriptions stay on the disk
- Moving history and favourites between devices without a server of our own: see syncing and the backup file
