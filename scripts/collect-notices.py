import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tomllib


root = Path(__file__).resolve().parents[1]
out = root / 'target' / 'notices'


def run(*args):
    return subprocess.check_output(args, cwd=root, encoding='utf-8').strip()


def copy(path, group):
    dest = out / group / path.name
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(path, dest)


if run('rustc', '--print', 'host-tuple') != 'x86_64-pc-windows-gnu':
    raise SystemExit('Expected x86_64-pc-windows-gnu')
if out.exists():
    raise SystemExit('Move target/notices before regenerating')
metadata = json.loads(run('cargo', 'metadata', '--locked', '--offline', '--all-features',
                          '--format-version', '1'))
locked = tomllib.loads((root / 'Cargo.lock').read_text(encoding='utf-8'))
checksums = {(p['name'], p['version']): p['checksum'] for p in locked['package'] if 'source' in p}
for package in metadata['packages']:
    if not package['source']:
        continue
    src = Path(package['manifest_path']).parent
    archive = src.parents[2] / 'cache' / src.parent.name / (src.name + '.crate')
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    if digest != checksums.pop((package['name'], package['version'])):
        raise SystemExit(f'Checksum mismatch for {src.name}')
    with tarfile.open(archive) as crate:
        notices = [m for m in crate if m.isfile() and Path(m.name).name.lower().startswith(
            ('license', 'licence', 'notice', 'copying', 'copyright'))]
        if not notices:
            raise SystemExit(f'Missing license for {src.name}')
        for member in notices:
            if Path(member.name).parent != Path(src.name):
                raise SystemExit(f'Review nested notice in {src.name}')
            path = src / Path(member.name).name
            if path.read_bytes() != crate.extractfile(member).read():
                raise SystemExit(f'Notice mismatch in {src.name}')
            copy(path, src.name)
if checksums:
    raise SystemExit(f'Unresolved packages: {list(checksums)}')

rust = Path(run('rustc', '--print', 'sysroot')) / 'share/doc/rust'
version = 'rust-' + run('rustc', '-V').split()[1]
copy(rust / 'COPYRIGHT-library.html', version)
if not (rust / 'licenses/MIT.txt').is_file():
    raise SystemExit('Missing Rust license directory')
for path in (rust / 'licenses').glob('*.txt'):
    copy(path, version + '/licenses')
mingw = Path(shutil.which('gcc')).parents[1] / 'share/licenses'
for name in ('crt/COPYING.MinGW-w64-runtime.txt', 'libgcc/COPYING3',
             'libgcc/COPYING.RUNTIME', 'winpthreads/COPYING'):
    copy(mingw / name, 'mingw/' + name.split('/')[0])
copy(root / 'LICENSE', '.')
