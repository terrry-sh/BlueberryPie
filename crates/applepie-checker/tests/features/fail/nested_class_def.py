# Feature: Nested class definitions (rejected)
# Classes are module-scope declarations; a `class` inside another body is
# never collected, so its name could not resolve anywhere. Both nested
# declarations are reported (AP1010).
# expect: AP1010 AP1010
def make() -> int:
    class Hidden:
        v: int = 1
    return 1

class Wrapper:
    class Inner:
        v: int = 2
