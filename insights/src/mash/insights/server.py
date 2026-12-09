"""The analytical runtime as a private HTTP worker for a Mash server.

A Mash server forwards a client's request here when that client has no local
``mash-insights``. The contract is the one-request process protocol unchanged:
the body is the request, the answer is its success or failure envelope. Each
request runs in a worker process forked from a warm parent, started with the
server, that has already imported the numerical libraries and compiled the
clustering kernels. So a request starts quickly, can be stopped at its
deadline, and returns its memory when it ends.

The server authenticates the machine and names the group whose saved reports
the request may touch. Where only the server can reach the worker (the Compose
stack's internal network) the worker authenticates nobody. Where every program
on the computer can (a loopback port), ``MASH_INSIGHTS_TOKEN`` holds a token
only the server also has, and every request but the health check must carry it.
"""

import hmac
import multiprocessing
import os
import re
import tempfile
import threading
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from multiprocessing import forkserver
from multiprocessing.connection import Connection
from pathlib import Path
from typing import cast

import orjson

from .__main__ import MAX_INPUT_BYTES, respond
from .models import Error, Failure

# Set, it names the bearer token every request must carry.
TOKEN_VARIABLE = "MASH_INSIGHTS_TOKEN"
REPORTS_HEADER = "x-mash-reports"
TIMEOUT_HEADER = "x-mash-timeout-ms"
# One group's saved reports: the server sends a hash, never a name or a path.
REPORTS_NAME = re.compile(r"[0-9a-f]{64}")
MAX_TIMEOUT_MS = 150_000
DEFAULT_TIMEOUT_MS = 30_000
# Numerical work is memory-bound; more at once only makes each slower.
CONCURRENT = 2
QUEUE_SECONDS = 30
PRELOAD = [
    "mash.insights.__main__",
    "numpy",
    "sklearn",
    "umap",
    "altair",
    "vl_convert",
    "mash.insights.warm",
]


def _failure(code: str, message: str) -> bytes:
    return (
        orjson.dumps(Failure(error=Error(code=code, message=message)).model_dump())
        + b"\n"
    )


def _work(request: Path, reports_dir: Path, answer: Connection) -> None:
    """One request, in its own process: read it, answer it, leave."""
    try:
        answer.send_bytes(respond(request.read_bytes(), reports_dir))
    finally:
        answer.close()


class Worker:
    """Runs each request in a killable process, a bounded number at a time."""

    def __init__(self, reports_root: Path) -> None:
        self.reports_root = reports_root
        # Importing UMAP starts Numba's threading layer in the fork server, and
        # the fork server takes this environment when it starts. Without TBB,
        # Numba's default is GNU OpenMP, which terminates a forked worker at its
        # first parallel kernel; "forksafe" is TBB or else Numba's workqueue.
        os.environ["NUMBA_THREADING_LAYER"] = "forksafe"
        self.context = multiprocessing.get_context("forkserver")
        self.context.set_forkserver_preload(PRELOAD)
        self.capacity = threading.BoundedSemaphore(CONCURRENT)

    def start(self) -> None:
        """Start the fork server now, so its preloads are ready for requests."""
        forkserver.ensure_running()

    def run(self, request: Path, reports: str, timeout_ms: int) -> bytes:
        if not self.capacity.acquire(timeout=QUEUE_SECONDS):
            return _failure("busy", "Mash Insights is busy. Try again shortly.")
        try:
            reports_dir = self.reports_root / reports
            reports_dir.mkdir(parents=True, exist_ok=True)
            receiving, sending = self.context.Pipe(duplex=False)
            process = self.context.Process(
                target=_work, args=(request, reports_dir, sending), daemon=True
            )
            process.start()
            sending.close()
            try:
                if not receiving.poll(timeout_ms / 1000):
                    return _failure(
                        "deadline", "Analysis exceeded its execution deadline."
                    )
                return receiving.recv_bytes()
            except EOFError:
                return _failure(
                    "worker_failed", "The analytical worker stopped unexpectedly."
                )
            finally:
                receiving.close()
                if process.is_alive():
                    process.kill()
                process.join()
        finally:
            self.capacity.release()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    @property
    def owner(self) -> "Server":
        return cast("Server", self.server)

    def log_message(self, format: str, *args: object) -> None:  # noqa: A002
        """Requests carry history; nothing about them is logged."""

    def _send(self, status: HTTPStatus, body: bytes) -> None:
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _refused(self) -> bool:
        """Answer 401 unless the request carries the server's token."""
        token = self.owner.token
        if token is None:
            return False
        given = self.headers.get("authorization", "")
        if hmac.compare_digest(given.encode(), b"Bearer " + token):
            return False
        # Any body is unread, so this connection cannot be used again.
        self.close_connection = True
        self._send(
            HTTPStatus.UNAUTHORIZED,
            _failure("unauthorized", "This request carries no valid token."),
        )
        return True

    def do_GET(self) -> None:  # noqa: N802
        if self.path == "/healthz":
            self._send(HTTPStatus.OK, b'{"ok":true}\n')
        elif not self._refused():
            self._send(HTTPStatus.NOT_FOUND, _failure("not_found", "Unknown route."))

    def do_POST(self) -> None:  # noqa: N802
        if self._refused():
            return
        if self.path != "/run":
            self._send(HTTPStatus.NOT_FOUND, _failure("not_found", "Unknown route."))
            return
        reports = self.headers.get(REPORTS_HEADER, "")
        try:
            length = int(self.headers.get("content-length", ""))
            timeout_ms = int(self.headers.get(TIMEOUT_HEADER, DEFAULT_TIMEOUT_MS))
        except ValueError:
            length = timeout_ms = -1
        if (
            not REPORTS_NAME.fullmatch(reports)
            or not 0 < timeout_ms <= MAX_TIMEOUT_MS
            or length < 0
        ):
            # The body is unread, so this connection cannot be used again.
            self.close_connection = True
            self._send(
                HTTPStatus.BAD_REQUEST,
                _failure("invalid_request", "Request headers are not valid."),
            )
            return
        if length > MAX_INPUT_BYTES:
            self.close_connection = True
            self._send(
                HTTPStatus.REQUEST_ENTITY_TOO_LARGE,
                _failure("input_too_large", "Request exceeds 257 MiB."),
            )
            return
        with tempfile.NamedTemporaryFile(dir=self.owner.spool) as spooled:
            remaining = length
            while remaining:
                chunk = self.rfile.read(min(remaining, 1024 * 1024))
                if not chunk:
                    self.close_connection = True
                    return
                spooled.write(chunk)
                remaining -= len(chunk)
            spooled.flush()
            body = self.owner.worker.run(Path(spooled.name), reports, timeout_ms)
        self._send(HTTPStatus.OK, body)


class Server(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(
        self,
        address: tuple[str, int],
        reports_root: Path,
        token: str | None = None,
    ) -> None:
        super().__init__(address, Handler)
        self.token = token.encode() if token else None
        self.worker = Worker(reports_root)
        self.worker.start()
        self.spool = reports_root / ".spool"
        self.spool.mkdir(parents=True, exist_ok=True)


def serve(listen: str, reports_root: Path) -> None:
    host, _, port = listen.rpartition(":")
    if not host or not port.isdigit():
        raise SystemExit("--serve takes HOST:PORT")
    token = os.environ.get(TOKEN_VARIABLE)
    with Server((host, int(port)), reports_root, token) as server:
        server.serve_forever()
