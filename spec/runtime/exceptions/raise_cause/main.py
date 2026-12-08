try:
    raise ValueError("outer") from TypeError("inner")
except ValueError as error:
    print("caught", error)
    raise RuntimeError("next") from error
