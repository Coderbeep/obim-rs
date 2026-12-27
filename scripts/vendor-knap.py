"""Reproduce the offline renderer from two unmodified npm release archives.

    python3 scripts/vendor-knap.py knap-0.6.0.tgz dayjs-1.11.23.tgz

No install hooks or other package code run while vendoring.
"""
import base64
import gzip
import hashlib
from pathlib import Path
import re
import sys
import tarfile

root = Path(__file__).resolve().parents[1]


def release(path, digest):
    if hashlib.sha512(Path(path).read_bytes()).digest() != base64.b64decode(digest):
        raise SystemExit(f"Unexpected npm integrity for {path}")
    return tarfile.open(path, 'r:gz')


def source(package, name):
    return package.extractfile('package/' + name).read().decode()


knap = release(sys.argv[1], 'FpuNFQ67rrgbZu3prheLA05/ND0gdHchRBC43Abn5CmROwn8XdYdar5+fRcylN/jrDnSNKj3aFdg92qvQJbYZA==')
dayjs = release(sys.argv[2], 'QDTCU0M0MxR3hQfnlDJfwekQiaanm1ubOD231u73WBckQ/fsamwRLiE2GBz6D3a/xF1NgfiDLJjXBa1hYOYTtQ==')
for name, package in [('knap', knap), ('dayjs', dayjs)]:
    (root / f'licenses/{name}-MIT.txt').write_text(source(package, 'LICENSE'))

# Wrap the release's CommonJS entry and only the Day.js plugins it imports.
# No runtime loader, filesystem or module resolution is exposed to Knap.
entry = source(knap, 'dist/index.cjs')
bundle = 'const knap = (() => { const modules = Object.create(null);\n'
for name in sorted(set(re.findall(r'require\("([^"]+)"\)', entry))):
    if name != 'dayjs' and not name.startswith('dayjs/plugin/'):
        raise SystemExit(f"Unexpected dependency {name}")
    file = 'dayjs.min.js' if name == 'dayjs' else name.removeprefix('dayjs/')
    bundle += f'{{ const module = {{exports: {{}}}}, exports = module.exports;\n{source(dayjs, file)}\n'
    bundle += f'modules["{name}"] = module.exports; }}\n'
bundle += 'const module = {exports: {}}, exports = module.exports, require = id => modules[id];\n'
bundle += entry + '\nreturn module.exports; })();\n'
(root / 'src/standalone/knap/knap.js.gz').write_bytes(gzip.compress(bundle.encode(), mtime=0))
