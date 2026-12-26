"""Strict SDK input validation, with Mash's byte-level limits kept explicit."""

from typing import Annotated

from pydantic import AfterValidator, ConfigDict, Field, TypeAdapter, ValidationError

# The serve-side message ceiling is a contract constant, aligned exactly
# with the host's MAX_SOURCE_MESSAGES (crates/mash-ingest/src/ingestion.rs):
# the host enforces its own limit, and a lower SDK-side cap silently
# truncated large threads after the Python cutover (defect F2-C).
MAX_MESSAGES = 2_000_000
STRICT = ConfigDict(
    strict=True, revalidate_instances="always", hide_input_in_errors=True
)


class InvalidChat(ValueError):
    """The supplied history cannot be written without losing its meaning."""


def invalid(error: ValidationError) -> InvalidChat:
    # Validation errors must not echo a person's dialogue or tool arguments.
    detail = error.errors(include_input=False, include_url=False)[0]
    location = ".".join(str(part) for part in detail["loc"]) or "history"
    return InvalidChat(f"{location}: {detail['msg']}")


def validated[T](adapter: TypeAdapter[T], value: object) -> T:
    try:
        return adapter.validate_python(value, strict=True)
    except ValidationError as error:
        raise invalid(error) from error


def _utf8(value: str) -> bytes:
    try:
        return value.encode()
    except UnicodeError as error:
        raise ValueError("text must contain valid UTF-8") from error


def _identifier(value: str) -> str:
    if (
        not value.strip()
        or len(_utf8(value)) > 256
        or any(ord(char) < 32 or 127 <= ord(char) <= 159 for char in value)
    ):
        raise ValueError("identifiers need 1–256 UTF-8 bytes and no control characters")
    return value


def _revision(value: str) -> str:
    # A wire revision is the connector's opaque checkpoint token. The Rust
    # readers emit the checkpoint fingerprint, which is the empty string
    # for a plain file source, so — unlike an identifier — a revision may
    # be empty. Length and control-character limits still apply.
    if len(_utf8(value)) > 256 or any(
        ord(char) < 32 or 127 <= ord(char) <= 159 for char in value
    ):
        raise ValueError(
            "revisions need at most 256 UTF-8 bytes and no control characters"
        )
    return value


def _label(value: str) -> str:
    if len(_utf8(value)) > 4096 or "\0" in value:
        raise ValueError("chat metadata needs at most 4096 UTF-8 bytes and no NUL")
    return value


def _text(value: str) -> str:
    # No per-message byte cap: the Rust readers (the parity reference) have
    # none, and the host already bounds a whole source in aggregate
    # (MAX_SOURCE_BYTES), so a message cannot outgrow its source's bound.
    # A per-message cap here only diverged from the host and aborted reads
    # of real stores (defect F2-B). If a cap is ever justified, it belongs
    # at the host level as a single source of truth, never per-reader.
    _utf8(value)
    return value


type Identifier = Annotated[str, AfterValidator(_identifier)]
type Revision = Annotated[str, AfterValidator(_revision)]
type Label = Annotated[str, AfterValidator(_label)]
type Text = Annotated[str, AfterValidator(_text)]
type Timestamp = Annotated[int, Field(ge=-(2**63), lt=2**63)]
type ExecutionTime = Annotated[int, Field(ge=0, lt=2**63)]
type ModelName = Annotated[Label, Field(min_length=1, pattern=r"^\S+$")]

IDENTIFIER = TypeAdapter(Identifier, config=STRICT)
SOURCE_KEY = TypeAdapter(Annotated[str, Field(min_length=1)], config=STRICT)


def identifier(value: str) -> None:
    validated(IDENTIFIER, value)
