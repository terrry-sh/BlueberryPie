values: dict[str, int] = {'a': 1, 'b': 2, 'a': 3}
alias = values
print(values, len(values), values['a'])
values['b'] = 5
values['c'] = 7
print(alias, 'b' in values, 'x' in values)
try:
    print(values['missing'])
except KeyError:
    print('missing key')
for key in values:
    print(key, values[key])
