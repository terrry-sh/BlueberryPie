from typing import Literal, TypedDict


class Config(TypedDict):
    host: str
    port: int


class ValidConfig(TypedDict):
    ok: Literal[True]
    host: str
    port: int


class ConfigError(TypedDict):
    ok: Literal[False]
    message: str
