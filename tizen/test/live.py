#!/usr/bin/env python3
"""Makes live.ts: a made-up channel of 14 seconds as broadcasters send it, for the tests of stream.js.

An interlaced H.264 picture whose groups depend on each other, MPEG layer 2 sound, DVB subtitles and Swedish
teletext. All but the teletext is written by ffmpeg, so that the reader isn't only tested with what it expects.
    python3 tizen/test/live.py
"""
import os, struct, subprocess, tempfile
here = os.path.dirname(os.path.abspath(__file__))
tmp = tempfile.mkdtemp()
at = lambda n: os.path.join(tmp, n)

def sup():
    """Pictures as on a Blu-ray, which ffmpeg turns into DVB subtitles: at 3 and 8 seconds, for 3 seconds each."""
    out = b''
    def part(t, kind, body):
        nonlocal out
        out += b'PG' + struct.pack('>IIBH', int(t * 90000), 0, kind, len(body)) + body
    w, h = 200, 40
    for n, t in enumerate((3, 8)):
        rows = b''
        for y in range(h):
            for c, run in ((1, 50), (2, 100), (3, 50)) if n == 0 else ((2, 200),):
                rows += bytes([0, 0x80 | 0x40 | run >> 8, run & 255, c])
            rows += b'\0\0'
        part(t, 0x16, struct.pack('>HHBHBBBB', 720, 576, 0x10, n * 2, 0x80, 0, 0, 1) + struct.pack('>HBBHH', 0, 0, 0, 260, 500))
        part(t, 0x17, struct.pack('>BBHHHH', 1, 0, 260, 500, w, h))
        part(t, 0x14, bytes([0, n, 1, 235, 128, 128, 255, 2, 81, 240, 90, 255, 3, 16, 128, 128, 255]))
        part(t, 0x15, struct.pack('>HBB', 0, n, 0xC0) + (len(rows) + 4).to_bytes(3, 'big') + struct.pack('>HH', w, h) + rows)
        part(t, 0x80, b'')
        part(t + 3, 0x16, struct.pack('>HHBHBBBB', 720, 576, 0x10, n * 2 + 1, 0, 0, 0, 0))
        part(t + 3, 0x17, struct.pack('>BBHHHH', 1, 0, 260, 500, w, h))
        part(t + 3, 0x80, b'')
    return out

HAM = [0x15, 0x02, 0x49, 0x5e, 0x64, 0x73, 0x38, 0x2f, 0xd0, 0xc7, 0x8c, 0x9b, 0xa1, 0xb6, 0xfd, 0xea]
turn = lambda b: int(f'{b:08b}'[::-1], 2)
odd = lambda c: c | (0 if bin(c).count('1') % 2 else 128)
SWEDISH = {'å': 0x7d, 'ä': 0x7b, 'ö': 0x7c, 'é': 0x60, 'Å': 0x5d, 'Ä': 0x5b, 'Ö': 0x5c}

def unit(magazine, row, body):
    head = magazine & 7 | row << 3
    line = bytes([HAM[head & 15], HAM[head >> 4]]) + body
    return bytes([3, 44, 0xe0 | 7, 0xe4]) + bytes(turn(b) for b in line)

def teletext(page, lines):
    """One page of magazine 1 with the Swedish letters, and the header of another one after it."""
    header = lambda p: unit(1, 0, bytes(HAM[v] for v in (p & 15, p >> 4, 0, 8, 0, 0, 0, 2 << 1)) + bytes(odd(32) for _ in range(32)))
    units = [header(page)]
    for row, tint, text in lines:
        body = [tint, 11, 11] + [SWEDISH.get(c, ord(c)) for c in text] + [10, 10]
        units.append(unit(1, row, bytes(odd(c) for c in (body + [32] * 40)[:40])))
    units.append(header(0xff))
    while (len(units) + 1) % 4: units.append(bytes([0xff, 44]) + b'\xff' * 44)
    return b'\x10' + b''.join(units)

