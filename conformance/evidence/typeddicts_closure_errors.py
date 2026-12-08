# upstream: typeddicts_* core family
# expect: AP2010 AP2010 AP2010 AP2060 AP2031 AP2031 AP2205
from typing import TypedDict


class User(TypedDict):
    identifier: int
    name: str


missing: User = {"identifier": 1}
extra: User = {"identifier": 1, "name": "Ada", "other": True}
wrong: User = {"identifier": "one", "name": "Ada"}


class Child(User):
    name: str


user: User = {"identifier": 1, "name": "Ada"}
user.get("missing")
user.pop("name")
user.clear()
