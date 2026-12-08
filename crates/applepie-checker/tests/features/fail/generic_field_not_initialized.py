# expect: AP2201
# M13: M9's definite-initialization flow runs unchanged on generic class
# bodies — a field typed with the class's own parameter must still be
# initialized on every constructor path (assignments inside the declaring
# body use the unsubstituted parameter view).
class Box[T]:
    value: T

    def __init__(self, v: T, ok: bool) -> None:
        if ok:
            self.value = v

b: Box[int] = Box(1, True)
