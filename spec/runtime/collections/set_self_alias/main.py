values: set[int] = {1, 2}
alias = values
values.update(values)
values.intersection_update(alias)
print(len(values), 1 in values, 2 in values)
values.remove(1)
print(len(alias), 1 in alias)
values |= {3}
values &= {2, 3}
values ^= {3, 4}
values -= {2}
print(len(alias), 2 in alias, 3 in alias, 4 in alias)
