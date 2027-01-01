"""Tries the TV app on a running emulator, with the pretend provider. The build for tests tells what
is written on the screen (`Told.kt`), and where in the video it is shows in the picture itself.

Usage: run.py APK FOLDER [TEST…]. In place of names, `play` or `plans` runs one half, and `touch` what a phone does. Needs adb and ffmpeg. A picture of each failure goes to FOLDER, with what the screen said in each step.
"""
import hashlib, os, re, subprocess, sys, time, traceback
import provider

APP = 'io.github.mattira_elkjop.ipanatv'
UP, DOWN, LEFT, RIGHT, OK, BACK, TAB, DEL = 19, 20, 21, 22, 23, 4, 61, 67
# Page up and page down stop at the ends of a list, where up and down go round.
TOP, END = 92, 93
apk, folder = sys.argv[1:3]
begun = time.monotonic()
pictures = 0
# When the latest picture was taken.
shot = 0.0


def adb(*what, timeout=120):
    for _ in range(5):
        done = subprocess.run(['adb', *what], capture_output=True, timeout=timeout)
        # The connection to the emulator is gone for a moment now and then, and nothing has reached it.
        if not re.search(rb'^(adb: |error: )*(device \S* ?(not found|offline)|no devices|closed)', done.stderr, re.M):
            break
        say(f'the emulator is not there: {done.stderr.decode(errors="replace").strip()}')
        time.sleep(2)
    return done.stdout


def sh(line):
    return adb('shell', line).decode(errors='replace')


def say(text):
    print(f'{time.monotonic() - begun:6.1f} s  {text}', flush=True)


def keys(*codes, wait=0.4):
    for code in codes:
        sh(f'input keyevent {code}')
        time.sleep(wait)


def hold(code):
    sh(f'input keyevent --longpress {code}')
    time.sleep(0.8)


def told():
    """What the app says is on its screen: the texts with their places, from the top, and the place of the video."""
    for _ in range(3):
        lines = re.findall(r'TOLD (\w+)(.*)', sh(f'dumpsys activity provider {APP}/.Told'))
        assert not any(kind == 'wrong' for kind, _ in lines), lines
        # Otherwise it is busy, or only starting.
        if lines and lines[-1][0] == 'end':
            break
        time.sleep(0.5)
    texts, video = [], None
    for kind, rest in lines:
        if kind in ('text', 'video'):
            *place, text = rest[1:].split(' ', 4) if kind == 'text' else [*rest.split(), '']
            place = tuple(map(int, place))
            if kind == 'text':
                texts.append((text, place))
            else:
                video = place
    return sorted(texts, key=lambda t: (t[1][1], t[1][0])), video


def look():
    """What is written on the screen, a line for each text."""
    text = '\n'.join(t for t, _ in told()[0])
    with open(f'{folder}/screens.txt', 'a') as f:
        f.write(f'--- {time.monotonic() - begun:.1f} s\n{text}\n')
    return text


def picture(why):
    """Keeps a picture for people."""
    global pictures
    pictures += 1
    with open(f'{folder}/{pictures:02}-{why}.png', 'wb') as f:
        f.write(adb('exec-out', 'screencap', '-p'))


def see(pattern, seconds=20):
    """Waits until this is on the screen."""
    end = time.monotonic() + seconds
    while True:
        text = look()
        if found := re.search(pattern, text):
            return found
        if time.monotonic() > end:
            raise AssertionError(f'"{pattern}" is not on the screen after {seconds} s, but:\n{text}')
        time.sleep(0.2)


def squares():
    """The second in the squares of the video that is on the screen now, or nothing if they can't be seen."""
    global shot
    video = told()[1]
    if not video:
        return None
    shot = time.monotonic()
    raw = adb('exec-out', 'screencap')
    wide, high = int.from_bytes(raw[:4], 'little'), int.from_bytes(raw[4:8], 'little')
    start = len(raw) - wide * high * 4
    if start not in (12, 16):
        return None
    left, top, right, bottom = video
    scale = min((right - left) / 320, (bottom - top) / 180)
    x0, y0 = (left + right - 320 * scale) / 2, (top + bottom - 180 * scale) / 2
    on = []
    for n in range(14):
        x, y = int(x0 + (56 + 16 * n) * scale), int(y0 + 64 * scale)
        if not (0 <= x < wide and 0 <= y < high):
            return None
        at = start + (y * wide + x) * 4
        light = sum(raw[at:at + 3]) / 3
        # Something lies over it.
        if 100 < light < 155:
            return None
        on.append(light > 128)
    if not on[0] or on[1] or not on[13] or sum(on[2:12]) % 2 != on[12]:
        return None
    return int(''.join('01'[o] for o in on[2:12]), 2)


def second(seconds=30):
    """The second of the video that is shown."""
    end = time.monotonic() + seconds
    while (at := squares()) is None:
        assert time.monotonic() < end, f'no video is seen after {seconds} s, but:\n{look()}'
        time.sleep(0.2)
    return at


def plays(seconds=40):
    """Waits until the picture goes on as fast as it should. Tells where it is."""
    end = time.monotonic() + seconds
    tries = []
    while True:
        a, t = second(), shot
        time.sleep(3)
        b, gone = second(), shot - t
        if gone / 2 <= b - a <= gone + 3:
            return b
        # Just after a change it can still be the picture of before, or VLC has to find its pace.
        tries.append(f'from {a} to {b} in {gone:.0f} s')
        assert time.monotonic() < end, f'the picture does not go on as it should: {tries}'


def bar(pattern, key):
    """The same as `see`, for the bar over the picture: it goes by itself, and this key brings it back."""
    end = time.monotonic() + 40
    while not re.search(pattern, text := look()):
        assert time.monotonic() < end, f'"{pattern}" is not in the bar, but:\n{text}'
        keys(key, wait=0.2)


