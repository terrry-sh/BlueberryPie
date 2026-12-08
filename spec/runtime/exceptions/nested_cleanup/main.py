def run(value: int) -> int:
    try:
        try:
            if value == 1:
                return 11
            if value == 2:
                raise ValueError("original")
            return 33
        finally:
            print("inner", value)
            if value == 2:
                raise TypeError("replacement")
    except TypeError as error:
        print("caught", error)
        return 22
    finally:
        print("outer", value)

print(run(1))
print(run(2))
print(run(3))
