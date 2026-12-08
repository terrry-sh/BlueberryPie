# upstream: typeddicts_alt_syntax.py, typeddicts_extra_items.py
# expect: AP0001 AP0001
from typing import TypedDict


class Extensible(TypedDict, extra_items=int):
    name: str


class InvalidTotal(TypedDict, total=1):
    value: int
