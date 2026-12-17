"""Authorize one recorded retry of a known transient test failure.

This landing helper runs in minimal checkouts, so it uses only the standard
library. Unknown failures and incomplete evidence leave the queue stopped.
"""

from __future__ import annotations

import json
import os
import re
import selectors
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlparse

SHA = re.compile(r"[0-9a-f]{40}")
REPOSITORY = re.compile(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+")
ANSI = re.compile(r"\x1b\[[0-9;]*m")
FAILURE = re.compile(
    r"(?:TRY\s+\d+\s+)?FAIL\s+\[[^\]\n]+\]\s+\([^\)\n]+\)"
    r"\s+([\w:.-]+)\s+([\w:]+)"
)
STATUS = re.compile(r"(?:PASS|SKIP|FAIL|RETRY|SLOW)\s+\[")
COMMAND_TIMEOUT = 60


class Refused(Exception):
    """The available evidence does not authorize an automatic retry."""


@dataclass(frozen=True)
class FailedCheck:
    run: str
    job: str
    check: int


def known_failures(log: str) -> set[str]:
    """Classify every failing attempt, excluding nextest's repeated summary."""
    text = ANSI.sub("", log)
    lines = text.splitlines()
    labels: set[str] = set()
    classified: set[tuple[str, str]] = set()
    summary = False
    found = False
    for index, line in enumerate(lines):
        if re.search(r"\bSummary\s+\[", line):
            summary = True
        failure = FAILURE.search(line)
        if not failure:
            continue
        found = True
        end = index + 1
        while (
            end < len(lines)
            and not STATUS.search(lines[end])
            and not re.search(r"\bSummary\s+\[", lines[end])
        ):
            end += 1
        block = "\n".join(lines[index + 1 : end])
        # These are observed startup failures under shared-disk stalls. An
        # assertion failure elsewhere, or a permanent setup error, is not one.
        if (
            "crates/mash-server/src/test_support.rs:" in block
            and "called `Result::unwrap()` on an `Err` value: AppError" in block
            and 'kind: QdrantUnavailable, message: "Qdrant at ' in block
            and "is running but did not answer in time" in block
        ):
            labels.add("qdrant-fixture-startup-timeout")
        elif (
            "crates/mash-server/src/test_support.rs:" in block
            and "called `Result::unwrap()` on an `Err` value: AppError" in block
            and 'kind: SearchNotReady, message: "Qdrant views are missing;' in block
        ):
            labels.add("qdrant-fixture-startup-views")
        elif summary and (failure[1], failure[2]) in classified:
            continue
        else:
            raise Refused("a failed test does not match a known transient signature")
        classified.add((failure[1], failure[2]))
    if not found:
        raise Refused("the failed job contains no classifiable nextest failures")
    return labels


def failed_checks(payload: object, repository: str, commit: str) -> list[FailedCheck]:
    """Require a complete, bounded check list and genuine GitHub job links."""
    if not isinstance(payload, dict):
        raise Refused("invalid check response")
    checks = payload.get("check_runs")
    if not isinstance(checks, list) or payload.get("total_count") != len(checks):
        raise Refused("check evidence is incomplete")
    failures: list[FailedCheck] = []
    for check in checks:
        if not isinstance(check, dict):
            raise Refused("invalid check")
        if check.get("head_sha") != commit or check.get("status") != "completed":
            raise Refused("a check belongs to another commit or is incomplete")
        conclusion = check.get("conclusion")
        if conclusion in ("success", "neutral", "skipped"):
            continue
        if conclusion != "failure":
            raise Refused("a check has an unclassified terminal outcome")
        check_id = check.get("id")
        if not isinstance(check_id, int) or check_id < 1:
            raise Refused("a failed check has no check-run identity")
        address = check.get("details_url")
        if not isinstance(address, str):
            raise Refused("a failed check has no job address")
        parsed = urlparse(address)
        match = re.fullmatch(
            rf"/{re.escape(repository)}/actions/runs/(\d+)/job/(\d+)", parsed.path
        )
        if (
            parsed.scheme != "https"
            or parsed.netloc != "github.com"
            or parsed.query
            or parsed.fragment
            or not match
        ):
            raise Refused("a failed check does not name this repository's job")
        failures.append(FailedCheck(match[1], match[2], check_id))
    if not failures:
        raise Refused("there are no failed checks to classify")
    return failures


def command(arguments: list[str], _directory: Path, limit: int = 1024 * 1024) -> str:
    """Keep raw output private and bounded in memory; never print failed logs."""
    try:
        process = subprocess.Popen(
            arguments,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
        )
    except OSError as error:
        raise Refused("an evidence or recording command did not finish") from error
    output = bytearray()
    deadline = time.monotonic() + COMMAND_TIMEOUT
    try:
        assert process.stdout is not None
        with process.stdout, selectors.DefaultSelector() as selector:
            selector.register(process.stdout, selectors.EVENT_READ)
            while selector.get_map():
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise Refused(
                        "an evidence or recording command exceeded its time bound"
                    )
                for key, _ in selector.select(remaining):
                    chunk = os.read(key.fd, min(65536, limit + 1 - len(output)))
                    if not chunk:
                        selector.unregister(key.fileobj)
                        continue
                    output.extend(chunk)
                    if len(output) > limit:
                        raise Refused(
                            "an evidence or recording command exceeded its output bound"
                        )
        try:
            result = process.wait(timeout=max(0.001, deadline - time.monotonic()))
        except subprocess.TimeoutExpired as error:
            raise Refused(
                "an evidence or recording command exceeded its time bound"
            ) from error
        if result:
            raise Refused("an evidence or recording command failed")
        return output.decode("utf-8", errors="replace")
    finally:
        if process.poll() is None:
            process.kill()
        process.wait()


def document(text: str) -> dict[str, object]:
    try:
        payload = json.loads(text)
    except json.JSONDecodeError as error:
        raise Refused("invalid evidence JSON") from error
    if not isinstance(payload, dict):
        raise Refused("invalid evidence object")
    return payload


def job_evidence(
    job: dict[str, object],
    run: dict[str, object],
    check: FailedCheck,
    commit: str,
    repository: str,
) -> None:
    for payload, identity in ((job, check.job), (run, check.run)):
        if (
            payload.get("id") != int(identity)
            or payload.get("head_sha") != commit
            or payload.get("status") != "completed"
            or payload.get("conclusion") != "failure"
        ):
            raise Refused("job/run identity, source or terminal outcome does not match")
    if job.get("run_id") != int(check.run) or run.get("event") != "merge_group":
        raise Refused("failed job does not belong to the observed merge-group run")
    if (
        job.get("check_run_url")
        != f"https://api.github.com/repos/{repository}/check-runs/{check.check}"
    ):
        raise Refused("the failed check does not name this job's check run")
    steps = job.get("steps")
    if not isinstance(steps, list) or not steps:
        raise Refused("missing job steps")
    failed = 0
    for step in steps:
        if not isinstance(step, dict) or step.get("status") != "completed":
            raise Refused("incomplete job step evidence")
        conclusion = step.get("conclusion")
        if conclusion == "failure":
            failed += 1
        elif conclusion not in ("success", "skipped"):
            raise Refused("unclassified job step outcome")
    if failed != 1:
        raise Refused("the job must have exactly one failed step")


def durable_file(path: Path, data: bytes) -> None:
    with path.open("xb") as output:
        output.write(data)
        output.flush()
        os.fsync(output.fileno())
    sync_directory(path.parent)


def sync_directory(path: Path) -> None:
    descriptor = os.open(path, os.O_RDONLY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)


def authorize(repository: str, number: str, commit: str, expected_head: str) -> None:
    if (
        not REPOSITORY.fullmatch(repository)
        or not number.isdecimal()
        or int(number) < 1
        or not SHA.fullmatch(commit)
        or not SHA.fullmatch(expected_head)
    ):
        raise Refused("invalid retry identity")
    number = str(int(number))
    os.umask(0o077)
    root = Path(
        os.environ.get(
            "MASH_QUEUE_LOGS", "/home/james/scratch/mash-artifacts/merge-queue"
        )
    )
    root.mkdir(parents=True, exist_ok=True)
    gh = os.environ.get("MASH_GH", "gh")
    with tempfile.TemporaryDirectory(prefix="classify-", dir=root) as temporary:
        directory = Path(temporary)
        head = command(
            [
                gh,
                "pr",
                "view",
                number,
                "--repo",
                repository,
                "--json",
                "headRefOid",
                "--jq",
                ".headRefOid",
            ],
            directory,
        ).strip()
        if head != expected_head:
            raise Refused(
                "the pull request's source changed since its queue observation"
            )
        key = f"{repository.lower().replace('/', '__')}-{number}-{head}"
        receipt = root / key
        if receipt.exists():
            raise Refused("this source revision already consumed its one retry")
        try:
            payload = json.loads(
                command(
                    [
                        gh,
                        "api",
                        f"repos/{repository}/commits/{commit}/check-runs?per_page=100",
                    ],
                    directory,
                )
            )
        except json.JSONDecodeError as error:
            raise Refused("invalid check JSON") from error
        statuses = document(
            command(
                [gh, "api", f"repos/{repository}/commits/{commit}/status?per_page=100"],
                directory,
            )
        )
        contexts = statuses.get("statuses")
        if (
            not isinstance(contexts, list)
            or statuses.get("total_count") != len(contexts)
            or any(
                not isinstance(context, dict) or context.get("state") != "success"
                for context in contexts
            )
        ):
            raise Refused("legacy status checks failed or are incomplete/unclassified")
        labels: set[str] = set()
        for check in failed_checks(payload, repository, commit):
            job = document(
                command(
                    [gh, "api", f"repos/{repository}/actions/jobs/{check.job}"],
                    directory,
                )
            )
            run = document(
                command(
                    [gh, "api", f"repos/{repository}/actions/runs/{check.run}"],
                    directory,
                )
            )
            job_evidence(job, run, check, commit, repository)
            log = command(
                [
                    gh,
                    "run",
                    "view",
                    check.run,
                    "--repo",
                    repository,
                    "--job",
                    check.job,
                    "--log-failed",
                ],
                directory,
                limit=16 * 1024 * 1024,
            )
            labels.update(known_failures(log))
        if (
            command(
                [
                    gh,
                    "pr",
                    "view",
                    number,
                    "--repo",
                    repository,
                    "--json",
                    "headRefOid",
                    "--jq",
                    ".headRefOid",
                ],
                directory,
            ).strip()
            != head
        ):
            raise Refused("the pull request source changed during classification")
        # mkdir is the cross-process claim. Once claimed, even an uncertain
        # Beads reply or interrupted requeue requires inspection, not a retry.
        try:
            receipt.mkdir(mode=0o700)
        except FileExistsError as error:
            raise Refused(
                "another waiter already consumed this revision's retry"
            ) from error
        sync_directory(root)
        identity = f"[mash-queue-retry:v1 {repository}#{number} {head}]"
        note = (
            f"{identity} One retry authorized for queue commit {commit}; "
            f"known signatures: {', '.join(sorted(labels))}. "
            "Raw test logs were not copied. Repeated or unknown failures still stop landing."
        )
        durable_file(
            receipt / "decision.json",
            (
                json.dumps(
                    {"head": head, "queue_commit": commit, "signatures": sorted(labels)}
                )
                + "\n"
            ).encode(),
        )
        command(
            [os.environ.get("MASH_BD", "bd"), "comments", "add", "mash-y59l", note],
            directory,
        )
        durable_file(receipt / "recorded", b"recorded\n")
        if (
            command(
                [
                    gh,
                    "pr",
                    "view",
                    number,
                    "--repo",
                    repository,
                    "--json",
                    "headRefOid",
                    "--jq",
                    ".headRefOid",
                ],
                directory,
            ).strip()
            != head
        ):
            raise Refused("the pull request source changed before requeue")
        print(
            f"Recorded one known-flake retry in mash-y59l: {', '.join(sorted(labels))}."
        )


def main() -> int:
    try:
        if len(sys.argv) != 5:
            raise Refused(
                "expected repository, pull request, queue commit and observed source head"
            )
        authorize(*sys.argv[1:])
    except (Refused, OSError) as error:
        print(f"No automatic flaky retry: {error}.", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