def requests(path):
    return [r for r in provider.seen if r[1] == path]


def wait_for(what, seconds, else_):
    end = time.monotonic() + seconds
    while not what():
        assert time.monotonic() < end, f'{else_}, after {seconds} s'
        time.sleep(0.5)


def again(path):
    """Waits until the fault of this channel has been, and the app has connected again."""
    wait_for(lambda: int(path[-4]) in provider.failed, 40, 'the fault did not come')
    fault = provider.failed[int(path[-4])]
    wait_for(lambda: requests(path)[-1][0] > fault, 60, 'it waits for ever')
    say(f'connected again after {requests(path)[-1][0] - fault:.0f} s')


def begin():
    """Starts the app. Android sometimes puts a page of its own over it soon after an installation."""
    calm = 0
    for _ in range(15):
        front = re.findall(r'mCurrentFocus=.*', sh('dumpsys window'))
        if any(f'{APP}/' in f for f in front):
            calm += 1
            if calm == 4:
                return
        else:
            if calm:
                say(f'something came over the app: {front}')
            calm = 0
            sh(f'am start -W -n {APP}/.MainActivity')
        time.sleep(1)
    raise AssertionError(f'the app does not come to the front: {front}')


def fill(lists):
    """Presses OK until the picture fills the screen, in place of these lists."""
    for _ in range(4):
        if lists not in look():
            return
        keys(OK, wait=1.5)
    assert lists not in look(), 'it does not play'


def channel(n):
    keys(7 + n, OK, wait=1)
    fill('All channels')


def test_playlist():
    begin()
    see('Your playlist')
    sh(f"input text '{provider.HOST}/list.m3u'")
    time.sleep(2)
    # Not the arrows: an older Android gives them to its keyboard.
    keys(TAB, TAB, TAB, TAB, OK)
    see('Steady One')


def test_channel():
    channel(1)
    say(f'at second {plays()}')


def test_other_channel():
    channel(8)
    wait_for(lambda: requests('/live/u/p/8.ts'), 10, 'it was not asked for')
    plays()


def test_broken_connection():
    channel(6)
    plays()
    again('/live/u/p/6.ts')
    time.sleep(5)
    plays()


def test_silent_provider():
    channel(7)
    plays()
    again('/live/u/p/7.ts')
    time.sleep(5)
    plays()


def slow():
    """The older emulator plays a picture at four fifths of its speed, or slower, so its buffer hardly ever runs empty."""
    # A busy emulator sometimes answers nothing at first.
    answers = []
    wait_for(lambda: answers.append(sh('getprop ro.build.version.sdk').strip()) or answers[-1].isdigit(), 20, 'the emulator does not tell its version')
    return int(answers[-1]) < 28


LARGER = r'kept stopping, so the buffer is now \d+ s'


def test_larger_buffer_picture():
    if slow():
        return 'skipped: this emulator is too slow for it'
    channel(2)
    plays()
    say(see(LARGER, 150)[0])
    provider.steady.add(2)
    time.sleep(8)
    plays()
    assert len(requests('/live/u/p/2.ts')) == 1, 'it connected again'


def test_larger_buffer_sound():
    if slow():
        return 'skipped: this emulator is too slow for it'
    channel(3)
    say(see(LARGER, 150)[0])
    assert len(requests('/live/u/p/3.ts')) == 1, 'it connected again'


def test_held_ok():
    """With a remote control that tells only when OK goes down and up. Others repeat and mark it, as `hold` does."""
    channel(1)
    plays()
    sh(f'dumpsys activity provider {APP}/.Told hold=1500')
    see('Sleep timer', 5)
    see('Favourite')
    # Letting go of it chooses nothing, and leads nowhere.
    time.sleep(2)
    see('Favourite')
    keys(BACK, wait=1)
    assert 'Sleep timer' not in look(), 'the buttons are still there'
    hold(OK)
    see('Sleep timer', 5)
    picture('buttons')
    # To the left of the first button is the last one, with everything else above it.
    keys(LEFT, OK, wait=1)
    see('Stop playing')
    picture('more')
    for _ in range(12):
        keys(RIGHT, wait=1)
        now = look()
        if 'Sound and subtitle delay' in now:
            break
        # A line without an arrow does nothing. Another menu is left again.
        keys(*([] if 'Stop playing' in now else [LEFT]), DOWN, wait=0.8)
    keys(RIGHT, wait=1)
    # Left and Back lead one menu back, to the same line.
    for way in (LEFT, BACK):
        see('Subtitles: original')
        keys(RIGHT, wait=1)
        see('0.1 s later')
        keys(way, wait=1)
    see('Subtitles: original')
    keys(BACK, wait=1)
    see('Sound and subtitle delay')
    keys(BACK, wait=1)
    see('Stop playing')
    keys(BACK, wait=1)
    assert 'Stop playing' not in look(), 'the menu is still open'
    see('Sleep timer')
    keys(BACK, wait=1)
    assert 'Sleep timer' not in look(), 'the buttons are still there'
    # A short press is still one.
    sh(f'dumpsys activity provider {APP}/.Told hold=100')
    see('Hold OK for sound', 5)
    assert 'Sleep timer' not in look(), 'a short press opened the menu'
    plays()


def test_vlc_log():
    """What About says of VLC."""
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, END, OK, wait=0.6)
    see('Backup and sync')
    keys(END, RIGHT, wait=0.6)
    see('VLC, the second player')
    see('needed')
    for _ in range(8):
        # What the chosen line is for stands below the list.
        if 'OK shows when and why' in look():
            break
        keys(DOWN, wait=0.5)
    keys(OK, wait=1)
    see('Took over by itself')
    keys(BACK, wait=1)


