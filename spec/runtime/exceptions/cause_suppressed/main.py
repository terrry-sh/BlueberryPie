try:
    raise ValueError("original")
except ValueError:
    print("caught")
    raise RuntimeError("replacement") from None
