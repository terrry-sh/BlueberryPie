# Feature: Checked subscript assignment
# M22 admits item stores for lists, dictionaries, and required-key TypedDicts.
# expect: ok
xs: list[int] = [1]
xs[0] = 2

table: dict[str, int] = {"answer": 41}
table["answer"] = 42
