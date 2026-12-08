# Feature: Shared fields across a class union
# A statically declared projection is readable when every alternative
# provides it; discriminants can refine the owner for variant-only fields.
# expect: ok
class Square:
    area: int

class Circle:
    area: int

def total(shape: Square | Circle) -> int:
    return shape.area
