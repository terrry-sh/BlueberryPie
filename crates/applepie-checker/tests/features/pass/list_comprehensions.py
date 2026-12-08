# Feature: Nested typed list comprehensions with local targets and filters.
# expect: ok
xs: list[int] = [1, 2]
ys: list[int] = [3, 4]
outer: str = "still here"
pairs: list[int] = [x + y for x in xs if x > 0 for y in ys if y > 3]
same: str = outer
