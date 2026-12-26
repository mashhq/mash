"""Controller ordering and uncertain outcomes with synthetic programs only."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from native.config import Config
from native.operations import (
    CommandFailed,
    Failure,
    Operations,
    StartFailed,
    point,
    stage,
)
from native.rollout import Rollout


class StandIn(Operations):
    def __init__(self, job: Path):
        super().__init__(job)
        self.calls: list[str] = []
        self.phase = "pending"
        self.fail: str | None = None
        self.rejected: str | None = None
        self.lost_activation = False
        self.pending = [57]
        self.definition = job.parent / "supervisor.service"
        self.definition.write_text("[Service]\nExecStart=/synthetic/mash\n")

    def command(self, step, arguments, timeout=600, *, check=True):
        self.calls.append(step)
        if self.rejected == step:
            raise CommandFailed("injected command error")
        if self.fail == step:
            raise Failure("injected failure")
        if step == "watcher-stop-policy":
            return subprocess.CompletedProcess(
                arguments,
                0,
                b"KillSignal=2\nKillMode=mixed\nTimeoutStopUSec=infinity\nSendSIGKILL=no\n",
                b"",
            )
        if step == "supervisor-persistence":
            return subprocess.CompletedProcess(
                arguments,
                0,
                f"LoadState=loaded\nTransient=no\nFragmentPath={self.definition}\n".encode(),
                b"",
            )
        return subprocess.CompletedProcess(
            arguments, 0, b"active\n" if step == "unit-state" else b"", b""
        )

    def report(self, step, arguments, timeout=600):
        self.calls.append(step)
        if self.rejected == step:
            raise CommandFailed("injected command error")
        if self.fail == step:
            raise Failure("injected failure")
        if step.endswith("identity"):
            return {"build": ("b" if step == "candidate-identity" else "a") * 40}
        if step == "preflight":
            return {"pending_migrations": self.pending}
        if step == "quiesced-readiness":
            return {"ready": True}
        if step == "activate":
            self.phase = "active"
            if self.lost_activation:
                raise Failure("lost reply after durable activation")
        if step in ("activate", "inspect"):
            return {
                "phase": self.phase,
                "revision": arguments[-2],
                "operation": arguments[-1],
            }
        return {}

    def start(self, program):
        self.calls.append("candidate-start")
        if self.fail == "candidate-start":
            raise StartFailed("injected spawn failure")
        process = subprocess.Popen(["true"])
        process.wait()
        return process


class RolloutTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        service = self.root / ".mash/service"
        service.mkdir(parents=True)
        release = self.root / "previous"
        candidate = self.root / "candidate"
        for folder in (release, candidate):
            folder.mkdir()
            for name in ("mash", "mash-server"):
                program = folder / name
                program.write_text(f"#!/bin/sh\n# {folder.name}/{name}\nexit 0\n")
                program.chmod(0o755)
        launch = self.root / "mash"
        launch.symlink_to(release / "mash")
        self.config = Config(
            service,
            launch,
            self.root / "releases",
            candidate / "mash",
            candidate / "mash-server",
            "b" * 40,
            "watch.service",
            ("dash.service",),
        )
        self.io = StandIn(self.root / "job")
        self.rollout = Rollout(self.config, self.io)

    def run_rollout(self, healthy):
        with (
            patch.object(Path, "home", return_value=self.root),
            patch.object(Rollout, "healthy", return_value=healthy),
        ):
            self.rollout.run()

    def test_promoted_candidate_is_not_restored_after_lost_reply(self):
        self.io.lost_activation = True
        self.run_rollout(True)
        self.assertNotIn("restore", self.io.calls)
        self.assertLess(
            self.io.calls.index("rehearse"), self.io.calls.index("unit-stop")
        )
        self.assertLess(
            self.io.calls.index("checkpoint"), self.io.calls.index("old-stop")
        )
        self.assertLess(
            self.io.calls.index("backup"), self.io.calls.index("candidate-start")
        )
        self.assertEqual(
            self.config.launch.resolve(),
            self.config.releases / self.config.revision / "mash",
        )

    def test_unhealthy_candidate_restores_before_restarting_previous(self):
        with self.assertRaisesRegex(Failure, "previous service was restored"):
            self.run_rollout(False)
        self.assertNotIn("activate", self.io.calls)
        for first, second in (
            ("candidate-stop", "restore"),
            ("restore", "finalize"),
            ("finalize", "previous-start"),
            ("previous-start", "unit-start"),
        ):
            self.assertLess(self.io.calls.index(first), self.io.calls.index(second))
        self.assertEqual(self.config.launch.resolve(), self.root / "previous/mash")
        self.assertEqual(
            json.loads((self.io.job / "state.json").read_bytes())["state"],
            "rolled_back",
        )

    def test_unknown_activation_state_never_restores(self):
        self.io.fail = "inspect"
        with self.assertRaises(Failure):
            self.run_rollout(True)
        self.assertNotIn("restore", self.io.calls)
        self.assertNotIn("previous-start", self.io.calls)

    def test_unexpected_active_candidate_requires_forward_recovery(self):
        self.io.phase = "active"
        with self.assertRaisesRegex(Failure, "forward recovery"):
            self.run_rollout(False)
        self.assertNotIn("restore", self.io.calls)
        self.assertNotIn("unit-start", self.io.calls)

    def test_failed_restore_does_not_switch_back_or_restart(self):
        self.io.fail = "restore"
        with self.assertRaises(Failure):
            self.run_rollout(False)
        self.assertNotIn("finalize", self.io.calls)
        self.assertNotIn("unit-start", self.io.calls)
        self.assertEqual(
            self.config.launch.resolve(),
            self.config.releases / self.config.revision / "mash",
        )

    def test_failed_preflight_leaves_running_service_and_pointer_alone(self):
        self.io.fail = "preflight"
        with self.assertRaises(Failure):
            self.run_rollout(False)
        self.assertNotIn("unit-stop", self.io.calls)
        self.assertEqual(self.config.launch.resolve(), self.root / "previous/mash")

    def test_known_checkpoint_failure_resumes_units_without_restarting_service(self):
        self.io.rejected = "checkpoint"
        with self.assertRaisesRegex(Failure, "supervisors were kept"):
            self.run_rollout(False)
        self.assertIn("unit-start", self.io.calls)
        self.assertNotIn("old-stop", self.io.calls)
        self.assertNotIn("recovery-start", self.io.calls)

    def test_quiesced_readiness_precedes_checkpoint_and_cold_stop(self):
        self.run_rollout(True)
        for first, second in (
            ("unit-stop", "quiesced-readiness"),
            ("quiesced-readiness", "checkpoint"),
        ):
            self.assertLess(self.io.calls.index(first), self.io.calls.index(second))

    def test_known_stale_quiesced_service_resumes_supervisors_before_cold_stop(self):
        self.io.rejected = "quiesced-readiness"
        with self.assertRaisesRegex(Failure, "quiesced readiness failed"):
            self.run_rollout(False)
        self.assertIn("unit-start", self.io.calls)
        for step in ("checkpoint", "old-stop", "backup", "stage", "restore"):
            self.assertNotIn(step, self.io.calls)
        self.assertEqual(self.config.launch.resolve(), self.root / "previous/mash")

    def test_unknown_quiesced_readiness_never_stops_service_or_resumes_units(self):
        self.io.fail = "quiesced-readiness"
        with self.assertRaises(Failure):
            self.run_rollout(False)
        self.assertNotIn("old-stop", self.io.calls)
        self.assertNotIn("unit-start", self.io.calls)

    def test_unknown_watcher_drain_keeps_old_service_and_pointer(self):
        self.io.fail = "unit-stop"
        with self.assertRaises(Failure):
            self.run_rollout(False)
        for forbidden in ("checkpoint", "old-stop", "backup", "stage", "unit-start"):
            self.assertNotIn(forbidden, self.io.calls)
        self.assertEqual(self.config.launch.resolve(), self.root / "previous/mash")

    def test_unsafe_watcher_policy_refuses_before_stopping_anything(self):
        original = self.io.command

        def unsafe(step, arguments, timeout=600, *, check=True):
            if step == "watcher-stop-policy":
                return subprocess.CompletedProcess(
                    arguments, 0, b"KillSignal=15\n", b""
                )
            return original(step, arguments, timeout, check=check)

        with (
            patch.object(self.io, "command", side_effect=unsafe),
            self.assertRaisesRegex(Failure, "not graceful"),
        ):
            self.run_rollout(False)
        for forbidden in ("unit-stop", "checkpoint", "old-stop", "backup"):
            self.assertNotIn(forbidden, self.io.calls)

    def test_inactive_watcher_is_not_stopped_or_started(self):
        original = self.io.command
        commands = []

        def inactive(step, arguments, timeout=600, *, check=True):
            commands.append((step, arguments))
            if step == "unit-state" and arguments[-1] == self.config.watcher:
                return subprocess.CompletedProcess(arguments, 3, b"inactive\n", b"")
            return original(step, arguments, timeout, check=check)

        with patch.object(self.io, "command", side_effect=inactive):
            self.run_rollout(True)
        for step in ("unit-stop", "unit-start"):
            self.assertEqual(
                [arguments[-1] for action, arguments in commands if action == step],
                list(self.config.dashboards),
            )

    def test_missing_supervisor_after_policy_read_refuses_before_stopping_anything(
        self,
    ):
        original = self.io.command

        def missing(step, arguments, timeout=600, *, check=True):
            if step == "unit-state":
                return subprocess.CompletedProcess(arguments, 4, b"unknown\n", b"")
            return original(step, arguments, timeout, check=check)

        with (
            patch.object(self.io, "command", side_effect=missing),
            self.assertRaisesRegex(Failure, "supervisor state"),
        ):
            self.run_rollout(False)
        for forbidden in ("unit-stop", "checkpoint", "old-stop", "backup"):
            self.assertNotIn(forbidden, self.io.calls)

    def test_deactivating_watcher_from_an_earlier_stop_is_not_treated_as_inactive(self):
        original = self.io.command

        def deactivating(step, arguments, timeout=600, *, check=True):
            if step == "unit-state" and arguments[-1] == self.config.watcher:
                return subprocess.CompletedProcess(arguments, 3, b"deactivating\n", b"")
            return original(step, arguments, timeout, check=check)

        with (
            patch.object(self.io, "command", side_effect=deactivating),
            self.assertRaisesRegex(Failure, "not stably"),
        ):
            self.run_rollout(False)
        for forbidden in ("unit-stop", "checkpoint", "old-stop", "backup", "stage"):
            self.assertNotIn(forbidden, self.io.calls)
        self.assertEqual(self.config.launch.resolve(), self.root / "previous/mash")

    def test_only_exact_active_and_inactive_states_are_accepted(self):
        original = self.io.command
        for code, output in (
            (3, b"failed\n"),
            (0, b"reloading\n"),
            (3, b"activating\n"),
            (3, b""),
            (0, b"active\ninactive\n"),
        ):

            def state(
                step, arguments, timeout=600, *, check=True, code=code, output=output
            ):
                if step == "unit-state":
                    return subprocess.CompletedProcess(arguments, code, output, b"")
                return original(step, arguments, timeout, check=check)

            with (
                self.subTest(output=output),
                patch.object(self.io, "command", side_effect=state),
                self.assertRaises(Failure),
            ):
                self.rollout.units()

    def test_known_backup_failure_restarts_unchanged_previous_service(self):
        self.io.rejected = "backup"
        with self.assertRaisesRegex(Failure, "supervisors were restarted"):
            self.run_rollout(False)
        self.assertLess(
            self.io.calls.index("old-stop"), self.io.calls.index("recovery-start")
        )
        self.assertLess(
            self.io.calls.index("recovery-start"), self.io.calls.index("unit-start")
        )
        self.assertNotIn("stage", self.io.calls)
        self.assertNotIn("restore", self.io.calls)
        self.assertEqual(self.config.launch.resolve(), self.root / "previous/mash")

    def test_unknown_backup_failure_does_not_restart_anything(self):
        self.io.fail = "backup"
        with self.assertRaises(Failure):
            self.run_rollout(False)
        self.assertNotIn("recovery-start", self.io.calls)
        self.assertNotIn("unit-start", self.io.calls)

    def test_failed_old_stop_requires_inspection_even_with_a_known_exit(self):
        self.io.rejected = "old-stop"
        with self.assertRaises(Failure):
            self.run_rollout(False)
        self.assertNotIn("recovery-start", self.io.calls)
        self.assertNotIn("unit-start", self.io.calls)

    def test_expired_health_deadline_performs_no_more_probes(self):
        with patch("native.rollout.time.monotonic", return_value=60):
            self.assertFalse(self.rollout.healthy(60))
        self.assertNotIn("probe", self.io.calls)

    def run_cold_candidate(self, ready_after: float, *, admitted: bool) -> float:
        now = 0.0
        original = self.io.command

        def sleep(seconds: float) -> None:
            nonlocal now
            now += seconds

        def command(step, arguments, timeout=600, *, check=True):
            result = original(step, arguments, timeout, check=check)
            if step == "probe":
                result.returncode = int(now < ready_after)
                result.stdout = json.dumps(
                    {
                        "phase": "pending",
                        "revision": arguments[-2],
                        "operation": arguments[-1],
                    }
                ).encode()
            return result

        with (
            patch.object(Path, "home", return_value=self.root),
            patch("native.rollout.time.monotonic", side_effect=lambda: now),
            patch("native.rollout.time.sleep", side_effect=sleep),
            patch.object(self.io, "command", side_effect=command),
        ):
            if admitted:
                self.rollout.run()
            else:
                with self.assertRaisesRegex(Failure, "previous service was restored"):
                    self.rollout.run()
        return now

    def test_candidate_can_finish_recovery_after_one_minute(self):
        self.assertEqual(self.run_cold_candidate(90, admitted=True), 90)
        self.assertEqual(self.io.phase, "active")
        self.assertNotIn("restore", self.io.calls)

    def test_cold_candidate_has_no_probe_beyond_the_ten_minute_cap(self):
        # Six seconds at the end must be reserved for an individual probe.
        self.assertEqual(self.run_cold_candidate(600, admitted=False), 594)
        self.assertNotIn("activate", self.io.calls)
        self.assertIn("restore", self.io.calls)

    def test_artifact_mismatch_and_non_symlink_pointer_are_refused(self):
        path = stage(
            self.config.artifact_mash,
            self.config.artifact_server,
            self.config.releases,
            self.config.revision,
        )
        path.write_text("changed")
        with self.assertRaises(Failure):
            stage(
                self.config.artifact_mash,
                self.config.artifact_server,
                self.config.releases,
                self.config.revision,
            )
        regular = self.root / "regular"
        regular.write_text("keep this file")
        with self.assertRaises(Failure):
            point(regular, path, path)
        self.assertEqual(regular.read_text(), "keep this file")
        with self.assertRaisesRegex(Failure, "pointer changed"):
            point(self.config.launch, path, path)
        self.assertEqual(self.config.launch.resolve(), self.root / "previous/mash")

    def test_candidate_reuses_only_an_identical_reader_package(self):
        destination = Path("connectors/agent-readers")
        readers = self.config.artifact_mash.parent / destination
        readers.mkdir(parents=True)
        binary = readers / "mash-agent-connector"
        binary.write_bytes(b"synthetic reader")
        binary.chmod(0o755)
        python_binary = readers / "mash-agent-connector-py"
        python_binary.write_bytes(b"synthetic python reader")
        python_binary.chmod(0o755)
        manifest = readers / "connectors.toml"
        manifest.write_text("protocol = 1\n")
        args = (
            self.config.artifact_mash,
            self.config.artifact_server,
            self.config.releases,
            self.config.revision,
        )
        candidate = stage(*args)
        self.assertEqual(stage(*args), candidate)
        staged = candidate.parent / destination
        self.assertEqual((staged / binary.name).read_bytes(), binary.read_bytes())
        self.assertEqual(
            (staged / python_binary.name).read_bytes(), python_binary.read_bytes()
        )
        self.assertEqual((staged / manifest.name).read_bytes(), manifest.read_bytes())
        manifest.write_text("protocol = 2\n")
        with self.assertRaisesRegex(Failure, "different artifacts"):
            stage(*args)

    def test_failed_stage_leaves_the_release_path_available(self):
        args = (
            self.config.artifact_mash,
            self.config.artifact_server,
            self.config.releases,
            self.config.revision,
        )
        with (
            patch(
                "native.operations.shutil.copyfileobj",
                side_effect=OSError("copy failed"),
            ),
            self.assertRaisesRegex(OSError, "copy failed"),
        ):
            stage(*args)
        self.assertFalse((self.config.releases / self.config.revision).exists())
        self.assertTrue(stage(*args).is_file())

    def test_definite_start_failure_restores_previous_service(self):
        self.io.fail = "candidate-start"
        with self.assertRaisesRegex(Failure, "previous service was restored"):
            self.run_rollout(True)
        self.assertNotIn("activate", self.io.calls)
        self.assertIn("previous-start", self.io.calls)

    def test_inventory_rejects_unknown_fields_relative_paths_and_unit_commands(self):
        request = self.root / "config.json"
        valid = {
            "service": str(self.config.service),
            "launch": str(self.config.launch),
            "releases": str(self.config.releases),
            "artifact_mash": str(self.config.artifact_mash),
            "artifact_server": str(self.config.artifact_server),
            "revision": self.config.revision,
            "watcher": self.config.watcher,
            "dashboards": list(self.config.dashboards),
        }
        request.write_text(json.dumps(valid))
        self.assertEqual(Config.read(request), self.config)
        for changes in (
            {"unexpected": True},
            {"service": "relative"},
            {"watcher": "stop; echo bad"},
            {"revision": "b" * 8},
            {"dashboards": [self.config.watcher]},
        ):
            request.write_text(json.dumps(valid | changes))
            with self.assertRaises((ValueError, TypeError)):
                Config.read(request)

    def test_process_failure_is_logged_and_job_is_never_reused(self):
        operations = Operations(self.root / "process-job")
        with self.assertRaises(CommandFailed):
            operations.command(
                "rejected", ["sh", "-c", "printf private-failure >&2; exit 7"]
            )
        self.assertEqual(
            json.loads((operations.job / "state.json").read_bytes())["state"], "failed"
        )
        self.assertEqual(
            (operations.job / "001-rejected.stderr").read_bytes(), b"private-failure"
        )
        with self.assertRaises(FileExistsError):
            Operations(operations.job)

    def test_interrupted_process_is_not_a_completed_command_failure(self):
        operations = Operations(self.root / "interrupted-job")
        with self.assertRaises(Failure) as raised:
            operations.command("interrupted", ["sh", "-c", "kill -TERM $$"])
        self.assertNotIsInstance(raised.exception, CommandFailed)
        self.assertIn("was interrupted", str(raised.exception))


if __name__ == "__main__":
    unittest.main()
