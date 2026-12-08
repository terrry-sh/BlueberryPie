# Feature: Ordered comparisons
# `<`, `<=`, `>`, `>=` are defined for numbers across the int/float tower,
# strings lexicographically, and lists element-wise; equality is total.
# expect: ok
lt: bool = 1 < 2
mixed: bool = 1 <= 1.5
lex: bool = "apple" < "banana"
xs: list[int] = [1, 2]
ys: list[int] = [1, 3]
elem: bool = xs < ys

same: bool = 1 == 2
diff: bool = "a" != None
