def choose() -> int:
    try:
        return 4
    except ValueError:
        return 0
    else:
        print("wrong else")

print(choose())
for value in [1, 2]:
    try:
        if value == 1:
            continue
        break
    except ValueError:
        print("wrong handler")
    else:
        print("wrong loop else")
print("done")
