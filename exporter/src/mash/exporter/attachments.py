"""Attachment references sent with an exported message."""

from base64 import b64decode, b64encode
from binascii import Error as Base64Error
from dataclasses import dataclass
from typing import Annotated, ClassVar, Literal, Self

from pydantic import ConfigDict, Field, model_validator

from .validation import STRICT, InvalidChat, Label


@dataclass(frozen=True, kw_only=True)
class Attachment:
    """An attachment's source; Mash applies its attachment sharing settings.

    External references carry metadata only and are never fetched by Mash.
    """

    __pydantic_config__: ClassVar[ConfigDict] = STRICT

    kind: Literal["external", "base64"]
    name: Annotated[Label, Field(min_length=1, max_length=1024)]
    media_type: Annotated[Label, Field(min_length=1, max_length=128)]
    data: str | None = None

    @model_validator(mode="after")
    def source_matches_kind(self) -> Self:
        if self.kind == "base64":
            if self.data is None:
                raise ValueError("an embedded attachment needs data")
            try:
                if len(self.data) > 4 * ((4 * 1024 * 1024 + 2) // 3):
                    raise ValueError("attachment data exceeds 4 MiB")
                decoded = b64decode(self.data, validate=True)
            except (Base64Error, ValueError) as error:
                raise ValueError(
                    "attachment data must be valid bounded base64"
                ) from error
            if len(decoded) > 4 * 1024 * 1024:
                raise ValueError("attachment data exceeds 4 MiB")
        elif self.data is not None:
            raise ValueError("an external attachment cannot contain data")
        return self

    @classmethod
    def external(cls, *, name: str, media_type: str) -> Self:
        return cls(kind="external", name=name, media_type=media_type)

    @classmethod
    def embedded(cls, *, name: str, media_type: str, data: bytes) -> Self:
        if not isinstance(data, bytes) or len(data) > 4 * 1024 * 1024:
            raise InvalidChat("attachment data must be bytes of at most 4 MiB")
        return cls(
            kind="base64",
            name=name,
            media_type=media_type,
            data=b64encode(data).decode(),
        )