def test_playlist_from_google_drive():
    """A new device gets its playlist and the history from the user's other devices."""
    sh(f'pm clear {APP}')
    begin()
    see('Your playlist')
    see('Google Drive needs Backup and sync')
    picture('first page')
    # Past the button "Open" and the one for a backup.
    keys(*[TAB] * 6, OK)
    see('ABCD-EFGH')
    picture('the code')
    see('Your sync password')
    sh("input text 'not%sthis%sone'")
    keys(66)
    see('Wrong password')
    picture('wrong password')
    keys(*[67] * 12, wait=0.1)
    sh("input text 'a%sgood%spassword'")
    keys(66)
    see('Steady One')
    picture('the playlist is there')
    # Half of it was watched on the other device.
    at, _ = film()
    assert 285 < at < 330, f'the film goes on at second {at}'


def test_suggested_password():
    """A backup with the logins: eight characters are not enough, and four words are suggested."""
    # From the beginning: the settings remember the line of the test before.
    to_channels()
    keys(*[LEFT] * 4, END, OK, wait=0.6)
    see('Backup and sync')
    keys(END, wait=0.6)
    for _ in range(4):
        if 'Save a backup' in look():
            break
        keys(UP, wait=0.8)
    keys(RIGHT, wait=0.6)
    # The first line is the sync. Going back from there leaves the lines, so it is passed over.
    keys(DOWN, OK, wait=1)
    see('With playlist logins')
    keys(DOWN, OK, wait=1.5)
    see('At least 12 characters')
    sh("input text 'eightlet'")
    keys(66, wait=1.5)
    see('needs at least 12 characters')
    for _ in range(3):
        if re.search(r'^[a-z]+ [a-z]+ [a-z]+ [a-z]+$', look(), re.M):
            break
        # Not the arrows: an older Android gives them to its keyboard.
        keys(TAB, OK, wait=1)
    see(r'(?m)^[a-z]+ [a-z]+ [a-z]+ [a-z]+$')
    picture('suggested')
    keys(BACK, BACK, wait=1)


def test_lighter_version():
    if slow():
        return 'skipped: this emulator is too slow for it'
    channel(4)
    see('Hold OK for a lighter version', 120)
    hold(OK)
    see('Lighter version')
    keys(OK, wait=1)
    see('HD')
    keys(OK)
    wait_for(lambda: requests('/live/u/p/5.ts'), 15, 'the lighter version was not asked for')
    plays()


def film():
    """Goes to the film, from anywhere, and plays it. Tells the second that is seen first, and how long that took."""
    keys(BACK, wait=1)
    for _ in range(4):
        keys(LEFT)
    keys(TOP)
    keys(DOWN, DOWN, OK)
    see('Counting Film')
    # It is chosen already, and RIGHT would lead on to the star.
    t = time.monotonic()
    fill('All movies')
    at = second()
    took = shot - t
    plays()
    return at, took


def test_film_resumes():
    first, _ = film()
    assert first < 40, f'it begins at second {first}'
    keys(*[RIGHT] * 6, wait=0.3)
    time.sleep(6)
    left = plays()
    assert left > first + 25, f'the jump led from {first} to {left}'
    time.sleep(12)
    left = second()
    # As when the power goes: the app is not told.
    sh(f'am force-stop {APP}')
    begin()
    see('Counting Film|Steady')
    back, took = film()
    say(f'left at second {left}, back at {back} after {took:.0f} s')
    # It has played on while the test looked.
    assert left - 25 <= back <= left + took + 5, f'left at second {left}, but back at {back}'


def test_search_here():
    """From the titles up to the field that searches them, with the ticks, and back to where it was."""
    keys(BACK, wait=1)
    for _ in range(4):
        keys(LEFT)
    keys(TOP)
    keys(DOWN, DOWN, OK)
    see('Counting Film')
    see('Search all movies')
    see('Search categories')
    keys(UP, OK, wait=1)
    see('Search in Movies')
    see('Live TV and series too')
    picture('search-empty')
    # OK opens the keyboard, which a test does not need.
    sh("input text 'count'")
    see('\nTitles\n(.*\n)*The Counting Film')
    see('Counting Film')
    keys(DOWN, wait=0.6)
    # The categories too, and live TV and series.
    keys(RIGHT, OK, RIGHT, RIGHT, RIGHT, OK, UP)
    for _ in range(6):
        sh(f'input keyevent {DEL}')
    sh("input text 'te'")
    see('Tests')
    picture('search-all')
    keys(DOWN, wait=0.6)
    keys(DOWN, OK, wait=1)
    see('Steady One')
    keys(BACK, wait=1)
    see('Search in Movies')
    keys(BACK, wait=1)
    see('Counting Film')
    see('All movies')
    assert 'Search in Movies' not in look()
    picture('search-closed')


def test_quick_keys():
    """Quickly past the other places to the settings, and round at the ends of the places."""
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, TOP, DOWN, OK, wait=0.6)
    for _ in range(3):
        keys(*[LEFT] * 4, TOP, DOWN, wait=0.6)
        # Series and recordings are empty here, so the settings come after the movies. All in one go, as by a quick thumb.
        sh(f'input keyevent {DOWN} {DOWN}')
        time.sleep(2)
        keys(OK, wait=1)
        see('Playlists')
    keys(*[LEFT] * 4, END, DOWN, OK, wait=0.8)
    see('Search for channels')
    keys(*[LEFT] * 4, TOP, UP, wait=0.8)
    keys(OK, wait=1)
    see('Playlists')
    picture('round')


