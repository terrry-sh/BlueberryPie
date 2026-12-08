# Feature: Dict subscript with a mismatched key type (rejected)
# Reading `table[k]` requires k to match the declared key type; a wrong key
# would silently read an absent entry.
# expect: AP2060
table: dict[str, int] = {"a": 1}
value: int = table[1]
