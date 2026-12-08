# expect: AP2010 AP2010 AP2060 AP2060
from typing import TypedDict


class Movie(TypedDict):
    name: str
    year: int


missing: Movie = {"name": "Alien"}
wrong: Movie = {"name": "Alien", "year": "old"}
bad_read: int = wrong["director"]
wrong["year"] = "old"
