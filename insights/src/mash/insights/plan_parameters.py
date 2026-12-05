"""Bind scalar parameters in DuckDB's serialized syntax tree for dependency lookup."""

import duckdb
import orjson

from .errors import AnalyticsError
from .models import Scalar


def bound_sql(
    connection: duckdb.DuckDBPyConnection, sql: str, parameters: dict[str, Scalar]
) -> str:
    # get_table_names does not accept prepared parameters. DuckDB owns parsing and
    # reserialization, so strings, comments and quoted identifiers remain intact.
    row = connection.execute("SELECT json_serialize_sql(?)", [sql]).fetchone()
    assert row is not None
    parsed = orjson.loads(row[0])
    if parsed.get("error"):
        raise AnalyticsError("query_failed", "DuckDB could not inspect the query.")
    resolved = substitute(
        parsed, {key.lower(): value for key, value in parameters.items()}
    )
    row = connection.execute(
        "SELECT json_deserialize_sql(?)", [orjson.dumps(resolved).decode()]
    ).fetchone()
    assert row is not None
    return row[0]


def substitute(node: object, parameters: dict[str, Scalar]) -> object:
    if isinstance(node, list):
        return [substitute(item, parameters) for item in node]
    if not isinstance(node, dict):
        return node
    if node.get("class") != "PARAMETER":
        return {key: substitute(value, parameters) for key, value in node.items()}
    identifier = str(node["identifier"]).lower()
    if identifier not in parameters:
        raise AnalyticsError("query_failed", "A query parameter is missing.")
    value = parameters[identifier]
    types = {str: "VARCHAR", int: "BIGINT", float: "DOUBLE", bool: "BOOLEAN"}
    constant = {
        "type": {"id": types.get(type(value), "NULL"), "type_info": None},
        "is_null": value is None,
    }
    if value is not None:
        constant["value"] = value
    return {
        "class": "CONSTANT",
        "type": "VALUE_CONSTANT",
        "alias": node.get("alias", ""),
        "query_location": node.get("query_location", 0),
        "value": constant,
    }
