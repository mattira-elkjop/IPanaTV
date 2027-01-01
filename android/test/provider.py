"""A pretend provider for the tests on an emulator: made-up channels, some of them with faults, and a film.

Usage: provider.py FOLDER. It makes the videos there first, with ffmpeg. A row of black and
white squares in the picture is the number of its second, so that a picture tells where it is. The same
number stands below it for people.
"""
import http.server, json, os, re, select, subprocess, sys, threading, time
from urllib.parse import parse_qsl

PORT = 8099
polls = []
# How the emulator calls the computer that it runs on. An address of the TV itself would mean a recording.
HOST = f'http://10.0.2.2:{PORT}'
# The squares have room for 1023.
LENGTH = 690
BEGUN = time.time()
CHANNELS = {
    1: 'Steady One', 2: 'Pausing Picture', 3: 'Pausing Sound', 4: 'Narrow FHD', 5: 'Narrow HD',
    6: 'Breaking Off', 7: 'Going Silent', 8: 'Steady Two',
}
# Every request, for the tests: when, and what.
seen = []
# When the app let go of which channel.
over = []
# When the fault of a channel was.
failed = {}
# When the programme began that is on now, in the playlist with catch-up.
aired = 0
# When the programme begins that is to be reminded of, by the clock of the device.
soon = 0
# The channels that have stopped pausing.
steady = set()


def make(folder):
    os.makedirs(folder, exist_ok=True)
    # White, black, the ten digits of the second as 0 and 1, whether they have an odd number of 1, and white.
    # Each is 16 wide and 32 high, in a picture of 320 by 180. `run.py` knows this too.
    digits = [f'mod(floor(floor(t)/{2 ** n}),2)' for n in range(9, -1, -1)]
    on = ['1', '0', *digits, f'mod({"+".join(digits)},2)', '1']
    count = ','.join([f"drawbox=x={48 + 16 * n}:y=48:w=16:h=32:color=white:t=fill:enable='{o}'" for n, o in enumerate(on) if o != '0']
                     + ["drawtext=text='%{eif\\:t\\:d}':fontsize=40:fontcolor=white:x=(w-tw)/2:y=100"])
    picture = ['-f', 'lavfi', '-i', f'color=c=black:s=320x180:r=25:d={LENGTH}', '-f', 'lavfi', '-i', f'sine=frequency=330:duration={LENGTH}',
               '-vf', count, '-c:v', 'libx264', '-preset', 'ultrafast', '-g', '25', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '96k']
    # As many bytes in each second, so that a place in the file is a time.
    todo = {
        'picture.ts': picture + ['-b:v', '200k', '-maxrate', '300k', '-bufsize', '300k', '-muxrate', '700k', '-f', 'mpegts'],
        'sound.ts': ['-f', 'lavfi', '-i', f'sine=frequency=440:duration={LENGTH}', '-c:a', 'aac', '-b:a', '96k', '-muxrate', '200k', '-f', 'mpegts'],
        'film.mkv': picture,
    }
    jobs = [subprocess.Popen(['ffmpeg', '-v', 'error', '-y', *how, f'{folder}/{name}']) for name, how in todo.items() if not os.path.exists(f'{folder}/{name}')]
    assert not any(j.wait() for j in jobs), 'ffmpeg failed'


def playlist():
    lines = ['#EXTM3U']
    for n, name in CHANNELS.items():
        lines += [f'#EXTINF:-1 group-title="Tests",{name}', f'{HOST}/live/u/p/{n}.ts']
    lines += ['#EXTINF:-1 group-title="Films",The Counting Film (2001)', f'{HOST}/movie/u/p/50.mkv']
    return '\n'.join(lines).encode()


def catchup():
    """Two channels with a guide, of which the first can be watched from the past."""
    return f"""#EXTM3U url-tvg="{HOST}/guide.xml"
#EXTINF:-1 tvg-id="one" group-title="Tests" catchup="default" catchup-days="2" catchup-source="{HOST}/past/{{utc}}.ts",{CHANNELS[1]}
{HOST}/live/u/p/1.ts
#EXTINF:-1 tvg-id="two" group-title="Tests",{CHANNELS[8]}
{HOST}/live/u/p/8.ts""".encode()


def guide():
    at = lambda t: time.strftime('%Y%m%d%H%M%S +0000', time.gmtime(t))
    shows = ''.join(f'<programme start="{at(aired)}" stop="{at(aired + 3600)}" channel="{c}"><title>Long Evening</title></programme>' for c in ('one', 'two'))
    return f'<tv>{shows}</tv>'.encode()


def reminded():
    """A channel whose next programme begins soon."""
    at = lambda t: time.strftime('%Y%m%d%H%M%S +0000', time.gmtime(t))
    shows = ''.join(f'<programme start="{at(a)}" stop="{at(b)}" channel="one"><title>{name}</title></programme>' for name, a, b in (('Long Evening', soon - 1800, soon), ('Soon Starting', soon, soon + 1800)))
    return f'<tv>{shows}</tv>'.encode()


