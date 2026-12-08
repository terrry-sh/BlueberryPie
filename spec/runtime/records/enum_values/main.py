from enum import Enum

class Color(Enum):
    RED = 1
    CRIMSON = 1
    GREEN = 2

print(Color.RED, Color.CRIMSON, Color.GREEN)
print(Color.RED == Color.CRIMSON, Color.RED == Color.GREEN)
