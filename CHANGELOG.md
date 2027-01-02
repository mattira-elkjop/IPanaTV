# Changes

## 1.38.0

On Samsung TVs:
- **A trial of subtitles in live channels.** Samsung's player doesn't tell of them, so the app reads the channel by itself, over the one connection, and draws DVB subtitles and teletext over the picture. While a channel plays, open **Technical details** and press Left. The page tells what your TV can do. Everything else plays as before

## 1.37.1

On Samsung TVs:
- **The small picture ends when you leave Live TV.** It stayed over the settings, films and series, and the channel went on. Other devices already did this
- **Going through covers is quick.** The TV fetched and read each cover that went past. Now it reads those that are on the screen when you pause
- A cover that was found makes only its own place anew, and no longer all on the screen
- **Settings, About** tells where your keys were the slowest

## 1.37.0

**The app opens much faster for those who have used it for long.** It went through all titles of the playlist once for every group of favourites and for the watch history, and at every opening it searched all episodes for series that the provider has taken away. A computer does in 0.13 s now what took it 0.4 s. All devices gain from this, slow TVs the most.

On Samsung TVs:
- **The small picture beside the guide shows on TVs that left it black.** They put it out of the screen, which the test in **Technical details** has shown
- **The app goes on answering while the playlist is refreshed.** Most of that work is done beside it
- **Descriptions of programmes come at once**, and no longer after a pause of 0.7 s
- **Settings, About** tells what opening the playlist was spent on

On all devices, times in the TV guide are read faster when it is refreshed.

## 1.36.0

**Reminders also come while the app is closed**, without any server. Each device has its own choice in Settings, Channels and guide:
- **When reminders come**: at the start, or 5, 10, 15, 30 or 60 minutes before, on all devices
- **Reminders when closed**:
  - A phone or tablet shows a notification. It is on at first, and Android asks for your permission with the first reminder
  - An Android TV turns on and opens IPanaTV, which asks whether to watch the programme. It is off at first. From Android 10 on, the app shows you which permission the TV needs
  - Windows wakes the computer if it sleeps, and opens IPanaTV. It is off at first
- A reminder for a locked channel doesn't tell its name or the programme. With a PIN for the whole app, none does
- On Windows, the button in the taskbar blinks if a reminder comes while the window is behind others
- On Samsung TVs reminders still need the app to be open

**The Samsung app answers the remote control faster.** A key press redraws only the rows that change, and no longer the whole guide or list. Logos stay in place meanwhile. What can wait, such as descriptions and sync, no longer starts between two key presses. **Settings**, **About** tells how long your last key presses took to show

## 1.35.0

On all devices:
- **A new device can get its playlist from Google Drive.** Choose **Get it from Google Drive** on the first page, sign in with the code, and enter your sync password. The playlist comes with your favourites and watch history, and the device is in the sync from then on. It needs **Backup and sync** on another device of yours, with the playlist logins included. If they are not, the app tells what to do
- **Samsung TVs: Settings, About tells what opening the app was spent on**, this time and the time before
- **Samsung TVs: sync, descriptions and covers wait until the lists are there** when the app opens
- **The TV guide is refreshed again by itself on Android and Samsung TVs, phones and tablets.** With a saved guide the app waited half an hour before it looked for a newer one, and with "At each opening" it never did. After some days the guide was gone
- **Samsung TVs: the guide is there while the playlist is refreshed** when the app opens. The plain list stood in its place until then. Empty rows tell when a newer guide is on its way
- **Samsung TVs: test small pictures**, if the picture beside the guide stays black. While a channel plays, open **Technical details** and press Right. It shows the picture in six ways, so that you can tell which ones your TV can draw
- **Samsung TVs: the last category** is no longer drawn over the line at the bottom

## 1.34.0

On TVs, while something plays over the whole screen:
- **Holding OK shows one row of buttons** under the picture: Subtitles, Sound, Favourite, Record, From start, Picture, Sleep timer and More on a channel. Films and episodes have Speed and the next episode there too. Each button tells how it is set now
- **Choices open above their button.** Back or Left leads to the buttons again, with the same one chosen
- **More** has everything else in a few lines, with the settings of the channel together in **Channel settings**. It is one press to the left of the first button
- The same buttons come with Down in a film. In the lists, holding OK works as before

## 1.33.0

On all devices:
- **A safer sync password.** A button suggests four random words, which are easy to remember and very hard to guess. To include logins, your network folder or your TV key, the password needs at least 12 characters. If yours is shorter, the app asks for a new one when you turn that on. A password that you already use goes on working
- A new backup with logins needs 12 characters too. Older backups open as before

On Windows:
- **Updates are checked against the project's own key**, as on Android and Samsung TVs. Until now the app relied on what GitHub said

On Android TVs, phones and tablets:
- Ticking **Include my network folder** stays in the settings

## 1.32.0

On Windows and Android:
- **Recordings in a shared folder show up on your other devices.** Until now each device only knew what it had recorded itself. Now it looks into the network folder, or the folder on a drive, and lists what others have recorded there. With the sync, you can also go on watching where you stopped on another device, and the channel's name is there
- **The network folder can come along with the sync**, with its login. Turn on **Include my network folder** in Backup and sync on the device that has it. It is off at first, and encrypted like all the rest. Each device still records to the place that you have chosen on it