def crc(d):
    c = 0xffffffff
    for b in d:
        c ^= b << 24
        for _ in range(8): c = (c << 1 ^ 0x04c11db7 if c & 0x80000000 else c << 1) & 0xffffffff
    return d + struct.pack('>I', c)

def stream():
    """Only the teletext, as a stream of its own that ffmpeg puts into the channel."""
    counts, out = {}, b''
    def packets(pid, body):
        nonlocal out
        first = True
        while body:
            n = counts[pid] = (counts.get(pid, -1) + 1) % 16
            head = bytes([0x47, (0x40 if first else 0) | pid >> 8, pid & 255])
            if len(body) >= 184: out += head + bytes([0x10 | n]) + body[:184]; body = body[184:]
            else:
                pad = 183 - len(body)
                out += head + bytes([0x30 | n, pad]) + (b'\0' + b'\xff' * (pad - 1) if pad else b'') + body; body = b''
            first = False
    def tables():
        pat = crc(bytes([0, 0xb0, 13, 0, 1, 0xc1, 0, 0, 0, 1, 0xf0, 0]))
        about = bytes([0x56, 5]) + b'swe' + bytes([2 << 3 | 1, 0x99])
        pmt = crc(bytes([2, 0xb0, 18 + len(about), 0, 1, 0xc1, 0, 0, 0xe1, 1, 0xf0, 0, 6, 0xe1, 1, 0xf0, len(about)]) + about)
        packets(0, b'\0' + pat); packets(0x1000, b'\0' + pmt)
    def page(t, lines):
        body = teletext(0x99, lines)
        p = int(t * 90000)
        pts = bytes([0x21 | p >> 29 & 14, p >> 22 & 255, 1 | p >> 14 & 254, p >> 7 & 255, 1 | p << 1 & 254])
        packets(0x101, b'\0\0\1\xbd' + struct.pack('>H', len(body) + 39) + bytes([0x84, 0x80, 36]) + pts + b'\xff' * 31 + body)
    for t in range(0, 14):
        tables()
        page(t, {3: [(20, 7, 'Välkommen till kvällens'), (22, 3, 'nyheter från Åre')], 4: [(20, 7, 'Välkommen till kvällens'), (22, 3, 'nyheter från Åre')], 9: [(22, 6, 'Vädret: sol och snö')]}.get(t, []))
    return out

open(at('a.sup'), 'wb').write(sup())
open(at('t.ts'), 'wb').write(stream())
run = lambda *a: subprocess.run(['ffmpeg', '-v', 'error', '-y', *a], check=True)
run('-copyts', '-fix_sub_duration', '-i', at('a.sup'), '-c:s', 'dvbsub', '-metadata:s:0', 'language=fin', '-muxdelay', '0', '-muxpreload', '0', '-f', 'mpegts', at('d.ts'))
run('-f', 'lavfi', '-i', 'testsrc2=s=480x270:r=25', '-f', 'lavfi', '-i', 'sine=f=440:r=48000', '-i', at('d.ts'), '-fix_teletext_pts', '0', '-i', at('t.ts'), '-t', '14',
    '-map', '0:v', '-map', '1:a', '-map', '2:s', '-map', '3', '-c:s', 'copy', '-c:d', 'copy', '-copyts', '-metadata:s:a', 'language=swe', '-metadata:s:s:0', 'language=fin',
    '-vf', 'pad=480:272,setsar=1', '-c:v', 'libx264', '-pix_fmt', 'yuv420p', '-b:v', '150k', '-maxrate', '200k', '-bufsize', '200k', '-x264-params', 'tff=1:open-gop=1:keyint=25:min-keyint=25:bframes=3:scenecut=0:aud=1',
    '-c:a', 'mp2', '-b:a', '64k', '-ac', '2', os.path.join(here, 'live.ts'))
if 'KEEP' in os.environ: print(tmp)
print(os.path.getsize(os.path.join(here, 'live.ts')))
