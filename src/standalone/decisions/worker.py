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
if sys.argv[1:] != ["--prepare"]:
    os.environ["HF_HUB_OFFLINE"] = "1"

import torch
from kev.checkpoint import Checkpoint, LoadOptions
from kev.serve import Server, SystemOneRequest

ck = Checkpoint("jaredpalmer/kev-0.8b@v1.0")
tok, model = ck.load("mps", LoadOptions(backend="mlx", dtype=torch.bfloat16))
server = Server(ck, tok, model, "mps")
# Run Metal initialization before accepting any real selection.
probe = SystemOneRequest(state="An apple", questions={
    "q0": {"type": "noul", "instructions": "Is this a fruit?"}
})
server.answer(probe)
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