On all devices:
- **Text contrast** in Settings, Appearance: **Clearer** or **Strongest** make grey texts, times and lines easier to see, with whatever colours you use. Each device has its own choice, and nothing changes unless you choose it
- Three more colour themes that are easy to see: **Black and yellow**, **Navy and yellow**, and **White and blue**
- A playlist refresh no longer closes a menu that you have open. The newer playlist waits until you are done
- If you ask for a new TV guide and then start to watch something, it is fetched afterwards. Before, it was forgotten
- If you begin the sync anew with another password, the old file in Google Drive is deleted instead of written over, because Google keeps what was in it for a while
- **What is in a locked category can't be reached in any other way** until the PIN is entered. The search never showed it, but some things still led there: the last channel, a reminder, a programme of the past in Continue, the next episode, and a lighter copy of a channel
- **A locked or hidden category stays so if your provider renames or splits it**
- Titles that your provider has removed wait for the PIN too, if that playlist has locked categories, because nothing tells any more where they belonged. This goes for Continue, recordings and downloads
- "Lock now" also stops what plays, if it is from a locked category
- On Samsung TVs, leaving the app locks it again, as on the other devices

On TVs, phones and tablets:
- **Up and down go round**: down from the last line leads to the first one, and up from the first to the last. That goes for the main menu, all other menus, categories, channels and titles. Where the search is above a list, up leads there first, and once more to the end. A key that is held down stops at the end
- On Android, going quickly down the main menu to Settings no longer jumps back to Series
- **Back goes one menu back**, and closes only the first one. Before, it closed all of them at once
- On Samsung TVs, left now goes back from Subtitles, Sound, Picture and Sleep timer too. It closed the menu there
- From the delay of sound or subtitles, both lead back to the one before it
- The search in everything says what each title is: movies and series stand apart, each below its own heading. Also on Windows

## 1.31.0

On all devices:
- **A lock beside the name of each category that you have locked**: a closed one while it needs the PIN, an open one in colour once you have entered it. It is also there among the categories that a search has found
- **Live TV, movies and series each have their own locks and hidden categories.** Locking or hiding a category under movies no longer touches the one of the same name under series or live TV. With "Hide new categories", a category that is new under series is hidden there only
- What you had locked or hidden before stays so everywhere, so that nothing opens by itself. Remove the lock, or show the category, where you don't want it
- The sync takes this along. A device with an earlier version keeps such a category locked or hidden everywhere until it is updated

## 1.30.0

On Windows:
- **Put IPanaTV on a TV from the computer**: **Settings**, **Install on a TV**. For Android TV, Google TV, and Samsung TVs from 2020 or newer. An Android phone isn't needed for it any more
- The page shows the steps, finds the TVs in your home network and gets the newest version for them. It tells you a month before the certificate of a Samsung TV ends, and renews it

On Android TVs and Samsung TVs:
- **Search where you are.** Go up from the titles to search what is open, or up from the categories to search those. Live TV, movies and series each have it
- Ticks below the field widen it: titles or categories, only what was open or everything of that kind, or live TV, movies and series at once
- Back leads to where you were, and from a category that you found back to the results

On Windows, Android phones and tablets:
- **The key for your Samsung TVs can be in your encrypted sync**, if you tick it. A lost phone then doesn't cost the TV its watch history, and your other devices can update the TV too

## 1.29.0

On Android phones and tablets:
- **Put IPanaTV on an Android TV from the phone**, over your home network: **Settings**, **Android TV**. It works with TVs, boxes and sticks with Android TV or Google TV, and needs no other app and no typed address on the TV. The phone shows the steps
- The phone sends its own copy, so nothing is downloaded, and the TV gets the same version
- Newer TVs show a code of six digits that you type on the phone. Older ones ask on their screen
- **Several TVs from one phone.** It can also bring a newer version to a TV that can't update itself. The watch history there stays
- A TV that is recording is left alone until the recording is finished
- The key that lets the phone in is saved encrypted on the phone

## 1.28.1

On Android TVs, phones and tablets:
- Fixed: **holding OK while something plays** opens the menu with sound, subtitles, picture and the sleep timer with every remote control. With some nothing happened
- **The bar over the picture tells how to get there**: hold OK on a channel, or press down in a film
- **Settings**, **About** tells how often VLC, the second player, was needed, when and why. It is saved encrypted on the device, without the names of what you watched

## 1.28.0

On Samsung TVs. A TV with 1.26.0 or newer fetches this version by itself:
- **Opens a long playlist much faster.** The TV remembers what it found in the playlist, from the second start with this version on. **Settings**, **About** tells how long the last start took
- **The menu opens at once when you hold OK**, also while descriptions, scores, covers or the sync wait for a server
- Fixed: the app said that there was no room for the watch history although there was. On a slow TV the first attempt to save could be cut off while the playlist was being opened
- **The watch history is saved on its own**, before anything large. If the TV refuses to save it, the second copy still gets it, and the newer of the two counts at the next start
- **The small picture beside the guide** could stay black on some TVs. The app now places it in another way. If it still stays black, turn it off under **Settings**, **Playback**

On all TVs:
- **Press right to open a line with an arrow** in a menu, and left to go back. OK still works too

## 1.27.0

Samsung TVs get most of what the Android TV app has. A TV with 1.26.0 fetches this version by itself:
- **The TV guide along the time**: channels below each other, programmes beside them. Go right for what comes later, and left for what has been on
- **The channel plays small beside the guide**, so you can go on looking. Press OK again for the full screen, without a new connection
- **Press OK on a programme** to watch it, be reminded of it, or see it from the beginning if the provider keeps it
- **Catch-up can be wound**: forward, back, and to live
- **Press left while a channel plays** to get back to the guide. The channel goes on beside it. From other lists, such as search results, the channels come over the picture, with what is on now and next
- **Channel numbers** with the number buttons of the remote control
- **Hold OK while something plays** for the whole menu: favourite, sleep timer, tracks and the rest
- **Sleep timer**, also until the end of what plays
- **Channels that keep stopping** get a larger buffer by themselves, and then the offer of a lighter version of the channel
- **Reminders have a button that opens the channel**
- **Series without a name in the playlist** get it from the provider, as in the other apps

## 1.26.0

