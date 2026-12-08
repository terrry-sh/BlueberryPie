# Feature: Nested generic containers
# Generic type arguments compose: `list[list[int]]` subscripts outside-in.
# expect: ok
matrix: list[list[int]] = [[1, 2], [3, 4]]
first: int = matrix[0][0]
row: list[int] = matrix[1]
