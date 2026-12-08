# expect: AP1011
# M14: parameterizing a non-generic base is meaningless — `Plain` declares no
# type parameters, so `(Plain[int])` is an invalid generic application.
class Plain:
    item: int

    def get(self) -> int:
        return 0

class Paramed(Plain[int]):
    item: int

    def get(self) -> int:
        return 0