On Samsung TVs:
- **The app updates itself.** It fetches a new version in the background, never while something plays, and uses it the next time you open the app. Or choose **Update** under **Settings**, **About** to have it at once
- Every version is checked for the project's signature before it starts. If a new one doesn't start on your TV, the one before it comes back by itself. Your watch history stays as it is
- **Install this version with your phone once more**: Settings, Samsung TV. After that the phone is only needed to renew the certificate, or when the TV says so
- **Check for updates automatically** in the settings now also counts on Samsung TVs
- **Covers from Wikipedia or TMDB are there at once** when you open the app again: it remembers for a month where it found them
- Fixed: **Find missing covers and descriptions** found no covers on Samsung TVs, and **Show covers and logos** could not turn them off there
- Fixed: going down to Settings quickly could jump back to Series

## 1.25.0

On phones and tablets:
- **Search right where you are**: the magnifying glass at the top of Live, Movies and Series searches only there. Close it, and the category you had open is back
- **Search categories**: type above the list of categories to find one by its name
- Search in the main menu still looks everywhere
- **Several Samsung TVs**: each one that this phone installed IPanaTV on is listed with its version and its certificate, and can be updated alone or together with the others. The reminder names the TV whose certificate ends. Two TVs with the same name are no longer mixed up
- The phone tells once when a Samsung TV has an older version than the phone

For everyone:
- **Age ratings are found far more often**. Wikipedia lets apps that don't say who made them ask only a few times a minute. The app now says it, and tries again by itself a minute later
- **Finnish age ratings from Finland's own register**, also for single episodes, when the country for age ratings is Finland. The names of titles you stay on then go to KAVI, which keeps the register
- "Home Alone 2" is now recognised as "Home Alone 2: Lost in New York", for covers and descriptions too
- **A page for installing, step by step for each device**: <https://mattira-elkjop.github.io/IPanaTV/>
- The files of a release have the same names from now on: `IPanaTV-Windows.zip`, `IPanaTV-Android.apk` and `IPanaTV-Samsung.wgt`

## 1.24.0

- **Opening a series tells about the series**, above or beside its episodes, until you choose an episode
- **Age ratings, scores, descriptions and covers** say when they are still looked for, and when nothing was found or the service couldn't be reached. Before, you couldn't tell the difference
- **An episode shows its own score and that of the whole series**. With an OMDb key also its own age rating, where there is one
- **Fixed: Google's page could refuse the sign-in to Google Drive** with "Error 400: invalid_request". The code is no longer part of the link: paste it on the page. On phones a touch on the code copies it, and so does the button that opens the page
- **Fixed: the sign-in to Google Drive could be lost** when you went to the browser and back. It now goes on however often you switch, and even if the phone closes the app meanwhile

On phones and tablets:
- **Movies and episodes no longer start by accident.** A touch chooses a title and shows what it is about at the top, with buttons to play it, read everything about it and see what else can be done. The round button on a row starts it at once. Touch a movie once more to close it
- **Stopping a rolling list with a finger** no longer opens what is under the finger
- If you turn off "Show descriptions" in the settings, a touch starts movies at once, as before
- **Samsung TV**: the steps tell where developer mode is on newer TVs: in Apps, all the way down under App Settings

On TVs:
- **All about a title without holding OK**: press right in the list. On Android TVs that leads to the star and the new button beside it. The info button of a remote control does the same

On Samsung TVs:
- **It now runs on a real Samsung device**, a projector with Tizen 6.5: installed from a phone, with its playlist, TV guide and live channels
- **The TV guide refreshes about twice as fast**, and the lists can be used meanwhile: another part of the app reads it, beside them
- **Playlists and history from the phone** are unlocked by the TV's web engine, which is much faster at it. The screen says what it is doing

On slow devices:
- **Syncing starts faster**: the key made from your password is kept, encrypted, instead of being made again every time the app opens

## 1.23.0

- **IPanaTV for Samsung TVs from 2020 or newer**, put there by your Android phone or tablet. This is the first version. So far it has only been tried in browsers that act like such a TV, so tell on the project page how it goes on yours
  - It has live TV with what is on, movies, series, search, favourites, categories, resuming, audio tracks, subtitles, playback speed and the same settings and colours
  - It shares watch history, favourites and settings with your other devices through Google Drive, if you turn it on
  - **Get it from your phone** brings your playlists and history to the TV without typing
  - Not in it yet: the TV guide along the time, the small picture beside the list, skipping intros, and what a web app on a TV can't do: recording and pausing live TV
- **Signing in to Google Drive** is easier: the QR code on a TV has the code in it, and on Windows a button opens Google's page and copies the code

On Android phones and tablets also:
- **Signing in to Google Drive** has a button that opens Google's page right on the phone, instead of a QR code for another one. The code goes along in the link, and is copied in case Google asks for it
- **Samsung TV** in the settings: puts the app on the TV in three steps, over your home network. You need a free Samsung account, and the TV's developer mode
  - Your phone makes a key and a certificate of your own for the TV. The certificate lasts about a year: IPanaTV on the phone and on the TV reminds you a month before, and renewing keeps the history
  - Updates go the same way, and keep what is on the TV
  - **Save the TV key** keeps it in a file with a password, for a new phone

## 1.22.0

- **Clearer texts everywhere**: settings, menus, questions and messages are rewritten in shorter, everyday words, and the same thing has the same name in every app
  - A setting is named after what it does, and says in a sentence what you get. Longer explanations are behind **More**
  - An error says what happened and what you can do
  - Some settings have new names. For example "Fetched ahead for channels" is now **Buffer for live TV**, "Pausing channels" is **Pause live TV**, and "Move its times" is **Fix wrong guide times**. What you have chosen stays as it was

On Android also:
- **The app has the same version number as the one for Windows** and is no longer called a trial. It installs over the earlier one, and keeps your history and settings
- **Every setting explains itself**: on a TV below the list, for the setting that you are on, and on a phone or tablet under each of them. Hold OK on **Skip intro button** and **Pause live TV** for more

