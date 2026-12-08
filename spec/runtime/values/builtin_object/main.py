print('before')
first = object()
second = object()
print(first == first, first == second, hasattr(first, '__dict__'))
