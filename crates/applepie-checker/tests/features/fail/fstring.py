# Feature: f-string format specifications remain excluded.
# expect: AP0001
name = "ada"
msg: str = f"hello {name:>8}"
