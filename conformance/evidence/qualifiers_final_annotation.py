# upstream: qualifiers_final_annotation.py
# adapted existing behavior only
# Feature: typing.Annotated (pass)
# `Annotated[T, ...]` is T for checking purposes: metadata is runtime-only
# and carries no type meaning (typing spec "qualifiers"). It composes with
# other qualifiers.
# expect: ok
from typing import Annotated, ClassVar

size: Annotated[int, "max-1024"] = 8
n: int = size


class Registry:
    count: Annotated[ClassVar[int], "global"] = 0
    label: Annotated[str, "display"]

    def __init__(self, label: str) -> None:
        self.label = label


r: Registry = Registry("a")
m: int = r.count
