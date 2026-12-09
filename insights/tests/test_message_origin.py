"""Message origins and the automated-message count cross the service boundary."""

import pytest
from pydantic import ValidationError

from mash.insights.analysis.models import AnalysisOptions
from mash.insights.analysis.selection import prepare
from mash.insights.models import Dataset, Message


def test_serialized_datasets_without_origins_still_load(dataset):
    earlier = dataset.model_dump(mode="json")
    for message in earlier["messages"]:
        del message["origin"]
    del earlier["excluded_automated_messages"]
    loaded = Dataset.model_validate(earlier)
    assert [message.origin for message in loaded.messages] == ["person"]
    assert loaded.excluded_automated_messages == 0


def test_messages_accept_only_known_origins(dataset):
    fields = dataset.messages[0].model_dump()
    assert (
        Message.model_validate({**fields, "origin": "notification"}).origin
        == "notification"
    )
    with pytest.raises(ValidationError):
        Message.model_validate({**fields, "origin": "robot"})


def test_prepared_analysis_reports_the_automated_messages_left_out(dataset):
    selected = dataset.model_copy(update={"excluded_automated_messages": 4})
    prepared = prepare(selected, AnalysisOptions(action="prepare"))
    assert prepared.excluded_automated_messages == 4
    assert (
        prepare(dataset, AnalysisOptions(action="prepare")).model_dump()[
            "excluded_automated_messages"
        ]
        == 0
    )
