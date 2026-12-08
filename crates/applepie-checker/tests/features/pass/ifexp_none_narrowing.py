# Feature: None narrowing in conditional expressions (ok)
# `v if v != None else default` checks each operand under its side of the
# condition, so the whole expression types as the non-None branch alone.
# expect: ok
def size(v: int | None) -> int:
    return v if v != None else 0

print(size(None), size(4))
