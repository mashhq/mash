"""Old bundles are overwritten before upgrade; quiescence must still be explicit."""

import json
import os
import subprocess
import unittest

import test_compose
from test_compose import ROOT, TEST_ENV


STOP = "compose --file compose.yaml --file retire-insights.yaml --profile maintenance stop mash insights"
REMOVE = "compose --file compose.yaml --file retire-insights.yaml --profile maintenance rm --force insights"
OWNERSHIP = "compose --profile maintenance run --rm --no-deps insights-ownership"
UP = "compose up --detach --wait --wait-timeout 900 --remove-orphans postgres qdrant mash"


class RetiredWriter(unittest.TestCase):
    def test_real_compose_overlay_keeps_only_historical_stop_identity(self) -> None:
        result = subprocess.run(
            [
                "docker",
                "compose",
                "--file",
                str(ROOT / "compose.yaml"),
                "--file",
                str(ROOT / "retire-insights.yaml"),
                "--profile",
                "maintenance",
                "config",
                "--format",
                "json",
            ],
            env=os.environ | TEST_ENV,
            capture_output=True,
            text=True,
            timeout=30,
            check=True,
        )
        model = json.loads(result.stdout)
        self.assertEqual(model["name"], "mash")
        historical = model["services"]["insights"]
        self.assertEqual(historical["profiles"], ["maintenance"])
        self.assertEqual(historical["entrypoint"], ["false"])
        self.assertEqual(historical["network_mode"], "none")
        self.assertNotIn("volumes", historical)
        self.assertNotIn("build", historical)
        self.assertEqual(model["volumes"]["insights"]["name"], "mash_insights")

    def test_legacy_new_and_interrupted_upgrade_keep_private_data_and_stop_order(
        self,
    ) -> None:
        for present in (False, True):
            for fail in ("", STOP, REMOVE, OWNERSHIP):
                with self.subTest(present=present, fail=fail):
                    fixture = test_compose.ServiceBundle()
                    fixture.setUp()
                    try:
                        self.check_upgrade(fixture, present, fail)
                    finally:
                        fixture.doCleanups()

    def check_upgrade(
        self, fixture: test_compose.ServiceBundle, present: bool, fail: str
    ) -> None:
        bundle = fixture.unpack("1.2.3")
        # The old service entry is already gone, as after unpacking a new bundle.
        self.assertNotIn("\n  insights:\n", (bundle / "compose.yaml").read_text())
        state = fixture.root / "engine"
        state.mkdir()
        (state / "mash").touch()
        if present:
            (state / "insights").touch()
        private = state / "private-paid-result"
        private.write_bytes(b"private paid result and saved labels\x00unchanged")
        before = private.read_bytes()
        fixture.environment["ENGINE_STATE"] = str(state)
        fixture.environment["FAIL_COMMAND"] = fail
        script = fixture.root / "tools/docker"
        script.write_text(
            '#!/bin/sh\nset -eu\necho "$*" >> "$FAKE_DOCKER_LOG"\n'
            '[ "$*" != "${FAIL_COMMAND:-}" ] || exit 42\n'
            'case "$*" in\n'
            '  "compose version") echo "Docker Compose version v2.40.0" ;;\n'
            '  "info --format {{.Architecture}}") echo x86_64 ;;\n'
            '  "info --format {{.MemTotal}}") echo 17179869184 ;;\n'
            "  info) ;;\n"
            f'  "{STOP}") rm -f "$ENGINE_STATE/mash" "$ENGINE_STATE/insights" ;;\n'
            f'  "{REMOVE}") [ ! -e "$ENGINE_STATE/insights" ] ;;\n'
            f'  "{OWNERSHIP}") [ ! -e "$ENGINE_STATE/mash" ] && [ ! -e "$ENGINE_STATE/insights" ]; touch "$ENGINE_STATE/owned" ;;\n'
            f'  "{UP}") [ -e "$ENGINE_STATE/owned" ]; touch "$ENGINE_STATE/mash" ;;\n'
            '  *) echo "unexpected docker operation" >&2; exit 64 ;;\n'
            "esac\n"
        )
        result = fixture.install(bundle)
        calls = fixture.log.read_text().splitlines()
        if fail:
            self.assertEqual(result.returncode, 42, result.stderr)
            self.assertNotIn(UP, calls)
            self.assertFalse((state / "owned").exists())
            fixture.environment["FAIL_COMMAND"] = ""
            fixture.log.write_text("")
            # Retry uses the same already-replaced bundle, without old config.
            result = fixture.install(bundle)
            calls = fixture.log.read_text().splitlines()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertLess(calls.index(STOP), calls.index(REMOVE))
        self.assertLess(calls.index(REMOVE), calls.index(OWNERSHIP))
        self.assertLess(calls.index(OWNERSHIP), calls.index(UP))
        self.assertEqual(private.read_bytes(), before)
        self.assertFalse(any("--volumes" in call for call in calls))
        self.assertFalse(
            any("retire-insights.yaml" in call and " up " in call for call in calls)
        )


if __name__ == "__main__":
    unittest.main()
