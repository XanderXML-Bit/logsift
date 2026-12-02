"""Create the synthetic queue incident in a new logs directory."""

import gzip
from pathlib import Path

logs = Path("logs")
logs.mkdir()

(logs / "dispatch.log").write_bytes(
    b'{"time":"2026-02-03T10:04:45Z","level":50,"component":"queue",'
    b'"msg":"delivery expired"}\n'
    b'{"time":"2026-02-03T10:05:00Z","level":40,"component":"queue",'
    b'"msg":"delivery retried"}\n'
    b' {"time":"2026-02-03T10:04:30Z","level":40,"component":"queue",'
    b'"msg":"queue stalled"}'
)
(logs / "dispatch.log.1.gz").write_bytes(
    gzip.compress(
        b'{"time":"2026-02-03T10:03:59Z","level":40,"component":"queue",'
        b'"msg":"queue slow"}\n'
        b'{"time":"2026-02-03T10:04:00Z","level":40,"component":"queue",'
        b'"msg":"queue stalled"}\n'
        b'{"time":"2026-02-03T10:04:12Z","level":30,"component":"queue",'
        b'"msg":"batch accepted"}\n'
        b'{"time":"2026-02-03T10:04:20Z","level":40,"component":"relay",'
        b'"msg":"relay busy"}\n',
        mtime=0,
    )
)
Path("unreadable.gz").write_bytes(b"\x1f\x8b")
