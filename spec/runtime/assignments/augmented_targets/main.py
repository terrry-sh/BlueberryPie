class Counter:
    number: int
    values: list[int]
    seen: set[int]

    def __init__(self) -> None:
        self.number = 7
        self.values = [1]
        self.seen = {1}


def increment() -> int:
    print("right")
    return 2


counter = Counter()
values: list[int] = counter.values
seen: set[int] = counter.seen
counter.number -= increment()
counter.values += (2, 3)
counter.seen |= {2}
print(counter.number, values, len(seen), 2 in seen)

def index() -> int:
    print("index")
    return 0


rows: list[list[int]] = [[4]]
row: list[int] = rows[0]
rows[index()] += {5}
print(row)

letters: list[str] = ["a"]
letters[:] = "éx"
print(letters)
