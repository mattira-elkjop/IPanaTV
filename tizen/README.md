# IPanaTV for Samsung TVs

A web app for Samsung TVs from 2020 (Tizen 5.5) or newer. People install it from the phone app: Settings, **Samsung TV**. Samsung's store is not used.

- `native/` is the bridge to the shared core (`../core`), which decides everything, as in the other apps. It becomes WebAssembly. TVs of 2020 have the web engine of Chromium 69, so `build.sh` rewrites it with [Binaryen](https://github.com/WebAssembly/binaryen) to what that one knows
- `app/core.js` runs the core beside the screen (or on it, if a TV allows no workers), and gives it files, time and the network. `app/safe.js` keeps what is saved: a database, and a second copy of what must not be lost in two files that take turns, each with a checksum. The key is in the TV's own key store
- `app/app.js` the screens, `app/player.js` the picture, sound and subtitles, through Samsung's AVPlay
- `app/config.xml` the name and ID. **They never change**: another ID would be another app, without the history

## Making it
`./build.sh` needs Rust with the target `wasm32-wasip1`, and Node. It writes `out/IPanaTV-Samsung-<version>.wgt`, without a signature: the phone signs it with the user's own certificate, and adds `signed.json`, which tells when that ends.

## Trying it
Without a TV, in a browser with a pretend TV, player and provider:
- `node test/app.test.js` the whole app. `--old=<Chromium 69>` tries it as on the oldest TVs, `--shots=<folder>` saves pictures
- `node test/player.test.js` the player alone

Only a real TV shows whether its player does what Samsung describes, above all subtitles inside films.

## Releasing
The release has the `.wgt`. Afterwards put its `version`, `link`, `sha256` and `size` into `latest.json` here. The phone and the TV look there for newer versions.
