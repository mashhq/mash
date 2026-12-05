import pytest

from mash.insights import AnalyticsError
from mash.insights.dataset import validate_identity
from mash.insights.models import Chat


@pytest.mark.parametrize(
    "mutation",
    [
        lambda s: s.sources.append(s.sources[0]),
        lambda s: setattr(s.messages[0], "source_id", "unknown"),
        lambda s: setattr(s.messages[0], "chat_id", "unknown"),
        lambda s: setattr(s.messages[0], "turn_id", "unknown"),
        lambda s: setattr(s.evidence[0], "source_id", "server"),
        lambda s: setattr(s.evidence[0], "revision", 99),
        lambda s: setattr(s.evidence[0], "message_id", "unknown"),
        lambda s: setattr(s.evidence[0], "chat_id", "unknown"),
        lambda s: s.messages.append(s.messages[0].model_copy(update={"id": "another"})),
    ],
)
def test_invalid_identity_is_rejected(dataset, mutation):
    mutation(dataset)
    with pytest.raises(AnalyticsError) as error:
        validate_identity(dataset)
    assert error.value.code == "invalid_dataset"


def test_turn_cannot_reference_another_chat(dataset):
    dataset.chats.append(Chat(source_id="laptop", id="another", agent="codex"))
    dataset.turns[0].chat_id = "another"
    with pytest.raises(AnalyticsError, match="turn reference"):
        validate_identity(dataset)
