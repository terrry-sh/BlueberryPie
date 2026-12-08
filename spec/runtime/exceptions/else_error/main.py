try:
    print("body")
except ValueError:
    print("wrong handler")
else:
    raise ValueError("from else")
