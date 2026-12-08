# Feature: Member access on self
# `self.<field>` resolves against the class's annotated field table; reading an
# unknown field is AP2040 (see fail/unknown_field.py).
# expect: ok
class Point:
    x: int
    y: int

    def magnitude_sq(self) -> int:
        return self.x * self.x + self.y * self.y
