"""An expired systemctl observation must leave an admitted watcher pass alive."""

import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

from native.operations import Failure, Operations


class WatcherStopTests(unittest.TestCase):
    def test_expired_stop_observation_never_kills_the_draining_watcher(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            watcher = root / "legacy-watch.py"
            watcher.write_text("""import pathlib,signal,sys,time
root = pathlib.Path(sys.argv[1])
requested = False
def stop(signum, frame):
    global requested
    requested = True
    (root / 'requested').touch()
signal.signal(signal.SIGINT, stop)
(root / 'ready').touch()
deadline = time.monotonic() + 10
while not (requested and (root / 'release').exists()):
    if time.monotonic() > deadline:
        raise SystemExit(9)
    time.sleep(0.01)
(root / 'completed').touch()
""")
            process = subprocess.Popen([sys.executable, str(watcher), str(root)])
            try:
                deadline = time.monotonic() + 3
                while not (root / "ready").exists():
                    self.assertIsNone(process.poll())
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(0.01)
                client = root / "systemctl.py"
                client.write_text("""import os,pathlib,signal,sys,time
root = pathlib.Path(sys.argv[2])
os.kill(int(sys.argv[1]), signal.SIGINT)
while not (root / 'completed').exists():
    time.sleep(0.01)
""")
                operations = Operations(root / "job")
                with self.assertRaisesRegex(Failure, "timed out"):
                    operations.command(
                        "unit-stop",
                        [sys.executable, str(client), str(process.pid), str(root)],
                        timeout=1.0,
                    )
                self.assertTrue((root / "requested").exists())
                self.assertIsNone(process.poll(), "only the systemctl client times out")
                self.assertFalse((root / "completed").exists())
                (root / "release").touch()
                self.assertEqual(process.wait(timeout=3), 0)
                self.assertTrue((root / "completed").exists())
            finally:
                if process.poll() is None:
                    process.kill()
                process.wait()
