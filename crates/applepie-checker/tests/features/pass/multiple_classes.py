# Feature: Multiple classes
# Several classes may coexist; each resolves its own annotated field table.
# expect: ok
class A:
    x: int

    def get(self) -> int:
        return self.x

class B:
    y: str

    def get(self) -> str:
        return self.y
