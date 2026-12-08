# Feature: Non-shared members across a class union (rejected)
# A projected field must exist on every current union alternative. Use a
# discriminant or a protocol before accessing an alternative-specific field.
# expect: AP2001
class Square:
    area: int

class Circle:
    radius: int

def total(s: Square | Circle) -> int:
    return s.area
