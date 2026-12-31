"""Private, one-request-at-a-time bridge to the pinned Kev 1.0 System One API."""
import json
import os
import sys

# Keep stdout exclusively for replies, including during third-party imports.
out = sys.stdout
sys.stdout = sys.stderr
os.environ["KEV_PREFIX_CACHE"] = "0"
os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"
os.environ["HF_HUB_DISABLE_IMPLICIT_TOKEN"] = "1"
# Only the old developer script uses --prepare. The in-app installer always
# launches the private interpreter in offline mode.
if os.environ.get("OBIM_KEV_RUNTIME") or sys.argv[1:] != ["--prepare"]:
    os.environ["HF_HUB_OFFLINE"] = "1"

# The private install has no project build step and never consults a
# shared model cache. The older script-managed layout still works as-is.
root = os.environ.get("OBIM_KEV_RUNTIME")
if root:
    sys.path.insert(0, os.path.join(root, "source"))

import torch
from kev.checkpoint import Checkpoint, LoadOptions
from kev.serve import Server, SystemOneRequest

if root:
    import kev.checkpoint as checkpoint

    ck = Checkpoint(os.path.join(root, "adapter"))
    # The pinned MLX loader calls resolve_run("base@revision") after
    # loading the tokenizer. Map that single request to our verified files.
    base = os.path.join(root, "base")
    ck.meta.base = base
    ck.meta.base_revision = None

    def local_base(request):
        if request != base + "@":
            raise ValueError("Unexpected Kev model request")
        return base

    checkpoint.resolve_run = local_base
else:
    ck = Checkpoint("jaredpalmer/kev-0.8b@v1.0")
tok, model = ck.load("mps", LoadOptions(backend="mlx", dtype=torch.bfloat16))
server = Server(ck, tok, model, "mps")
# Run Metal initialization before accepting any real selection.
probe = SystemOneRequest(state="An apple", questions={
    "q0": {"type": "noul", "instructions": "Is this a fruit?"}
})
result = server.answer(probe)
if result.get("truncated") or not 0.5 < result["answers"]["q0"]["noul"] <= 1:
    raise RuntimeError("Kev failed the offline startup check")
print("ready", file=out, flush=True)


def answer(line):
    try:
        req = SystemOneRequest.model_validate_json(line)
        return json.dumps(server.answer(req), allow_nan=False)
    except Exception:
        return "{}"


# EOF on this private channel (including editor exit) releases the model.
while line := sys.stdin.buffer.readline():
    print(answer(line), file=out, flush=True)
    del line
server.close()
