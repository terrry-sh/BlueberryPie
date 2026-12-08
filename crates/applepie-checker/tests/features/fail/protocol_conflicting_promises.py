# expect: AP2102
# M15: conditional-promise bindings are shared across one class's bases —
# one parameter cannot promise `int` to one protocol and `str` to another;
# the conflicting requirement is rejected at the class.
class WantsInt(Protocol):
    item: int

class WantsStr(Protocol):
    item: str

class D[T](WantsInt, WantsStr):
    item: T

    def __init__(self, item: T) -> None:
        self.item = item
