for value in [1, 2, 3]:
    try:
        if value == 2:
            continue
        print("body", value)
    finally:
        print("cleanup", value)
print("done")
