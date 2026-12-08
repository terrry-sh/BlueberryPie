# Feature: Variable type inference
# Module-level and function-local variables may drop their type annotation;
# the checker infers a specific type from the initializer. Only class fields
# (dataclass-style records) stay explicit. Ambiguous or unresolved inference
# is an error (AP2012; see fail/ambiguous_inference.py).
# expect: ok
count = 5
label = "apple"
ratio = 1.5
flag = True

nums = [1, 2, 3]
table = {"a": 1}

def add_one(x: int) -> int:
    return x + 1

total = count + len(nums)
print(total, label, flag)
