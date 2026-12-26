#!/usr/bin/env python3
"""Coverage lint for seams.yaml, the seam & ownership manifest.

The manifest is the map the swarm dispatcher reads (design input #4, §3.4).
This lint is what makes it enforceable rather than documentation in YAML:

* every tracked path is owned by exactly one seam (after that seam's
  `exclude` list is subtracted) — an uncovered or double-owned path fails;
* collision points are first-class: each names a real path set (directly, or
  by reference to the seam that owns it), and every collision a seam names
  exists;
* every `verify` entry names a real just recipe or a `probe:` executor verb;
* with `--lanes FILE`, a proposed lane set is checked against the dispatcher
  rules: no seam in two lanes, no blocked / single-owner / unverifiable seam
  in a lane, every collision point of a leaky seam assigned to its lane or to
  the serial track, and — the real invariant — pairwise-disjoint write sets
  across the lanes, collision assignments included.

`--hash` prints the manifest's content hash; an approved plan pins that hash
so a lane is governed by exactly the pinned revision.

Run it through `just seams-check`. The checks here judge the manifest against
the tracked tree (`git ls-files`); `--files-from` exists for tests.
"""

from __future__ import annotations

import argparse
import fnmatch
import hashlib
import re
import subprocess
import sys
from pathlib import Path

import yaml

GRADES = ("lane-safe", "leaky", "single-owner", "unverifiable")
RECIPE_LINE = re.compile(r"^([a-z][a-z0-9_-]*)(\s[^:]*)?:(\s.*)?$")


def is_virtual(pattern: str) -> bool:
    """A scope like ops://stores/* names operations, not files."""
    return "://" in pattern


def matches(pattern: str, path: str) -> bool:
    if pattern.endswith("/**"):
        prefix = pattern[:-3]
        return path == prefix or path.startswith(prefix + "/")
    if any(char in pattern for char in "*?["):
        return fnmatch.fnmatchcase(path, pattern)
    return path == pattern


def expand(patterns: list[str], files: list[str]) -> set[str]:
    return {path for path in files if any(matches(p, path) for p in patterns)}


def seam_files(seam: dict, files: list[str]) -> set[str]:
    owned = expand(seam.get("scope") or [], files)
    return owned - expand(seam.get("exclude") or [], files)


def seam_virtual_scopes(seam: dict) -> set[str]:
    return {p for p in seam.get("scope") or [] if is_virtual(p)}


def collision_files(point: dict, seams_by_id: dict, files: list[str]) -> set[str]:
    if "seam" in point:
        return seam_files(seams_by_id[point["seam"]], files)
    return expand(point.get("scope") or [], files)


def load_manifest(text: str) -> dict:
    manifest = yaml.safe_load(text)
    if not isinstance(manifest, dict):
        raise ValueError("seams.yaml must be a mapping")
    return manifest


def just_recipes(justfile_text: str) -> set[str]:
    recipes = set()
    for line in justfile_text.splitlines():
        if ":=" in line:
            continue
        matched = RECIPE_LINE.match(line)
        if matched:
            recipes.add(matched.group(1))
    return recipes


