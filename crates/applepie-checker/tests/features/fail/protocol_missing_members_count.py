# expect: AP2101 AP2101 AP2101 AP2101 AP2101
# M13+M15: every missing member reports individually and deterministically
# — five requirements, five diagnostics, in sorted name order.
class P(Protocol):
    alpha: int
    beta: int
    gamma: int

    def fa(self) -> int:
        return 0

    def fz(self) -> int:
        return 0

class Impl(P):
    ok: bool

    def __init__(self) -> None:
        self.ok = True
