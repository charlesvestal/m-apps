# SPDX-License-Identifier: MIT
"""kit/files.rs on the computer (tests/files_host.rs), on FAT32 images made by mkfs.fat: random changes checked against a
model, fsck.fat and mtools, the power cut at every write, and names. Needs dosfstools and mtools; without them, says so
and passes. FILES_SEEDS=200 for more random runs."""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
sys.path.insert(0, str(Path(__file__).resolve().parent))
from host import build  # noqa: E402

missing = [t for t in ('mkfs.fat', 'fsck.fat', 'mcopy') if not shutil.which(t)]
if missing:
    print(f'files SKIPPED: needs {", ".join(missing)}')
    sys.exit(0)
host = build('files_host')
ENV = {**os.environ, 'MTOOLS_SKIP_CHECK': '1', 'LC_ALL': 'C.UTF-8'}


def make(path, per_cluster, mib=34):
    path.unlink(missing_ok=True)
    subprocess.run(['mkfs.fat', '-F', '32', '-s', str(per_cluster), '-C', str(path), str(mib*1024)], check=True, capture_output=True)


def run(*args):
    done = subprocess.run([host, *map(str, args)], capture_output=True, text=True, timeout=1200, env=ENV)
    if done.returncode:
        sys.exit(f'files {args}: FAILED\n{done.stdout[-2000:]}{done.stderr[-3000:]}')
    return done.stdout


def tree(folder):
    # (mtools reads each half of a character past 16 bits as _)
    shown = lambda p: ''.join('__' if ord(c) > 0xffff else c for c in str(p.relative_to(folder)))
    return {shown(p): None if p.is_dir() else p.read_bytes() for p in sorted(folder.rglob('*'))}


def random_run(seed):
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        image, want, got = tmp/'card', tmp/'want', tmp/'got'
        want.mkdir()
        got.mkdir()
        make(image, (1, 2, 8)[seed % 3])
        out = run('random', image, seed, 1500, want)
        if any(want.iterdir()):
            subprocess.run(['mcopy', '-s', '-n', '-i', image, '::/*', got], check=True, capture_output=True, env=ENV)
        a, b = tree(want), tree(got)
        if a != b:
            sys.exit(f'files: seed {seed}: mtools reads the card differently: {sorted(set(a) ^ set(b))[:5]}')
        return out


with ThreadPoolExecutor(os.cpu_count()) as pool:
    for out in pool.map(random_run, range(1, 1+int(os.environ.get('FILES_SEEDS', '12')))):
        print(out, end='')
with tempfile.TemporaryDirectory() as tmp:
    image = Path(tmp)/'card'
    for per_cluster in (1, 2):
        make(image, per_cluster)
        out = run('cuts', image)
        print(f'  {sum(int(l.split()[-2]) for l in out.splitlines())} power cuts, {per_cluster} sectors a cluster')
        make(image, per_cluster)
        print(run('names', image), end='')
print('files OK')
