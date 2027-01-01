# Privacy policy of IPanaTV

Last changed: 1 January 2027

IPanaTV is a media player for Windows, Android TVs, phones and tablets, and Samsung TVs. It is free and open source, so everything said here can be checked in its [code](https://github.com/mattira-elkjop/IPanaTV). **The people who make it receive no data about you.** There are no accounts, no advertisements, no statistics and no servers of our own.

## What stays on your device
Your playlists with their links and logins, watch history, favourites, what you want to watch next, the words you follow, categories, settings and your keys for other services are saved on your device, encrypted. If you delete the app's data, they are gone.

Recordings and downloads are different: they are ordinary video files in the folder that you choose, and are not encrypted. They stay there until you delete them. If you turn on pausing or rewinding of live channels, what is kept of the channel is such a file as well, until you leave the channel. After a crash it is deleted at the next start. What you plan to record is kept encrypted, on that device only. So that Windows can wake the computer, its Task Scheduler is told the times, but not what is recorded. Reminders work the same way: the device itself wakes up or shows them, no server is involved, and Windows and Android are told the times only. A notification on a phone shows the programme and the channel, unless the channel is locked.

If you record to a shared folder in your own network, its address, user name and password are kept encrypted on that device. They go only to the device that has the folder, and are never in a backup file. They are synced to your other devices only if you turn on **Include my network folder**, which is off at first. What you have recorded there, from which channel and how far you have watched it, is synced like the rest of your watch history.

## Whom the app contacts
- **Your own provider**, and the servers named in your playlist: to fetch the playlist, the TV guide, pictures, descriptions and what you play. Your login, or the MAC address for a portal, goes only to your provider. Like every server on the internet, they see your IP address.
- **A device in your own network**, only if you choose a shared folder there for recordings.
- **Another player**, only if you choose to play a title in one: it gets the title's link, which usually has your login in it.
- **GitHub**: to look for a new version and to download it. Nothing about you or your use is sent along. You can turn the check off in the settings.
- **TVmaze and Wikipedia, or TMDB if you add a key of your own**, only if you let the app look for missing covers and descriptions in public film databases: they get the names of titles that lack a cover or description. This is off until you turn it on.
- **Wikipedia and Wikidata, or TMDB if you add a key of your own**, only if you turn on age ratings: they get the names of films and series that you stay on, their year or their number there, and TMDB your key. The app compares the answer with the country that is set on your device, or that you choose. The country is not sent, and your location is never looked up. This is off until you turn it on.
- **KAVI**, Finland's authority for age ratings, only if you turn on age ratings and the country for them is Finland: its public register gets the names of films and series that you stay on.
- **OMDb**, only if you turn on scores: it gets the same, and the season and number of an episode, with your own key for it. It also tells the age rating of single episodes. The scores are those of IMDb and Rotten Tomatoes, which are not contacted. This is off until you turn it on.
- **The Android TV that you choose**, only if you put IPanaTV on that TV with the app on a phone or computer: see below.
- **Samsung, and the Samsung TV that you choose**, only if you put IPanaTV on that TV in the same way: see below.
- **Google Drive**, only if you turn on the sync and sign in: see below.

These services handle what they receive by their own privacy policies.

## Typing on your phone
Android TV can show a QR code, so that you can type a link, login, key or password on your phone. The page that opens comes from the TV itself, and only devices in your own network reach it. It is there only while the TV asks. What you type is encrypted with a key that is in the QR code and is not sent over the network. Nothing of it goes to the internet, or to us.

## Putting IPanaTV on an Android TV
The apps for Windows, and for Android phones and tablets, can do this over your home network. It only starts when you choose it. Nothing goes to the internet for it, except that Windows gets the app for the TV from GitHub.

- **What stays on your phone or computer**, encrypted: the key that lets it into the TV, and the name and address of each TV. They are never synced.
- **In your network**, the app looks for Android TVs only when you tell it to.

## Putting IPanaTV on a Samsung TV
The apps for Windows, and for Android phones and tablets, can do this over your home network. It only starts when you choose it.

- **The sign-in** is on Samsung's own page. It opens in your browser, where the app can't see what you type, or inside the app if you choose that. The app doesn't read or keep your password. It gets an access from Samsung, uses it once to ask for your certificates, and does not save it.
- **What Samsung receives** for the certificates: your account's number, your email address, and the number of each TV that you install on. Samsung puts the email address and the numbers into a certificate, which goes to the TV as a part of the app.
- **What stays on your phone or computer**, encrypted: the key made for your TV with its certificates, and the name, address and number of each TV. The key leaves that device only in a file that you save, encrypted with your password, or in your encrypted sync, if you tick that.
- **In your network**, the app looks for Samsung TVs only when you tell it to.

## Google Drive
Syncing through Google Drive is a choice, and is off until you turn it on. It keeps your watch history the same on your devices.

- **What the app can reach.** It asks Google for one permission only, `drive.file`: files that the app has made itself. It can't see, change or delete any other file of yours. It does not ask for your name, email address or contacts.
- **What it stores there.** One file, `IPanaTV.sync`, with your watch history, favourites, what you want to watch next, the words you follow, categories and most settings, and by a number that says nothing else how many of your devices take part. Beside it restore points, `IPanaTV before <day>.backup`: earlier copies of that file, one for each of the last seven days of use, one for each of the last months, and up to three from before you went back to one. Your playlists' links and logins, and your keys for TMDB and OMDb, are in these files only if you turn that on yourself. The same goes for the key for your Samsung TVs, and for the login of a shared folder for recordings, which each have a tick of their own. If you turn it off again, files without them take their place, and those that had them are deleted.
- **How it is protected.** The files are encrypted with your sync password before they leave your device. Neither Google nor we can read them, and nobody can bring the password back.
- **What it is used for.** Only for showing you the same on your own devices. It is never sold, shared, used for advertising, or given to anyone else.
- **The access to your Drive** is kept encrypted on your device. It goes nowhere but to Google.

### Stopping and deleting
- Turning the sync off in the app deletes the access to your Drive from that device. Your other devices go on syncing. To take the access away from all of them, remove IPanaTV at <https://myaccount.google.com/connections>.
- The files stay in your Drive, for your other devices. You see them there like any others, and can delete them when you no longer sync.

## Backup files and syncing through a folder
Both are encrypted with your password and are written only to where you choose. You choose whether your playlists' links and logins are in a backup file, and in what is synced. A folder that is synced has restore points too. If the place you choose belongs to a service such as OneDrive, that service stores the encrypted file.

## Changes and questions
Changes to this policy are made on this page, and its [history](https://github.com/mattira-elkjop/IPanaTV/commits/main/PRIVACY.md) shows them all. Ask questions in the [issues](https://github.com/mattira-elkjop/IPanaTV/issues), which are public, so leave out links and logins.
