"""Offline deployment isolation and GPU admission; never contact Modal or load models."""

import ast
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

import service


def test_deployment_import_needs_only_the_modal_client(tmp_path: Path) -> None:
    # Import the real SDK first, then make remote-image dependencies unavailable.
    # A fresh interpreter avoids already-imported test dependencies masking a leak.
    script = """
import builtins
import sys
def deny_network(event, args):
    if event in {"socket.connect", "socket.getaddrinfo"}:
        raise AssertionError("offline import attempted network access")
sys.addaudithook(deny_network)
import modal
original = builtins.__import__
blocked = {"fastapi", "numpy", "tokenizers", "huggingface_hub", "onnxruntime", "zstandard"}
def isolated(name, *args, **kwargs):
    if name.split(".")[0] in blocked:
        raise ModuleNotFoundError(name)
    return original(name, *args, **kwargs)
builtins.__import__ = isolated
import modal_worker
assert modal_worker.app.name == "mash-embeddings"
"""
    subprocess.run(
        [sys.executable, "-c", script],
        cwd=Path(__file__).parent,
        check=True,
        env={"MODAL_CONFIG_PATH": str(tmp_path / "absent-modal.toml")},
    )


def test_modal_edge_requires_authentication_and_disables_retries() -> None:
    # These are remote platform declarations; local ASGI handler tests cannot
    # prove Modal's edge authentication, so check the actual decorator arguments.
    tree = ast.parse(Path(__file__).with_name("modal_worker.py").read_text())
    settings = {
        node.func.attr: {
            kw.arg: ast.literal_eval(kw.value)
            for kw in node.keywords
            if kw.arg
            in {
                "requires_proxy_auth",
                "method",
                "retries",
                "max_containers",
                "min_containers",
                "timeout",
                "max_inputs",
            }
        }
        for node in ast.walk(tree)
        if isinstance(node, ast.Call)
        and isinstance(node.func, ast.Attribute)
        and node.func.attr in {"cls", "fastapi_endpoint", "concurrent"}
    }
    assert settings["fastapi_endpoint"] == {"method": "POST", "requires_proxy_auth": True}
    assert settings["cls"] == {
        "timeout": 120,
        "max_containers": 1,
        "min_containers": 0,
        "retries": 0,
    }
    assert settings["concurrent"]["max_inputs"] == 2


@pytest.mark.parametrize(
    "available, active",
    [
        (["CPUExecutionProvider"], "CPUExecutionProvider"),
        ([service.CUDA], "CPUExecutionProvider"),
    ],
)
def test_cloud_engine_refuses_missing_or_failed_cuda(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
    available: list[str],
    active: str,
) -> None:
    fallback_calls: list[bool] = []
    session = SimpleNamespace(
        get_providers=lambda: [active],
        disable_fallback=lambda: fallback_calls.append(True),
    )
    runtime = SimpleNamespace(
        get_available_providers=lambda: available,
        SessionOptions=lambda: None,
        InferenceSession=lambda *args, **kwargs: session,
    )
    monkeypatch.setitem(sys.modules, "onnxruntime", runtime)
    with pytest.raises(RuntimeError, match="CUDA"):
        service.load_engine(tmp_path)
    assert not fallback_calls


def test_cloud_engine_disables_cpu_fallback_before_warmup(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    events: list[str] = []
    session = SimpleNamespace(
        get_providers=lambda: [service.CUDA],
        disable_fallback=lambda: events.append("fallback-disabled"),
    )
    runtime = SimpleNamespace(
        get_available_providers=lambda: [service.CUDA],
        SessionOptions=lambda: None,
        InferenceSession=lambda *args, **kwargs: session,
    )
    monkeypatch.setitem(sys.modules, "onnxruntime", runtime)
    monkeypatch.setattr(service, "load_tokenizer", lambda root: object())
    monkeypatch.setattr(service, "embed", lambda *args: events.append("warmup"))
    engine = service.load_engine(tmp_path)
    assert engine.provider == service.CUDA
    assert engine.session is session
    assert events == ["fallback-disabled", "warmup"]
