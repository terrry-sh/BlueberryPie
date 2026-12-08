# Feature: __init__ returning a value (rejected)
# Constructors produce the new instance themselves; a `__init__` annotated
# `-> None` must not return a value.
# expect: AP2020
class Box:
    size: int

    def __init__(self) -> None:
        self.size = 1
        return 1
