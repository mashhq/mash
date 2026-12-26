"""Exercise the release archive and Debian packaging with synthetic binaries."""

import json
import os
import stat
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOTICE = ROOT / "crates/mash-server/src/insights/analysis/THIRD_PARTY_NOTICES.txt"


class ReleaseNotices(unittest.TestCase):
    def setUp(self) -> None:
        self.scratch = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.binaries = self.scratch / "binaries"
        self.binaries.mkdir()
        for name in ("mash", "mash-server", "mash-agent-connector"):
            (self.binaries / name).write_bytes(b"synthetic release binary\n")

    def archive(self, name: str) -> Path:
        destination = self.scratch / "dist" / name
        subprocess.run(
            [
                "bash",
                str(ROOT / "tools/package-binaries.sh"),
                str(self.binaries),
                str(destination),
            ],
            check=True,
            capture_output=True,
            timeout=30,
            umask=0o077,
        )
        return destination

    def test_release_archive_keeps_the_complete_current_notice(self) -> None:
        archive = self.archive("mash-test.tar.gz")
        with tarfile.open(archive) as packed:
            self.assertEqual(
                set(packed.getnames()),
                {
                    "mash",
                    "mash-server",
                    "THIRD_PARTY_NOTICES.txt",
                    "connectors/agent-readers",
                    "connectors/agent-readers/connectors.toml",
                    "connectors/agent-readers/mash-agent-connector",
                    "connectors/agent-readers/mash-agent-connector-py",
                },
            )
            notice = packed.extractfile("THIRD_PARTY_NOTICES.txt")
            self.assertIsNotNone(notice)
            assert notice is not None
            self.assertEqual(notice.read(), NOTICE.read_bytes())
            self.assertEqual(
                packed.getmember("connectors/agent-readers/mash-agent-connector").mode,
                0o755,
            )
            self.assertEqual(
                packed.getmember(
                    "connectors/agent-readers/mash-agent-connector-py"
                ).mode,
                0o755,
            )

    def test_debian_packages_retain_the_notice_from_the_release_archive(self) -> None:
        for target in ("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"):
            self.archive(f"mash-{target}.tar.gz")
        # Signing and index generation are deliberately outside this packaging
        # test. Real dpkg-deb still builds and extracts both architecture packages.
        tools = self.scratch / "tools"
        tools.mkdir()
        for name in ("apt-ftparchive", "gpg"):
            command = tools / name
            command.write_text("#!/bin/sh\nprintf '\\n'\n")
            command.chmod(0o755)
        environment = dict(os.environ)
        environment.pop("APT_SIGNING_KEY", None)
        environment["PATH"] = f"{tools}:{environment['PATH']}"
        completed = subprocess.run(
            [
                "bash",
                str(ROOT / "packaging/apt/build-repo.sh"),
                "1.2.3",
                str(self.scratch / "dist"),
                str(self.scratch / "repository"),
            ],
            env=environment,
            check=False,
            capture_output=True,
            timeout=30,
            umask=0o077,
        )
        self.assertEqual(
            completed.returncode,
            0,
            completed.stderr.decode("utf-8", errors="replace"),
        )
        for arch in ("amd64", "arm64"):
            destination = self.scratch / arch
            subprocess.run(
                [
                    "dpkg-deb",
                    "--extract",
                    str(self.scratch / "dist" / f"mash-cli_1.2.3_{arch}.deb"),
                    str(destination),
                ],
                check=True,
                capture_output=True,
                timeout=30,
            )
            readers = destination / "usr/lib/mash/connectors/agent-readers"
            self.assertEqual(
                (readers / "connectors.toml").read_bytes(),
                (ROOT / "packaging/connectors/agent-readers/connectors.toml").read_bytes(),
            )
            self.assertEqual(
                stat.S_IMODE((readers / "mash-agent-connector").stat().st_mode),
                0o755,
            )
            self.assertEqual(
                (
                    destination / "usr/share/doc/mash-cli/THIRD_PARTY_NOTICES.txt"
                ).read_bytes(),
                NOTICE.read_bytes(),
            )
            self.assertFalse((destination / "usr/bin/THIRD_PARTY_NOTICES.txt").exists())
            for directory in (
                "usr",
                "usr/bin",
                "usr/share",
                "usr/share/doc",
                "usr/share/doc/mash-cli",
            ):
                self.assertEqual(
                    stat.S_IMODE((destination / directory).stat().st_mode), 0o755
                )
            for binary in ("mash", "mash-server"):
                self.assertEqual(
                    stat.S_IMODE((destination / "usr/bin" / binary).stat().st_mode),
                    0o755,
                )
            for document in ("copyright", "THIRD_PARTY_NOTICES.txt"):
                self.assertEqual(
                    stat.S_IMODE(
                        (destination / "usr/share/doc/mash-cli" / document)
                        .stat()
                        .st_mode
                    ),
                    0o644,
                )

    def test_desktop_resource_uses_the_same_notice_source(self) -> None:
        # Tauri owns this foreign configuration; resolve its actual resource map.
        configuration = ROOT / "desktop/src-tauri/tauri.conf.json"
        resources = json.loads(configuration.read_text())["bundle"]["resources"]
        matches = [
            configuration.parent / source
            for source, destination in resources.items()
            if destination == "THIRD_PARTY_NOTICES.txt"
        ]
        self.assertEqual(len(matches), 1)
        self.assertEqual(matches[0].resolve(), NOTICE.resolve())


if __name__ == "__main__":
    unittest.main()
