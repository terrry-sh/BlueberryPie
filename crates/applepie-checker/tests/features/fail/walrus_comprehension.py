# Feature: Comprehension assignment expressions need enclosing-scope binding.
# expect: AP0001
values: list[int] = [1]
result = [(number := value) for value in values]
