# Feature: Explicitly imported typing names in annotations.
# expect: ok
import typing

xs: typing.List[int] = [1]
empty: typing.Optional[int] = None

def fail() -> typing.Never:
    raise RuntimeError("done")
