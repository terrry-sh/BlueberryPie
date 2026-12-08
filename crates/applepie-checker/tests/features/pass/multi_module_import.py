# Feature: Comma-separated direct imports and aliases.
# expect: ok
import typing, typing as t

xs: typing.List[int] = [1]
ys: t.List[int] = xs
