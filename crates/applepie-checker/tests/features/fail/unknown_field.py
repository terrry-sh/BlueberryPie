# Feature: Unknown class field (rejected)
# `self.<field>` must resolve against the class's annotated field table.
# expect: AP2040
class C:
    value: int

    def get(self) -> int:
        return self.nope
