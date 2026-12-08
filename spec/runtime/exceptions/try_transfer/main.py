def choose(value: int) -> int:
    try:
        if value == 1:
            return 10
        if value == 2:
            raise ValueError("two")
        return 30
    except ValueError:
        return 20

print(choose(1))
print(choose(2))
print(choose(3))

for number in [1, 2, 3]:
    try:
        if number == 2:
            continue
        if number == 3:
            break
        print("body", number)
    except ValueError:
        print("caught")
print("end")
