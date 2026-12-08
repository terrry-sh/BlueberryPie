values: set[int] = set()
print(len(values), values.discard(3), values.clear())
values.update([1, 2, 2])
alias = values
print(values.add(3), len(alias), 2 in alias)
print(values.copy() == values, values.issubset({1, 2, 3, 4}))
print(values.issuperset({1}), values.isdisjoint({9}))
print(len(values.union({3, 4})), len(values.intersection({2, 4})))
print(len(values.difference({1})), len(values.symmetric_difference({3, 4})))
values.difference_update({1})
values.intersection_update({2, 3})
values.symmetric_difference_update({3, 4})
print(len(alias), 2 in alias, 3 in alias, 4 in alias)
only: set[int] = {8}
print(only.pop(), len(only))
try:
    only.pop()
except KeyError:
    print('empty pop')
