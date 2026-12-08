def fail() -> int:
    raise ValueError("unused")

left: int = 7 if True else fail()
right: int = fail() if False else 9
print(left, right)
print(0 or 4, 3 and 5)
