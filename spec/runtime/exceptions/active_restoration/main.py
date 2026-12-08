try:
    raise ValueError("outer")
except ValueError as outer:
    print("outer", outer)
    try:
        raise TypeError("inner")
    except TypeError as inner:
        print("inner", inner)
    try:
        raise
    except ValueError as restored:
        print("restored", restored)

class Suppress:
    def __enter__(self) -> None:
        return None

    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        print("suppress", kind is None)
        return True

with Suppress():
    raise ValueError("suppressed")

try:
    raise RuntimeError("fresh")
except RuntimeError as fresh:
    print("fresh", fresh)
