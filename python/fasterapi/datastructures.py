from __future__ import annotations

from typing import Any, BinaryIO, TypeVar


class UploadFile:
    def __init__(
        self,
        filename: str | None = None,
        file: BinaryIO | None = None,
        size: int | None = None,
        headers: Any = None,
        content_type: str | None = None,
    ) -> None:
        self.filename = filename
        self.file = file
        self.size = size
        self.headers = headers
        self.content_type = content_type

    async def write(self, data: bytes) -> None:
        if self.file is not None and hasattr(self.file, "write"):
            self.file.write(data)

    async def read(self, size: int = -1) -> bytes:
        if self.file is not None and hasattr(self.file, "read"):
            return self.file.read(size)
        return b""

    async def seek(self, offset: int) -> None:
        if self.file is not None and hasattr(self.file, "seek"):
            self.file.seek(offset)

    async def close(self) -> None:
        if self.file is not None and hasattr(self.file, "close"):
            self.file.close()

    @classmethod
    def _validate(cls, value: Any, _: Any = None) -> UploadFile:
        if isinstance(value, cls):
            return value
        raise ValueError(f"Expected UploadFile, received: {type(value)}")


class DefaultPlaceholder:
    def __init__(self, value: Any) -> None:
        self.value = value

    def __bool__(self) -> bool:
        return bool(self.value)

    def __eq__(self, other: object) -> bool:
        return isinstance(other, DefaultPlaceholder) and other.value == self.value


DefaultType = TypeVar("DefaultType")


def Default(value: DefaultType) -> DefaultType:
    return DefaultPlaceholder(value)  # type: ignore[return-value]


_Unset = Default(None)
