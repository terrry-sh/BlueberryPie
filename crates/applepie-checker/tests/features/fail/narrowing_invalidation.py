# Feature: Mutable-call narrowing invalidation
# Passing a mutable object to unknown user code kills facts rooted in it.
# expect: AP2010
class Box:
    value: int | None

def may_mutate(box: Box) -> None:
    return None

box: Box = Box()
if box.value != None:
    may_mutate(box)
    stale: int = box.value
