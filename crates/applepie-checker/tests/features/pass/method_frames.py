# Feature: Method frames bind locals, params, and loop targets (ok)
# Everything a method declares types normally: inferred and annotated
# locals, parameters, for-targets over fields, and while-narrowing of an
# Optional field.
# expect: ok
class Ledger:
    entries: list[int]
    pending: int | None

    def __init__(self) -> None:
        self.entries = []
        self.pending = None

    def add(self, v: int) -> int:
        total: int = 0
        for e in self.entries:
            total = total + e
        total = total + v
        return total

    def flush(self) -> int:
        while self.pending != None:
            self.pending = None
        n: int = 0
        for x in self.entries:
            n = n + x
        return n

ledger = Ledger()
print(ledger.add(3), ledger.flush())
