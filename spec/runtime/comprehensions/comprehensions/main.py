def accept(value: int) -> bool:
    print("filter", value)
    return value > 1

def offset(value: int) -> list[int]:
    print("inner", value)
    return [value, value + 1]

outer: int = 99
values: list[int] = [1, 2, 3]
selected: list[int] = [outer * 2 for outer in values if accept(outer)]
print(selected, outer)

products: list[int] = [a * b for a in [1, 2] for b in offset(a) if b > 1]
print(products)

mapping: dict[int, int] = {key: key + 10 for key in [2, 1, 2]}
print(mapping)

nested: list[list[int]] = [[a + b for b in [1, 2]] for a in [10, 20]]
print(nested)