## 1.21.0

- **Pause live channels, and go back in them**: Settings, **Playback**. Off until you turn it on
  - **Pause only** writes from the moment that you pause. **Pause and rewind** writes all the time, so that you can also go back in what you have watched. It wears out small memory sooner
  - You choose how far it may reach back, from 15 to 120 minutes, and where it is kept: this device, a USB drive or a folder in your network
  - Some room is always left free: 1 GB or a tenth of the drive, whichever is more. Where less than about ten minutes would fit it is not offered, and the settings say so
  - While a channel is paused the app tells how long that can last. Before the room runs out it plays on by itself, and nothing that you have not seen is thrown away
  - The player shows how far behind live you are, and has **Go to live**
  - It takes no second connection, also while the channel is being recorded. What was kept is deleted when you leave the channel, or at the next start after a crash

- **Colours are chosen for each device** and are no longer synced or part of a backup, like the size of texts already. Each device keeps the colours that it has now

On Android also:
- All of this is here too. With it turned on, OK shows the bar first and pauses when it is pressed again, and left and right go back and forward
- **Pages for phones and tablets**, in the same app: the sections at the bottom of a phone, the categories behind the name at the top, and the picture above the list. A tablet looks like the TV and the PC
  - Over the picture: tap for the controls, tap twice at the sides to go back or forward and in the middle to pause. Swipe sideways to another moment or channel, up and down at the left for the brightness and at the right for the volume
  - The picture goes on in a small window when you leave the app
  - The app finds out by itself which pages suit the device. If it is wrong: Settings, **Appearance**, **This device is used by**. On a TV everything is as before

## 1.20.0

- **Mini player**: a small window with only the video, which stays above all others while you do something else. Its button is beside the one for full screen, or press **M**
  - Drag it where you like and pull an edge or a corner to make it larger. It remembers that until you close the app. The buttons come when the mouse is over it
  - **Esc** or a double-click brings the lists back, and **F** goes to full screen
- **A notice about new events that you follow**, if you want it: Settings, **Channels and guide**, **Tell about new events that you follow**. When your provider has added something with the words that you follow, such as a new match, a small note says so after the playlist has been refreshed. Each event is told once, and never over the video. Off until you turn it on

On Android TV also:
- The notice about new events is here too, on the bottom line

## 1.19.0

- **Record to a shared folder in your network**, such as one on a NAS, a router with a drive or another computer. Recordings, **Where they go…**, then **A folder in your network…**
  - The app connects by itself: nothing has to be set up in Windows. The login is kept encrypted on this device and is never synced
  - If the folder is away for a while, the recording goes on here and the rest is sent when it is back. The app says so meanwhile
- **Portals for TV boxes** (Stalker, Ministra) as a playlist: the portal's address and the MAC address that your provider knows, in Settings, **Playlists**, **Add portal**. Channels, the TV guide, films and series are there, and can be recorded and downloaded like others
  - A portal gives its films in small pieces, so the first time can take minutes if there are tens of thousands
  - Not there yet: descriptions of films and programmes that have been on already
  - Portals differ, and this has been tried only with a made-up one. If yours does not work, please tell what the app says
- **Events that you follow are sorted by the time in their names**, the next one first. Those without a time come after them, as your provider lists them
- **Channels with catch-up have a small clock**, in the lists and the TV guide, and so has every programme that is over and can still be watched
  - The app no longer offers catch-up where there is none: for a channel that is kept for 0 days, for one that only the playlist marks while your provider's own list does not, or where the playlist does not say how to ask for it. If your provider refuses two programmes of a channel, it is no longer offered there for a week
  - While you watch from the past, the player says **CATCH-UP**, when that was on and how far behind live you are, and has **Go to live**. A live channel says **LIVE**, and has a button to begin its programme from the beginning
  - Skipping goes up to the live moment and no further, and the picture comes sooner after a skip
- **Channel numbers in the TV guide**, if you want them: Settings, **Channels and guide**. It is the channel's place in the list, small below its name, and typing it goes to the channel
- **Match the screen's refresh rate to the video** in full screen: Settings, **Playback**. Films and European channels move more evenly on a screen that has a rate for them. Off until you turn it on
- **What the app calls itself at your provider** (the User-Agent) can be chosen for each playlist, for providers that let in only certain apps. Only that provider hears it
- **Play in another program**: choose one in Settings, **Playback**, and it is in the right-click menu of every title

On Android TV also:
- All of this is here too. The way to a shared folder is chosen from lists, so there is little to type, and that can be typed on a phone. **Play it in another app** is in the menu while something plays. If that app tells where it stopped, your place is kept
- **Recordings have their own place in the main menu**, below Series, as long as there are any or some are planned
- **Name and join series by hand**: hold OK on a series

## 1.18.1

- **Recordings are only under Recordings.** One that you had begun to watch also stood under Continue in Movies. Recordings itself shows how far you are, and goes on from there

## 1.18.0

- **Planned recordings.** Right-click a programme in the TV guide and choose **Record it**. For a channel without a guide, choose **Record**, **At another time…**
  - The computer may sleep and the app may be closed: Windows wakes the computer and starts the app out of the way. A computer that is shut down can't be woken. For a computer that does not wake up, Settings, **Recordings** has a trial of ten minutes that tells, and can keep it awake from a day before
  - If something else plays when it is time, the app asks two minutes before. Without an answer the recording is made, because that is what was planned. If you watch the same channel, it goes on from the recording with the same one connection
  - Two at the same time are noticed when you plan the second one
  - It begins some minutes before the programme and ends some after it, as you choose in Settings. If the TV guide moves the programme, the recording moves along
  - **Recordings** lists what is planned, and tells what was missed, and why. If the chosen drive is not there, the usual folder is used
