values: set[int] = {1, 2, 2}
alias: set[int] = values
values.add(3)
values.discard(1)
print(len(alias), 1 in alias, 3 in alias)

other: set[int] = set([2, 4])
print(len(values | other), len(values & other), len(values - other), len(values ^ other))
print(values.issubset(values | other), values.isdisjoint({9}))

values.update([4, 5])
values.intersection_update({2, 4})
print(len(alias), 2 in alias, 4 in alias, 5 in alias)
values.symmetric_difference_update({4, 6})
print(len(alias), 2 in alias, 4 in alias, 6 in alias)

made: set[int] = {item * 2 for item in [1, 2, 3] if item > 1}
print(len(made), 4 in made, 6 in made)
total: int = 0
for item in made:
    total += item
print(total)

numeric: set[float] = {1.0, 1.0, 2.0}
print(len(numeric), 1.0 in numeric)
