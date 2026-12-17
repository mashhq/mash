#!/usr/bin/env python3
"""Renumber only unpublished branch migrations before land rebases them.

This git plumbing helper uses the system Python like worktree.sh's other checks;
it must run before dependency installation. SQL bytes are never changed. Rebuild
the branch's linear commits, rather than adding a tip rename that would replay
the obsolete names during rebase. Git's reflog retains the original branch tip.
MASH_LAND_ARTIFACTS selects a private work directory outside the checkout;
otherwise use Mash's artifact directory here, or the user's cache elsewhere.
"""

from __future__ import annotations

import hashlib
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

DIRECTORY = "crates/mash-history/migrations"
PINS = "crates/mash-history/released-migrations.sha384"
NAME = re.compile(r"([0-9]+)_(.+)\.sql\Z")
PIN = re.compile(r"([0-9a-f]{96})  ([0-9]+_.+\.sql)\Z")


def git(
    *args: str, data: bytes | None = None, env: dict[str, str] | None = None
) -> bytes:
    return subprocess.run(
        ["git", *args], input=data, capture_output=True, check=True, env=env
    ).stdout


def pins(data: bytes) -> dict[str, str]:
    result: dict[str, str] = {}
    for line in data.decode().splitlines():
        match = PIN.fullmatch(line)
        if not match or match[2] in result:
            raise ValueError("malformed or duplicate migration pin")
        result[match[2]] = match[1]
    return result


def encode(values: dict[str, str]) -> bytes:
    return "".join(
        f"{checksum}  {name}\n" for name, checksum in values.items()
    ).encode()


def migrations(revision: str) -> dict[str, bytes]:
    names = (
        git("ls-tree", "--name-only", revision, f"{DIRECTORY}/").decode().splitlines()
    )
    result = {}
    numbers: set[int] = set()
    for path in names:
        name = path.removeprefix(f"{DIRECTORY}/")
        match = NAME.fullmatch(name)
        if not match or int(match[1]) in numbers:
            raise ValueError(
                f"{revision}: invalid or duplicate migration number: {name}"
            )
        numbers.add(int(match[1]))
        result[name] = git("show", f"{revision}:{path}")
    return result


def validated(revision: str) -> dict[str, bytes]:
    files = migrations(revision)
    if not files and not git("ls-tree", "--name-only", revision, PINS).strip():
        return files
    expected = pins(git("show", f"{revision}:{PINS}"))
    actual = {name: hashlib.sha384(sql).hexdigest() for name, sql in files.items()}
    if expected != actual:
        raise ValueError(f"{revision}: migration files and checksum pins differ")
    return files


def immutable(earlier: dict[str, bytes], later: dict[str, bytes]) -> None:
    for name, sql in earlier.items():
        if later.get(name) != sql:
            raise ValueError(f"released migration changed or removed: {name}")


def artifact_root() -> Path:
    scratch = Path("/home/james/scratch/mash-artifacts")
    default = (
        scratch
        if scratch.is_dir()
        else Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "mash"
    )
    root = Path(
        os.environ.get("MASH_LAND_ARTIFACTS", default / "land-migrations")
    ).resolve()
    checkout = Path(git("rev-parse", "--show-toplevel").decode().strip()).resolve()
    if root.is_relative_to(checkout):
        raise ValueError("migration work artifacts must be outside the checkout")
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    if root.stat().st_mode & 0o077:
        raise ValueError("migration artifact directory must be private (mode 0700)")
    return root


