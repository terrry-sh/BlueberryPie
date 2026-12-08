# Feature: Lexical scope declarations (pass)
# expect: ok
count = 0

def bump() -> None:
    global count
    count = count + 1
