def choose() -> int:
    try:
        print("body")
        raise ValueError("discarded")
    finally:
        print("cleanup")
        return 9

print(choose())
