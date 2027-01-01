# IPanaTV

A light Windows IPTV player in Rust: egui for the window, libVLC (loaded from `vlc\` next to the exe) for playback.

## Rules from the owner
- IPanaTV is only a player: it includes no content and works with no provider. Keep that stated in the README and where a playlist is added.
- Privacy comes first. Playlists, links and logins go only to the user's own provider, never anywhere else. No telemetry, no third-party services without asking.
- What several devices share is encrypted with the user's password, and playlists' links and logins go along only if the user ticks that. No Google account or access is ever in the repository.
- Everything saved locally is encrypted (`core/src/secret.rs`). Never print or commit a playlist, link or login. Tests use made-up data.
- Keep the app as light as possible: few dependencies, small files, little memory. Playlists can have 300,000 titles.
- The app always feels fast, light and responsive, and quick input never breaks it: a key answers at once and waits for nothing. What was asked for on the way is dropped once the user has gone on, and a late answer never moves the choice back. "quick keys at any moment" tests this on both TV apps.
- Films and episodes resume where they stopped. Live channels always start at the live moment, also after a pause, unless the user has turned on pausing for them (`core/src/rewind.rs`). What is kept for that has the limits that the user sets, never fills the drive, takes no second connection, and is deleted when the channel is left.
- The watch history and resume points must never be lost: not by a crash, a power cut, a damaged file, an update or the provider's changes. Keep the tests that damage and interrupt it, and add one for every new way it could fail.
- The repository is public. Never commit the owner's name, email, PC paths, playlists or provider. Commit as `mattira-elkjop` with GitHub's noreply address.
- Never name another IPTV app anywhere in the repository: not in code, notes, commits, the changelog or release notes. Describe a feature by what it does.
- Update checks and downloads must never delay opening the app or a stream. Updates are installed only after the app has closed.
- What one app can do, the others get too where it is possible.
- Every version of the app, on every kind of device, can share the same encrypted sync through Google Drive and open the same backups, for those who turn it on. Someone who uses several kinds of devices has one watch history on all of them. A new version (such as the one for Samsung TVs) is not finished without it, and the format stays readable for all.
- Most people have only a remote control for their TV. Wherever the TV app asks for text, it must also offer the phone (`core/src/phone.rs`, a QR code on the screen), and never need a keyboard.
- As few outside sources as possible, and no account or key where it can be avoided. If one is needed, say in the settings what it is for and that the rest works without it.
- A recording is never ended without a question, and never takes a second connection.
- The video plays beside the lists, and can go full screen.
- Everything needed for playback is bundled, so nothing has to be installed on another PC.

## Texts in the apps
For people who have never heard of the project. New texts and changed ones follow this, in every app:
1. Name what the setting does, using the usual term if there is one, and say in the help text what the user gets.
2. Everyday words, with the most important word first.
3. A name has about five words at most, and a help text is one short sentence, or two if needed.
4. The same word for the same thing everywhere.
5. An error says what happened and what to do next.
6. Longer explanations go behind "More", and nothing essential is only in a tooltip.
7. It has to be true on every device. Don't name hardware that the user may not have.

## Versions
- Ideas are kept in `BACKLOG.md`. Move them to `CHANGELOG.md` when they are built.
- All apps have the same version number, from `Cargo.toml`. For Android raise `versionCode` in `android/app/build.gradle.kts` too.
- For a new version: raise it in `Cargo.toml` and `icon.rc`, make `icon.o` again, run `cargo update -w`, and describe it in `CHANGELOG.md`. A push to `main` with a version that has no release yet makes one (`.github/workflows/build.yml`). The app updates itself from the latest release and needs the assets `IPanaTV-Windows.zip` and `IPanaTV-Windows.sig`, which the permanent key has signed (`tools/sign.js`, `src/project.der`); without it nobody on Windows gets the update. The names of the assets never change, because the page and the README link to the newest by them. The release has the TV app too, and is only made when Google accepts the project's ID. After it, put that APK's link, SHA-256 and size into `android/latest.json`, and those of `IPanaTV-Samsung.wgt` and `IPanaTV-Samsung-update.bin` into `tizen/latest.json` (see `tizen/README.md`).

## The project's page
`index.html`, `tv/` (the short address to type on a TV) and `page/` (its pictures) are the page on GitHub Pages, served from `main` as they are. It has the colours and shapes of the app, loads nothing from elsewhere and counts nobody. Its pictures are the real apps with made-up channels.

**With every new version, before it goes to `main`, compare the page and the README with what the version changes, and update both in the same push.** They are what people follow, so an old step there is a mistake in the release. Look at:
- ways to install or update, on every kind of device: a new one, a changed one, or one that no longer works (such as the phone app that puts IPanaTV on Android TVs and Samsung TVs)
- names of menus, buttons and settings that the steps mention, and the steps that the app itself shows: all three say the same
- which devices and system versions the app runs on, what it can and can't do on each, and the list of features
- the pictures, if what they show looks different now
- the addresses and names of files that both link to, and the short page in `tv/`

If nothing there has to change, say so when reporting the release.

## Commands
- Windows: `cargo test`, `cargo build --profile quick` (fast, for trying changes), `tools\package.ps1` (release folder and zip in `dist\`).
- To run a build, `vlc\` must be next to the exe: `tools\get-vlc.ps1 -To <folder of the exe>`. Set `IPANATV_DATA` to a folder of its own to keep test data apart from real settings.
- Linux and cloud sessions: `cargo check --target x86_64-pc-windows-gnu` (and `build`). The app and its tests need Windows. The part for Android compiles only for Android: `cargo check -p ipanatv-android --target aarch64-linux-android`, with the NDK's compiler as in `android/native.sh`; without `--target` its mistakes are not seen. The core's tests also run on Linux: `cargo test -p ipanatv-core`. GitHub Actions runs all tests and makes the package (`.github/workflows/build.yml`), and tries the TV app on emulators (`tv.yml`, `android/test/run.py`; one test alone: name it after the folder, or give it to the workflow as `tests`; `android/test/needed.py` decides whether a change needs the slow tests of recordings). To see the app without Windows, Wine under Xvfb shows it well, with a Wine folder for each window that is used at the same time, and a compositor for the see-through parts.

## Code
The app for Samsung TVs is in `tizen/` (see its README): the same core as WebAssembly, web pages made anew, and the TV's own player. The phone app (`android/…/samsung/`) and the Windows app (`core/src/samsung/`) install it, and then it updates itself: `starter.js` starts the newest version that it has fetched, or the one before if that one fails. So whatever a version saves must be readable by the version before it, and what is installed (`starter.js`, `worker.js`, `index.html`, `config.xml`) hardly ever changes.

What every system shares is in `core/` (its own crate, no window, no Windows): `accounts`, `data`, `drive` (Google Drive, only with the project's own ID), `adb` (the connection to an Android TV) and `installer` (puts the app on it, for the phone app and the Windows app), `near` (finds TVs in the home network), `samsung` (certificates, signing and installing for Samsung TVs, for the Windows app), `events` (the time in the name of an event), `episodes` (of series that the provider tells only by name at first), `finder`, `guide`, `info`, `intro`, `kavi` (Finland's own age ratings), `media`, `names`, `net`, `order`, `past` (programmes that the provider keeps), `place` (files in a folder that may be in the network and may be gone for a while), `phone` (typing on a phone for a TV, with its page `phone.html`), `ratings` (age ratings and scores, off by default), `portal` (portals for TV boxes: their lists, and the short-lived address of each title when it plays), `rates` (which rate of a screen suits a video), `recorder` (records a channel, and gives it and recordings to the player through an address on the device itself), `rewind` (keeps a live channel on the disk for pausing and going back), `schedule` (planned recordings: when they begin and end, what gives way, when the device has to be awake), `secret`, `share` (shared folders, SMB, without anything of the system), `shows`, `skip` (learns intros while an episode plays), `store`, `stream` (what is in a transport stream, with its times made even), `sync` (backup file, and joining what several devices know), `themes`, `wiki` (covers, texts and age ratings from Wikipedia and Wikidata), `library` (what the lists show, favourites and history on top of the others), `tv` (what a TV app shows and does). The Windows app in `src/` uses it under the same names (`crate::data`). Decisions belong in the core, so that every app makes them alike: move them there when a second app needs them.

- `main.rs` state, actions, downloads · `browse.rs` the window: places, categories, lists, covers · `about.rs` the panel about the chosen title · `timeline.rs` TV guide view · `settings.rs` settings pages · `look.rs` colours, buttons and rows · `icons.rs` drawn icons
- `player_page.rs` video, controls, resume, list in full screen · `overlay.rs` see-through controls in full screen · `vlc.rs` libVLC on its own thread
- `playlists.rs` playlist dialog · `accounts.rs` M3U and Xtream logins · `net.rs` fetching and downloads · `data.rs` playlist parsing · `guide.rs` TV guide, with its texts on the disk · `info.rs` descriptions from the provider · `shows.rs` episodes into series by their titles · `names.rs` names from the provider's lists and the user's own, `series.rs` naming and joining on screen · `order.rs` sorting and filters · `intro.rs` finds intros by how loud episodes are, `skip.rs` its button, with VLC's levels for `skip` in the core · `extras.rs` watched marks, new episodes, next episode, sleep timer, last channel
- `pause.rs` pausing and rewinding live channels: the buttons, the line and the settings
- `install.rs` the page that puts the app on Android and Samsung TVs, with the TV key
- `network.rs` the dialog for a shared folder · `screen.rs` the refresh rate in full screen · `mini.rs` the window as a mini player
- `record.rs` recording: its menus, questions, list and settings · `plan.rs` planned recordings: their dialogs, warnings and list · `wake.rs` the task that wakes Windows for them, and starts the app with `--recording`
- `mine.rs` the user's own categories, guide choices, PIN, reminders, backup and sync, with their dialogs
- `images.rs` covers and logos · `finder.rs` missing covers from public databases, off by default · `store.rs` settings, history, downloads · `secret.rs` encryption · `media.rs` film length and speed sums · `update.rs` new versions · `tests.rs`
- VLC draws in its own child window that covers anything egui paints there. Pop-ups and tooltips over it are cut out of that window (`uncover_popups`).
- VLC's level meter (`audiobargraph_a`) tells how loud the sound is, in bursts ahead of what is heard. `Places` in `vlc.rs` works out where in the film each level belongs by counting them, not by when they arrive.
- Colours come only from `Look`, which works them out from the chosen background and accent. A test checks that every pair can be read.
- Lists draw only the rows on screen, all of one height, and nothing is animated. Keep it so: the design is to run on slow TVs later.
- Saved files have earlier copies (`COPIES` in `store.rs`). After the user deletes something, use the `save_after_delete` functions so that it does not live on in those.
- `icon.o` holds the exe's icon and version; `icon.rc` says how to make it again.
