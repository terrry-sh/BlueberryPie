from typing import Literal

from .model import Config, ConfigError, ValidConfig


def validate(config: Config) -> ValidConfig | ConfigError:
    failed: Literal[False] = False
    succeeded: Literal[True] = True
    if config["port"] < 1 or config["port"] > 65535:
        error: ConfigError = {"ok": failed, "message": "port out of range"}
        return error
    if config["host"] == "":
        error: ConfigError = {"ok": failed, "message": "host is empty"}
        return error
    valid: ValidConfig = {"ok": succeeded, "host": config["host"], "port": config["port"]}
    return valid
