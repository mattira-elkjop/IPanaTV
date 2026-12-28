# IPanaTV for Android

For TVs with a remote control. It has the lists, series with all their seasons, favourites, the watch history and resuming. What is still to come is in `../BACKLOG.md`.

- `native/` is the bridge to the shared core (`../core`), `app/` the app in Kotlin with Android's own views.
- What is shown and what a press does is decided in `../core/src/tv.rs`. Kotlin only draws and plays: `MainActivity.kt` the screens, `Lines.kt` every list, `Look.kt` colours, texts and icons, `Images.kt` covers and logos, `PlayerView.kt` the player, `Engine.kt` Media3 and VLC, `Core.kt` the way to the core, `Safe.kt` the key that protects what is saved.
- Media3 plays first, because it starts sooner and needs less memory. VLC takes over by itself what Media3 can't play.
- All calls to the core that can take time go through one thread (`work`), one after the other. Nothing of the core, the network or an engine may wait on the thread of the screen.
- To build: `ANDROID_HOME` with NDK 29 and platform 36, the Rust targets `armv7-linux-androideabi` and `aarch64-linux-android`, and Gradle 9.9. Run `./native.sh`, then `gradle assembleRelease`.
- The key that signs the released versions is not here. Without `IPANATV_KEY` (a PKCS12 file) and `IPANATV_KEY_PASSWORD` the build is signed with a key of your own computer, and does not install over a released version.
- `IPANATV_ABIS=x86` makes one for an emulator, after `./native.sh x86`.
