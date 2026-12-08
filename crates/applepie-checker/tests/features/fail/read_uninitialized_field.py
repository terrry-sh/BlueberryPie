# Feature: Read of an uninitialized field (rejected)
# Reading self.<field> in __init__ before it is definitely assigned is an
# error.
# expect: AP2202
class C:
    value: int

    def __init__(self, v: int) -> None:
        print(self.value)
        self.value = v