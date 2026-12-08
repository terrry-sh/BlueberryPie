def truthy(v):
    if v:
        return 1
    return 0

print(truthy(0))
print(truthy(1))
print(truthy(0.0))
print(truthy(0.5))
print(truthy(""))
print(truthy("hi"))
print(truthy(True))
print(truthy(False))
print(truthy(None))

n = 0
while not n:
    n = n + 1
print(n)