def prepare(main: str) -> None:
    head = git("rev-parse", "HEAD").decode().strip()
    base = git("merge-base", head, main).decode().strip()
    original, incoming, current = validated(base), validated(main), validated(head)
    immutable(original, incoming)
    immutable(original, current)
    shared = {name for name, sql in current.items() if incoming.get(name) == sql}
    added = sorted(
        set(current) - set(original) - shared,
        key=lambda name: int(name.split("_")[0]),
    )
    maximum = max((int(name.split("_")[0]) for name in incoming), default=0)
    if not any(int(name.split("_")[0]) <= maximum for name in added):
        return
    commits = git("rev-list", "--reverse", f"{base}..{head}").decode().splitlines()
    # Refuse merges and released branch commits before creating objects or moving
    # a ref. Their ancestry/release promises require a person's decision.
    trees: dict[str, dict[str, bytes]] = {}
    for commit in commits:
        if len(git("rev-list", "--parents", "-n", "1", commit).split()) != 2:
            raise ValueError(
                "automatic migration renumbering requires linear branch history"
            )
        if git("tag", "--contains", commit).strip():
            raise ValueError(
                "branch commit is tagged; refusing to renumber released migrations"
            )
        if b"\ngpgsig " in git("cat-file", "commit", commit).split(b"\n\n", 1)[0]:
            raise ValueError(
                "signed branch commit requires manual migration renumbering"
            )
        trees[commit] = validated(commit)
        immutable(original, trees[commit])
        if set(trees[commit]) - set(original) - set(added) - shared:
            raise ValueError(
                "branch removed an intermediate migration; resolve its history manually"
            )
    renamed = {
        name: f"{maximum + offset}_{name.split('_', 1)[1]}"
        for offset, name in enumerate(added, 1)
    }
    untracked = set(
        git("ls-files", "--others", "--exclude-standard", "-z").decode().split("\0")
    )
    if untracked & {f"{DIRECTORY}/{name}" for name in renamed.values()}:
        raise ValueError("an untracked file occupies a renumbered migration path")
    parent = base
    with tempfile.TemporaryDirectory(
        prefix="rewrite-", dir=artifact_root()
    ) as temporary:
        env = dict(os.environ, GIT_INDEX_FILE=str(Path(temporary) / "index"))
        for commit in commits:
            git("read-tree", commit, env=env)
            values = pins(git("show", f"{commit}:{PINS}"))
            for old in renamed:
                if old in trees[commit]:
                    git("update-index", "--force-remove", f"{DIRECTORY}/{old}", env=env)
            for old, new in renamed.items():
                if old not in trees[commit]:
                    continue
                blob = git("rev-parse", f"{commit}:{DIRECTORY}/{old}").decode().strip()
                git(
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    f"100644,{blob},{DIRECTORY}/{new}",
                    env=env,
                )
            data = encode(
                {renamed.get(name, name): checksum for name, checksum in values.items()}
            )
            blob = git("hash-object", "-w", "--stdin", data=data).decode().strip()
            git(
                "update-index", "--add", "--cacheinfo", f"100644,{blob},{PINS}", env=env
            )
            tree = git("write-tree", env=env).decode().strip()
            raw = git("cat-file", "commit", commit)
            headers, message = raw.split(b"\n\n", 1)
            metadata = dict(env)
            for line in headers.splitlines():
                if line.startswith((b"author ", b"committer ")):
                    role, identity = line.decode().split(" ", 1)
                    match = re.fullmatch(r"(.*) <(.*)> ([0-9]+ [+-][0-9]{4})", identity)
                    if not match:
                        raise ValueError(f"invalid commit identity: {commit}")
                    prefix = f"GIT_{role.upper()}"
                    metadata.update(
                        {
                            f"{prefix}_NAME": match[1],
                            f"{prefix}_EMAIL": match[2],
                            f"{prefix}_DATE": match[3],
                        }
                    )
            parent = (
                git("commit-tree", tree, "-p", parent, data=message, env=metadata)
                .decode()
                .strip()
            )
    git(
        "update-ref",
        "-m",
        "land: renumber unpublished migrations",
        "HEAD",
        parent,
        head,
    )
    git("reset", "--hard", parent)
    for old, new in renamed.items():
        print(f"Renumbered unpublished migration {old} -> {new}", file=sys.stderr)


def resolve() -> None:
    base, ours, theirs = (pins(git("show", f":{stage}:{PINS}")) for stage in (1, 2, 3))
    for name, checksum in base.items():
        if ours.get(name) != checksum or theirs.get(name) != checksum:
            raise ValueError(f"rebase changed an existing migration pin: {name}")
    for name in set(ours) & set(theirs):
        if ours[name] != theirs[name]:
            raise ValueError(f"conflicting migration pin: {name}")
    Path(PINS).write_bytes(encode(ours | theirs))
    git("add", "--", PINS)


def main() -> int:
    try:
        match sys.argv[1:]:
            case ["prepare", revision]:
                prepare(revision)
            case ["resolve"]:
                resolve()
            case ["verify", revision]:
                immutable(validated(revision), validated("HEAD"))
            case _:
                raise ValueError("expected prepare REV, resolve, or verify REV")
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        print(f"land migrations: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
