"""Retire a saved monthly writeup after moving its paid text into sections."""

from pathlib import Path

from ..reflection.history import PeriodHistory
from ..reflection.memory import MemoryRows
from ..reflection.service import forgotten, removed
from .document_models import Definition
from .reflections import ReflectionStore
from .section_store import SectionStore


def adopt(
    directory: Path,
    definition: Definition,
    history: PeriodHistory,
    memory: MemoryRows | None,
) -> None:
    old = ReflectionStore(directory, definition.scope)
    nodes = definition.scope.nodes
    # Lock ordering is old writeup, then sections. Section writes never take
    # the old lock. A concurrent read cannot retire an unfinished migration.
    with old.lock:
        saved = old.get(nodes, history.period)
        if saved is None:
            return
        if (
            saved.writeup.generated_by.via == "mashy"
            and not removed(saved, history)
            and not forgotten(saved, memory)
        ):
            SectionStore(directory).adopt(definition, saved)
        # If any section write fails, this is never reached: the original is
        # retained and a later read completes only the missing sections.
        old.delete(nodes, history.period)
