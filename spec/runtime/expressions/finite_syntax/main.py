def mark(value: int) -> int:
    print("mark", value)
    return value

left: list[int] = [0]
right: list[int] = [0]
left = right = [1, 2]
print(left, right)

first, (middle, *rest) = (1, (2, 3, 4))
print(first, middle, rest)

if (found := 3) > 2:
    print(found)
print(mark(1) < mark(2) < mark(3))
print(mark(3) < mark(2) < mark(1))
print(None is None, True is not False)

items: list[int] = [5]
items[0] += 2
print(items)
nested_items: list[list[int]] = [[1]]
alias: list[int] = nested_items[0]
nested_items[0] += [2]
print(alias, nested_items)
numbers: dict[str, int] = {"a": 2}
numbers["a"] *= 3
print(numbers)
print(5 | 2, 5 & 2, 5 ^ 2)
