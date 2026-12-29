#!/bin/sh
# Install the optional Apple Silicon decision model outside Obim's workspaces.
set -eu
cd "$(dirname "$0")/.."
if [ "$(uname -s)-$(uname -m)" != Darwin-arm64 ]; then
    echo "Local MLX setup requires an Apple Silicon Mac." >&2
    exit 1
fi
command -v uv >/dev/null || { echo "Install uv first (https://docs.astral.sh/uv/)." >&2; exit 1; }
umask 077
root="$HOME/Library/Application Support/Obim/Kev"
source="$root/source"
ref=6b719c3c3f367295f6ef336f4f751cf5ff970abc
mkdir -p "$root"
if [ ! -d "$source" ]; then
    git clone --depth=1 --branch kev-1.0 https://github.com/jaredpalmer/kev.git "$source"
fi
if [ "$(git -C "$source" rev-parse HEAD)" != "$ref" ] || [ -n "$(git -C "$source" status --porcelain)" ]; then
    echo "Expected a clean Kev 1.0 checkout in $source. Left it unchanged." >&2
    exit 1
fi
(cd "$source" && uv sync --frozen --extra serve --no-dev)
export HF_HUB_DOWNLOAD_TIMEOUT=120
python="$source/.venv/bin/python"
worker=src/standalone/decisions/worker.py
"$python" -I "$worker" --prepare </dev/null
# Test the actual offline configuration before offering it to the app.
"$python" -I "$worker" </dev/null
printf '%s\n' 'kev-0.8b@v1.0' > "$root/installed"
echo 'Kev is ready. Open Obim and choose Settings → Suggestions → Use local Kev.'
