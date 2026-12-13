"""Measure SDK write cost for three additions to a 10,000-message chat.

Uses synthetic dialogue in a temporary directory, never agent history.
Run with the repository's resource-limited test launcher on Xenia.
"""

import json
import tempfile
from pathlib import Path
from time import perf_counter

from mash import exporter


def main() -> None:
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        results = []
        for mode in ("snapshot", "append"):
            inbox = exporter.Inbox(mode, root=root)
            metadata = exporter.Chat(id="measured", title="Synthetic history")
            if mode == "append":
                with inbox.append(metadata.id, metadata):
                    pass
            chat = exporter.Chat(id=metadata.id, title=metadata.title)
            for number in range(10_000):
                chat.add(exporter.Message(id=str(number), role="user", text="x" * 100))
            path = inbox.write(chat, complete=True)
            before = path.stat().st_size
            additions = [
                exporter.Message(id=str(10_000 + i), role="user", text="next")
                for i in range(3)
            ]
            start = perf_counter()
            if mode == "append":
                with inbox.append(metadata.id, metadata) as log:
                    for message in additions:
                        log.add(message)
            else:
                for message in additions:
                    chat.add(message)
                inbox.write(chat, complete=True)
            elapsed = perf_counter() - start
            after = path.stat().st_size
            results.append(
                {
                    "mode": mode,
                    "messages_before": 10_000,
                    "added": 3,
                    "seconds": round(elapsed, 6),
                    "bytes_written": after - before if mode == "append" else after,
                }
            )
        print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
