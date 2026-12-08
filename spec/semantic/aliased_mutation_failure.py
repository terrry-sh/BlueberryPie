class Box:
    value: int | None

    def __init__(self, value: int | None) -> None:
        self.value = value


def clear(box: Box) -> None:
    box.value = None


def use(box: Box) -> int:
    alias = box
    if box.value != None:
        clear(alias)
        return box.value + 1
    return 0


use(Box(1))
