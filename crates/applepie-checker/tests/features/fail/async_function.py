# Feature: async functions (fail)
# Coroutines require an event loop; the subset models direct calls only.
# expect: AP0001
async def g() -> None:
    pass
