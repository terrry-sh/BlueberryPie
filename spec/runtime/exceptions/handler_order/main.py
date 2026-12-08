try:
    raise TypeError("wrong type")
except ValueError:
    print("wrong handler")
except TypeError as error:
    print("typed", error)

try:
    raise ValueError("value")
except Exception as base_error:
    print("base", base_error)
