from typing import Callable

type Pair[T] = tuple[T, T]

def choose[T](pair: Pair[T], callback: Callable[[T], T]) -> T:
    return callback(pair[1])

def plus_four(value: int) -> int:
    return value + 4

def exclaim(value: str) -> str:
    return value + '!'

numbers: Pair[int] = (2, 3)
words: Pair[str] = ('a', 'b')
print(choose(numbers, plus_four))
print(choose(words, exclaim))

def narrowed(value: int | None) -> int:
    if value is None:
        return 0
    return value + 1
print(narrowed(None), narrowed(5))