def validate(manifest: dict, files: list[str], recipes: set[str]) -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []
    if manifest.get("version") != 1:
        errors.append(f"manifest version must be 1, got {manifest.get('version')!r}")

    seams = manifest.get("seams") or []
    seams_by_id: dict[str, dict] = {}
    for seam in seams:
        seam_id = seam.get("id")
        if not seam_id:
            errors.append(f"seam without an id: {seam!r}")
            continue
        if seam_id in seams_by_id:
            errors.append(f"duplicate seam id: {seam_id}")
        seams_by_id[seam_id] = seam
        grade = seam.get("grade")
        if grade not in GRADES:
            errors.append(f"seam {seam_id}: grade {grade!r} not one of {GRADES}")
        lanes = seam.get("lanes") or ""
        if not (lanes in ("open", "assigned-only", "none") or lanes.startswith("blocked:")):
            errors.append(f"seam {seam_id}: lanes {lanes!r} is not open, assigned-only, none or blocked:<reason>")
        if grade == "single-owner" and lanes != "none":
            errors.append(f"seam {seam_id}: a single-owner seam must declare lanes: none")
        if grade == "unverifiable" and not lanes.startswith("blocked:"):
            errors.append(f"seam {seam_id}: an unverifiable seam must be blocked")
        if not (seam.get("scope") or []) and not seam.get("note"):
            errors.append(f"seam {seam_id}: an empty scope needs a note saying why")

    points = manifest.get("collision_points") or []
    point_ids: set[str] = set()
    for point in points:
        point_id = point.get("id")
        if not point_id:
            errors.append(f"collision point without an id: {point!r}")
            continue
        if point_id in point_ids:
            errors.append(f"duplicate collision point id: {point_id}")
        point_ids.add(point_id)
        if ("seam" in point) == bool(point.get("scope")):
            errors.append(f"collision point {point_id}: give exactly one of seam: or scope:")
            continue
        if "seam" in point and point["seam"] not in seams_by_id:
            errors.append(f"collision point {point_id}: unknown seam {point['seam']!r}")
        if point.get("scope"):
            for pattern in point["scope"]:
                if not is_virtual(pattern) and not expand([pattern], files):
                    errors.append(f"collision point {point_id}: scope {pattern!r} matches no tracked path")

    owners: dict[str, list[str]] = {}
    for seam in seams:
        seam_id = seam.get("id")
        if not seam_id:
            continue
        for pattern in seam.get("scope") or []:
            if not is_virtual(pattern) and not expand([pattern], files):
                warnings.append(f"seam {seam_id}: scope {pattern!r} matches no tracked path yet")
        for path in seam_files(seam, files):
            owners.setdefault(path, []).append(seam_id)
        for ref in seam.get("collisions") or []:
            if ref not in point_ids:
                errors.append(f"seam {seam_id}: unknown collision point {ref!r}")
        for pattern in seam.get("fixtures") or []:
            if not expand([pattern], files):
                errors.append(f"seam {seam_id}: fixtures {pattern!r} matches no tracked path")
        for entry in seam.get("verify") or []:
            if entry.startswith("probe:"):
                continue
            parts = entry.split()
            if len(parts) >= 2 and parts[0] == "just" and parts[1] in recipes:
                continue
            errors.append(f"seam {seam_id}: verify entry {entry!r} names no known just recipe or probe verb")

    for path in files:
        held = owners.get(path, [])
        if not held:
            errors.append(f"uncovered path (no seam owns it): {path}")
        elif len(held) > 1:
            errors.append(f"double-owned path: {path} is owned by {', '.join(sorted(held))}")
    return errors, warnings


