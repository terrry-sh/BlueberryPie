# Feature: Fields initialized on every __init__ branch (ok)
# A field assigned in both the `if` and the `else` branch is definitely
# initialized after the statement; only a missing branch is AP2201.
# expect: ok
class C:
    value: int
    label: str

    def __init__(self, v: int) -> None:
        if v > 0:
            self.value = v
            self.label = "pos"
        else:
            self.value = 0 - v
            self.label = "neg"

c = C(3)
print(c.label)
