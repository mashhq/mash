#!/usr/bin/env python3
"""Stage the connector readers into the profile directory of every
target the current Cargo configuration will build for.

Readers are discovered relative to the test executable, and Cargo
places artifacts under a directory named for the target: the host
directory when no target is configured, the triple for a named
target, and the filename stem for a custom target JSON. The
effective target set is the union of CARGO_BUILD_TARGET and the
configured build.target (Cargo builds for both when both are set),
and the configured value is parsed as the TOML it is — resolving it
in shell kept misparsing valid configurations (arrays, commas
inside a path, `host-tuple` inside a filename).

Usage:
  stage-readers-for-build.py TARGET_DIR   stage for the effective set
  stage-readers-for-build.py --targets    print the resolved target
                                          values, one per line (empty
                                          when none is configured)
"""

import os
import subprocess
import sys
import tomllib


def configured_targets():
    out = subprocess.run(
        ["cargo", "-Z", "unstable-options", "config", "get", "build.target"],
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        return []
    value = out.stdout.strip().split("=", 1)[1].strip()
    parsed = tomllib.loads(f"value = {value}")["value"]
    values = parsed if isinstance(parsed, list) else [parsed]
    # Cargo trims the target it is given (and config get echoes an
    # env-provided value back unstripped), so normalize here and let
    # the union in effective_targets dedupe on the trimmed value.
    return [v.strip() for v in values]


def effective_targets():
    targets = configured_targets()
    env = os.environ.get("CARGO_BUILD_TARGET", "").strip()
    if env and env not in targets:
        targets.append(env)
    return targets


def host_triple():
    out = subprocess.run(["rustc", "-vV"], capture_output=True, text=True).stdout
    return next(
        line.split(": ", 1)[1] for line in out.splitlines() if line.startswith("host:")
    )


def resolved(target, host):
    return host if target == "host-tuple" else target


def segment(target, host):
    target = resolved(target, host)
    if target.endswith(".json"):
        return os.path.basename(target)[: -len(".json")]
    return target


def main():
    if sys.argv[1] == "--targets":
        host = host_triple()
        for target in sorted({resolved(t, host) for t in effective_targets()}):
            print(target)
        return
    target_dir = sys.argv[1]
    targets = effective_targets()
    if not targets:
        profiles = [os.path.join(target_dir, "debug")]
    else:
        host = host_triple()
        profiles = [
            os.path.join(target_dir, segment(target, host), "debug")
            for target in sorted(set(targets))
        ]
    for profile in profiles:
        subprocess.run(
            ["bash", "tools/stage-connector-readers.sh", "--profile", profile],
            check=True,
        )


if __name__ == "__main__":
    main()
