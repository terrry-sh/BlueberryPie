# Feature: Typed list reads and writes through slices, including steps.
# expect: ok
values: list[int] = [1, 2, 3, 4]
middle: list[int] = values[1:3]
reverse: list[int] = values[::-1]
values[::2] = [7, 8]
text: str = "apple"[1:4]
