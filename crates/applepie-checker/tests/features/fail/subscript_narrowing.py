# Feature: Narrowing through subscripts (rejected)
# Refinement applies to names and `self` fields only: `items[i]` re-reads the
# container on every use, so its Optional element type cannot be narrowed.
# Bind the element to a loop variable instead (see pass/while_none_narrowing.py).
# expect: AP2050
def total_of(items: list[int | None]) -> int:
    total: int = 0
    i: int = 0
    while i < len(items):
        if items[i] != None:
            total = total + items[i]
        i = i + 1
    return total
