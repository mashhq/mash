"""The report handoff runs before either private-data writer starts."""

import json
import os
import subprocess
import unittest

import test_compose
from test_compose import ROOT, TEST_ENV


class ReportOwnership(unittest.TestCase):
    def test_maintenance_has_only_the_owned_volume_and_explicit_limits(self) -> None:
        result = subprocess.run(
            [
                "docker",
                "compose",
                "--file",
                str(ROOT / "compose.yaml"),
                "--profile",
                "maintenance",
                "config",
                "--format",
                "json",
            ],
            env=os.environ | TEST_ENV,
            capture_output=True,
            text=True,
            check=True,
        )
        model = json.loads(result.stdout)
        service = model["services"]["insights-ownership"]
        self.assertEqual(service["image"], TEST_ENV["MASH_SERVER_IMAGE"])
        self.assertEqual(service["user"], "0:0")
        self.assertEqual(service["network_mode"], "none")
        self.assertTrue(service["read_only"])
        self.assertFalse(service.get("privileged"))
        self.assertFalse(service.get("environment"))
        self.assertEqual(service["cap_drop"], ["ALL"])
        self.assertEqual(set(service["cap_add"]), {"CHOWN", "DAC_OVERRIDE"})
        self.assertEqual(
            service["volumes"],
            [
                {
                    "type": "volume",
                    "source": "insights",
                    "target": "/var/lib/mash-insights",
                    "volume": {},
                }
            ],
        )
        self.assertEqual(service["ulimits"]["nofile"], {"soft": 32768, "hard": 32768})
        self.assertEqual(int(service["mem_limit"]), 128 * 1024**2)
        self.assertEqual(float(service["cpus"]), 1)
        self.assertEqual(service["pids_limit"], 32)
        self.assertIn("130s", service["entrypoint"])
        self.assertEqual(service["entrypoint"][-1], "__insights-volume-ownership")
        self.assertFalse(model["services"]["mash"].get("cap_add"))

    def test_installer_stops_both_writers_and_refuses_failed_handoff(self) -> None:
        fixture = test_compose.ServiceBundle()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        bundle = fixture.unpack("1.2.3")
        result = fixture.install(bundle)
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = fixture.log.read_text().splitlines()
        stop = calls.index(
            "compose --file compose.yaml --file retire-insights.yaml --profile maintenance stop mash insights"
        )
        removal = calls.index(
            "compose --file compose.yaml --file retire-insights.yaml --profile maintenance rm --force insights"
        )
        handoff = calls.index(
            "compose --profile maintenance run --rm --no-deps insights-ownership"
        )
        up = calls.index(
            "compose up --detach --wait --wait-timeout 900 --remove-orphans postgres qdrant mash"
        )
        self.assertLess(stop, handoff)
        self.assertLess(stop, removal)
        self.assertLess(removal, handoff)
        self.assertLess(handoff, up)
        before = fixture.settings(bundle)
        fake = fixture.root / "tools/docker"
        fake.write_text(
            fake.read_text().replace(
                'case "$*" in', 'case "$*" in\n *insights-ownership*) exit 42 ;;'
            )
        )
        fixture.log.write_text("")
        failed = fixture.install(bundle)
        self.assertEqual(failed.returncode, 42)
        self.assertNotIn("compose up ", fixture.log.read_text())
        for key in ("MASH_NODE_TOKEN", "MASH_POSTGRES_PASSWORD", "MASH_QDRANT_KEY"):
            self.assertEqual(before[key], fixture.settings(bundle)[key])


if __name__ == "__main__":
    unittest.main()
