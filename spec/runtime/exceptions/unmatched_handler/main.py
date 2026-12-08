try:
    print("before")
    raise TypeError("unmatched")
except ValueError:
    print("wrong handler")
