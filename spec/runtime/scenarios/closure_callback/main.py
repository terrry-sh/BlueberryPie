from typing import Callable

def make_tracker() -> Callable[[int], int]:
    totals: list[int] = [0]
    def update(amount: int) -> int:
        totals[0] = totals[0] + amount
        return totals[0]
    return update

tracker = make_tracker()
print(tracker(2))
print(tracker(3))
