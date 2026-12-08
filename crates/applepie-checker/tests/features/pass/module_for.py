# Feature: Module-level for loops
# A `for` loop at module scope infers its loop variable from the list's
# element type.
# expect: ok
for x in [1, 2, 3]:
    print(x)

total = 0
for n in [10, 20, 30]:
    total = total + n
print(total)
