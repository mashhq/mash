"""Require saved supervisor definitions before a rollout stops any process."""

from pathlib import Path

from .operations import Failure, Operations


def definition(output: bytes) -> Path:
    """Validate systemd's effective definition, including runtime-path aliases."""
    try:
        lines = output.decode("utf-8").splitlines()
        values = dict(line.split("=", 1) for line in lines)
    except (UnicodeDecodeError, ValueError) as cause:
        raise Failure("cannot read configured supervisor definition") from cause
    if (
        len(lines) != 3
        or set(values) != {"LoadState", "Transient", "FragmentPath"}
        or values["LoadState"] != "loaded"
        or values["Transient"] != "no"
    ):
        raise Failure("configured supervisor is not a loaded persistent unit")
    fragment = Path(values["FragmentPath"])
    if not fragment.is_absolute():
        raise Failure("configured supervisor has no saved unit file")
    try:
        saved = fragment.resolve(strict=True)
        if not saved.is_file() or saved.is_relative_to(Path("/run")):
            raise Failure("configured supervisor has no persistent unit file")
    except (OSError, RuntimeError) as cause:
        raise Failure("configured supervisor unit file is unavailable") from cause
    return saved


def require_persistent(operations: Operations, units: tuple[str, ...]) -> None:
    """Inspect every allowlisted unit before any stop, without reconstructing it."""
    for unit in units:
        result = operations.command(
            "supervisor-persistence",
            [
                "systemctl",
                "--user",
                "show",
                unit,
                "--no-pager",
                "--property=LoadState",
                "--property=Transient",
                "--property=FragmentPath",
            ],
            15,
        )
        try:
            definition(result.stdout)
        except Failure as cause:
            raise Failure(
                f"supervisor {unit} cannot be restarted safely; install its persistent unit file before deployment"
            ) from cause
