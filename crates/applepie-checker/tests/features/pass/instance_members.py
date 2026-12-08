# Feature: Instance members (ok)
# Reading and writing instance fields, and calling instance methods, resolve
# against the instance's class.
# expect: ok
class Counter:
    count: int

    def __init__(self, start: int) -> None:
        self.count = start

    def bump(self) -> int:
        self.count = self.count + 1
        return self.count

c: Counter = Counter(10)
v: int = c.count
c.count = 100
print(v, c.bump())