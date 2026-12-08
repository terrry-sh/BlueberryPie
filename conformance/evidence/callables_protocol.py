# upstream: callables_protocol.py
# adapted existing behavior only
# M31: only finite call-site expansions are admitted.
# expect: ok
from typing import NotRequired, Protocol, TypedDict, Unpack


class Options(TypedDict):
    label: str
    quiet: NotRequired[bool]


class Handler(Protocol):
    def __call__(self, *, label: str, quiet: bool = ...) -> int:
        return 1


def emit(prefix: str, count: int = 1, **options: Unpack[Options]) -> int:
    return count


def handle(**options: Unpack[Options]) -> int:
    return 1


checked: Handler = handle
positional: tuple[str, int] = ("item", 2)
options: Options = {"label": "log"}
result: int = emit(*positional, **options)
