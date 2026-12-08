class Box:
    value: int | None

    def __init__(self, value: int | None) -> None:
        self.value = value


def clear(box: Box) -> None:
    box.value = None


def use(box: Box) -> int:
    alias = box
    value: int | None = box.value
    if value != None:
        clear(alias)
        return value + 1
    return 0


print(use(Box(1)))
