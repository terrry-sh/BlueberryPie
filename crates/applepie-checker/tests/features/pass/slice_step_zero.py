# Feature: A zero slice step is well typed and raises ValueError only at runtime.
# expect: ok
values: list[int] = [1, 2]
bad: list[int] = values[::0]
