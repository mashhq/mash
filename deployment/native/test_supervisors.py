"""A collected transient unit must be refused while the old service still runs."""

import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from native import test_rollout
from native.operations import Failure
from native.supervisors import definition


class DefinitionsTests(unittest.TestCase):
    def test_persistent_definition_requires_a_loaded_regular_saved_file(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            saved = root / "watch.service"
            saved.write_text("[Service]\nExecStart=/synthetic/mash\n")
            output = f"LoadState=loaded\nTransient=no\nFragmentPath={saved}\n".encode()
            self.assertEqual(definition(output), saved)
            alias = root / "alias.service"
            alias.symlink_to(saved)
            self.assertEqual(
                definition(output.replace(str(saved).encode(), str(alias).encode())),
                saved,
            )
            for refused in [
                output.replace(b"Transient=no", b"Transient=yes"),
                output.replace(b"LoadState=loaded", b"LoadState=not-found"),
                output.replace(
                    str(saved).encode(), str(root / "missing.service").encode()
                ),
                output.replace(str(saved).encode(), str(root).encode()),
                output.replace(str(saved).encode(), b"relative.service"),
                output + b"Transient=no\n",
                b"\xff",
                b"",
                b"LoadState=loaded\n",
            ]:
                with self.subTest(output=refused), self.assertRaises(Failure):
                    definition(refused)

    def test_runtime_definition_is_refused_even_when_linked_from_home(self):
        with tempfile.TemporaryDirectory() as temporary:
            alias = Path(temporary) / "watch.service"
            alias.symlink_to("/run/user/1000/systemd/transient/watch.service")
            output = f"LoadState=loaded\nTransient=no\nFragmentPath={alias}\n".encode()
            with (
                patch.object(
                    Path,
                    "resolve",
                    return_value=Path("/run/user/1000/systemd/transient/watch.service"),
                ),
                patch.object(Path, "is_file", return_value=True),
                self.assertRaises(Failure),
            ):
                definition(output)


class PersistenceRolloutTests(unittest.TestCase):
    def setUp(self):
        self.scenario = test_rollout.RolloutTests()
        self.scenario.setUp()
        self.addCleanup(self.scenario.doCleanups)

    def test_transient_dashboard_refuses_before_stopping_any_supervisor(self):
        scenario = self.scenario
        original = scenario.io.command
        checked = []

        def transient(step, arguments, timeout=600, *, check=True):
            if step == "supervisor-persistence":
                checked.append(arguments[3])
                if arguments[3] == scenario.config.dashboards[-1]:
                    return subprocess.CompletedProcess(
                        arguments,
                        0,
                        b"LoadState=loaded\nTransient=yes\nFragmentPath=/run/user/1000/systemd/transient/eval.service\n",
                        b"",
                    )
            return original(step, arguments, timeout, check=check)

        with (
            patch.object(scenario.io, "command", side_effect=transient),
            self.assertRaisesRegex(Failure, "persistent unit file"),
        ):
            scenario.run_rollout(False)
        self.assertEqual(
            checked, [scenario.config.watcher, *scenario.config.dashboards]
        )
        for forbidden in (
            "unit-state",
            "unit-stop",
            "checkpoint",
            "old-stop",
            "backup",
            "stage",
            "candidate-start",
        ):
            self.assertNotIn(forbidden, scenario.io.calls)
        self.assertEqual(
            scenario.config.launch.resolve(), scenario.root / "previous/mash"
        )