- **Skipping in a recording works on Windows.** The picture could stay black or stand still after a skip although the time went on, with channels that send a whole picture only every few seconds. Now a recording goes on from the whole picture just before that moment
  - A recording is resumed where you left it. It began from its start again
  - "Buffering…" stays until it really goes on, and if a recording still stands still after a skip, it is opened again there by itself
- **A category of your own stays where you made it.** One made under Series no longer shows up under Live and Movies too
  - The ones you have are placed by what is in them. One with both films and series is shown in both. An empty one is shown everywhere until you put the first title into it
  - The same name can be used under each, for different categories

On Android TV also:
- Planned recordings are here too: hold OK on a programme or a channel. The TV can be off, but must not be cut from power. **Try whether this device wakes up** in Settings tells whether yours does
- **A channel that broke off could stand still** for as long as you had watched it, if the provider had started it anew meanwhile. Now it goes on
- When you change the channel, the old connection is closed before the new one opens. They could overlap for a moment, which a provider that allows only one may refuse

## 1.17.0

- **A channel that keeps stopping gets a larger buffer by itself.** After three stops within five minutes, the app fetches more ahead: 5 seconds in place of the usual 2, and 10 if that is not enough. A line below the picture says so
  - It lasts until you change the channel or close it. Your own setting stays as it is
  - If the stream comes in too slowly all the time, more seconds would not help. Then nothing is opened again, and the app offers a lighter version of the channel, if there is one
  - Broken connections don't count, and a channel that is being recorded is left alone
- Stops are counted better. Some that the buffer had covered were counted as well

On Android TV also:
- The larger buffer is new here too. Most channels get it without a new connection
- **A channel could wait for ever** if the connection broke just while it was waiting for more. Now it connects again
- Hold OK for a lighter version of a channel that comes in too slowly

## 1.16.0

- **Recording.** Right-click a channel and choose **Record**, or press the round button while it plays: until the programme ends, for some hours, or until you stop it. **Recordings** has a place of its own at the left
  - They go to the folder or USB drive that you choose in Settings, **Recordings**, as ordinary video files that other players open too. They are not encrypted
  - The channel that is recorded can be watched meanwhile with the same one connection to your provider. So can the recording itself, from its beginning, while it still goes on. It resumes like a film
  - A recording is never ended without a question: the app asks before it plays something else that needs the connection, and before it closes
  - The computer does not go to sleep by itself during a recording. The app has to stay open
  - A stream that breaks off is tried again, and goes on in the same recording. If the power goes, all but the last moments are kept. Some room is always left free, and drives that take no files over 4 GB get several
  - Recording at a planned time, to a network share and to a cloud drive are still to come
- **Covers, descriptions and age ratings need no account or key any more.** Turn them on in Settings, **Covers and texts**. Series are looked for at TVmaze and then Wikipedia, films at Wikipedia, and age ratings in Wikidata
  - A key of your own for TMDB is now a choice that finds more titles, and ratings for more countries. Only the scores from IMDb and Rotten Tomatoes still need one, from OMDb
- **A missing description is looked for in the same places as a missing cover**, for films and series. It is looked for again when you turn this on, or add a key, after a title has been opened

On Android TV also:
- **Type on your phone.** Where a TV asks for a playlist, a login, a key, a password or words to search for, it also shows a QR code. Point the camera of a phone in the same Wi-Fi at it, type or paste there, and it is on the TV. Nothing has to be installed. What you type is encrypted and goes straight to the TV, never over the internet
- QR codes also for the address of Google's sign-in and for bringing a backup over
- **The settings have pages** at the left, with the same names as on Windows, in place of one long list
- Hold OK on a channel to record it. It goes on when you leave the app or the TV goes to standby, with a notice that can stop it. A TV or stick whose power is cut can't record

## 1.15.0

- **Watch next**: a mark for single films and episodes that you want to see soon, apart from the favourites, which are for whole series. Right-click a title, press W, or use the button beside its description. They have an entry of their own under Movies and Series, in the order you added them
  - The mark goes by itself when you have watched the title to its end, also in another copy, such as one in 4K, or on another device. It stays when you stop before that
  - It is shared between your devices like the favourites. Update all of them, as older versions don't show it
- **Age ratings, if you want them**: Settings, **Covers and texts**. From what age a film or series is suitable stands beside its year and length. It is the rating of the country that Windows is set to, or of one that you choose, and your place is never looked up. If there is none for that country, one from another is shown with its name. They come from TMDB with a free key of your own
- **Scores from IMDb and Rotten Tomatoes, if you want them**, in the same place: for films and series, and from IMDb for single episodes too. They come from OMDb with a free key of your own. Rotten Tomatoes has few scores for series there, and none for episodes
- Both are off until you turn them on. Then only the names of titles that you stay on are sent, never your playlist, login or history. Your keys go along to your other devices only together with the playlists' logins
- **Begin with the channel that was watched last**: Settings, **Playback**. Off by default
- **The size of texts and everything else**: Settings, **Appearance**, from 80 to 200 %
- **Xtream logins without a playlist file have their series now.** The provider then tells only their names at first, and the app asks for the episodes when you open one. Those that you have opened are asked for again when they have changed, so that new episodes are marked
- **Episodes stand where the provider says they belong** when a title leaves its season or number in doubt. That is put right when you open the series
- When a film or an episode was added is told below its description, if the provider says so

On Android TV also:
- **Missing covers and descriptions can be looked for in public film databases**, as on Windows: Settings, **From public film databases**. Off by default. With a free key for TMDB films and series are found, without one only series, at TVmaze. A cover that your provider names but that can't be loaded is looked for too
- Hold OK on a film or an episode for **Add to Watch next**
- **Begin with the last channel** also counts when you left the app with Back or while a channel played, though Android may have kept it in memory
- The country for age ratings comes from the time zone that the device is set to, and needs no permission
- With the sync and its logins, the keys come from your computer, so that you need not type them with the remote control

