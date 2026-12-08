# Feature: Membership operand type mismatch (rejected)
# A list membership tests elements and a dict membership tests keys; an
# operand of the wrong type would always be False by accident.
# expect: AP2031 AP2031
xs: list[int] = [1, 2]
hit: bool = "one" in xs
d: dict[str, int] = {"a": 1}
key_hit: bool = 1 in d
