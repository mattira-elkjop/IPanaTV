"""Which groups of tests a change needs: `needed.py <the commit before>`, as a list for the workflow.

The tests of planned recordings wait for real times, so they run only when a change could reach recordings.
A file that is not known here to be harmless counts as one that could: a recording can't be made again."""
import json
import re
import subprocess
import sys

# What recordings have nothing to do with.
HARMLESS = re.compile(r'''
    [^/]*\.md | LICENSE | \.nojekyll | index\.html | page/.* | tv/.* | icon.* | build\.rs | src/.* | tools/.* | tizen/.* | \.github/workflows/build\.yml | android/latest\.json |
    android/test/needed\.py |
    core/src/(tests\.rs|tests/.*|ask_web\.rs|share_none\.rs|themes|wiki|kavi|finder|ratings|rates|names|order|shows|episodes|events|intro|skip|info|phone|adb|installer)(\.rs|\.html)? |
    android/app/src/main/(res|assets)/.* |
    android/app/src/main/kotlin/.*/(Look|Images|Lines|Timeline|Handover|Updates|Samsung\w*|AndroidPage)\.kt
''', re.X)
CODE = re.compile(r'''("(?:[^"\\]|\\.)*")|//[^\n]*|/\*.*?\*/''', re.S)
# The version changes with every release, and the lock file with it.
VERSION = re.compile(r'versionCode = \d+|(?<=name = "ipanatv"\n)version = "[^"]*"')


def git(*of):
    return subprocess.run(['git', *of], capture_output=True, encoding='utf-8', errors='replace')


def bones(name, text):
    """A file without what it says and without its comments."""
    text = VERSION.sub('', text)
    if name.endswith(('.rs', '.kt', '.kts')):
        text = CODE.sub(lambda m: '""' if m[1] else '', text)
        return ''.join(text.split())
    return text


def reaches_recordings(before, after='HEAD'):
    """The files that could, or a reason to try everything."""
    changed = git('diff', '--name-only', '--no-renames', before, after)
    if changed.returncode:
        return ['the commit before is not known']
    found = []
    for name in changed.stdout.split('\n'):
        if not name or HARMLESS.fullmatch(name):
            continue
        old, new = (git('show', f'{c}:{name}') for c in (before, after))
        if old.returncode or new.returncode or bones(name, old.stdout) != bones(name, new.stdout):
            found.append(name)
    return found


if __name__ == '__main__':
    assert bones('a.rs', 'let a = "one"; // two\n') == bones('a.rs', 'let a = "other";')
    assert bones('a.rs', 'let a = "one";') != bones('a.rs', 'let b = "one";')
    assert not HARMLESS.fullmatch('core/src/schedule.rs') and HARMLESS.fullmatch('core/src/tests/schedule.rs')
    why = reaches_recordings(sys.argv[1]) if len(sys.argv) > 1 and sys.argv[1] else ['nothing to compare with']
    print('Recordings are tried, because of: ' + ', '.join(why) if why else 'Nothing here reaches recordings', file=sys.stderr)
    print(json.dumps(['play', 'pause'] + ['plans'] * bool(why)))