## 1.14.0

- **Follow events by the words in their names.** Providers add a channel for a match and take it away afterwards, so a star on it does not last. Now you choose words instead, and every channel that has them is among the favourites of Live, below your favourite channels, for as long as your provider lists it
  - All the words have to be there: "sport" and "league" find only what has both
  - Follow as many as you like, such as one for each of two teams. What any of them finds is shown
  - One can be limited to a category, so that a short word does not bring ordinary channels along
  - Right-click an event and choose **Follow events like this**: its own words are there to click, and you see what they find now. Or search for the words and press **Follow these words**
  - What you follow stands above the favourite channels. A click on it stops it
  - It is shared between your devices like the favourites. Update all of them, as older versions don't show it
- **The TV guide shows the whole name of a channel that has no programmes**, so that events can be told apart

On Android TV also:
- Hold OK on an event and choose **Follow events like this**, then tick the words with OK. Nothing has to be typed. Hold OK on **Favourites** for what you follow

## 1.13.1

- The place where you left Live, Movies and Series is also kept when the app or the device ends all of a sudden, such as when the TV loses its power
- On Android TV, the star is not shown in the settings any more

## 1.13.0

- **Favourites are the first category under Live, Movies and Series**, each with its own, and no longer a place of their own. The category is there once you have a favourite in that part
- **Continue and the watch history are one list**: everything that you have watched, the latest first. A series is there once. Films and series that you have watched to the end stay in it, with a green tick, and the ones you have begun say how much is left
- **A series that you had finished comes first when it gets a new episode**, with a mark on its cover, under Continue and among the favourites. It stays there until you watch the episode or take the series away
- **The same marks in every list**: a green tick, "3 left" or "1 new episode"
- **The order of favourite films and series is a choice**: added last, watched last, A to Z, or your own. Favourite channels stay in the order you give them
- **A star always means the whole series**, also when you press it at an episode, so that the two can't be mixed up. Episodes that were favourites have become their series
- A favourite series tells of its new episodes even if you have not begun to watch it
- **Live, Movies and Series open where you left them**: the same category and the same title, also after the app was closed

On Android TV also:
- **A star at the top right** of films and series. Go right from the end of a row, or up from the first one, and press OK. Within a series it is to the right of the episodes
- **Holding OK begins with that star**, so holding OK and pressing it once more is enough

## 1.12.0

- **Fixed on Windows: after signing in to Google, the app did not ask for the password for syncing**, so that nothing was shared although it seemed to be connected. It asks now, and the page says so when the password is missing
- **When the sync shows nothing from your other device, it says why**: how many devices take part, and whether the playlist of another one was not recognised as yours. That happens when the provider has several addresses, or one device has the playlist as a file
- **Join two playlists that are the same** with one press, on either device: Settings, **Backup and sync** on Windows, and **Sync with Google Drive** on the TV. The watch history, favourites and categories of both are then on both, and nothing is lost
- **The sync is your backup now, with restore points**: one from before each of the last seven days of use, and one for each of the last months, so that there is always one from about a month ago and one from about three once you have used it for that long. Bring back only what is missing, or make everything as it was then, resume points and watched marks too, if somebody watched on in your place. How it was before you went back is kept as well
- **Logins stay out of it unless you want them in**: when you untick the playlists' logins, they are now taken out of the restore points too, and your other devices stop sharing theirs
- M3U links whose username has a sign such as @ in it are recognised on the other device

On Android TV also:
- **The channel plays in a small box at the top right of the guide**, no longer behind it, with the title and description to its left. OK on that channel fills the screen
- **Back leads to the channel that plays** after you have looked around in the guide. Back once more shows the guide with that channel chosen
- Saving everything to a file asks whether the playlists' logins shall be in it

## 1.11.0

- **Continue is where it belongs**: it is the first entry under Movies and under Series, with the watch history of each below it, and no longer a place of its own. Programmes of the past that you left before the end are under Movies
- **Recent channels above the categories** of Live, if you want them: Settings, **Channels and guide**. Off by default
- The mark for new episodes is on Series now, and on its Continue

On Android TV also:
- **Live and the TV guide are one**: categories at the left, the channels with their programmes at the right, and what the chosen programme is about above them
- **The channel plays behind the guide**: OK starts it there, and OK once more fills the screen. Back or Left shows the guide again while the channel goes on. The guide lets the picture through, and the description stays easy to read
- **The menu at the left edge is hidden** until you go left to it, which leaves more room for everything else. Holding OK still leads everywhere
- Your favourite channels are an entry above the categories

## 1.10.0

- **Continue has each series once**, with the episode where you go on, for as long as there are episodes that you have not watched. That is also so when you began with the last one. **Play** goes straight on, and **Episodes** opens all seasons
- **A series comes back under Continue when it gets new episodes**, at the top and marked **New**, also when you had watched all of it long ago
- Continue has its own lists for **Series**, **Movies** and **Recent channels**. The watch history holds films and episodes only, so that channels no longer bury them
- **Remove from Continue** with a right click. The title stays in the history, and comes back when you watch it again or there are new episodes
- **The search finds programmes too**: besides channels with the name it shows the channels where it is on now, and when it comes next on others. Choose one that is still to come to be reminded
- **What the programme is about, while you watch**: in full screen the list of channels has the description and the coming programmes of the chosen channel, and the controls have the description of what you are watching
- Copying from the app, such as the code for Google Drive, and pasting into it from other programs works again

## 1.9.1

