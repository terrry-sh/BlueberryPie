from enum import Enum
class Color(Enum):
    RED = 1
    CRIMSON = 1
    BLUE = 2
print(Color.RED is Color.CRIMSON, Color.RED == Color.CRIMSON)
print(Color.RED is Color.BLUE, Color.RED == Color.BLUE)
print(Color.RED, Color.BLUE)
