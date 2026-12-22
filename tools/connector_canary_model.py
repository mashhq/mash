"""Loopback model responses for two real native-writer turns."""

import json  # The upstream model wire formats are JSON.
import re
from collections.abc import Generator, Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread

from connector_canary_read import SECOND, VALUE

FIXTURE_CHANNELS = frozenset(
    {
        "codex",
        "claude-code",
        "opencode-v1",
        "opencode",
        "antigravity-cli",
        "copilot-vscode",
    }
)
GEMINI_STREAM_PATH = re.compile(r"/v1beta/models/[\w.-]+:streamGenerateContent")
MAX_REQUEST = 2 * 1024 * 1024


def configure(channel: str, work: Path, env: dict[str, str], endpoint: str) -> None:
    if channel == "codex":
        home = Path(env["CODEX_HOME"])
        home.mkdir()
        (home / "config.toml").write_text(
            f"""
model = "gpt-5.4-mini"
model_provider = "fixture"
approval_policy = "never"
sandbox_mode = "read-only"
[model_providers.fixture]
name = "Canary fixture"
base_url = "{endpoint}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
""",
            encoding="utf-8",
        )
    elif channel == "claude-code":
        # The local endpoint does not authenticate. Bare mode expects a key.
        env.update(ANTHROPIC_API_KEY="canary-fixture", ANTHROPIC_BASE_URL=endpoint)
    elif channel == "antigravity-cli":
        env.update(GEMINI_API_KEY="canary-fixture", GOOGLE_GEMINI_BASE_URL=endpoint)
        directory = Path(env["HOME"]) / ".gemini" / "antigravity-cli"
        directory.mkdir(parents=True)
        (directory / "settings.json").write_text(
            '{"modelProvider":"gemini"}\n', encoding="utf-8"
        )
    else:
        env["OPENAI_API_KEY"] = "canary-fixture"
        base_url = {"baseURL": f"{endpoint}/v1"}
        provider = (
            {"provider": {"openai": {"options": base_url}}}
            if channel == "opencode-v1"
            else {"providers": {"openai": {"settings": base_url}}}
        )
        (work / "opencode.json").write_text(
            json.dumps(
                {
                    "permission": {"*": "deny", "read": "allow"},
                    "share": "disabled",
                    **provider,
                }
            ),
            encoding="utf-8",
        )


@dataclass
class Scenario:
    endpoint: str
    file: Path = Path("canary.txt")
    read_confirmed: bool = False


def responses_events(request: dict, scenario: Scenario) -> Iterator[dict]:
    items = request["input"]
    tool_results = [row for row in items if row.get("type") == "function_call_output"]
    if any(VALUE in json.dumps(row) for row in tool_results):
        scenario.read_confirmed = True
    resumed = any(SECOND in json.dumps(row) for row in items)
    tools = {row.get("name"): row for row in request.get("tools", [])}
    item = {
        "type": "message",
        "id": "msg_canary_resume" if resumed else "msg_canary_first",
        "role": "assistant",
        "status": "completed",
        "content": [{"type": "output_text", "text": VALUE, "annotations": []}],
    }
    if not tool_results and not resumed:
        if "exec_command" in tools:
            tool_name = "exec_command"
            arguments = {"cmd": "cat canary.txt"}
        elif "read" in tools:
            tool_name = "read"
            fields = tools["read"].get("parameters", {}).get("properties", {})
            arguments = {"path" if "path" in fields else "filePath": "canary.txt"}
        else:
            tool_name = None
        if tool_name:
            item = {
                "type": "function_call",
                "id": "fc_canary",
                "call_id": "call_canary",
                "name": tool_name,
                "arguments": json.dumps(arguments),
                "status": "completed",
            }
    response = {
        "id": "resp_canary",
        "created_at": 1,
        "object": "response",
        "status": "completed",
        "model": request["model"],
        "output": [item],
        "usage": {
            "input_tokens": 10,
            "output_tokens": 10,
            "total_tokens": 20,
            "input_tokens_details": {"cached_tokens": 0},
            "output_tokens_details": {"reasoning_tokens": 0},
        },
    }
    yield {"type": "response.created", "response": {**response, "output": []}}
    yield {"type": "response.output_item.added", "output_index": 0, "item": item}
    if item["type"] == "message":
        yield {
            "type": "response.output_text.delta",
            "output_index": 0,
            "content_index": 0,
            "item_id": item["id"],
            "delta": VALUE,
        }
    yield {"type": "response.output_item.done", "output_index": 0, "item": item}
    yield {"type": "response.completed", "response": response}


