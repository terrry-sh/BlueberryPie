inner: list[int] = [1]
values: dict[str, list[int]] = {'a': inner}
alias = values['a']
alias.append(2)
values['b'] = inner
print(values, alias)
values['a'] = [9]
print(values, inner)
