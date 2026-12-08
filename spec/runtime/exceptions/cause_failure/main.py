def cause() -> TypeError:
    print("cause")
    raise TypeError("cause failed")

print("before")
raise ValueError("outer") from cause()
