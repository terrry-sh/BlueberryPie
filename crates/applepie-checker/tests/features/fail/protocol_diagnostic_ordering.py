# expect: AP2102 AP2020
# M15: flattening runs right after collection, so inheritance diagnostics
# precede statement-phase type errors — the ordering of failure classes is
# itself part of the contract.
class Readable(Protocol):
    def read(self) -> int:
        return 0

class BadSeek(Readable, Protocol):
    def read(self) -> str:
        return ""

def broken() -> int:
    return "s"
