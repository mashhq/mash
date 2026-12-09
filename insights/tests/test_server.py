import http.client
import multiprocessing
import threading

import orjson
import pytest

from mash.insights import server as worker

REPORTS = "a" * 64


@pytest.fixture
def served(tmp_path):
    server = worker.Server(("127.0.0.1", 0), tmp_path)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    yield server
    server.shutdown()
    server.server_close()
    thread.join()


def post(
    served,
    request,
    *,
    reports=REPORTS,
    timeout_ms="30000",
    path="/run",
    authorization=None,
):
    connection = http.client.HTTPConnection(*served.server_address, timeout=60)
    headers = {worker.TIMEOUT_HEADER: timeout_ms}
    if authorization is not None:
        headers["authorization"] = authorization
    if reports is not None:
        headers[worker.REPORTS_HEADER] = reports
    connection.request("POST", path, body=orjson.dumps(request), headers=headers)
    response = connection.getresponse()
    body = orjson.loads(response.read())
    connection.close()
    return response.status, body


def test_health_needs_no_request(served):
    connection = http.client.HTTPConnection(*served.server_address, timeout=10)
    connection.request("GET", "/healthz")
    response = connection.getresponse()
    assert (response.status, orjson.loads(response.read())) == (200, {"ok": True})


def test_chart_request_gets_the_process_protocols_answer(served, result_fixture):
    status, body = post(
        served,
        {
            "operation": "chart",
            "result": result_fixture(
                [("agent", "VARCHAR"), ("n", "BIGINT")],
                [["codex", 1], ["claude-code", 1]],
            ).model_dump(),
            "chart": {"type": "bar", "x": "agent", "y": "n"},
        },
    )
    assert status == 200
    assert body["ok"]
    assert body["result"]["visualization"]["type"] == "bar"


def test_invalid_request_is_a_failure_envelope(served):
    status, body = post(served, {"operation": "schema", "unknown": 1})
    assert status == 200
    assert body == {
        "ok": False,
        "error": {
            "code": "invalid_request",
            "message": "Request does not match the analytical protocol.",
        },
    }


def test_saved_reports_stay_in_the_named_groups_directory(served, tmp_path):
    status, body = post(
        served, {"operation": "report_inspect", "request": {"action": "list"}}
    )
    assert (status, body["ok"]) == (200, True)
    assert (tmp_path / REPORTS).is_dir()
    assert not (tmp_path / ("b" * 64)).exists()


@pytest.mark.parametrize(
    ("reports", "timeout_ms"),
    [
        (None, "30000"),
        ("../escape", "30000"),
        ("A" * 64, "30000"),
        (REPORTS, "0"),
        (REPORTS, "150001"),
        (REPORTS, "soon"),
    ],
)
def test_headers_must_name_a_group_and_a_bounded_deadline(served, reports, timeout_ms):
    status, body = post(
        served, {"operation": "schema"}, reports=reports, timeout_ms=timeout_ms
    )
    assert status == 400
    assert body["error"]["code"] == "invalid_request"


def test_unknown_route_is_refused(served):
    status, body = post(served, {"operation": "schema"}, path="/other")
    assert (status, body["error"]["code"]) == (404, "not_found")


@pytest.mark.filterwarnings("ignore:This process:DeprecationWarning")
def test_a_request_past_its_deadline_is_stopped(served, monkeypatch):
    def never(request, reports_dir, answer):
        threading.Event().wait()

    monkeypatch.setattr(worker, "_work", never)
    # A forked worker sees the replaced function; a forkserver's would not.
    served.worker.context = multiprocessing.get_context("fork")
    status, body = post(served, {"operation": "schema"}, timeout_ms="200")
    assert status == 200
    assert body["error"]["code"] == "deadline"


TOKEN = "f" * 64


@pytest.fixture
def guarded(tmp_path):
    server = worker.Server(("127.0.0.1", 0), tmp_path, TOKEN)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    yield server
    server.shutdown()
    server.server_close()
    thread.join()


UNAUTHORIZED = {
    "ok": False,
    "error": {
        "code": "unauthorized",
        "message": "This request carries no valid token.",
    },
}


@pytest.mark.parametrize(
    "authorization",
    [
        None,
        "",
        "Bearer",
        "Bearer " + "e" * 64,
        "Bearer " + TOKEN[:-1],
        "Bearer " + TOKEN + "f",
        "bearer " + TOKEN,
        "Basic " + TOKEN,
        TOKEN,
    ],
)
def test_a_guarded_worker_refuses_a_request_without_its_token(
    guarded, tmp_path, authorization
):
    request = {"operation": "report_inspect", "request": {"action": "list"}}
    status, body = post(guarded, request, authorization=authorization)
    assert (status, body) == (401, UNAUTHORIZED)
    # Refused before anything was read or done for it.
    assert not (tmp_path / REPORTS).exists()
    # An unknown route says no more without the token than a known one.
    status, body = post(
        guarded, request, path="/elsewhere", authorization=authorization
    )
    assert (status, body) == (401, UNAUTHORIZED)


def test_a_guarded_worker_answers_its_token_and_the_health_check(guarded, tmp_path):
    status, body = post(
        guarded,
        {"operation": "report_inspect", "request": {"action": "list"}},
        authorization="Bearer " + TOKEN,
    )
    assert (status, body["ok"]) == (200, True)
    assert (tmp_path / REPORTS).is_dir()
    # The owner of the service checks health without the token.
    connection = http.client.HTTPConnection(*guarded.server_address, timeout=10)
    connection.request("GET", "/healthz")
    response = connection.getresponse()
    assert (response.status, orjson.loads(response.read())) == (200, {"ok": True})
    connection.request("GET", "/elsewhere")
    response = connection.getresponse()
    assert response.status == 401
    connection.close()


def test_a_worker_without_a_token_is_unchanged(served):
    # The Compose stack: only the server reaches it, and it sends no token.
    assert served.token is None
    status, body = post(served, {"operation": "schema"}, authorization="Bearer x")
    assert (status, body["ok"]) == (200, True)


def test_serve_reads_the_token_from_its_environment(monkeypatch, tmp_path):
    made = {}

    class Recorded:
        def __init__(self, address, reports_root, token):
            made.update(address=address, token=token)

        def __enter__(self):
            return self

        def __exit__(self, *_):
            return False

        def serve_forever(self):
            return None

    monkeypatch.setattr(worker, "Server", Recorded)
    monkeypatch.setenv(worker.TOKEN_VARIABLE, TOKEN)
    worker.serve("127.0.0.1:8790", tmp_path)
    assert made == {"address": ("127.0.0.1", 8790), "token": TOKEN}
    monkeypatch.delenv(worker.TOKEN_VARIABLE)
    worker.serve("127.0.0.1:8790", tmp_path)
    assert made["token"] is None