def test_any_quick_keys():
    """Quick keys at any moment: the app goes on, and can be used as before."""
    import random
    keys(BACK, wait=1)
    pid, some = sh(f'pidof {APP}').strip(), random.Random(11)
    assert pid
    for n in range(12):
        # All of one burst go in one go, without OK, which could change settings.
        burst = some.choices([LEFT, UP, RIGHT, DOWN, TOP, END], [3, 4, 3, 6, 1, 1], k=40)
        sh('input keyevent ' + ' '.join(map(str, burst)))
        text = look()
        assert text.strip(), f'nothing on the screen after {burst}'
        if n % 3 == 2 and 'Playlists' not in text:
            keys(OK, wait=1)
            keys(BACK, wait=1)
        assert sh(f'pidof {APP}').strip() == pid, f'the app has ended after {burst}'
    for _ in range(3):
        keys(*[LEFT] * 4, wait=0.3)
        if 'Hold OK for sound' not in look():
            break
        keys(BACK, wait=1)
    keys(*[LEFT] * 4, TOP, DOWN, DOWN, OK, wait=0.6)
    see('Counting Film')


def test_locked_category():
    """A lock for the category of the film: open once the PIN was entered, then closed. The pictures show both."""
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, TOP, DOWN, DOWN, OK)
    see('Counting Film')
    keys(LEFT, DOWN, wait=1)

    def pick(what, down):
        menu()
        see(what)
        keys(*[DOWN] * down, OK, wait=1)

    def pin():
        see('PIN')
        sh("input text '2468'")
        keys(66, wait=1.5)
    # After many quick keys there may be a line for what was watched above it.
    for _ in range(3):
        menu()
        there = 'Lock with a PIN' in look()
        keys(BACK, wait=1)
        if there:
            break
        keys(DOWN, wait=1)
    # Below "Hide category".
    pick('Lock with a PIN', 1)
    pin()
    see('Films is locked when you close the app')
    see('Counting Film')
    picture('lock-open')
    pick('Lock now', 2)
    # Its film is nowhere any more, and the list is that of all movies.
    wait_for(lambda: 'Counting Film' not in look(), 10, 'the film is still there')
    for _ in range(3):
        keys(DOWN, wait=1.5)
        if 'This category is locked' in look():
            break
    see('This category is locked')
    picture('lock-closed')
    keys(OK, wait=1)
    pin()
    see('Counting Film')
    pick('Remove PIN lock', 1)
    see('Counting Film')
    menu()
    see('Lock with a PIN')
    keys(BACK, wait=1)


def test_update_keeps_the_place():
    left = second()
    time.sleep(12)
    adb('install', '-r', apk)
    begin()
    see('Counting Film|Steady')
    back, _ = film()
    say(f'left after second {left}, back at {back}')
    assert back >= left - 15, f'left after second {left}, but back at {back}'


def pausing(n):
    """Sets how channels are paused: 0 is off, 1 pause only, 2 pause and rewind."""
    to_channels()
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, END, OK, wait=0.5)
    for _ in range(16):
        if 'Longest pause' in look():
            break
        keys(DOWN, wait=1)
    see('Longest pause')
    keys(RIGHT, wait=0.8)
    keys(OK, wait=1.5)
    keys(TOP, *[DOWN] * n, OK, wait=0.5)
    see(('Off', r'Pause only(?! saves)', 'Pause and rewind')[n])
    keys(BACK, wait=1)
    to_channels()


def kept():
    """The files of what is kept."""
    return [f for f in sh(f'ls -aR /sdcard/Android/data/{APP}/files/Recordings').split() if re.fullmatch(r'\d+-\d+\.ts', f)]


def paused(seconds, anew=False):
    """Pauses for so long with OK, and checks that it goes on where it was. The second that is shown then."""
    left, t = second(), shot
    # The first one brings the bar.
    keys(OK, OK, wait=0.7)
    say(see('Paused[^\n]*')[0])
    time.sleep(seconds)
    keys(OK, wait=1)
    time.sleep(4)
    back = plays()
    say(f'paused after second {left}, back at {back} after {shot - t:.0f} s')
    # Reading the screen takes its time too, and meanwhile it plays.
    # The provider's seconds begin again after 120 for a new connection.
    on = (back - left) % 120 if anew else back - left
    assert 0 <= on <= shot - t - seconds + 8, 'it did not go on where it was'
    return back


def test_pause_and_rewind():
    pausing(2)
    before = len(requests(FIRST))
    channel(1)
    plays()
    assert kept(), 'nothing is kept'
    paused(25)
    keys(OK, *[LEFT] * 3, wait=0.3)
    # How far behind live it is stands at the end of the bar.
    bar(r'−(0:[3-5]|[1-9]:\d)\d', UP)
    time.sleep(4)
    there, t = plays(), shot
    keys(DOWN, OK, wait=1)
    bar('LIVE', OK)
    now = plays()
    say(f'back to {there}, and live at {now}')
    assert now > there + shot - t + 40, 'it did not go to live'
    assert len(requests(FIRST)) == before + 1, 'it connected again'
    keys(BACK, wait=3)
    keys(BACK, wait=3)
    to_channels()
    wait_for(lambda: not kept(), 15, 'what was kept is still there')


def test_pause_only():
    pausing(1)
    before = len(requests(FIRST))
    channel(1)
    plays()
    assert not kept(), 'it is kept without a pause'
    paused(25, True)
    assert len(requests(FIRST)) == before + 2, 'it connected more than once'
    late = provider.over[-1][0] - requests(FIRST)[-1][0]
    assert late < 0.3, f'both were open for {late:.1f} s'
    pausing(0)


def device_time():
    now = []
    wait_for(lambda: now.append(sh('date +%s').strip()) or now[-1].isdigit(), 20, 'the emulator does not tell the time')
    return int(now[-1])


