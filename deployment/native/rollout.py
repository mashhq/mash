"""One native rollout: rehearse, stop, back up, admit or restore. No retries."""

import json
import re
import secrets
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

from .config import Config
from .operations import (
    CommandFailed,
    Failure,
    Operations,
    StartFailed,
    point,
    replace,
    stage,
)
from .supervisors import require_persistent


# Match the native `services start` answer limit. Qdrant may still be
# recovering when the server's first startup attempt exits.
CANDIDATE_ADMISSION_SECONDS = 10 * 60


@dataclass(frozen=True)
class Identity:
    build: str

    @classmethod
    def read(cls, value: dict[str, object]) -> "Identity":
        build = value.get("build")
        if not isinstance(build, str) or not re.fullmatch(r"[0-9a-f]{40}", build):
            raise Failure("executable did not report a full build revision")
        return cls(build)


@dataclass(frozen=True)
class Gate:
    phase: str

    @classmethod
    def read(cls, value: dict[str, object], revision: str, operation: str) -> "Gate":
        phase = value.get("phase")
        if (
            value.get("revision") != revision
            or value.get("operation") != operation
            or not isinstance(phase, str)
            or phase not in ("pending", "active")
        ):
            raise Failure("candidate admission result does not match this rollout")
        return cls(phase)


def wait_start(process: subprocess.Popen | None, timeout: float) -> None:
    # Do not terminate services-start: its preparation can still be writing.
    # Restore's start lock also refuses work until preparation has exited.
    if process is None:
        return
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired as cause:
        raise Failure(
            "candidate preparation is still running; keep the service gated and inspect the job"
        ) from cause


