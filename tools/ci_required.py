"""Require CI's current dependency results, including unknown terminal states.

GitHub reported a runner-starved matrix as `abandoned`, outside its documented
results. A failure/cancelled denylist let that run's required check succeed.
Only explicitly expected successes or conditional skips may pass here.
This checks GitHub's needs context, not independent evidence for each matrix leg.
"""

from __future__ import annotations

# The required job runs in a minimal checkout without Python dependencies.
import json
import sys

ALWAYS = frozenset({"changes", "file-lines"})
RUST_JOBS = frozenset(
    {
        "connector-sdk",
        "protocol",
        "dependencies",
        "lint",
        "rust",
        "rust-postgres",
        "rust-models",
        "stable-source",
        "tooling",
    }
)
CONDITIONAL = RUST_JOBS | {"connector-canary"}


class Refused(ValueError):
    """The dependency context does not establish that the required work passed."""


def validate(payload: object) -> None:
    """Reject absent jobs, unexpected states and skips not justified by changes."""
    if not isinstance(payload, dict) or set(payload) != ALWAYS | CONDITIONAL:
        raise Refused("CI dependency names are missing or unexpected")
    results: dict[str, str] = {}
    for name, dependency in payload.items():
        if not isinstance(dependency, dict):
            raise Refused(f"{name}: invalid dependency context")
        result = dependency.get("result")
        if not isinstance(result, str) or result not in {"success", "skipped"}:
            raise Refused(
                f"{name}: result {result!r} is not success or an expected skip"
            )
        results[name] = result
    changes = payload["changes"].get("outputs")
    expected_results = dict.fromkeys(ALWAYS, "success")
    for area, jobs in (("rust", RUST_JOBS), ("connector_canary", {"connector-canary"})):
        selected = changes.get(area) if isinstance(changes, dict) else None
        if not isinstance(selected, str) or selected not in {"true", "false"}:
            raise Refused(f"changes: missing or invalid {area} output")
        expected_results.update(
            dict.fromkeys(jobs, "success" if selected == "true" else "skipped")
        )
    for name, actual in results.items():
        expected = expected_results[name]
        if actual != expected:
            raise Refused(f"{name}: expected {expected}, got {actual}")


def main() -> int:
    try:
        validate(json.load(sys.stdin))
    except (json.JSONDecodeError, Refused) as error:
        print(f"CI required: {error}", file=sys.stderr)
        return 1
    print("CI required: every dependency has its expected result")
    return 0


if __name__ == "__main__":
    sys.exit(main())
