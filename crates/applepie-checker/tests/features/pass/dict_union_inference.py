# Feature: Dict literal union inference
# A dict literal whose values have mixed specific types infers a union value
# type, assignable to an annotation spelling the same union.
# expect: ok
table: dict[str, int | str] = {"age": 30, "name": "ada"}
