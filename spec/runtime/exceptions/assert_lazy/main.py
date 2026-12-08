def message() -> str:
    print("evaluated")
    return "bad"

assert True, message()
print("assertion passed")
