# expect: ok
from typing import Literal, TypedDict


class Success(TypedDict):
    ok: Literal[True]
    value: int


class Failure(TypedDict):
    ok: Literal[False]
    reason: str


def explain(result: Success | Failure) -> str:
    if result["ok"] == True:
        value: int = result["value"]
        return "success"
    return result["reason"]
