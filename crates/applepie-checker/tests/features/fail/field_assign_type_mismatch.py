# Feature: Field assignment type mismatch (rejected)
# self.<field> = value must match the field's declared type.
# expect: AP2203
class C:
    value: int

    def __init__(self, v: int) -> None:
        self.value = "s"