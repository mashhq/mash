"""Private inventory input for a Linux native-service rollout."""

import json
import re
from dataclasses import dataclass
from pathlib import Path

# This helper runs in Ansible's locked interpreter, which has no JSON or model
# dependencies beyond the standard library. Do not install packages on nodes.


@dataclass(frozen=True)
class Config:
    service: Path
    launch: Path
    releases: Path
    artifact_mash: Path
    artifact_server: Path
    revision: str
    watcher: str
    dashboards: tuple[str, ...]

    @classmethod
    def read(cls, path: Path) -> "Config":
        raw = path.read_bytes()
        if len(raw) > 16_384:
            raise ValueError("native rollout configuration is too large")
        value = json.loads(raw)
        names = {field for field in cls.__dataclass_fields__}
        if not isinstance(value, dict) or set(value) != names:
            raise ValueError("native rollout configuration has unexpected fields")
        paths: dict[str, Path] = {}
        for name in (
            "service",
            "launch",
            "releases",
            "artifact_mash",
            "artifact_server",
        ):
            item = value[name]
            if not isinstance(item, str) or not Path(item).is_absolute():
                raise ValueError(f"{name} must be an absolute path")
            paths[name] = Path(item)
        revision = value["revision"]
        if not isinstance(revision, str) or not re.fullmatch(r"[0-9a-f]{40}", revision):
            raise ValueError("native rollout requires a full commit ID")
        watcher, dashboards = value["watcher"], value["dashboards"]
        if not isinstance(watcher, str) or not isinstance(dashboards, list):
            raise TypeError("native rollout requires explicit supervisor units")
        if len(dashboards) > 8 or any(
            not isinstance(unit, str)
            or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_.@-]*\.service", unit)
            for unit in [watcher, *dashboards]
        ):
            raise ValueError("invalid native rollout supervisor unit")
        if len({watcher, *dashboards}) != 1 + len(dashboards):
            raise ValueError("duplicate native rollout supervisor unit")
        return cls(
            paths["service"],
            paths["launch"],
            paths["releases"],
            paths["artifact_mash"],
            paths["artifact_server"],
            revision,
            watcher,
            tuple(dashboards),
        )
