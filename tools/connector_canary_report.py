"""Summarize sanitized connector canary results and deduplicate failure issues."""

from __future__ import annotations

import argparse
import json  # GitHub artifacts and gh's structured output are JSON.
import re
import subprocess
from pathlib import Path

from connector_canary import SCHEMA, Result, valid_version
from connector_canary_catalog import CHANNELS
from connector_canary_model import FIXTURE_CHANNELS


def load_reports(directory: Path) -> list[Result]:
    reports = []
    paths = sorted(directory.glob("connector-canary-*/result.json"))
    # download-artifact extracts a lone match at the root of the download.
    flat = directory / "result.json"
    if flat.is_file():
        paths.append(flat)
    for path in paths:
        if path.stat().st_size > 8192:
            raise ValueError("Unexpected canary report size")
        report = Result(**json.loads(path.read_text(encoding="utf-8")))
        if (
            report.schema != SCHEMA
            or report.channel not in CHANNELS
            or CHANNELS[report.channel].reader != report.reader
            or report.status not in {"passed", "capture_unavailable", "reader_failure"}
            or not re.fullmatch(r"[A-Za-z0-9 .,:()_+-]{1,220}", report.detail)
            or not re.fullmatch(r"[A-Za-z0-9_-]{1,30}", report.system)
        ):
            raise ValueError("Unexpected canary report fields")
        valid_version(report.version)
        reports.append(report)
    if len({report.channel for report in reports}) != len(reports):
        raise ValueError("Canary run has duplicate channel reports")
    return reports


def publish(report: Result, repo: str, run_id: str) -> None:
    title = f"Connector canary failed for {report.channel} {report.version}"
    existing = json.loads(
        subprocess.check_output(
            [
                "gh",
                "issue",
                "list",
                "--repo",
                repo,
                "--state",
                "all",
                "--search",
                f'"{title}" in:title',
                "--json",
                "title,number",
            ],
            text=True,
        )
    )
    if any(issue["title"] == title for issue in existing):
        return
    reproduction = (
        "Re-run the capture with the same version using "
        f"`just connector-canary capture {report.channel} {report.version} "
        "--reader target/debug/connectors/agent-readers/mash-agent-connector-py`. "
        if CHANNELS[report.channel].credential or report.channel in FIXTURE_CHANNELS
        else "Replay the two revisions from the matching desktop release. "
    )
    body = (
        f"The {report.reader} reader failed the synthetic session from "
        f"{report.channel} version {report.version} on {report.system}.\n\n"
        f"{report.detail}\n\n"
        f"[Canary run](https://github.com/{repo}/actions/runs/{run_id})\n\n"
        f"{reproduction}See "
        f"[the capture and replay instructions](https://github.com/{repo}/blob/main/docs/internal/connectors.md#upstream-release-canaries). "
        "Only share a minimized, sanitized synthetic fixture.\n"
    )
    subprocess.run(
        ["gh", "issue", "create", "--repo", repo, "--title", title, "--body-file", "-"],
        input=body,
        text=True,
        check=True,
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reports", type=Path)
    parser.add_argument("--repo")
    parser.add_argument("--run-id")
    parser.add_argument("--summary", type=Path)
    args = parser.parse_args()
    if args.repo and (
        not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", args.repo)
        or not re.fullmatch(r"[0-9]+", args.run_id or "")
    ):
        parser.error("--repo requires a repository slug and a numeric --run-id")
    reports = load_reports(args.reports)
    summary = "\n".join(
        [
            "## Connector release canaries",
            "",
            *(
                f"- `{row.channel}` `{row.version}` **{row.status}**. {row.detail}."
                for row in reports
            ),
            "",
        ]
    )
    if args.summary is not None:
        with args.summary.open("a", encoding="utf-8") as file:
            file.write(summary)
    else:
        print(summary)
    failures = [row for row in reports if row.status == "reader_failure"]
    if args.repo:
        for row in failures:
            publish(row, args.repo, args.run_id)
    if not reports:
        return 1
    return 4 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
