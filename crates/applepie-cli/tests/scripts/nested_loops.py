total = 0
for i in range(1, 4):
    j = 0
    while j < i:
        if j == 1:
            total = total + 10
        else:
            total = total + 1
        j = j + 1
print(total)

def grade(n):
    if n >= 90:
        return "A"
    elif n >= 80:
        return "B"
    elif n >= 70:
        return "C"
    else:
        return "F"

print(grade(95))
print(grade(85))
print(grade(72))
print(grade(50))