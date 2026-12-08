# Feature: checked while-else and for-else suites.
# expect: ok
i: int = 0
while i < 3:
    i = i + 1
else:
    print(i)
for value in [1, 2]:
    if value == 2:
        break
else:
    print(0)
