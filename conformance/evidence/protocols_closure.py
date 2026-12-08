# upstream: protocols_* family
# expect: ok
from typing import Callable, ClassVar, Protocol, Self, runtime_checkable


class Named(Protocol):
    name: str

    def rename(self, value: str) -> None:
        return None


class User:
    name: str

    def __init__(self, name: str = "user") -> None:
        self.name = name

    def rename(self, value: str) -> None:
        self.name = value


named: Named = User()
factory: type[Named] = User


class Box[T](Protocol):
    value: T

    def copy(self) -> Self:
        return self


class IntBox:
    value: int

    def __init__(self) -> None:
        self.value = 1

    def copy(self) -> Self:
        return self


box: Box[int] = IntBox()
copy: Box[int] = box.copy()


class Readable(Protocol):
    def read(self) -> str:
        return ""


class Seekable(Readable, Protocol):
    def seek(self, offset: int) -> None:
        return None


class File(Seekable):
    def read(self) -> str:
        return "data"

    def seek(self, offset: int) -> None:
        return None


file: Seekable = File()


class Callback(Protocol):
    def __call__(self, value: int) -> str:
        return ""


def render(value: int) -> str:
    return "value"


callback: Callback = render
result: str = callback(1)


@runtime_checkable
class RuntimeNamed(Protocol):
    name: str


candidate: User | int = User()
if isinstance(candidate, RuntimeNamed):
    runtime_name: str = candidate.name


class SettingsProtocol(Protocol):
    version: ClassVar[int]


class Settings:
    version: ClassVar[int] = 1


settings_type: type[SettingsProtocol] = Settings
