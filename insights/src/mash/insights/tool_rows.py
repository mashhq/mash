"""Preserve endpoint-owned execution measurements when selecting a dataset.

A duration derived from the call's and the result's message timestamps needs
both messages, so it does not survive a selection that keeps only one. The
start taken from the calling message's timestamp stays while that message does.
"""

from .models import Message, ToolCall


def select_tools(
    rows: list[ToolCall], messages: list[Message], *, dated: bool = False
) -> list[ToolCall]:
    selected = {(message.source_id, message.id): message for message in messages}
    output = []
    for row in rows:
        call = selected.get((row.source_id, row.call_message_id))
        result = selected.get((row.source_id, row.result_message_id))
        if call is None and result is None:
            continue
        if (call is not None or row.call_message_id is None) and (
            result is not None or row.result_message_id is None
        ):
            # A time window can leave the turn of a call's ancestor unselected.
            members = [m.turn_id for m in (call, result) if m and m.turn_id]
            turn_id = members[0] if members else None
            output.append(row.model_copy(update={"turn_id": turn_id}) if dated else row)
            continue
        call_execution = row.call_execution if call is not None else None
        result_execution = row.result_execution if result is not None else None
        candidates = [
            (result_execution, result.id if result else None),
            (call_execution, call.id if call else None),
        ]
        execution, evidence = next(
            ((e, ref) for e, ref in candidates if e and e.duration_ms is not None),
            next(((e, ref) for e, ref in candidates if e is not None), (None, None)),
        )
        ambiguous = row.pairing_status == "ambiguous"
        measured = execution is not None and execution.duration_ms is not None
        duration_status = "measured" if measured else "missing"
        pairing_status = "call_only" if call is not None else "result_only"
        if ambiguous:
            duration_status = "ambiguous"
            pairing_status = "ambiguous"
        # A selected result may belong to a different turn from its excluded call.
        anchor = call if call is not None else result
        assert anchor is not None
        timed = execution is not None and (
            execution.started_at_ms is not None or execution.completed_at_ms is not None
        )
        called_at = call.created_at if call is not None else None
        if timed or called_at is None or called_at < 0:
            called_at = execution.started_at_ms if execution else None
        output.append(
            row.model_copy(
                update={
                    "turn_id": anchor.turn_id
                    if dated or call is None
                    else row.turn_id or anchor.turn_id,
                    "call_message_id": call.id if call else None,
                    "result_message_id": result.id if result else None,
                    "tool_name": row.tool_name if call else None,
                    "tool_kind": row.tool_kind if call else None,
                    "pairing_status": pairing_status,
                    "duration_status": duration_status,
                    "call_execution": call_execution,
                    "result_execution": result_execution,
                    "status": execution.status if execution else None,
                    "started_at": called_at,
                    "completed_at": execution.completed_at_ms if execution else None,
                    "duration_ms": execution.duration_ms
                    if execution and not ambiguous
                    else None,
                    "duration_source": execution.duration_source
                    if execution and not ambiguous
                    else None,
                    "duration_message_id": evidence
                    if measured and not ambiguous
                    else None,
                }
            )
        )
    return output
