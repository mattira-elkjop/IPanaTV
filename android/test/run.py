"""Tries the TV app on a running emulator, with the pretend provider. It reads the screen as a viewer would.

Usage: run.py APK FOLDER [TEST…]. Needs adb, ffmpeg and tesseract. Pictures of each step go to FOLDER.
"""
import os, re, subprocess, sys, time, traceback
import provider

APP = 'io.github.mattira_elkjop.ipanatv'
UP, DOWN, LEFT, RIGHT, OK, BACK, TAB = 19, 20, 21, 22, 23, 4, 61
apk, folder = sys.argv[1:3]
begun = time.monotonic()
pictures = 0
# When the latest picture was taken. Reading it takes longer.
shot = 0.0


def adb(*what, timeout=120):
    return subprocess.run(['adb', *what], capture_output=True, timeout=timeout).stdout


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


def look():
    """What is written on the screen."""
    global pictures, shot
    pictures += 1
    shot = time.monotonic()
    name = f'{folder}/{pictures:03}.png'
    with open(name, 'wb') as f:
        f.write(adb('exec-out', 'screencap', '-p'))
    # A light text on dark is read better the other way round, but one with a frame sometimes is not.
    ways = ('format=gray,negate', "format=gray,lutyuv=y='if(gt(val,215),0,255)'")
    readers = [subprocess.Popen(f'ffmpeg -v error -i {name} -vf "{how}" -f image2 -c:v pgm -frames:v 1 - | tesseract - - --psm 11',
                                shell=True, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) for how in ways]
    text = ''.join(r.communicate()[0].decode() for r in readers)
    return re.sub(r'\s*\n\s*', '\n', text)


def see(pattern, seconds=20):
    """Waits until this is on the screen."""
    end = time.monotonic() + seconds
    while True:
        text = look()
        if found := re.search(pattern, text):
            return found
        if time.monotonic() > end:
            raise AssertionError(f'"{pattern}" is not on the screen after {seconds} s, but:\n{text}')


def second(seconds=30):
    """The second of the video that is shown."""
    return int(see(r'\b(1[0-6]\d\d)\b', seconds)[1]) - 1000


def plays(seconds=40):
    """Waits until the picture goes on as fast as it should. Tells where it is."""
    end = time.monotonic() + seconds
    told = []
    while True:
        a, t = second(), shot
        time.sleep(3)
        b, gone = second(), shot - t
        if gone / 2 <= b - a <= gone + 3:
            return b
        # Just after a change it can still be the picture of before, or VLC has to find its pace.
        told.append(f'from {a} to {b} in {gone:.0f} s')
        assert time.monotonic() < end, f'the picture does not go on as it should: {told}'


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
    return int(sh('getprop ro.build.version.sdk')) < 28


def test_larger_buffer_picture():
    if slow():
        return 'skipped: this emulator is too slow for it'
    channel(2)
    plays()
    say(see(r'kept stopping, so \d+ s are fetched ahead', 150)[0])
    provider.steady.add(2)
    time.sleep(8)
    plays()
    assert len(requests('/live/u/p/2.ts')) == 1, 'it connected again'


def test_larger_buffer_sound():
    if slow():
        return 'skipped: this emulator is too slow for it'
    channel(3)
    say(see(r'kept stopping, so \d+ s are fetched ahead', 150)[0])
    assert len(requests('/live/u/p/3.ts')) == 1, 'it connected again'


def test_lighter_version():
    if slow():
        return 'skipped: this emulator is too slow for it'
    channel(4)
    see('Hold OK for a lighter version', 120)
    hold(OK)
    see('lighter version: HD')
    keys(OK)
    wait_for(lambda: requests('/live/u/p/5.ts'), 15, 'the lighter version was not asked for')
    plays()


def film():
    """Goes to the film, from anywhere, and plays it. Tells the second that is seen first, and how long that took."""
    keys(BACK, wait=1)
    for _ in range(4):
        keys(LEFT)
    for _ in range(5):
        keys(UP)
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


def test_update_keeps_the_place():
    left = second()
    time.sleep(12)
    adb('install', '-r', apk)
    begin()
    see('Counting Film|Steady')
    back, _ = film()
    say(f'left after second {left}, back at {back}')
    assert back >= left - 15, f'left after second {left}, but back at {back}'


TESTS = [
    test_playlist, test_channel, test_other_channel, test_broken_connection, test_silent_provider,
    test_larger_buffer_picture, test_larger_buffer_sound, test_lighter_version, test_film_resumes, test_update_keeps_the_place,
]

if __name__ == '__main__':
    provider.serve(folder)
    say('The videos are made')
    adb('install', '-r', apk)
    say('The app is installed')
    wrong = passed = skipped = 0
    # Only some of them, by their names, after the playlist that they all need.
    some = [t for t in TESTS if not sys.argv[3:] or t is test_playlist or t.__name__ in sys.argv[3:]]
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
            say(f'the screen now:\n{look()}')
            if test is test_playlist:
                break  # Without one there is nothing to try.
    say(f'{passed} of {len(some)} passed, {skipped} skipped, {pictures} pictures')
    crash = adb('logcat', '-d', '-b', 'crash').decode(errors='replace')
    if APP in crash:
        wrong += 1
        print('The app crashed:\n' + crash[-6000:])
    sys.exit(wrong > 0)
