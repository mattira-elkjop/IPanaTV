<img src="page/icon.svg" width="72" alt="">

# IPanaTV

A light, free and open IPTV player for Windows, Android TV, Android phones and tablets, and Samsung TVs.

> **IPanaTV is only a player.** It includes no channels, films, playlists or other content, and it is not connected to or working with any IPTV provider. You add your own playlist, from a provider whose content you have the right to watch.

![IPanaTV on Windows: covers of movies, with a live channel playing beside them](page/windows.webp)

## Download
| Your device | |
|---|---|
| Windows 10 or 11, 64-bit | **[Download](https://github.com/mattira-elkjop/IPanaTV/releases/latest/download/IPanaTV-Windows.zip)**, then [the steps](#windows) |
| Android phone or tablet, Android 8 or newer | **[Download](https://github.com/mattira-elkjop/IPanaTV/releases/latest/download/IPanaTV-Android.apk)**, then [the steps](#android-phones-and-tablets) |
| Android TV or Google TV, Android 8 or newer | With the app on Windows or an Android phone, or with an address to type on the TV, see [the steps](#android-tv-and-google-tv) |
| Samsung TV from 2020 or newer | With the app on Windows or an Android phone, see [the steps](#samsung-tv) |

These links always lead to the newest version. The same with pictures, made for phones too: **[mattira-elkjop.github.io/IPanaTV](https://mattira-elkjop.github.io/IPanaTV/)**

## Install
### Windows
1. Right-click the downloaded file and choose **Properties**. Tick **Unblock** at the bottom, if it is there, and press **OK**.
2. Right-click the file again and choose **Extract All**. Pick a folder where the app can stay.
3. Open the folder and start **IPanaTV**. Keep the `vlc` folder next to it.

**"Windows protected your PC"**: Windows shows this for programs without a paid signature. Choose **More info**, then **Run anyway**. It asks only the first time.

### Android phones and tablets
1. Download the file on the device. If the browser asks, choose to keep it.
2. Open it. Android asks whether your browser may install apps: tap **Settings**, allow it, and go back.
3. Tap **Install**.

### Android TV and Google TV
There are three ways, the easiest first. All three give the same app, and it updates itself afterwards.

**From Windows, or an Android phone or tablet, with IPanaTV on it**

It sends the app over your home network, so nothing is typed or downloaded on the TV. Both have to be in the same network. One device can do that for several TVs.
1. On the TV, open **Settings**, **System**, **About** and press OK seven times on **Android TV OS build**.
2. Go back to **System**, open **Developer options** and turn on **Wireless debugging**. Press OK on it and choose **Pair device with pairing code**. Leave the code on the screen. Older TVs have **USB debugging** or **Network debugging** instead, and show no code.
3. In IPanaTV, open **Settings**, **Install on a TV** on Windows, or **Settings**, **Android TV** on the phone. Choose **Find my TV** and type the code. An older TV asks on its screen instead: choose **Allow** there.
4. IPanaTV is installed and opens on the TV. If it only says that the TV is chosen, press **Install** as well.
5. Turn debugging off again on the TV. IPanaTV works without it.

**With an address, on the TV itself**
1. Install **Downloader** by AFTVnews from the TV's app store. It is free.
2. Allow it to install apps: in the TV's **Settings**, **Apps**, **Security & restrictions**, **Unknown sources**, turn on **Downloader**. If you can't find it, open **Settings**, **System**, **About**, press OK seven times on **Android TV OS build**, and look again.
3. Open Downloader and type `mattira-elkjop.github.io/IPanaTV/tv`, with the same capital letters.
4. Choose **Download**, and then **Install**.

**With a USB stick**: [download the file](https://github.com/mattira-elkjop/IPanaTV/releases/latest/download/IPanaTV-Android.apk) on a computer, copy it to the stick, and open it on the TV with a file manager from the TV's app store.

Amazon's newest sticks (Fire TV Stick 4K Select, and Fire TV Stick HD from 2026) take no apps from outside Amazon's store. IPanaTV hasn't been tried on the older ones.

Your playlist needs no typing on the TV: scan the QR code that the app shows with any phone. Or choose **Get it from Google Drive**, if another device of yours already shares its playlist logins through Backup and sync.

### Samsung TV
IPanaTV on Windows, or on an Android phone or tablet, puts the app on the TV. You need a free Samsung account, and both have to be in the same network. On Windows open **Settings**, **Install on a TV**. On the phone open **Settings**, **Samsung TV**. Then follow the three steps. One device can do that for several TVs.

The first step is the TV's developer mode, which is well hidden:
1. Open **Apps** on the TV. On newer TVs, where Apps is a tab of the home screen, scroll all the way down and open **App Settings**. On older ones stay in Apps.
2. Type **12345** with the remote. If it has no number keys, its **123** button shows numbers on the screen.
3. In the window that opens, turn on **Developer mode** and type the address of your phone or computer, which the app shows.
4. Hold the remote's power button until the TV restarts. Leave developer mode on: turning it off can remove the app.

Samsung's certificate for your TV lasts about a year. The device that installed it reminds you before it ends, and renewing keeps the watch history. Keep the TV key, as the app asks you to: save it to a file, or tick it for your encrypted sync. Without that key, updates delete the TV's watch history. It has nearly everything that the others have. The TV's own player leaves no way for recording, pausing live TV and skipping intros.

### Updates
On Windows and Android the app tells you about a new version and installs it if you want. On a Samsung TV the app fetches it in the background and uses it the next time you open the app. If a new version doesn't start there, the one before it comes back. The TV needs the phone or computer again only to renew the certificate, or when the app says so.

You can check that a file is the one published here: its SHA-256 checksum is shown next to it on the [release page](https://github.com/mattira-elkjop/IPanaTV/releases/latest). In PowerShell, `Get-FileHash` gives the one of your copy.

## What it does
- M3U links and files, Xtream logins, portals for TV boxes (Stalker, Ministra) and TV guides (EPG); several playlists side by side
- Live TV, movies and series kept apart, with logos and covers, categories and fast search
- Short descriptions of programmes, films, series and episodes before you choose
- Channels as a list or as a TV guide along the time
- Dark and light themes, or your own colours, with clearer texts and lines for those who need them
- Series open into seasons and episodes, and go on with the next one, also by themselves if you want
- Name a series yourself, or join two that are one, with a right click
- Mark episodes, seasons or whole series as watched
- A quiet mark when a series you have watched goes on with new episodes
- A button that skips the intro of a series, learned from its sound while you watch
- Skips recaps and end credits too, where the file marks them
- Search that also finds what is on now and what comes later, with reminders that also come while the app is closed (not on Samsung TVs yet), and programmes that have been on already if your provider keeps them
- The times of the TV guide moved for all channels, a category or one channel, and its channel chosen by hand
- Playback speed, picture shape, and sound and subtitles moved in time
- Sleep timer
- The refresh rate of the screen matched to the video in full screen, if you turn it on
- For providers that need it: what the app calls itself there (the User-Agent). And another player for what you would rather watch in one
- Sorting by name, what was added last, year and what you watched last
- The video plays beside the lists, in full screen with the list over it, or in a small window that stays above all others
- Follow events, such as the matches of your team, by the words in their names: they are among the favourites for as long as your provider lists them, the next one first. If you want, the app tells when there is a new one
- Watch next: a mark for single films and episodes, which goes by itself when you have watched them to the end
- Record a channel to a folder, a USB drive or a shared folder in your network, and watch it meanwhile with the same connection
- Pause live channels and go back in them, if you turn it on, within the time and room that you allow
- What one device has recorded to a shared folder is on your others too, and goes on where you stopped
- Plan recordings from the TV guide or by time. The device may sleep: it is woken for them
- Missing covers and descriptions, and age ratings, found without any account, if you turn them on
- On a TV: search what is open, by going up from the titles or the categories
- On a TV: hold OK over the picture for a row of buttons, such as subtitles, recording or the sleep timer
- On a TV: type long links, logins and passwords on your phone, through a QR code
- Age ratings for your country, and scores from IMDb and Rotten Tomatoes, if you turn them on
- Text and buttons in the size you want
- Start with the channel that you watched last, if you like
- Favourites as the first category of live, movies and series, categories of your own, and the provider's in your own order or hidden
- A PIN for chosen categories or the whole app, with a lock that shows what is open, and a private mode without history
- Live TV, movies and series each have categories, locks and hidden categories of their own
- The same history and favourites on several devices, through your Google Drive or a folder that you share between them. That is your backup too, with restore points from the last days and months. Or save it all to an encrypted file
- A larger buffer for a channel that keeps stopping, until you change the channel
- Speed check, other versions of a title, and downloads that start playing as soon as they can be watched without stops
- What a programme is about and what comes after it, over the picture while you watch
- Continue has what you watched, the latest first: films resume where you stopped, a series goes on with the right episode and comes to the top when it has new ones, live channels are always live. A green tick marks what you have finished
- Live, movies and series open where you left them
- Subtitles and audio tracks, also from your own subtitle files. Samsung TVs don't find the subtitles of some live channels
- Downloads that continue after an interruption


| | |
|---|---|
| ![The TV guide on Android TV](page/tv-guide.webp) | ![Movies on a Samsung TV](page/samsung.webp) |

The channels and titles in the pictures are made up.

## Privacy
Links and logins are encrypted on your computer and are sent only to your own provider. Covers and logos come from the image servers named in your playlist; you can turn them off in Settings, **Covers and descriptions**. Descriptions of programmes come from your TV guide. For those of films, series and episodes, for the names of series whose titles have none, and for the end of your subscription, your own provider is asked with the login you already use there. The answers are kept encrypted, and you can turn descriptions off in the same place. To look for a new version the app asks GitHub for the latest release, without sending anything about you; you can turn that off in Settings, **Updates**. Nothing else is sent anywhere.

If you turn on **Backup and sync**, the watch history, favourites, what you want to watch next, the words you follow, categories and settings are encrypted with your own password and written to the folder that you choose, or to your Google Drive: one file, `IPanaTV.sync`, and restore points beside it, `IPanaTV before <day>.backup`. The app can reach nothing else in the Drive. Links and logins go along only if you tick that, and a shared folder for recordings has a tick of its own. When you untick it, they are taken out of the file and the restore points too. Nobody can open it without the password, and nobody can bring that back.

**What is kept of a live channel** so that you can pause it or go back is an ordinary file too, in the place that you choose. It is deleted when you leave the channel, or at the next start if the app was closed by force.

**Recordings** are ordinary video files in the folder that you choose. They are not encrypted, so that any player opens them. The login of a shared folder in your network is kept encrypted on the device where you typed it, and goes only to the device that has the folder. Your own devices get it too if you tick **Include my network folder** for the sync. What one of them has recorded in that folder, the others find there. The names and channels of those recordings, and how far you have watched them, are in the sync as well.

The [privacy policy](PRIVACY.md) has all of this in detail, also for Google Drive.

If you turn on **Find missing covers and descriptions** in Settings, the names of titles without a cover or description of their own are sent to [TVmaze](https://www.tvmaze.com) and [Wikipedia](https://en.wikipedia.org), which need no account, or to [TMDB](https://www.themoviedb.org) if you add your own key. It is off until you do. Your playlist, links, logins and history are never sent. This product uses the TMDB API but is not endorsed or certified by TMDB.

**Age ratings** and **scores** are off too until you turn them on. Then the names of films and series that you stay on are sent to Wikipedia and [Wikidata](https://www.wikidata.org) for the ratings, to the register of [KAVI](https://luokittelu.kavi.fi), Finland's authority for them, if your country there is Finland, or to [TMDB](https://www.themoviedb.org) if you add your own key, and to [OMDb](https://www.omdbapi.com) for the scores at IMDb and Rotten Tomatoes, with a free key of your own. The country for the ratings comes from the settings of your device, or you choose it. Where you are is never looked up. IPanaTV has nothing to do with any of these services.

## Keys on Windows
| Key | |
|---|---|
| ↑ ↓, Enter | Choose, and play or open |
| ← → among covers and in the TV guide | Choose |
| Ctrl+K | Search |
| Space | Pause |
| S | Add to or remove from favourites. With an episode it is the whole series |
| W | Add a film or an episode to Watch next, or take it away |
| I | Skip the intro, recap or credits, while the button for it is there |
| ← → elsewhere | Back 10 s, forward 30 s |
| F or double-click | Full screen |
| M | Mini player: a small window that stays above all others |
| ↑ ↓ in full screen | Volume |
| Enter in full screen | The list over the picture |
| Page Up, Page Down | Previous and next channel |
| L | Back to the last channel, and again to return |
| 0–9 | Go to the channel with that number |
| Esc | One step back: close a menu or the settings, leave full screen, stop |
| Backspace | Leave a series |

See [what has changed](CHANGELOG.md) and [what may come](BACKLOG.md).

## Build
The notes for the other apps: [Android](android/README.md), [Samsung TV](tizen/README.md). For Windows:

Install [Rust](https://rustup.rs), then run `tools\package.ps1`.

To sync through Google Drive, a build needs an ID of its own from Google, in the environment variables `IPANATV_GOOGLE_ID` and `IPANATV_GOOGLE_SECRET`. Without them the app leaves that choice out.

## Licence
IPanaTV is open source under the [MIT licence](LICENSE): anyone may use, change and share it, also in a version of their own, as long as the licence text stays with it. Its Rust libraries, listed in `Cargo.lock`, have licences of their own that allow the same; they are in `LICENCES.txt` beside the app. [VLC](https://www.videolan.org/vlc/) by VideoLAN is included unchanged and keeps its own licence, in `vlc\COPYING.txt`. Suggested passwords are made of words from the [large word list](https://www.eff.org/dice) of the Electronic Frontier Foundation ([CC BY 3.0 US](https://creativecommons.org/licenses/by/3.0/us/)).
