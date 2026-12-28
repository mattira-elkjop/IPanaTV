# IPanaTV for Android

A trial so far: it opens a playlist, plays a title with one of two engines and shows how that went. The plan is in `../BACKLOG.md`.

- `native/` is the bridge to the shared core (`../core`), `app/` the app in Kotlin with Android's own views.
- To build: `ANDROID_HOME` with NDK 29 and platform 36, the Rust targets `armv7-linux-androideabi` and `aarch64-linux-android`, and Gradle 9.9. Run `./native.sh`, then `gradle assembleRelease`.
- The key that signs the released versions is not here. Without `IPANATV_KEY` (a PKCS12 file) and `IPANATV_KEY_PASSWORD` the build is signed with a key of your own computer, and does not install over a released version.
- `IPANATV_ABIS=x86` makes one for an emulator, after `./native.sh x86`.
