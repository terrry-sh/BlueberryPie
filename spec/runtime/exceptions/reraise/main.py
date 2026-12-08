def fail() -> None:
    raise ValueError("first")

try:
    try:
        fail()
    except TypeError:
        print("wrong")
    except ValueError as error:
        print("inner", error)
        raise
except ValueError as error:
    print("outer", error)

print("done")
