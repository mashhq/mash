"""Compare an advisory merge-candidate test plan with actual job results."""

import argparse
import json  # GitHub run metadata and advisory artifacts use JSON.
import re
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

ADVISER = "ci-test-selection-adviser.lock.yml"
CI = "ci.yml"
# The gh-aw safe output publishes this single-file artifact under its filename.
ADVISER_ARTIFACT = "ci-test-plan.json"
SOURCE_ARTIFACT = "ci-test-plan-source"
WORKFLOWS = {
    "windows": "Windows",
    "desktop": "Desktop check",
    "docs": "Documentation",
    "front-ends": "Front ends",
    "visual": "Visual baselines",
}
CI_JOBS = {
    "connector-canary": "Connector canary tooling",
    "connector-sdk": "connector-sdk",
    "protocol": "protocol",
    "dependencies": "dependencies",
    "lint": "lint",
    "rust": "rust",
    "rust-postgres": "rust-postgres",
    "rust-models": "rust-models",
    "stable-source": "stable-source",
    "tooling": "tooling",
}
SUITES = WORKFLOWS.keys() | CI_JOBS.keys()
PASSED_OR_UNRUN = {"success", "skipped", "neutral"}
BASELINE_JOBS = {"changes", "ci / required", "file-lines"}


def github(*arguments: str) -> str:
    return subprocess.check_output(["gh", *arguments], text=True)


def artifact(repo: str, run: int, name: str) -> object:
    with TemporaryDirectory() as temporary:
        subprocess.run(
            [
                "gh",
                "run",
                "download",
                str(run),
                "--repo",
                repo,
                "--name",
                name,
                "--dir",
                temporary,
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=True,
        )
        path = Path(temporary) / Path(name).with_suffix(".json")
        if path.stat().st_size > 16 * 1024:
            raise ValueError("Artifact exceeds the size limit")
        return json.loads(path.read_text(encoding="utf-8"))


def proposed_suites(payload: object) -> set[str]:
    if not isinstance(payload, dict) or set(payload) != {"suites"}:
        raise ValueError("Expected a suites object")
    suites = payload["suites"]
    if not isinstance(suites, dict) or not suites.keys() <= SUITES:
        raise ValueError("Plan includes an unknown suite")
    if any(
        not isinstance(reason, str) or not 1 <= len(reason) <= 400
        for reason in suites.values()
    ):
        raise ValueError("Every selected suite needs a bounded justification")
    return set(suites)


def source_run(repo: str, adviser_run: int) -> tuple[int, str]:
    source = artifact(repo, adviser_run, SOURCE_ARTIFACT)
    if not isinstance(source, dict) or set(source) != {"run", "sha"}:
        raise ValueError("Expected source run metadata")
    run, sha = source["run"], source["sha"]
    if (
        type(run) is not int
        or run <= 0
        or not isinstance(sha, str)
        or not re.fullmatch(r"[a-f0-9]{40}", sha)
    ):
        raise ValueError("Malformed source run metadata")
    return run, sha


def jobs(repo: str, run: int) -> list[tuple[str, str]]:
    data = json.loads(github("run", "view", str(run), "--repo", repo, "--json", "jobs"))
    return [
        (job["name"].partition(" (")[0], job["conclusion"] or "pending")
        for job in data["jobs"]
    ]


def outcome(results: list[str]) -> str:
    if "failure" in results:
        return "failed"
    if not results or any(result not in PASSED_OR_UNRUN for result in results):
        return "unobserved"
    return "passed" if "success" in results else "skipped"


def audit(repo: str, adviser_run: int) -> None:
    run, sha = source_run(repo, adviser_run)
    source = json.loads(github("api", f"repos/{repo}/actions/runs/{run}"))
    if (
        source["path"] != f".github/workflows/{CI}"
        or source["event"] != "merge_group"
        or source["head_repository"]["full_name"] != repo
        or source["head_sha"] != sha
    ):
        raise ValueError("Source CI did not run against the proposed merge candidate")
    plan = proposed_suites(artifact(repo, adviser_run, ADVISER_ARTIFACT))
    ci_jobs = jobs(repo, run)
    outcomes = {
        suite: outcome([result for name, result in ci_jobs if name == job])
        for suite, job in CI_JOBS.items()
    }
    candidates = json.loads(
        github(
            "run",
            "list",
            "--repo",
            repo,
            "--event",
            "merge_group",
            "--commit",
            sha,
            "--limit",
            "25",
            "--json",
            "databaseId,workflowName,status",
        )
    )
    latest = {}
    for candidate in candidates:
        latest.setdefault(candidate["workflowName"], candidate)
    for suite, workflow in WORKFLOWS.items():
        candidate = latest.get(workflow)
        outcomes[suite] = (
            outcome(
                [
                    result
                    for name, result in jobs(repo, candidate["databaseId"])
                    if name not in BASELINE_JOBS and not name.endswith(" / required")
                ]
            )
            if candidate and candidate["status"] == "completed"
            else "unobserved"
        )
    print(f"## Test selection for `{sha[:12]}`")
    print()
    print(
        f"[Advisory plan](https://github.com/{repo}/actions/runs/{adviser_run}) · [Baseline CI](https://github.com/{repo}/actions/runs/{run})"
    )
    print()
    print("| Suite | Suggested | Baseline |")
    print("| --- | --- | --- |")
    for suite, result in sorted(outcomes.items()):
        print(f"| {suite} | {'yes' if suite in plan else 'no'} | {result} |")
    omitted = sorted(suite for suite in SUITES - plan if outcomes[suite] == "failed")
    print()
    print("Omitted suites with failed jobs: " + (", ".join(omitted) or "none observed"))


def completed_adviser(repo: str, ci_run: int) -> int | None:
    runs = json.loads(
        github(
            "run",
            "list",
            "--repo",
            repo,
            "--workflow",
            ADVISER,
            "--status",
            "success",
            "--limit",
            "12",
            "--json",
            "databaseId",
        )
    )
    for row in runs:
        adviser_run = row["databaseId"]
        try:
            source, _ = source_run(repo, adviser_run)
        except (OSError, ValueError, subprocess.CalledProcessError):
            continue
        if source == ci_run:
            return adviser_run
    return None


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--ci-run", type=int)
    group.add_argument("--adviser-run", type=int)
    arguments = parser.parse_args()
    if not re.fullmatch(r"[\w.-]+/[\w.-]+", arguments.repo):
        parser.error("Expected a repository slug")
    adviser = arguments.adviser_run or completed_adviser(
        arguments.repo, arguments.ci_run
    )
    if adviser:
        try:
            audit(arguments.repo, adviser)
        except (
            OSError,
            ValueError,
            KeyError,
            TypeError,
            subprocess.CalledProcessError,
        ):
            print(
                "Test selection comparison unavailable. Check the source run and plan artifact."
            )
    else:
        print("No completed advisory plan for this candidate yet.")


if __name__ == "__main__":
    main()
