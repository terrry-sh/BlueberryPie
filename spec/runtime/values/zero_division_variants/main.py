try:
    print(1.0 / 0.0)
except ZeroDivisionError:
    print("float zero")

try:
    print(3 % 0)
except ZeroDivisionError:
    print("mod zero")
