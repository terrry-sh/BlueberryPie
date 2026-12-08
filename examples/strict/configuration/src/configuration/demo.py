from .model import Config, ConfigError, ValidConfig
from .validate import validate


def describe(config: Config) -> str:
    result: ValidConfig | ConfigError = validate(config)
    if result["ok"] == True:
        return result["host"]
    return result["message"]


sample: Config = {"host": "localhost", "port": 8080}
answer: str = describe(sample)
