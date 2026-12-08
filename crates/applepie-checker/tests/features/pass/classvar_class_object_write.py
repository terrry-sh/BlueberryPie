# Feature: ClassVar write through the class object (pass)
# The typing spec's sanctioned class-variable write goes through the *class*
# (`Starship.stats = {}`), never through an instance.
# expect: ok
from typing import ClassVar


class Starship:
    damage: int
    stats: ClassVar[dict[str, int]] = {}

    def __init__(self, damage: int) -> None:
        self.damage = damage


ship: Starship = Starship(3000)
Starship.stats = {"hits": 0}
n: int = ship.stats["hits"]
