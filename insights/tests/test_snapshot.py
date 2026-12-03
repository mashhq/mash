import pytest

from mash_insights import AnalyticsError, connect
from mash_insights.models import Chat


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
def test_invalid_identity_is_rejected(snapshot, mutation):
    mutation(snapshot)
    with pytest.raises(AnalyticsError) as error:
        connect(snapshot=snapshot)
    assert error.value.code == "invalid_snapshot"


def test_turn_cannot_reference_another_chat(snapshot):
    snapshot.chats.append(Chat(source_id="laptop", id="another", agent="codex"))
    snapshot.turns[0].chat_id = "another"
    with pytest.raises(AnalyticsError, match="turn reference"):
        connect(snapshot=snapshot)


def test_session_owns_snapshot_copy(snapshot):
    with connect(snapshot=snapshot) as session:
        snapshot.sources[0].revision = 100
        snapshot.chats.clear()
        result = session.sql("SELECT count(*) AS n FROM chats")
        assert result.rows == [[2]]
        assert result.provenance.sources[0].revision == 3
        result.provenance.sources[0].revision = 1000
        following = session.sql("SELECT count(*) AS n FROM chats")
        assert following.provenance.sources[0].revision == 3
