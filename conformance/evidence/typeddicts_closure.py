# upstream: typeddicts_class_syntax.py, typeddicts_inheritance.py,
# typeddicts_operations.py, typeddicts_required.py,
# typeddicts_type_consistency.py, typeddicts_usage.py
# expect: ok
from typing import Final, NotRequired, Required, TypedDict


class Identity(TypedDict, total=False):
    alias: str
    identifier: Required[int]


class Metadata(TypedDict):
    score: float


class User(Identity, Metadata, total=True):
    name: str
    note: NotRequired[str]


user: User = {"identifier": 1, "score": 4.5, "name": "Ada"}
same: User = User(identifier=2, score=5.0, name="Grace", alias="g")
identifier: int = user["identifier"]
name: str | None = user.get("name")
note: str = user.setdefault("note", "active")
removed: str = user.pop("note")
keys: list[str] = user.keys()
values: list[str | int | float] = user.values()
frozen_binding: Final[User] = user


class Summary(TypedDict):
    identifier: int
    name: str


summary: Summary = same

