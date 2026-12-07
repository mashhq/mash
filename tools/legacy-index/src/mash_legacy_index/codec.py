"""Frozen schema-71 text decoding and version-1 canonical archive framing."""

import io
import os
from pathlib import Path
from typing import BinaryIO, Mapping

import blake3
import orjson
import zstandard
from pydantic import BaseModel, ConfigDict

MAX_TEXT = 256 * 1024 * 1024
MAX_LINE = 64 * 1024 * 1024
MAX_ARCHIVE = 8 * 1024 * 1024 * 1024


class Manifest(BaseModel):
    model_config = ConfigDict(extra="forbid")
    format_version: int = 1
    digest: str
    bytes: int
    chats: int
    messages: int


def silver_text(value: str | bytes | None) -> str | None:
    if value is None or isinstance(value, str):
        return value
    if not isinstance(value, bytes):
        raise ValueError("Invalid packed canonical text storage type")
    with zstandard.ZstdDecompressor().stream_reader(io.BytesIO(value)) as reader:
        unpacked = reader.read(MAX_TEXT + 1)
    if len(unpacked) > MAX_TEXT:
        raise ValueError("Packed canonical text exceeds legacy decoding bound")
    return unpacked.decode("utf-8", errors="strict")


class Writer:
    def __init__(self, path: Path):
        self.file: BinaryIO = os.fdopen(
            os.open(path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600), "wb"
        )
        self.hash = blake3.blake3()
        self.bytes = 0
        self.frames = 0
        self.chats = 0
        self.messages = 0

    def write(self, frame: Mapping[str, object]) -> None:
        # This is the Rust-owned archive boundary. The disposable import runner
        # validates every emitted frame against its canonical typed Rust schema.
        encoded = orjson.dumps(frame, option=orjson.OPT_APPEND_NEWLINE)
        if len(encoded) > MAX_LINE or self.bytes + len(encoded) > MAX_ARCHIVE:
            raise ValueError("Archive size bound exceeded")
        self.file.write(encoded)
        self.hash.update(encoded)
        self.bytes += len(encoded)
        self.frames += 1
        self.chats += frame["type"] == "chat"
        self.messages += frame["type"] == "message"

    def finish(self) -> Manifest:
        self.write(
            {
                "type": "end",
                "digest": self.hash.hexdigest(),
                "frames": self.frames,
                "chats": self.chats,
                "messages": self.messages,
            }
        )
        self.file.flush()
        os.fsync(self.file.fileno())
        self.file.close()
        return Manifest(
            digest=self.hash.hexdigest(), bytes=self.bytes, chats=self.chats, messages=self.messages
        )