- **Sync through Google Drive**: your watch history, favourites, categories and most settings are the same on your computers and your TV. Turn it on in Settings, **Backup and sync**, enter the code that it shows on any phone or computer, and use the same password on every device. The app keeps one file in your Drive, `IPanaTV.sync`, and can reach nothing else there. It is encrypted with your password before it leaves the device. Your playlists' links and logins stay out of it unless you tick that
- Turning the sync off on one device leaves your other devices signed in
- A [privacy policy](https://github.com/mattira-elkjop/IPanaTV/blob/main/PRIVACY.md) that tells what goes where
- The app for Android TV is on this page too, as `IPanaTV-TV-1.9.1.apk`. It is still a trial

## 1.9.0

- **Backup file with a password** (Settings, **Backup and sync**): playlists, favourites, categories, watch history and settings in one encrypted file. Restoring only adds: what this computer knows already is never lost
- **The same on all devices**: share the watch history, favourites, categories and most settings through a folder that a program of yours keeps the same on several computers, such as OneDrive or Syncthing. Everything is encrypted with your password before it leaves the app. It is off until you turn it on, and your playlists' links and logins stay out of it unless you tick that. Google Drive is prepared too, but needs an ID from Google that this version does not have yet
- **Move the times of the TV guide** when programmes come too early or too late: for all channels in Settings, **Channels and guide**, or for one category or channel with a right click. The rule that is closest to the channel counts
- **Choose a channel's TV guide by hand**, when the playlist names the wrong one or none: right-click the channel
- **Search the TV guide** across all channels, with **Remind me** for what is to come. A reminder comes a minute before, while the app is open
- **Watch what has been on already**, if your provider keeps it: right-click a channel or a programme in the TV guide. It resumes like a film
- **Playback speed, picture shape and sound delay**, in the player's menu for sound and subtitles
- **What the stream is**: resolution, frames per second, sound and speed, in the same menu
- **Channels by their number**: type it. In full screen it changes the channel
- **Short channel names** without "SE:" and "FHD", as a choice
- **Categories of your own**: right-click a title and choose **Put into my categories**. It stays in its own category too
- **Volume per channel**, for those that are louder than others
- **Hide new categories** that the provider adds, as a choice
- **PIN lock** for chosen categories or the whole app, and **private mode**, which writes nothing into the watch history
- **Skip recaps and end credits** too, where the file marks them as chapters. After the credits comes the next episode
- `LICENCES.txt` has the licences of all the libraries inside
- **Sort the categories**: A to Z, Z to A, most titles first, as in the playlist, or your own order. Press **Edit** above the categories. When you move a category yourself, the order becomes your own, and it stays when the playlist is refreshed
- When the category you are in is gone after a refresh, all titles are shown instead of an empty list
- The rounded length "1 h 0 min" is written "1 h"

## 1.8.0

- **All seasons of a series in one view.** The episodes stand below each other with a heading for each season, so it is always clear which season an episode belongs to
- The seasons stand beside the episodes, with how many you have watched. A click goes to a season, and the mark follows when you scroll. In a narrow window they are above the episodes instead
- A series opens at the episode where you left off
- Episodes without a description take less room, so that more of them fit on the screen

## 1.7.1

- New installations start live channels with 2 seconds fetched ahead instead of 10, so that channels change much faster. If you already use the app your own choice stays; change it in Settings, **Playback**

## 1.7.0

- **Skip intro.** While the intro of a series plays, a button offers to skip it, over the picture in full screen and with the controls otherwise. The I key does the same. Nothing is ever skipped by itself
  - The app learns an intro by its sound, from two episodes in which it plays through. The button comes from the third one on, about eight seconds into the intro. It uses only the stream you are watching, so it takes no extra connection
  - What it keeps is how loud the intro is over time, no sound, encrypted on your computer. It goes away with the watch history or the playlist
  - Where the file marks its intro as a chapter, the button is there at once, also in films
  - It can't learn when the sound is passed through to a receiver undecoded, or when an intro is different every time. You can turn it off in Settings, **Playback**
- **Faster channel changes for fast connections**: live channels can start with only 0.5 or 1 second fetched ahead (Settings, **Playback**). In a test the picture came after 1.0 and 1.6 seconds, against 3.0 with 2 seconds ahead. The lower it is, the sooner a short slow moment stops the picture
- Saved files such as the watch history are read more carefully: a whole file could be put aside as damaged if it was being replaced at that very moment. The app runs only once at a time, so nobody should have met this

## 1.6.0

- **Series are grouped much better.** Names with and without å, ä, ö, ø, ü, ñ, é and similar letters are one series, shown with the right letters: "Gasmamman" is "Gåsmamman". So are names that are given twice, such as "Pørni - Pörni", and names with the letters written out, such as "paa" for "på"
- A title with only a season, such as "Morden I Sandhamn S01", goes into that season of its series
- **Names for series without one**: when the titles only say "EP01 - 23 September 2009", the app looks for the name in your provider's own lists. It asks only your own provider, only about series that seem to be missing from your playlist, never while something plays, and it keeps the answer encrypted. It is turned off together with the descriptions in Settings, **Covers and texts**
- **Name and join series yourself**: right-click a series and choose **Name and join**. Join two series that are really one, or give a series the name you like. The same menu undoes it. Your choices are kept on your computer, encrypted, and stay when the playlist is refreshed
- **TV guide view**: the categories with their search stay at the left where the window is wide enough, instead of the menu. While nothing plays the guide is wider, and shows more hours
- Favourites, watched episodes and the marks for new episodes follow in all of this
- Fixed: new episodes of the very first series you started were not marked as new at the first refresh

## 1.5.0

- **A new look.** Live, Movies, Series, Favourites, Continue and Downloads are always at hand on the left, the lists are in the middle, and the video with everything about the chosen title is on the right. The settings and playlists are pages in the same window, and the video goes on beside them
- **Your own colours**: six ready-made themes, dark and light, or any background and accent you like. The other colours follow by themselves, so that texts can always be read
- **See what it is about before you choose.** Channels show what is on now and a line about it. Films, series and episodes show a description, length and more. Choose a title with one click or the arrow keys and it opens on the right; Enter or a double click plays it, or opens a series
  - Descriptions of programmes come from the TV guide you already have. For films, series and episodes your own provider is asked, only about the title you stop at, and the answer is kept encrypted on your computer. An M3U link works too if it holds an Xtream login. You can turn it off in Settings, **Covers and texts**
- **TV guide view** of the channels: programmes along the time. Move with the arrow keys, the wheel and Shift, or the buttons for earlier and later
- **The list in full screen**: Enter, or the button with lines, opens the channels or episodes over the picture. Choose with the arrow keys
- Downloads have a place of their own, also for those that are no longer in your playlist
- Mute, by clicking the loudspeaker. Ctrl+K searches from anywhere
- Rows can be roomy or compact
- Esc goes one step back: it closes a menu or the settings first, and only then stops what is playing
- As light as before: the same memory and start time with 280,000 titles as 1.4.2

## 1.4.2

- Series are grouped better: "SO1E06" with the letter O is read as S01E06, and "Leif & Billy", "Leif `&amp;` Billy" and "Leif Och Billy" are one series
- Codes of web pages in titles, such as `&amp;`, are shown as the character they stand for

## 1.4.1

- **Update and restart**: one button downloads the new version, installs it and opens the app again. It is in Settings too, and so is **Restart now** for an update that is already downloaded. While it downloads you can still change your mind
- **Series tell how far you are**: "3 of 16 watched", or "Watched" by itself once you have finished every episode
- **New episodes of your series**: when a refresh brings new episodes of a series you have started, a small mark appears on **Watch history**. A full mark means that you had watched every episode and the series goes on, a hollow one that you were still in the middle of it. The watch history names those series at the top, and the new episodes say **New** in the list. The mark stays until each new episode has been on screen in the list of its series, so that nobody misses it when several people share the app. This is worked out on your computer, and nothing is sent

## 1.4.0

- **Mark as watched or not**, with a right click: an episode or film, everything before it, a season or a whole series. Marked titles don't fill the watch history
- **Play the next episode by itself**, as a choice under **Subtitles, audio, timer** in the player. There are 8 seconds to stop it, and after three episodes without a sign of you it asks whether you are still watching
- **Sleep timer** in the same place: 15 to 90 minutes, or when the film or episode ends. Your place is kept
- **Channel keys**: Page Up and Page Down change the channel, and L goes back to the last one
- The audio language you choose is remembered, as subtitles already were
- A series now opens at the first episode you have not finished, also when you have watched further ahead or out of order
- The watch history is read even more carefully before a file is judged to be damaged

## 1.3.0

- **Series are shown as one title each.** Open one to choose the season and episode. It opens where you left off, or at the next episode if you finished the last one. Your watch history is unchanged
- **Next episode** in the player, also into the next season
- A whole series can be a favourite
- **Sorting**: playlist order, name, added, year and last watched, each in both directions. "Added" goes by the numbers that the provider gives to new titles
- **Show only** what you have not watched, or only 4K
- Settings can **look for missing covers** in TVmaze (series) or TMDB (films and series, with a free key of your own). Off unless you turn it on, because it sends the names of titles to them. Nothing else is sent
- **Right-click a title** to add it to or remove it from the favourites, or to remove it from the watch history
- IPanaTV now has an open source licence (MIT)
- The README and the playlist window say that IPanaTV is only a player, without content of its own and without ties to any provider
- Fixed: at some window sizes the video and the controls were moved to the left, over the list

## 1.2.3

- **How often the playlist and TV guide refresh** can be chosen in Settings: at every start, every 3 to 72 hours, or only by hand. The time also counts while the app is closed. It used to be nearly every start; now it is every 12 hours unless you change it. It never happens during playback
- The app's version and the end of your subscription are shown at the top. The date comes from your provider, for Xtream logins and for M3U links that contain such a login
- Settings show how long the app took to open
- A progress bar while a new version is downloaded, both in the small message and in Settings
- New versions are downloaded at full speed. Only while something is playing does the download slow down, to leave room for the stream

## 1.2.2

- Waiting after you jump to another place, pause, or start a title no longer counts as the stream stopping. The warning comes only when playback itself stops at least twice within ten minutes

## 1.2.1

- In full screen the picture stays still when the mouse moves. The controls appear on top of it with a see-through background, and the subtitles move up above them meanwhile
- The notice about a slow stream is a full sentence, with buttons that do what it suggests: play a lighter version, download first, or fetch more ahead

## 1.2.0

- **Live TV, Movies and Series** are kept apart, each with its own categories, search and counts. **All** shows everything together, and the app remembers what you chose
- Moving a category up or down also works while searching
- Films in less common formats are no longer taken for live channels, so they can be resumed and downloaded

## 1.1.0

**Favourites and categories**
- Star channels, films and episodes with ☆, the S key or the button below the list, and put them in your own order
- Hide, show and reorder categories with **Edit** above the category list, or by right-clicking one

**Better playback**
- Choose how much video is fetched ahead, separately for channels and films
- **Check speed** tells whether your provider sends a film fast enough
- A notice when a stream keeps stopping, with what arrives and what is needed
- **Download and play when ready** starts a film as soon as it can be watched to the end without stops
- Other versions of a title (4K, HD, SD…) are listed beside it, and a film goes on where the other version was

**Safer watch history**
- Earlier copies of the history, favourites, settings and their key are kept and used if a file is damaged or a save is interrupted
- A film stays "Watched" when it is opened again, and a place is not lost by opening the film for a moment
- History and favourites follow titles that the provider gives another number
- Opening the app twice shows the open window, so that two windows can't overwrite each other's history

**Updates**
- A small message tells when there is a new version. It can be installed at once, or automatically after the app has closed

## 1.0.0

First version.
