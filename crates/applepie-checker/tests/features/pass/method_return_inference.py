# Feature: Inferred method returns are real types
# A method without `->` has its return type inferred from its body and
# published on the class: callers outside the class are checked against it,
# exactly as for annotated methods.
# expect: ok
class C:
    v: int

    def __init__(self) -> None:
        self.v = 1

    def get(self):
        return self.v

c = C()
n: int = c.get()
print(n)
