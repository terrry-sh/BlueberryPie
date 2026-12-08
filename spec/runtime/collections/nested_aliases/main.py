inner: list[int] = [1]
outer: list[list[int]] = [inner, inner]
copy = outer[:]
outer[0].append(2)
print(outer, copy, inner)
copy[1] += [3]
print(outer, inner)
copy[0] = [9]
print(outer, copy)
