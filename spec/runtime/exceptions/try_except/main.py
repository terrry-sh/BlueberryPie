def fail() -> None:
    raise ValueError("boom")

try:
    print("try")
    fail()
except ValueError as error:
    print("caught", error)
else:
    print("else")

try:
    print("second")
    print("work")
except ValueError:
    print("wrong")
else:
    print("done")
