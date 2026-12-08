# Feature: Unions stay minimal and flat
# Joining types repeatedly flattens nested unions and drops duplicates, so a
# three-way union is spelled exactly once and stays one static type.
# expect: ok
def pick(flag: int) -> int | str | None:
    if flag == 0:
        return "zero"
    if flag < 0:
        return None
    return flag

values: list[int | str] = [1, "a", 2]
table: dict[str, int | str | bool] = {"a": 1, "b": True, "c": "x"}
out: int | str | None = pick(-1)
print(values[1], table["b"], out)
