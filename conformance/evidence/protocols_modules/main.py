# upstream: protocols_modules.py
# expect: AP2010 AP2010 AP2010
import backend_options
import backend_reporter
from typing import Protocol


class Options1(Protocol):
    timeout: int
    one_flag: bool
    other_flag: bool


class Options2(Protocol):
    timeout: str


op1: Options1 = backend_options
op2: Options2 = backend_options


class Reporter1(Protocol):
    def on_error(self, x: int) -> None:
        return None

    def on_success(self) -> None:
        return None


class Reporter2(Protocol):
    def on_error(self, x: int) -> int:
        return 0


class Reporter3(Protocol):
    def not_implemented(self, x: int) -> int:
        return 0


rp1: Reporter1 = backend_reporter
rp2: Reporter2 = backend_reporter
rp3: Reporter3 = backend_reporter
