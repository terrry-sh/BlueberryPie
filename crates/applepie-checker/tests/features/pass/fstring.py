# Feature: finite, statically checked f-string interpolation.
# expect: ok
name: str = "Ada"
greeting: str = f"hello {name}!"
braces: str = F"{{{name}}}"
literal: str = f"{{name}}"
