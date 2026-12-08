def summarize(rows: list[tuple[str, int]]) -> tuple[int, int]:
    totals: dict[str, int] = {}
    seen: set[str] = set()
    for name, amount in rows:
        if amount < 0:
            continue
        seen.add(name)
        if name in totals:
            totals[name] = totals[name] + amount
        else:
            totals[name] = amount
    total: int = 0
    for name in totals:
        print(name, totals[name])
        total += totals[name]
    large: list[str] = [name for name in totals if totals[name] > 3]
    print(large, len(seen))
    return (len(totals), total)

print(summarize([]))
print(summarize([("a", 9223372036854775807 + 1), ("ignored", -5), ("b", 3), ("a", 2)]))