def sooner(at=85):
    """Puts the clock forward to shortly before the next time that can be chosen. Without that a test waits
    for up to eight minutes, and with it for three. Real time passes from then on."""
    adb('root')
    adb('wait-for-device')
    now = device_time()
    if 'uid=0' not in sh('id') or now % 86_400 > 85_000:
        return
    sh('settings put global auto_time 0')
    # Finding the way through the menus takes half a minute more.
    then = time.strftime('%m%d%H%M%Y.%S', time.gmtime(now + (at - now) % 300 + 1))
    say(f'the clock goes on by {(at - now) % 300} s: {sh(f"TZ=GMT date {then}").strip()}')


def awake():
    """A test that has failed may have left the device asleep."""
    sh('dumpsys deviceidle unforce')
    sh('input keyevent 224')


def to_channels():
    """The list of channels, from its top, wherever the test before has left the app."""
    sh(f'am force-stop {APP}')
    awake()
    begin()
    see('Steady One|Counting Film')
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, TOP, DOWN, OK)
    see('Steady Two')
    keys(TOP, TOP, wait=0.3)


def menu():
    """The same as holding OK, which the older Android does too briefly in a test."""
    keys(82, wait=1)


def plan(at=85):
    """Plans a recording of the first channel, as soon as there is time for a warning. Tells when it begins."""
    # The hours that are offered end at midnight.
    if (left := 86_400 - device_time() % 86_400) < 900:
        say(f'waits {left} s for the next day')
        time.sleep(left + 5)
    sooner(at)
    to_channels()
    menu()
    see('Record')
    # After the star and Play. Right opens what has an arrow, and left goes back to the same line.
    keys(DOWN, DOWN, RIGHT, wait=1)
    see('Choose a time')
    keys(LEFT, wait=1)
    see('About this')
    keys(RIGHT, wait=1)
    see('Choose a time')
    keys(END, OK, wait=0.6)
    see('Tomorrow')
    now = device_time()
    start = (now + 170) // 300 * 300 + 300
    keys(OK, wait=1.5)
    keys(*[DOWN] * (start // 3600 - now // 3600), OK, wait=1.5)
    first = max(start // 3600 * 3600, now // 300 * 300 + 300)
    keys(*[DOWN] * ((start - first) // 300), OK, wait=1.5)
    see('15 min')
    keys(OK)
    at = see(r'will be recorded \w+ (\d\d:\d\d)')[1]
    assert at == time.strftime('%H:%M', time.gmtime(start)), f'it was planned for {at}'
    say(f'it is planned for {start - device_time()} s from now')
    return start


def begins(start, asked):
    """Waits until it is recorded, with one new connection."""
    wait_for(lambda: len(requests(FIRST)) > asked, start - device_time() + 60, 'it was not recorded')
    late = device_time() - start
    say(f'it began {late} s after its time')
    assert -5 < late < 30, 'that is not when it should'


def one_at_a_time():
    say(f'the channel was let go {requests(FIRST)[-1][0] - provider.over[-1][0]:.1f} s before the recording')


def stop():
    to_channels()
    menu()
    see('Stop recording')
    keys(DOWN, DOWN, OK, wait=2)
    menu()
    see('Record')
    assert 'Stop recording' not in look(), 'it goes on'
    keys(BACK)


FIRST = '/live/u/p/1.ts'


def test_planned_recording():
    """Turns the TV off and lets Android end the app, as it does when it needs the memory."""
    # From three minutes before its time the app stays awake by itself, and then Android would not end it.
    start = plan(15)
    asked = len(requests(FIRST))
    keys(3, 223, wait=3)
    for _ in range(8):
        sh(f'am kill {APP}')
        time.sleep(2)
        if not sh(f'pidof {APP}').strip():
            break
    else:
        say('Android keeps the app, although it was asked to end it')
    say(f'ended {start - device_time()} s before the time')
    sh('dumpsys deviceidle force-idle')
    try:
        begins(start, asked)
    except AssertionError:
        print('The alarms:\n' + '\n'.join(l for l in sh('dumpsys alarm').splitlines() if APP in l)[:3000])
        print('The service:\n' + sh(f'dumpsys activity services {APP}')[:3000])
        raise
    time.sleep(30)
    assert len(requests(FIRST)) == asked + 1, 'it connected again'
    sh('dumpsys deviceidle unforce')
    keys(224, 82, wait=2)
    stop()


def test_recording_ends_what_plays():
    start = plan()
    channel(8)
    plays()
    asked = len(requests(FIRST))
    see(r'will be recorded at \d\d:\d\d', max(5, start - device_time()))
    # Nobody answers.
    begins(start, asked)
    begun = requests(FIRST)[-1][0]
    wait_for(lambda: provider.over and provider.over[-1][1] == '/live/u/p/8.ts', 5, 'the channel still plays')
    assert provider.over[-1][0] < begun + 0.3, f'both were open for {provider.over[-1][0] - begun:.1f} s'
    one_at_a_time()
    stop()


def test_recording_of_what_plays():
    start = plan()
    channel(1)
    plays()
    asked = len(requests(FIRST))
    begins(start, asked)
    begun = requests(FIRST)[-1][0]
    wait_for(lambda: provider.over and provider.over[-1][0] > begun - 10, 6, 'the connection of before is still open')
    assert provider.over[-1][0] < begun + 0.3, f'both were open for {provider.over[-1][0] - begun:.1f} s'
    one_at_a_time()
    time.sleep(6)
    say(f'the picture goes on at second {plays()}')
    assert len(requests(FIRST)) == asked + 1, 'it connected again'
    stop()


def test_recordings():
    """They have their own place in the main menu, once there are any."""
    sh(f'am force-stop {APP}')
    awake()
    begin()
    see('Steady One|Counting Film')
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, TOP, *[DOWN] * 3, OK)
    # There are no series here, so they are after the movies.
    see('All recordings')
    fill('All recordings')
    plays()
    keys(BACK, wait=1)


def test_portal():
    """As with a new app, a portal in place of the playlist: its address and a MAC address."""
    sh(f'pm clear {APP}')
    begin()
    see('Your playlist')
    sh(f"input text '{provider.HOST}/c/'")
    keys(TAB, wait=1)
    sh("input text '001a79123456'")
    time.sleep(1)
    keys(TAB, TAB, TAB, OK)
    see('From a portal')
    asked = len(requests('/portal.php'))
    channel(1)
    plays()
    provider.failed.pop(6, None)
    channel(6)
    again('/live/u/p/6.ts')
    plays()
    assert len(requests('/portal.php')) >= asked + 2, 'it did not ask for new addresses'
    first, _ = film()
    keys(*[RIGHT] * 6, wait=0.3)
    time.sleep(6)
    assert plays() > first + 25, 'it does not skip'


def test_catchup():
    """What is on now, from its beginning: it says so, can be skipped in, and leads back to live."""
    provider.aired = int(time.time()) // 60 * 60 - 300
    sh(f'pm clear {APP}')
    begin()
    see('Your playlist')
    sh(f"input text '{provider.HOST}/catchup.m3u'")
    time.sleep(2)
    keys(TAB, TAB, TAB, TAB, OK)
    see('Long Evening', 40)
    channel(1)
    bar('LIVE', OK)
    plays()
    keys(BACK, wait=1.5)
    menu()
    see('from the beginning')
    # With a guide it is the first.
    keys(OK)
    wait_for(lambda: any(r[1].startswith('/past/') for r in provider.seen), 15, 'the past was not asked for')
    bar('CATCH|Was on', UP)
    first = second()
    assert first < 60, f'it begins at second {first}'
    keys(*[RIGHT] * 6, wait=0.3)
    bar('behind live', UP)
    time.sleep(6)
    there = plays()
    assert there > first + 25, f'the jump led from {first} to {there}'
    # Not past the live moment.
    keys(*[RIGHT] * 12, wait=0.3)
    keys(*[RIGHT] * 25, wait=0.25)
    time.sleep(6)
    there = plays()
    assert there < time.time() - provider.aired + 10, f'it is at {there}, which has not been yet'
    before = len(requests('/live/u/p/1.ts'))
    # The chosen button is Go to live.
    keys(DOWN, OK, wait=1)
    wait_for(lambda: len(requests('/live/u/p/1.ts')) > before, 15, 'it does not go to live')
    bar('LIVE', OK)
    plays()


# A phone, by touch

def tap(pattern, seconds=20, held=False, before=0):
    """Touches the words on the screen that match, the lowest ones if there are several. Or so far before them."""
    end = time.monotonic() + seconds
    while True:
        spots = [place for text, place in told()[0] if re.search(pattern, text)]
        if spots:
            left, top, right, bottom = max(spots, key=lambda p: p[1])
            return touch(left - before if before else (left + right) // 2, (top + bottom) // 2, held)
        assert time.monotonic() < end, f'"{pattern}" is not on the screen, but:\n{look()}'
        time.sleep(0.2)


def touch(x, y, held=False):
    sh(f'input swipe {x} {y} {x} {y} 1200' if held else f'input tap {x} {y}')
    time.sleep(1.2)


def size():
    w, h = re.findall(r'cur=(\d+)x(\d+)', sh('dumpsys window displays'))[0]
    return int(w), int(h)


def swipe(x1, y1, x2, y2, ms=500):
    """In parts of the screen."""
    w, h = size()
    sh(f'input swipe {int(x1 * w)} {int(y1 * h)} {int(x2 * w)} {int(y2 * h)} {ms}')


def part(x, y):
    w, h = size()
    touch(int(x * w), int(y * h))


def lying(yes=True):
    wait_for(lambda: (size()[0] > size()[1]) == yes, 15, f'the screen is not {"lying" if yes else "upright"}')


def test_touch_playlist():
    # A phone starts with its lock screen.
    sh('input keyevent 224; wm dismiss-keyguard; svc power stayon true')
    begin()
    see('Your playlist')
    lying(False)
    # The field for the link has been chosen already.
    sh(f"input text '{provider.HOST}/list.m3u'")
    time.sleep(1)
    tap('^Open')
    see('Steady One')
    # The places stand at the bottom.
    see('Movies')
    see('Settings')


def test_touch_channel():
    tap('Steady One')
    # First above the list, and over the whole screen when it is touched.
    say(f'above the list at second {plays()}')
    see('Steady Two')
    part(0.5, 0.15)
    lying()
    plays()
    part(0.5, 0.15)
    see('Steady One')
    # Up at the right is the sound, at the left the light.
    swipe(0.8, 0.7, 0.8, 0.4, 1500)
    # Back: the picture goes on above the channels.
    keys(BACK, wait=2)
    lying(False)
    see('Steady One')
    plays()


def test_touch_lists():
    keys(BACK, wait=1.5)
    tap('All channels|Channels')
    # The only category of the test.
    see('Tests')
    keys(BACK, wait=1)
    tap('Steady One', held=True)
    see('favourite|Record')
    keys(BACK, wait=1)
    tap('Settings')
    tap('Appearance')
    see('Text and button size')
    keys(BACK, wait=1)
    see('Playback')
    tap('Movies')
    see('Counting')
    # Searching only here, by the magnifying glass at the top right. Back closes it.
    part(0.93, 0.07)
    time.sleep(2)
    sh('input text zzz')
    see('Nothing found')
    sh('input keyevent 67 67 67')
    sh('input text count')
    see('Counting')
    # Enter puts the keyboard away.
    keys(66, wait=2)
    keys(BACK, wait=1.5)
    see('All movies')


def test_touch_film():
    tap('Counting')
    # A touch only chooses it.
    lying(False)
    tap(r'^\W*(Play|Resume)')
    lying()
    first = plays()
    # A third of the width is one of three minutes.
    swipe(0.35, 0.6, 0.65, 0.6, 1500)
    time.sleep(4)
    left = plays()
    assert left > first + 25, f'the swipe led from {first} to {left}'
    # The button of a headset reaches the picture after a touch too.
    keys(127, wait=2)
    # The time on the bar: the buttons lie over the squares.
    a = see(r'(\d+:\d\d) / 1')[1]
    time.sleep(4)
    b = see(r'(\d+:\d\d) / 1')[1]
    keys(126, wait=1)
    assert a == b, f'it went on from {a} to {b} while it was paused'
    plays()


def test_touch_window():
    sh('input keyevent 3')
    wait_for(lambda: 'mode=pinned' in sh('dumpsys activity activities') or 'windowingMode=pinned' in sh('dumpsys activity activities'), 15, 'there is no small window')
    time.sleep(8)
    left = second()
    sh(f'am start -W -n {APP}/.MainActivity')
    time.sleep(3)
    lying()
    back = plays()
    assert left <= back <= left + 60, f'{left} in the small window, but {back} afterwards'
    keys(BACK, wait=2)
    lying(False)
    see('Counting')


def core(test, **more):
    """One of the core's own tests, which play the other side."""
    return subprocess.Popen([os.environ['CORE_TESTS'], test, '--exact', '--ignored', '--nocapture'], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env={**os.environ, **more})


def test_touch_installer():
    """The page that puts the app on an Android TV, with a pretend one: the whole file has to arrive."""
    if 'CORE_TESTS' not in os.environ:
        return 'The tests of the core are not here'
    tv = core('adb::tests::waits_for_a_phone')
    while not (line := tv.stdout.readline()).startswith('PAIRS'):
        assert line, 'the pretend TV did not start'
    try:
        tap('Settings')
        tap('^Android TV$')
        tap('Turn on debugging')
        see('Wireless debugging')
        keys(BACK, wait=1)
        tap('Find my TV')
        picture('looking-for-a-tv')
        tap('Type the TV', seconds=40)
        # The computer, as an emulator sees it.
        sh(f"input text '10.0.2.2:{line.split()[1]}'")
        picture('address-of-a-tv')
        keys(TAB)
        sh('input text 314159')
        picture('code-of-a-tv')
        # The keyboard goes, and then there is only this button.
        keys(66)
        tap('^OK$')
        see('Sending IPanaTV|IPanaTV is on', 90)
        see('IPanaTV is on Pretend TV', 90)
        picture('on-the-tv')
        keys(BACK, wait=1)
        see('3. Update on the TV')
        see('Pretend TV')
        keys(BACK, wait=1)
    finally:
        said = tv.communicate('\n', timeout=20)[0]
    say(said.strip())
    with open(apk, 'rb') as f:
        assert hashlib.sha256(f.read()).hexdigest() in said, 'the file did not arrive whole'


def listening():
    """The ports where the system itself listens."""
    return {int(port, 16) for port, uid in re.findall(r'\d+: \S+:(\w{4}) \S+ 0A(?: \S+){3} +(\d+)', sh('cat /proc/net/tcp /proc/net/tcp6')) if uid == '1000'}


def test_touch_real_android():
    """Android itself as the TV: its own wireless debugging, its own pairing, and a real installation."""
    if 'CORE_TESTS' not in os.environ:
        return 'The tests of the core are not here'
    wait_for(lambda: 'BSSID: ' in sh('dumpsys wifi | grep "mWifiInfo SSID"'), 60, 'there is no Wi-Fi')
    near = re.search(r'BSSID: ([\w:]{17})', sh('dumpsys wifi | grep "mWifiInfo SSID"'))[1]
    sh('settings put global adb_wifi_enabled 1')
    time.sleep(2)
    # The answer to its question whether this network is trusted: IAdbManager.allowWirelessDebugging.
    say(sh(f'su 0 service call adb 4 i32 1 s16 {near}').strip())
    time.sleep(1)
    # It took the setting back while it asked.
    sh('settings put global adb_wifi_enabled 1')
    # Only the system may read where that is.
    at = lambda: sh('su 0 getprop service.adb.tls.port').strip()
    wait_for(lambda: at().isdigit() and at() != '0', 20, 'wireless debugging is not on')
    door = at()
    before = listening()
    # As with the picture to scan, so that the code is known: enablePairingByQrCode. The rest is the same.
    say(sh('su 0 service call adb 9 s16 studio-test s16 271828').strip())
    try:
        wait_for(lambda: listening() - before, 15, 'Android does not wait for the code')
    except AssertionError:
        say(sh('su 0 cat /proc/net/tcp /proc/net/tcp6; logcat -d | grep -iE "adb" | tail -40'))
        raise
    port = (listening() - before).pop()
    say(f'Android waits at {port}, and listens at {door}')
    adb('forward', 'tcp:7001', f'tcp:{port}')
    adb('forward', 'tcp:7002', f'tcp:{door}')
    version = re.search(r'versionCode = (\d+)', open('android/app/build.gradle.kts').read())[1]
    sh(f'pm uninstall {APP}')
    try:
        for expected in ('already: false', 'already: true'):
            out = core('installer::tests::a_real_android_gets_the_app', REAL='7002', APK=apk, CODE=version, PAIR='7001 271828' if 'false' in expected else '').communicate(timeout=180)[0]
            say(out.strip())
            assert expected in out, 'it did not go as it should'
        assert f'package:{APP}' in sh(f'pm list packages {APP}')
        assert 'ipanatv.apk' not in sh('ls /data/local/tmp')
    finally:
        # The others need it.
        adb('install', '-r', apk)


def soon():
    """A new app with a channel whose next programme begins in some minutes. Tells when."""
    awake()
    sh(f'pm clear {APP}')
    provider.soon = (device_time() + 290) // 60 * 60
    begin()
    see('Your playlist')
    sh(f"input text '{provider.HOST}/soon.m3u'")
    time.sleep(2)
    return provider.soon


def ended():
    """Leaves the app, and lets Android end it. An older one keeps it, asleep."""
    keys(3, wait=3)
    for _ in range(8):
        sh(f'am kill {APP}')
        time.sleep(1)
        if not sh(f'pidof {APP}').strip():
            return
    say('Android keeps the app')


def test_reminder_opens_the_app():
    """The TV is asleep and the app was ended. A minute before the programme both are there, and it asks."""
    start = soon()
    keys(TAB, TAB, TAB, TAB, OK)
    see('Long Evening', 40)
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, END, OK, wait=0.6)
    see('Channels and guide')
    keys(TOP, DOWN, DOWN, wait=0.6)
    see('Reminders when closed')
    keys(RIGHT, *[DOWN] * 6, OK, wait=0.6)
    if int(sh('getprop ro.build.version.sdk')) >= 29:
        see('Allow IPanaTV to open by itself')
        picture('allow')
        keys(DOWN, OK, wait=1)
        sh(f'appops set {APP} SYSTEM_ALERT_WINDOW allow')
    picture('reminder settings')
    keys(BACK, wait=1)
    keys(*[LEFT] * 4, TOP, DOWN, OK, wait=0.6)
    see('Steady One')
    keys(RIGHT, OK, wait=1.5)
    see('Remind me when it starts')
    keys(OK, wait=1)
    see('You will be reminded')
    ended()
    sh('input keyevent 223')
    say(f'asleep and ended {start - device_time()} s before the programme')
    try:
        wait_for(lambda: APP in sh('dumpsys window | grep mCurrentFocus') and 'Awake' in sh('dumpsys power | grep mWakefulness='), max(20, start - device_time() + 60), 'the app did not open')
    except AssertionError:
        say(sh(f'dumpsys alarm | grep -A6 {APP} | head -40; dumpsys power | grep mWakefulness=; dumpsys window | grep mCurrentFocus; appops get {APP}; logcat -d | grep -E "{APP}|ActivityTaskManager|PowerManagerService" | tail -40'))
        raise
    left = start - device_time()
    say(f'it opened {left} s before the programme')
    assert 20 < left < 75, 'that is not when it should'
    see('Watch it on')
    picture('reminded')
    keys(DOWN, OK)
    plays()


def test_touch_reminder():
    """A phone tells by a notification, with the app ended. Touching it opens the app, which asks."""
    start = soon()
    tap('^Open')
    see('Steady One', 40)
    tap('Search')
    time.sleep(2)
    sh('input text soon')
    see('Soon Starting', 30)
    keys(66, wait=2)
    tap('Soon Starting')
    see('Remind me when it starts')
    tap('Remind me when it starts')
    see('You will be reminded')
    ended()
    told = lambda: [l for l in sh('dumpsys notification --noredact').splitlines() if 'Soon Starting' in l]
    assert not told(), 'it was told too early'
    wait_for(told, start - device_time() + 30, 'nothing was told')
    left = start - device_time()
    say(f'it was told {left} s before the programme')
    assert 20 < left < 75, 'that is not when it should'
    sh('cmd statusbar expand-notifications')
    time.sleep(2)
    picture('notification')
    sh('cmd statusbar collapse')
    begin()
    see('Watch it on')
    picture('reminded')
    tap('Not now')


TOUCH = [test_touch_real_android, test_touch_playlist, test_touch_channel, test_touch_lists, test_touch_film, test_touch_window, test_touch_reminder, test_touch_installer]

TESTS = [
    test_playlist, test_channel, test_other_channel, test_broken_connection, test_silent_provider,
    test_larger_buffer_picture, test_larger_buffer_sound, test_lighter_version, test_held_ok, test_vlc_log, test_suggested_password, test_search_here, test_quick_keys, test_any_quick_keys, test_locked_category, test_film_resumes, test_update_keeps_the_place,
]
# These play for the longest.
PAUSE = [test_pause_and_rewind, test_pause_only]
# These wait for a time to come, so they run beside the others on GitHub.
PLANS = [test_planned_recording, test_recording_ends_what_plays, test_recording_of_what_plays, test_recordings, test_reminder_opens_the_app]
# These begin with an empty app, so they come last.
TESTS += PAUSE + PLANS + [test_catchup, test_portal, test_playlist_from_google_drive]

if __name__ == '__main__':
    provider.serve(folder)
    say('The videos are made')
    adb('install', '-r', apk)
    say('The app is installed')
    if f'{APP}/.Told' not in sh(f'dumpsys package {APP}'):
        sys.exit('This build has no part for the tests: make it with IPANATV_TOLD=1')
    wrong = passed = skipped = 0
    # Only some of them, by their names, after the playlist that they all need.
    names = sys.argv[3:]
    if names == ['touch']:
        TESTS, test_playlist = TOUCH, test_touch_playlist
        names = []
    some = [t for t in TESTS if not names or t is test_playlist or t.__name__ in names or ('plans' if t in PLANS else 'pause' if t in PAUSE else 'play') in names]
    for test in some:
        try:
            if why := test():
                skipped += 1
                say(f'{why}: {test.__name__}')
            else:
                passed += 1
                say(f'ok      {test.__name__}')
        except Exception as e:
            wrong += 1
            say(f'FAILED  {test.__name__}')
            traceback.print_exc()
            picture(test.__name__)
            say(f'the screen now:\n{look()}')
            if test is test_playlist:
                break  # Without one there is nothing to try.
    say(f'{passed} of {len(some)} passed, {skipped} skipped')
    crash = adb('logcat', '-d', '-b', 'crash').decode(errors='replace')
    if APP in crash:
        wrong += 1
        print('The app crashed:\n' + crash[-6000:])
    sys.exit(wrong > 0)
