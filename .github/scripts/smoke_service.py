"""A disposable Mash process for binary smoke tests, using explicit test backends.

This module uses only the standard library because release jobs run it before
installing any Python packages. Each process owns a distinct history group.
"""

from __future__ import annotations

import json
import os
import socket
import subprocess
import time
import urllib.error
import urllib.request
import uuid
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

TOKEN = "mash-disposable-smoke-test-token-only"

# How long a starting server may take to answer. It binds its port only after
# it has migrated the history database and set up its Qdrant collections, and
# on a slow CI runner Qdrant alone has taken 16-43 s to create one collection;
# a minute was not enough. The wait still ends: a server that exits, refuses
# the token or is still silent after this long fails with its log.
READY_SECONDS = 180
# Answers that no amount of waiting changes: the token or the route is wrong.
REFUSED = (401, 403, 404)
LOG_TAIL_LINES = 40


def environment() -> dict[str, str]:
    return {**os.environ, "MASH_SMOKE_TOKEN": TOKEN, "MASH_USAGE": "0"}


def command(binary: Path, root: Path, *arguments: str) -> dict:
    """Run the client against the configuration owned by this smoke test."""
    result = subprocess.run(
        [
            str(binary),
            "--config",
            str(root / "config.toml"),
            "--models-dir",
            str(root / "models"),
            *arguments,
        ],
        capture_output=True,
        text=True,
        encoding="utf-8",
        env=environment(),
        timeout=300,
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"mash {' '.join(arguments)} failed ({result.returncode}):\n"
            f"{result.stdout}\n{result.stderr}"
        )
    lines = [line for line in result.stdout.splitlines() if line.strip()]
    return json.loads(lines[-1])


def log_tail(log_path: Path) -> str:
    lines = log_path.read_text(encoding="utf-8", errors="replace").splitlines()
    return "\n".join(lines[-LOG_TAIL_LINES:])


def wait_until_ready(
    process: subprocess.Popen[bytes], address: str, log_path: Path
) -> None:
    """Wait for the server's first answer, failing with its log when it cannot."""
    started = time.monotonic()
    deadline = started + READY_SECONDS
    last = "no attempt yet"
    while True:
        if process.poll() is not None:
            raise RuntimeError(
                f"Mash smoke service exited ({process.returncode}) before it "
                f"answered; its log ends:\n{log_tail(log_path)}"
            )
        request = urllib.request.Request(
            f"{address}/v1/freshness",
            headers={"Authorization": f"Bearer {TOKEN}"},
        )
        try:
            with urllib.request.urlopen(request, timeout=2):
                return
        except urllib.error.HTTPError as error:
            last = f"HTTP {error.code}"
            if error.code in REFUSED:
                raise RuntimeError(
                    f"Mash smoke service answered {last}; its log ends:\n"
                    f"{log_tail(log_path)}"
                ) from None
        except (urllib.error.URLError, TimeoutError, ConnectionError) as error:
            last = str(getattr(error, "reason", error))
        if time.monotonic() >= deadline:
            raise RuntimeError(
                f"Mash smoke service did not become ready within {READY_SECONDS} s "
                f"(last answer: {last}); its log ends:\n{log_tail(log_path)}"
            )
        time.sleep(0.25)


@dataclass(frozen=True)
class Service:
    address: str
    group: str

    def client_configuration(self) -> str:
        return (
            "[server]\n"
            f"api_url={json.dumps(self.address)}\n"
            f"group_id={json.dumps(self.group)}\n"
            "node_id='machine'\ntoken_env='MASH_SMOKE_TOKEN'\n"
        )


@contextmanager
def running(binary: Path, root: Path) -> Iterator[Service]:
    """Serve until the caller finishes, terminating our child on every exit."""
    for variable in (
        "MASH_TEST_POSTGRES_URL",
        "MASH_TEST_ANALYTICS_POSTGRES_URL",
        "MASH_TEST_QDRANT_URL",
        "MASH_TEST_QDRANT_GRPC_URL",
    ):
        if not os.environ.get(variable):
            raise RuntimeError(f"{variable} must name a disposable test backend")
    server = binary.with_name(f"mash-server{binary.suffix}")
    root.mkdir(parents=True, exist_ok=True)
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]
    group = f"smoke-{uuid.uuid4().hex}"
    address = f"http://127.0.0.1:{port}"
    configuration = root / "server.toml"
    configuration.write_text(
        "version=1\n"
        f"listen='127.0.0.1:{port}'\n"
        f"data_dir={json.dumps(str(root / 'data'))}\n"
        "database_url_env='MASH_TEST_POSTGRES_URL'\n"
        "analytics_database_url_env='MASH_TEST_ANALYTICS_POSTGRES_URL'\n"
        "qdrant_url_env='MASH_TEST_QDRANT_URL'\n"
        "qdrant_grpc_url_env='MASH_TEST_QDRANT_GRPC_URL'\n"
        "[views.build]\nrepresentations='lexical-only'\n"
        f"[[nodes]]\ngroup_id='{group}'\n"
        "node_id='machine'\ntoken_env='MASH_SMOKE_TOKEN'\n",
        encoding="utf-8",
    )
    log_path = root / "server.log"
    with log_path.open("w", encoding="utf-8") as log:
        process = subprocess.Popen(
            [str(server), "--server-config", str(configuration)],
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=subprocess.STDOUT,
            env=environment(),
        )
        try:
            wait_until_ready(process, address, log_path)
            yield Service(address, group)
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=10)