class Provider(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    folder = ''

    def log_message(self, *a):
        pass

    def answer(self, body):
        first = re.match(r'bytes=(\d+)-', self.headers.get('Range') or '')
        a = int(first[1]) if first else 0
        self.send_response(206 if first else 200)
        if first:
            self.send_header('Content-Range', f'bytes {a}-{len(body) - 1}/{len(body)}')
        self.send_header('Accept-Ranges', 'bytes')
        self.send_header('Content-Length', str(len(body) - a))
        self.end_headers()
        self.wfile.write(body[a:])

    def do_POST(self):
        """A made-up Google: the code is allowed once it was asked for twice."""
        path = self.path.split('?')[0]
        seen.append((time.time(), path))
        sent = self.rfile.read(int(self.headers.get('Content-Length', 0)))
        if path == '/google/device/code':
            answer = {'device_code': 'd', 'user_code': 'ABCD-EFGH', 'verification_url': 'https://www.google.com/device', 'expires_in': 600, 'interval': 1}
        elif path == '/google/token' and b'device_code=d' in sent:
            polls.append(1)
            answer = {'refresh_token': 'lasting'} if len(polls) > 5 else {'error': 'authorization_pending'}
        else:
            answer = {'access_token': 'for-now'}
        self.answer(json.dumps(answer).encode())

    do_PATCH = do_POST

    def do_GET(self):
        path = self.path.split('?')[0]
        seen.append((time.time(), path))
        try:
            if path == '/google/drive/v3/files':
                return self.answer(json.dumps({'files': [{'id': 'one'}]}).encode())
            if path == '/google/drive/v3/files/one':
                # What the example `backup` of the core has made, with the password "a good password".
                return self.answer(open(f'{os.path.dirname(os.path.abspath(__file__))}/shared.sync', 'rb').read())
            if path == '/list.m3u':
                self.answer(playlist())
            elif path == '/catchup.m3u':
                self.answer(catchup())
            elif path == '/soon.m3u':
                self.answer(f'#EXTM3U url-tvg="{HOST}/soon.xml"\n#EXTINF:-1 tvg-id="one" group-title="Tests",{CHANNELS[1]}\n{HOST}/live/u/p/1.ts'.encode())
            elif path == '/soon.xml':
                self.answer(reminded())
            elif path == '/guide.xml':
                self.answer(guide())
            elif past := re.fullmatch(r'/past/(\d+)\.ts', path):
                self.past(int(past[1]) - aired)
            elif path == '/portal.php':
                self.answer(json.dumps({'js': portal(dict(parse_qsl(self.path.partition('?')[2])))}).encode())
            elif path == '/movie/u/p/50.mkv':
                self.answer(open(f'{self.folder}/film.mkv', 'rb').read())
            elif live := re.fullmatch(r'/live/u/p/([1-8])\.ts', path):
                self.channel(int(live[1]))
            else:
                self.send_response(404)
                self.send_header('Content-Length', '0')
                self.end_headers()
        except OSError:
            over.append((time.time(), path))  # The player went away.

    def past(self, at):
        """The programme from this second on, somewhat faster than it was."""
        self.send_response(200)
        self.send_header('Connection', 'close')
        self.end_headers()
        self.close_connection = True
        video = open(f'{self.folder}/picture.ts', 'rb').read()
        second = len(video) // LENGTH // 188 * 188
        for n, place in enumerate(range(max(at, 0) * second, len(video), second)):
            if select.select([self.connection], [], [], 0 if n < 5 else 0.7)[0]:
                raise ConnectionResetError
            self.wfile.write(video[place:place + second])

    def channel(self, n):
        """Three seconds at once and then as it is made, except for the fault that this channel has."""
        self.send_response(200)
        self.send_header('Connection', 'close')
        self.end_headers()
        self.close_connection = True
        video = open(f"{self.folder}/{'sound' if n == 3 else 'picture'}.ts", 'rb').read()
        second = len(video) // LENGTH // 188 * 188
        # A stream does not begin anew in the middle, so each has more than nine minutes until the end.
        at = int(time.time() - BEGUN) % 120
        if n in (6, 7):
            # Its clock begins anew after the fault, as when a provider starts a channel again.
            at = 0 if n in failed else 90
        begun = time.monotonic()
        lost = 0.0
        for sent in range(100_000):
            if n in (2, 3) and n not in steady and sent > 3 and sent % 20 == 0:
                # What comes late does not catch up, as with a network that is too weak now and then.
                lost += 5
            if n in (6, 7) and sent == 18 and n not in failed:
                # Once. An engine that gave up earlier does not count.
                failed[n] = time.time()
                time.sleep(90 if n == 7 else 0)
                return
            pace = 1.65 if n == 4 else 1
            wait = begun + max(0, sent - 3) * pace + lost - time.monotonic()
            # The player says nothing more, so if there is something to read, it has gone away.
            if select.select([self.connection], [], [], max(0, wait))[0]:
                raise ConnectionResetError
            place = (at + sent) % LENGTH * second
            self.wfile.write(video[place:place + second])


def portal(ask):
    """The same channels and film as a portal for TV boxes tells them. An address comes only when it is asked for."""
    kind, action, cmd = (ask.get(k, '') for k in ('type', 'action', 'cmd'))
    if action == 'handshake':
        return {'token': 'made-up'}
    if action == 'get_all_channels':
        return {'data': [{'id': str(n), 'name': name, 'cmd': f'ffrt http://localhost/ch/{n}_', 'tv_genre_id': '1'} for n, name in CHANNELS.items()]}
    if (kind, action) == ('itv', 'get_genres'):
        return [{'id': '1', 'title': 'From a portal'}]
    if (kind, action) == ('vod', 'get_ordered_list'):
        return {'total_items': 1, 'max_page_items': 14, 'data': [{'id': '50', 'name': 'Counting Film', 'cmd': '/media/50.mpg'}]}
    if action == 'create_link':
        at = f"live/u/p/{cmd.split('/ch/')[1].strip('_')}.ts" if '/ch/' in cmd else 'movie/u/p/50.mkv'
        return {'cmd': f'ffmpeg {HOST}/{at}?once={time.time()}'}
    return []


def serve(folder):
    make(folder)
    Provider.folder = folder
    server = http.server.ThreadingHTTPServer(('127.0.0.1', PORT), Provider)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()


if __name__ == '__main__':
    serve(sys.argv[1])
    threading.Event().wait()