def messages_events(request: dict, scenario: Scenario) -> Iterator[dict]:
    messages = request["messages"]
    results = [
        block
        for message in messages
        for block in message["content"]
        if isinstance(block, dict) and block.get("type") == "tool_result"
    ]
    if any(VALUE in json.dumps(row) for row in results):
        scenario.read_confirmed = True
    resumed = SECOND in json.dumps(messages)
    tool_call = not results and not resumed and bool(request.get("tools"))
    block = {"type": "text", "text": ""}
    delta = {"type": "text_delta", "text": VALUE}
    if tool_call:
        block = {"type": "tool_use", "id": "toolu_canary", "name": "Read", "input": {}}
        delta = {
            "type": "input_json_delta",
            "partial_json": '{"file_path":"canary.txt"}',
        }
    yield {
        "type": "message_start",
        "message": {
            "id": "msg_canary_resume" if resumed else "msg_canary_first",
            "type": "message",
            "role": "assistant",
            "content": [],
            "model": request["model"],
            "stop_reason": None,
            "stop_sequence": None,
            "usage": {"input_tokens": 10, "output_tokens": 10},
        },
    }
    yield {"type": "content_block_start", "index": 0, "content_block": block}
    yield {"type": "content_block_delta", "index": 0, "delta": delta}
    yield {"type": "content_block_stop", "index": 0}
    yield {
        "type": "message_delta",
        "delta": {"stop_reason": "tool_use" if tool_call else "end_turn"},
        "usage": {"output_tokens": 10},
    }
    yield {"type": "message_stop"}


def gemini_events(request: dict, scenario: Scenario) -> Iterator[dict]:
    parts = [part for turn in request["contents"] for part in turn["parts"]]
    results = [part["functionResponse"] for part in parts if "functionResponse" in part]
    if any(VALUE in json.dumps(row) for row in results):
        scenario.read_confirmed = True
    resumed = any(SECOND in part.get("text", "") for part in parts)
    tools = {
        tool["name"]
        for group in request.get("tools", [])
        for tool in group.get("functionDeclarations", [])
    }
    part = {"text": VALUE}
    if not results and not resumed and "read_file" in tools:
        part = {
            "functionCall": {
                "name": "read_file",
                "args": {"Path": str(scenario.file)},
            }
        }
    yield {
        "candidates": [
            {"content": {"role": "model", "parts": [part]}, "finishReason": "STOP"}
        ],
        "usageMetadata": {
            "promptTokenCount": 10,
            "candidatesTokenCount": 10,
            "totalTokenCount": 20,
        },
    }


@contextmanager
def fixture_model(file: Path) -> Generator[Scenario]:
    scenario = Scenario("", file)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: object) -> None:
            pass

        def do_POST(self) -> None:
            path = self.path.partition("?")[0]
            if path == "/v1/messages":
                respond = messages_events
            elif path == "/v1/responses":
                respond = responses_events
            elif GEMINI_STREAM_PATH.fullmatch(path):
                respond = gemini_events
            else:
                self.send_error(404)
                return
            try:
                length = int(self.headers.get("Content-Length", "0"))
                if not 0 < length <= MAX_REQUEST:
                    self.send_error(413)
                    return
                request = json.loads(self.rfile.read(length))
                events = list(respond(request, scenario))
            except (ValueError, KeyError, TypeError, AttributeError):
                self.send_error(400)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            for event in events:
                heading = f"event: {event['type']}\n" if path == "/v1/messages" else ""
                self.wfile.write(f"{heading}data: {json.dumps(event)}\n\n".encode())

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        scenario.endpoint = f"http://127.0.0.1:{server.server_port}"
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield scenario
        finally:
            server.shutdown()
            thread.join()
