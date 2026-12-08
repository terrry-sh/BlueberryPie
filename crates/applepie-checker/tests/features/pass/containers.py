# Feature: Container literals and subscripting
# list literals type to list[T], tuple literals to fixed-length tuple[A, B],
# and dict literals to dict[K, V]; subscripts yield the element/value type.
# expect: ok
xs: list[int] = [1, 2, 3]
pair: tuple[int, int] = (1, 2)
table: dict[str, int] = {"a": 1, "b": 2}
first: int = xs[0]
second: int = pair[1]
value: int = table["a"]
