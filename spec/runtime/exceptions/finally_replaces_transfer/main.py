for value in [1, 2]:
    try:
        print("body", value)
        raise ValueError("discarded")
    finally:
        print("cleanup", value)
        if value == 1:
            continue
        break
print("after")
