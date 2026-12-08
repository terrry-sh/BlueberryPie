# Feature: Instance field write through the class object (fail)
# A class object only accepts class-level state: instance fields must be
# assigned through an instance receiver.
# expect: AP2040
class Starship:
    damage: int

    def __init__(self, damage: int) -> None:
        self.damage = damage


Starship.damage = 5
