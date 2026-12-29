# IPanaTV for Android

For TVs with a remote control. It has the lists, search, live channels with the TV guide over the picture, series with all their seasons, favourites, events followed by the words in their names, the watch history, resuming, skip intro, and the choice of sound and subtitles. Also categories of your own, channels by their number, reminders, programmes that have been on already, moved times in the TV guide, a PIN, private mode, and backups. What is still to come is in `../BACKLOG.md`.

- `native/` is the bridge to the shared core (`../core`), `app/` the app in Kotlin with Android's own views.
- What is shown and what a press does is decided in `../core/src/tv.rs`. Kotlin only draws and plays: `MainActivity.kt` the screens, `Lines.kt` every list, `Look.kt` colours, texts and icons, `Timeline.kt` the TV guide, `Images.kt` covers and logos, `PlayerView.kt` the player, `Engine.kt` Media3 and VLC with their tracks, `Updates.kt` new versions, `Handover.kt` a page for a phone or PC in the same network that takes or gives a backup, because most TVs can't choose a file, `Core.kt` the way to the core, `Safe.kt` the key that protects what is saved.
- Media3 plays first, because it starts sooner and needs less memory. VLC takes over by itself what Media3 can't play, and what only it can do: moving sound and subtitles in time, and another speed for sound that goes to a receiver undecoded.
- All calls to the core that can take time go through one thread (`work`), one after the other. Nothing of the core, the network or an engine may wait on the thread of the screen.
- To build: `ANDROID_HOME` with NDK 29 and platform 36, the Rust targets `armv7-linux-androideabi` and `aarch64-linux-android`, and Gradle 9.9. Run `./native.sh`, which also collects the licences for the app, then `gradle assembleRelease`.
- The key that signs the released versions is not here. Without `IPANATV_KEY` (a PKCS12 file) and `IPANATV_KEY_PASSWORD` the build is signed with a key of your own computer, and does not install over a released version.
- `IPANATV_ABIS=x86` makes one for an emulator, after `./native.sh x86`.
- Every size is multiplied by `size` in `Look.kt`, which the user chooses in the settings.
- `latest.json` names the newest version: its `code` (as in `app/build.gradle.kts`), name, the link to the APK, its SHA-256 and its size. The app looks there, so publish the APK first and change this file after it. `IPANATV_UPDATES` gives a build another address, to try this.
