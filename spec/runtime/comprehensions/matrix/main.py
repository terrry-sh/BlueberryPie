outer: int = 99
pairs: list[tuple[int, int]] = [(1, 2), (3, 4)]
selected: list[int] = [left + right for left, right in pairs if left > 1]
print(selected, outer)
empty_source: list[int] = []
empty: list[int] = [value for value in empty_source]
print(empty)
mapping: dict[int, int] = {value: value * 2 for value in [2, 1, 2]}
print(mapping)
chosen: set[int] = {value * 2 for value in [1, 2, 3] if value > 1}
print(len(chosen), 4 in chosen, 6 in chosen)
