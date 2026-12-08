from dataclasses import dataclass
from typing import Callable

@dataclass
class Event:
    name: str
    amount: int

class Ledger:
    total: int

    def __init__(self) -> None:
        self.total = 0

    def apply(self, event: Event) -> int:
        if event.amount < 0:
            print("reject", event.name)
            return self.total
        self.total = self.total + event.amount
        print("accept", event.name, self.total)
        return self.total

def dispatch(callback: Callable[[Event], int], events: list[Event]) -> None:
    for event in events:
        callback(event)

ledger = Ledger()
dispatch(ledger.apply, [Event("first", 2), Event("bad", -1), Event("last", 3)])
print("final", ledger.total)
