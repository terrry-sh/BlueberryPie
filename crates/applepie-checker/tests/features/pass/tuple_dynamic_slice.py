# Feature: dynamic bounds preserve the homogeneous tuple element type.
# expect: ok
values: tuple[int, ...] = (1, 2, 3)
start: int = 1
step: int = -1
part: tuple[int, ...] = values[start::step]
