# Feature: Conditionally initialized field (rejected)
# A field assigned on only some paths through __init__ is not definitely
# initialized.
# expect: AP2201
class C:
    value: int

    def __init__(self, v: int) -> None:
        if v > 0:
            self.value = v