def check_lanes(manifest: dict, files: list[str], lanes_doc: dict) -> list[str]:
    errors: list[str] = []
    seams_by_id = {seam["id"]: seam for seam in manifest.get("seams") or [] if seam.get("id")}
    points_by_id = {point["id"]: point for point in manifest.get("collision_points") or [] if point.get("id")}
    serial = set(lanes_doc.get("serial_collisions") or [])
    for ref in serial:
        if ref not in points_by_id:
            errors.append(f"serial track holds unknown collision point {ref!r}")

    lanes = lanes_doc.get("lanes") or []
    write_sets: dict[str, set[str]] = {}
    seen_seams: dict[str, str] = {}
    for lane in lanes:
        lane_id = lane.get("id")
        if not lane_id:
            errors.append(f"lane without an id: {lane!r}")
            continue
        if lane_id in write_sets:
            errors.append(f"duplicate lane id: {lane_id}")
        held = set(lane.get("collisions") or [])
        for ref in held:
            if ref not in points_by_id:
                errors.append(f"lane {lane_id}: unknown collision point {ref!r}")
        lane_seams = lane.get("seams") or []
        if lane.get("scope") and len(lane_seams) != 1:
            errors.append(f"lane {lane_id}: a scope refinement needs exactly one seam")
        write: set[str] = set()
        for seam_id in lane_seams:
            if seam_id not in seams_by_id:
                errors.append(f"lane {lane_id}: unknown seam {seam_id!r}")
                continue
            # A seam may serve several lanes only when every lane holding it
            # narrows it with its own scope (per-store ops lanes are the
            # standing example); the write-set check then arbitrates.
            if seam_id in seen_seams and not (lane.get("scope") and seen_seams[seam_id]):
                errors.append(f"seam {seam_id} is in two lanes without scope refinements: {seen_seams[seam_id]} and {lane_id}")
            seen_seams[seam_id] = bool(lane.get("scope"))
            seam = seams_by_id[seam_id]
            grade, lanes_field = seam.get("grade"), seam.get("lanes") or ""
            if grade == "single-owner":
                errors.append(f"lane {lane_id}: seam {seam_id} is single-owner and never lanes")
            if grade == "unverifiable":
                errors.append(f"lane {lane_id}: seam {seam_id} is unverifiable; no lanes until that changes")
            if lanes_field.startswith("blocked:"):
                errors.append(f"lane {lane_id}: seam {seam_id} is {lanes_field}")
            if grade == "lane-safe" and lanes_field != "open":
                errors.append(f"lane {lane_id}: lane-safe seam {seam_id} is not open ({lanes_field})")
            if grade == "leaky":
                for ref in seam.get("collisions") or []:
                    if ref not in held and ref not in serial:
                        errors.append(
                            f"lane {lane_id}: leaky seam {seam_id} needs collision point {ref} "
                            "assigned to the lane or the serial track"
                        )
            if lane.get("scope"):
                write |= {p for p in lane["scope"] if is_virtual(p)}
                write |= expand([p for p in lane["scope"] if not is_virtual(p)], files)
            else:
                write |= seam_files(seam, files)
                write |= seam_virtual_scopes(seam)
        for ref in held:
            if ref in points_by_id:
                write |= collision_files(points_by_id[ref], seams_by_id, files)
        write_sets[lane_id] = write

    lane_ids = sorted(write_sets)
    for index, first in enumerate(lane_ids):
        for second in lane_ids[index + 1 :]:
            overlap = write_sets[first] & write_sets[second]
            if overlap:
                sample = ", ".join(sorted(overlap)[:5])
                errors.append(
                    f"lanes {first} and {second} have overlapping write sets "
                    f"({len(overlap)} paths, e.g. {sample})"
                )
    return errors


def manifest_hash(path: Path) -> str:
    return "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()


def tracked_files(root: Path) -> list[str]:
    result = subprocess.run(
        ["git", "ls-files"], cwd=root, check=True, capture_output=True, text=True
    )
    return [line for line in result.stdout.splitlines() if line]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path.cwd())
    parser.add_argument("--manifest", type=Path, default=None)
    parser.add_argument("--files-from", type=Path, default=None, help="file with one tracked path per line (tests)")
    parser.add_argument("--lanes", type=Path, default=None, help="a lane-set YAML to check against the dispatcher rules")
    parser.add_argument("--hash", action="store_true", help="print the manifest content hash and stop")
    args = parser.parse_args(argv)

    manifest_path = args.manifest or args.root / "seams.yaml"
    if args.hash:
        print(manifest_hash(manifest_path))
        return 0
    try:
        manifest = load_manifest(manifest_path.read_text())
    except (OSError, ValueError) as error:
        print(f"seams: cannot load {manifest_path}: {error}", file=sys.stderr)
        return 1
    if args.files_from:
        files = [line for line in args.files_from.read_text().splitlines() if line]
    else:
        files = tracked_files(args.root)
    justfile = args.root / "justfile"
    recipes = just_recipes(justfile.read_text()) if justfile.exists() else set()

    errors, warnings = validate(manifest, files, recipes)
    for warning in warnings:
        print(f"warning: {warning}")
    if args.lanes:
        errors += check_lanes(manifest, files, load_manifest(args.lanes.read_text()))
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    if errors:
        print(f"seams: {len(errors)} error(s) over {len(files)} tracked paths", file=sys.stderr)
        return 1
    print(f"seams: ok — {len(files)} tracked paths, each owned by exactly one seam; manifest {manifest_hash(manifest_path)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
