"""The connector registry: every built-in connector registers itself."""

import pytest

from mash.connectors.registry import load, register

EXPECTED = {
    "antigravity": ("mash.connectors.antigravity", "antigravity"),
    "claude": ("mash.connectors.claude", "claude-code"),
    "codex": ("mash.connectors.codex_combined", "codex"),
    "codex-rollouts": ("mash.connectors.codex", "codex"),
    "codex-store": ("mash.connectors.codex_store", "codex"),
    "copilot": ("mash.connectors.copilot_combined", "copilot"),
    "copilot-chat": ("mash.connectors.copilot_chat", "copilot"),
    "copilot-cli": ("mash.connectors.copilot_cli", "copilot"),
    "grok": ("mash.connectors.grok", "cursor"),
    "grok-build": ("mash.connectors.grok", "grok"),
    "opencode": ("mash.connectors.opencode", "opencode"),
}


def test_every_connector_registers_itself_on_load():
    specs = load()
    assert {
        name: (spec.module, spec.rust_provider) for name, spec in specs.items()
    } == EXPECTED


def test_registered_mains_are_callable():
    for spec in load().values():
        assert callable(spec.load_main())


def test_duplicate_registration_is_refused():
    load()
    with pytest.raises(ValueError, match="already registered"):
        register("opencode", module="mash.connectors.opencode", rust_provider="x")
