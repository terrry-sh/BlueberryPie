from enum import Enum


class Event(Enum):
    START = 1
    STOP = 2


class State:
    running: bool

    def __init__(self, running: bool) -> None:
        self.running = running
