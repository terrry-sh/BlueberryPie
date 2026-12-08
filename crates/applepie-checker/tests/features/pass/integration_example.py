# Feature: A realistic program (ok)
# A small account system composing most of the checked surface: protocols,
# Optional fields with narrowing, generics, builtins, while loops, and
# conditional expressions.
# expect: ok
from typing import Protocol
from typing import Optional

class Describable(Protocol):
    label: str

    def summary(self) -> str:
        return ""

class Account:
    label: str
    balance: int
    history: list[int]

    def __init__(self, label: str) -> None:
        self.label = label
        self.balance = 0
        self.history = []

    def deposit(self, amount: int) -> int:
        if amount <= 0:
            return self.balance
        self.balance = self.balance + amount
        push(self.history, amount)
        return self.balance

    def withdraw(self, amount: int) -> int:
        if amount > self.balance:
            return self.balance
        self.balance = self.balance - amount
        push(self.history, 0 - amount)
        return self.balance

    def summary(self) -> str:
        head: str = self.label + ": "
        return head + "balance tracked"

def report(item: Describable) -> str:
    return item.summary()

acct = Account("wallet")
acct.deposit(100)
acct.deposit(30)
acct.withdraw(50)

total: int = 0
for entry in acct.history:
    total = total + entry

largest: int = 0
i: int = 0
while i < len(acct.history):
    candidate: int = acct.history[i]
    largest = candidate if candidate > largest else largest
    i = i + 1

print(report(acct))
print(total, largest, len(acct.history))

maybe: Optional[int] = pop(acct.history)
last: int = maybe if maybe != None else 0
print(last)
