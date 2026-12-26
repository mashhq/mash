"""Self-registration for the built-in connectors.

Each connector module registers the names it serves at import time
with :func:`register`. :func:`load` imports every module in this
package once, so a connector is added by writing a module that
registers itself - no central table to edit. The parity harness and
the ``python -m mash.connectors <name>`` dispatcher both read the
registry; neither keeps its own list.
"""

from __future__ import annotations

import importlib
import pkgutil
from collections.abc import Callable
from dataclasses import dataclass


@dataclass(frozen=True)
class ConnectorSpec:
    """One servable connector: its harness name, module, Rust baseline."""

    name: str
    module: str
    rust_provider: str

    def load_main(self) -> Callable[[], None]:
        """Import the connector module and return its serve entry point."""

        module = importlib.import_module(self.module)
        main = getattr(module, "main", None)
        if not callable(main):
            raise TypeError(f"{self.module} does not define a callable main()")
        return main


_SPECS: dict[str, ConnectorSpec] = {}
_LOADED = False


def register(name: str, *, module: str, rust_provider: str) -> None:
    """Register one connector name; connector modules call this at import."""

    if name in _SPECS:
        raise ValueError(f"connector {name!r} is already registered")
    _SPECS[name] = ConnectorSpec(name=name, module=module, rust_provider=rust_provider)


def load() -> dict[str, ConnectorSpec]:
    """Import every package module once and return the registered specs."""

    global _LOADED
    if not _LOADED:
        import mash.connectors as package

        for info in pkgutil.iter_modules(package.__path__):
            if info.name not in ("registry", "__main__"):
                importlib.import_module(f"mash.connectors.{info.name}")
        _LOADED = True
    return dict(_SPECS)
