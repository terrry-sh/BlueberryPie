# Feature: Field writes on narrowed values (ok)
# Inside `if b != None:`, attribute assignment resolves through the refined
# type, matching how reads behave in the same branch.
# expect: ok
class Box:
    label: str

    def __init__(self, label: str) -> None:
        self.label = label

b: Box | None = Box("x")
if b != None:
    b.label = "y"
    print(b.label)
