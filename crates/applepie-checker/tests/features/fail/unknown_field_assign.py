# Feature: Unknown field assignment (rejected)
# self.<field> = value requires the field to exist in the class.
# expect: AP2040
class C:
    value: int

    def __init__(self, v: int) -> None:
        self.nope = v