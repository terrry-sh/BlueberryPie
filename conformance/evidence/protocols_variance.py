# upstream: protocols_variance.py
# expect: AP2020
from typing import Protocol


class Producer[T](Protocol):
    def get(self) -> T:
        return self.get()


class Sink[T](Protocol):
    def put(self, value: T) -> None:
        return None


class Cell[T](Protocol):
    value: T


def widen(value: Producer[int]) -> Producer[int | str]:
    return value


def narrow(value: Sink[int | str]) -> Sink[int]:
    return value


def reject_mutable_widening(value: Cell[int]) -> Cell[int | str]:
    return value
