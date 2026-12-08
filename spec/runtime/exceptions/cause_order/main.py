def make_cause() -> TypeError:
    print("cause")
    return TypeError("inner")

print("before")
raise ValueError("outer") from make_cause()
