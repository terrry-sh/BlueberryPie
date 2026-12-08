# Fixed and variable-length checked sequences support positional expansion.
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


def add(left: int, right: int) -> int:
    return left + right


variable: tuple[int, ...] = (1, 2)
items: list[int] = [3, 4]
tuple_result: int = add(*variable)
list_result: int = add(*items)
