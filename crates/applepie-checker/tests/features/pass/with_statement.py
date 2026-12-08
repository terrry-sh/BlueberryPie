# Feature: checked context-manager methods and enter-result binding.
# expect: ok
class Manager:
    def __enter__(self) -> int:
        return 1
    def __exit__(self, kind: object, error: object, trace: object) -> bool:
        return False

manager = Manager()
with manager as value:
    result: int = value
