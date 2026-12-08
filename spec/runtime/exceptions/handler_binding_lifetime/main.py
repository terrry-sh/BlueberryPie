try:
    raise ValueError("boom")
except ValueError as error:
    print("caught", error)
print("after")
print(error)
