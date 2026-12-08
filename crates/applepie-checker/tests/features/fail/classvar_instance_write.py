# Feature: ClassVar write through an instance (fail)
# The typing spec reserves `ClassVar` for class-level state: it cannot be
# assigned through an instance — including via `self` inside a method.
# expect: AP2042
from typing import ClassVar


class Registry:
    count: ClassVar[int] = 0

    def reset(self) -> None:
        self.count = self.count + 1


r: Registry = Registry()
