# Feature: Inferred method returns are enforced (rejected)
# The inferred return type of a method is authoritative everywhere: treating
# an int-returning method as str is an error, not a silent mismatch.
# expect: AP2010
class C:
    v: int

    def __init__(self) -> None:
        self.v = 1

    def get(self):
        return self.v

c = C()
s: str = c.get()
