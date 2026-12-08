# Feature: Classes and protocols
# A class may derive only from Protocol; fields are annotated at class scope
# and read through `self`. (Assigning `self.field = ...` in __init__ is
# deferred to the M9 field-initialization work.)
# expect: ok
class P(Protocol):
    value: int

class Counter:
    value: int

    def read(self) -> int:
        return self.value

    def double(self) -> int:
        return self.value * 2
