# Feature: Triple-quoted docstrings and multiline strings.
# expect: ok
def f() -> str:
    """Documented function."""
    return '''first
second'''
