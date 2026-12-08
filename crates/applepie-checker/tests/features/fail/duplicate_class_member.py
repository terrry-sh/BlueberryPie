# Feature: Duplicate class members (rejected)
# Declaring the same field or method name twice leaves the record layout
# ambiguous; the checker rejects the redeclaration instead of silently
# keeping the last one.
# expect: AP2205 AP2205 AP2205
class Bad:
    size: int
    size: str = "big"

    def get(self) -> int:
        return 0

    def get(self) -> int:
        return 1

class AlsoBad:
    v: int

    def v(self) -> int:
        return 0
