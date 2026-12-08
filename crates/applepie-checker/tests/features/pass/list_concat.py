# Feature: List concatenation
# `+` joins two lists only when their element types match exactly.
# expect: ok
front: list[int] = [1, 2]
back: list[int] = [3, 4]
all_items: list[int] = front + back
