# Feature: Fall-through return inference (rejected)
# A body that does not end in `return` can fall off the end and return None,
# so its inferred type would be `int | None` — not a single specific type.
# Annotate the return type explicitly.
# expect: AP2022
def maybe(x: int):
    if x > 0:
        return 1