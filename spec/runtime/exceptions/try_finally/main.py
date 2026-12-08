def finish(value: int) -> int:
    try:
        print("body", value)
        if value == 1:
            return value
        raise ValueError("bad")
    finally:
        print("cleanup", value)

print(finish(1))
try:
    finish(2)
except ValueError:
    print("caught")

for number in [1, 2, 3]:
    try:
        print("loop", number)
        if number == 2:
            break
    finally:
        print("loop cleanup", number)
print("done")
