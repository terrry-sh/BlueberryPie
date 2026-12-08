# Feature: qualified functional TypedDict calls remain excluded.
# expect: AP1009
import typing

Movie = typing.TypedDict("Movie", {"name": str})
