# Feature: Addressable-place and discriminant narrowing
# Literal TypedDict keys narrow their owning union; tuple positions retain
# their branch-local flow type.
# expect: ok
from typing import Literal, TypedDict

class Ready(TypedDict):
    kind: Literal["ready"]
    value: str

class Failed(TypedDict):
    kind: Literal["failed"]
    message: str

def render(result: Ready | Failed, pair: tuple[int | None, str]) -> str:
    if pair[0] != None and result["kind"] == "ready":
        count: int = pair[0]
        return result["value"]
    return "unavailable"
