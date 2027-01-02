# IPanaTV for Samsung TVs

A web app for Samsung TVs from 2020 (Tizen 5.5) or newer. People install it from the phone app (Settings, **Samsung TV**) or the app for Windows (Settings, **Install on a TV**). Samsung's store is not used.

- `native/` is the bridge to the shared core (`../core`), which decides everything, as in the other apps. It becomes WebAssembly. TVs of 2020 have the web engine of Chromium 69, so `build.sh` rewrites it with [Binaryen](https://github.com/WebAssembly/binaryen) to what that one knows
- `app/core.js` runs the core beside the screen (or on it, if a TV allows no workers), and gives it files, time and the network. `app/safe.js` keeps what is saved: a database, and a second copy of what must not be lost in two files that take turns, each with a checksum. The key is in the TV's own key store. A newer playlist or TV guide is made by a second worker, so that the lists go on meanwhile
- `app/timeline.js` the TV guide along the time
- `app/app.js` the screens, `app/player.js` the picture, sound and subtitles, through Samsung's AVPlay
- `app/stream.js` reads a live channel by itself, for the subtitles that AVPlay doesn't tell of. So far only a trial in Technical details. Its tests (`node tizen/test/stream.test.js`) use `test/live.ts`, which `test/live.py` makes
- `app/starter.js` what is installed begins with this. It starts the newest version that the app has fetched, or the installed one, and `app/worker.js` runs the core of a fetched one. These two, `app/index.html` and `app/config.xml` only change by an installation from the phone, so they hardly ever do. If they must, raise `NUMBER` in the starter and `NEEDS` in `pack.js`: TVs with an older starter then ask for the phone. Everything else comes with an update: a new script or style goes into `data-run` in `index.html`
- `app/config.xml` the name and ID. **They never change**: another ID would be another app, without the history

## Making it
`./build.sh` needs Rust with the target `wasm32-wasip1`, and Node. It writes `out/IPanaTV-Samsung-<version>.wgt`, without a signature: the phone signs it with the user's own certificate, and adds `signed.json`, which tells when that ends.

## Updating itself
`pack.js` puts the files of a version into one, signed with the project's permanent key, whose public half is in `starter.js`. Whoever makes an app of their own from this needs a key of their own there, and another ID in `app/config.xml`. The app looks into `latest.json` twice a day, unless that is turned off. It fetches a newer version while nothing plays, checks its size, SHA-256 and signature, and keeps it in a database of its own (`ipanatv-app`), beside the one that runs. The next start uses it, and checks the signature again.

A version says when it has come up (`Starter.well`) and when it can be used (`Starter.good`). A new one that stops, doesn't come up within a minute, or was begun twice in vain is refused for good, and the one before it starts again. The installed one is always there. If a TV doesn't run fetched scripts at all, the app finds that out before it fetches anything, and sends the user to the phone.

The history has its own database, which all versions share. So a version must save nothing that the one before it can't read.

## Trying it
Without a TV, in a browser with a pretend TV, player and provider:
- `node test/app.test.js` the whole app. `--old=<Chromium 69>` tries it as on the oldest TVs, `--shots=<folder>` saves pictures, `updates` runs only the tests of updating, `app` the others
- `node test/player.test.js` the player alone

Only a real TV shows whether its player does what Samsung describes, above all subtitles inside films.

## Releasing
The release has `IPanaTV-Samsung.wgt` for the phone and `IPanaTV-Samsung-update.bin` for TVs that have the app. Afterwards put `version`, and the `link`, `sha256` and `size` of the `.wgt`, into `latest.json` here, and under `update` the `link`, `sha256` and `size` of the `.bin` with its `needs`, which `pack.js` prints. The phone and the TV look there for newer versions.
