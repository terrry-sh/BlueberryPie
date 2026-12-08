# upstream: typeddicts_type_consistency.py
# adapted existing behavior only
# expect: ok
from typing import TypedDict


class Movie(TypedDict):
    name: str
    year: int


class Named(TypedDict):
    name: str


movie: Movie = {"name": "Blade Runner", "year": 1982}
also_movie: Movie = Movie(name="Arrival", year=2016)
title: str = movie["name"]
movie["year"] = 1983
named: Named = movie


def movie_title(item: Movie) -> str:
    return item["name"]


def copy_movie(item: Movie) -> Movie:
    return {"name": item["name"], "year": item["year"]}


from_literal: str = movie_title({"name": "Alien", "year": 1979})
