"""Publish only completed snapshots, including when concurrent readers are serving docs."""

import tempfile
from pathlib import Path


def publish(path, payload):
    if isinstance(payload, str):
        payload = payload.encode("utf-8")
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as stream:
        temporary = Path(stream.name)
        try:
            stream.write(payload)
            stream.close()
            temporary.chmod(0o644)
            temporary.replace(path)
        finally:
            temporary.unlink(missing_ok=True)
