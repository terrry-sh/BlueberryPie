# Feature: A dynamic bound cannot yield one fixed tuple shape.
# expect: AP2060
xs: tuple[int, str] = (1, "a")
bound: int = 0
print(xs[bound:2])
