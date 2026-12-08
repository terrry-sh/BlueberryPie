# Feature: None narrowing on self fields (ok)
# `if self.value != None:` refines an Optional field inside methods, for
# both reads and writes; early-return and lazy-init idioms work, and the
# refinement is method-local.
# expect: ok
class Cache:
    value: int | None

    def __init__(self) -> None:
        self.value = None

    def fill(self, v: int) -> None:
        if self.value == None:
            self.value = v

    def get(self) -> int:
        if self.value != None:
            return self.value
        return 0

class Cell:
    v: int | None

    def __init__(self) -> None:
        self.v = 7

    def take(self) -> int:
        if self.v == None:
            return 0
        return self.v

c = Cache()
c.fill(9)
print(c.get(), Cell().take())
