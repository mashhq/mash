"""Which Mash executable the hooks run."""

from __future__ import annotations

import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import recall_common as common  # noqa: E402


def program(folder: Path, name: str) -> str:
    path = folder / name
    path.write_text("#!/bin/sh\n")
    path.chmod(0o755)
    return str(path)


@unittest.skipIf(os.name == "nt", "the programs are shell scripts")
class ResolveBinaryTest(unittest.TestCase):
    def setUp(self) -> None:
        self.folder = self.directory()
        self.home = self.directory()
        self.mash = program(self.folder, "mash")
        self.dev = program(self.folder, "mash-dev")

    def directory(self) -> Path:
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        return Path(directory.name)

    def resolve(self, environment: dict[str, str]) -> str | None:
        home = mock.patch.object(Path, "home", return_value=self.home)
        with mock.patch.dict(os.environ, environment, clear=True), home:
            return common.resolve_binary()

    def test_a_mash_dev_on_path_runs_only_when_mash_bin_names_it(self) -> None:
        path = {"PATH": str(self.folder)}
        self.assertEqual(self.resolve(path), self.mash)
        self.assertEqual(self.resolve({**path, "MASH_BIN": f" {self.dev} "}), self.dev)

    def test_a_mash_bin_that_cannot_run_finds_no_mash(self) -> None:
        absent = str(self.folder / "absent")
        self.assertIsNone(self.resolve({"PATH": str(self.folder), "MASH_BIN": absent}))

    def test_mash_in_the_users_local_bin_is_found_without_path(self) -> None:
        local = self.home / ".local" / "bin"
        local.mkdir(parents=True)
        program(local, "mash-dev")
        self.assertIsNone(self.resolve({"PATH": ""}))
        installed = program(local, "mash")
        self.assertEqual(self.resolve({"PATH": ""}), installed)


if __name__ == "__main__":
    unittest.main()