class Rollout:
    def __init__(self, config: Config, operations: Operations):
        self.config = config
        self.io = operations
        self.operation = secrets.token_hex(16)
        self.candidate = config.artifact_mash
        self.previous = ""
        self.old_program = config.launch.resolve(strict=True)

    def hook(self, name: str, *arguments: str) -> list[str]:
        return [
            str(self.candidate),
            f"__service-{name}",
            str(self.config.service),
            *arguments,
        ]

    def admission(self, action: str) -> Gate:
        value = self.io.report(
            action,
            self.hook(f"{action}-deployment", self.config.revision, self.operation),
            10,
        )
        return Gate.read(value, self.config.revision, self.operation)

    def units(self) -> list[str]:
        active = []
        for unit in (self.config.watcher, *self.config.dashboards):
            result = self.io.command(
                "unit-state",
                ["systemctl", "--user", "is-active", unit],
                15,
                check=False,
            )
            try:
                state = result.stdout.decode("utf-8").strip()
            except UnicodeDecodeError as cause:
                raise Failure("cannot read configured supervisor state") from cause
            if result.returncode == 0 and state == "active":
                active.append(unit)
            elif result.returncode != 3 or state != "inactive":
                # Deactivating also returns 3. An earlier timed-out observer
                # can leave that watcher draining; never infer its admitted
                # pass finished from the exit code or submit another stop.
                raise Failure(
                    "configured supervisor state is not stably active or inactive; inspect it before deployment"
                )
        return active

    def supervisors(self, action: str, units: list[str]) -> None:
        for unit in units:
            self.io.command(f"unit-{action}", ["systemctl", "--user", action, unit])

    def watcher_stop_policy(self) -> None:
        expected = {
            "KillSignal": "2",
            "KillMode": "mixed",
            "TimeoutStopUSec": "infinity",
            "SendSIGKILL": "no",
        }
        result = self.io.command(
            "watcher-stop-policy",
            [
                "systemctl",
                "--user",
                "show",
                self.config.watcher,
                "--no-pager",
                *(f"--property={name}" for name in expected),
            ],
            15,
        )
        try:
            lines = result.stdout.decode("utf-8").splitlines()
            actual = dict(line.split("=", 1) for line in lines)
        except (UnicodeDecodeError, ValueError) as cause:
            raise Failure("cannot read effective watcher stop policy") from cause
        if actual != expected or len(lines) != len(expected):
            raise Failure(
                "watcher stop policy is not graceful; reload the canonical unit before deployment"
            )

    def keep_previous(self, active: list[str], *, stopped: bool) -> None:
        # Only checkpoint and backup failures use this path: neither changes
        # history, admission, binaries or the launch pointer. Never use it to
        # recover a failed stop, staging, activation or restoration operation.
        if self.config.launch.resolve(strict=True) != self.old_program:
            raise Failure("previous launch pointer changed; inspect before recovery")
        identity = Identity.read(
            self.io.report(
                "recovery-identity", [str(self.config.launch), "--version-info"], 10
            )
        )
        if identity.build != self.previous:
            raise Failure("previous executable changed; inspect before recovery")
        if stopped:
            self.io.command(
                "recovery-start", [str(self.config.launch), "services", "start"], 660
            )
        self.supervisors("start", active)
        self.io.record("rollout", "previous_kept")

    def run(self) -> None:
        config = self.config
        if config.service.resolve() != (Path.home() / ".mash/service").resolve():
            raise Failure(
                "native services commands must target this user's service directory"
            )
        if not config.launch.is_symlink():
            raise Failure("native rollout requires a launch symlink")
        service = config.service.resolve()
        for directory in (
            self.io.job.resolve(),
            (config.releases / config.revision).resolve(),
        ):
            if directory.is_relative_to(service) or service.is_relative_to(directory):
                raise Failure(
                    "rollout job and candidate release must be outside service data"
                )
        current = Identity.read(
            self.io.report(
                "previous-identity", [str(config.launch), "--version-info"], 10
            )
        )
        self.previous = current.build
        candidate = Identity.read(
            self.io.report(
                "candidate-identity", [str(config.artifact_mash), "--version-info"], 10
            )
        )
        if candidate.build != config.revision:
            raise Failure("candidate artifact does not match the requested commit")
        self.candidate = stage(
            config.artifact_mash,
            config.artifact_server,
            config.releases,
            config.revision,
        )
        replace(
            self.io.job / "deployment.json",
            json.dumps(
                {
                    "previous_revision": self.previous,
                    "candidate_revision": config.revision,
                    "operation": self.operation,
                    "previous_program": str(self.old_program),
                    "candidate_program": str(self.candidate),
                    "launch": str(config.launch),
                }
            ).encode(),
        )
        require_persistent(self.io, (config.watcher, *config.dashboards))
        preflight = self.io.report(
            "preflight",
            self.hook("preflight", str(self.candidate.with_name("mash-server"))),
        )
        pending = preflight.get("pending_migrations")
        if not isinstance(pending, list) or any(
            type(version) is not int for version in pending
        ):
            raise Failure("candidate returned an invalid migration preflight")
        if pending:
            self.io.report(
                "rehearse",
                self.hook(
                    "rehearse",
                    str(self.candidate.with_name("mash-server")),
                    str(self.io.job / "rehearsal"),
                ),
                2400,
            )
        self.watcher_stop_policy()
        active = self.units()
        replace(self.io.job / "supervisors.json", json.dumps(active).encode())
        # Watcher is first in this ordered list. No ingest occurs during rollout.
        self.supervisors("stop", active)
        try:
            readiness = self.io.report(
                "quiesced-readiness", self.hook("check-readiness"), 15
            )
            if readiness.get("ready") is not True:
                raise CommandFailed("previous service artifacts are not ready")
        except CommandFailed as cause:
            self.keep_previous(active, stopped=False)
            raise Failure(
                "quiesced readiness failed; previous service and supervisors were kept"
            ) from cause
        try:
            self.io.report("checkpoint", self.hook("checkpoint"), 660)
        except CommandFailed as cause:
            self.keep_previous(active, stopped=False)
            raise Failure(
                "checkpoint failed; previous service and supervisors were kept"
            ) from cause
        self.io.command("old-stop", [str(config.launch), "services", "stop"], 1800)
        backup = self.io.job / "backup"
        try:
            self.io.report(
                "backup",
                self.hook(
                    "backup-deployment",
                    str(backup),
                    str(config.launch),
                    self.previous,
                    config.revision,
                    self.operation,
                ),
                3600,
            )
        except CommandFailed as cause:
            self.keep_previous(active, stopped=True)
            raise Failure(
                "backup failed; previous service and supervisors were restarted"
            ) from cause
        self.io.report(
            "stage", self.hook("stage-deployment", config.revision, self.operation)
        )
        point(config.launch, self.candidate, self.old_program)
        deadline = time.monotonic() + CANDIDATE_ADMISSION_SECONDS
        try:
            started = self.io.start(config.launch)
        except StartFailed:
            started = None
        healthy = started is not None and self.healthy(deadline)
        if healthy:
            try:
                self.admission("activate")
            except Failure:
                # The durable decision, not the reply, determines rollback.
                pass
        decision = self.admission("inspect")
        if decision.phase == "active":
            if not healthy:
                raise Failure(
                    "candidate committed without this rollout's health check; forward recovery required"
                )
            wait_start(started, 30)
            if started is None or started.returncode != 0:
                raise Failure(
                    "candidate is committed but services-start failed; forward recovery required"
                )
            self.supervisors("start", active)
            self.io.record("rollout", "succeeded")
            return
        self.io.record("rollback", "started")
        self.io.command(
            "candidate-stop", [str(config.launch), "services", "stop"], 1800
        )
        # The health decision has been made. Wait for any preparation to drain
        # before stop/restore; never restore under a writer.
        wait_start(started, 660)
        # A preparation still running at the first stop may have launched the
        # owner afterward. Reconcile only after that preparation has exited.
        self.io.command(
            "candidate-settle", [str(config.launch), "services", "stop"], 1800
        )
        if self.admission("inspect").phase != "pending":
            raise Failure("candidate committed while stopping; rollback forbidden")
        arguments = (str(backup), self.previous, config.revision, self.operation)
        self.io.report("restore", self.hook("restore-deployment", *arguments), 3600)
        point(config.launch, self.old_program, self.candidate.resolve())
        self.io.report("finalize", self.hook("finalize-rollback", *arguments), 3600)
        self.io.command(
            "previous-start", [str(config.launch), "services", "start"], 660
        )
        self.supervisors("start", active)
        self.io.record("rollout", "rolled_back")
        raise Failure("candidate was not admitted; the previous service was restored")

    def healthy(self, deadline: float) -> bool:
        while time.monotonic() + 6 < deadline:
            try:
                result = self.io.command(
                    "probe",
                    self.hook("probe-deployment", self.config.revision, self.operation),
                    6,
                    check=False,
                )
                if result.returncode == 0:
                    Gate.read(
                        json.loads(result.stdout), self.config.revision, self.operation
                    )
                    return True
            except (Failure, ValueError):
                return False
            time.sleep(min(1, max(0, deadline - time.monotonic())))
        return False
