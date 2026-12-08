# upstream: typeddicts_alt_syntax.py
# expect: AP1009
from typing import TypedDict


Movie = TypedDict("Movie", {"name": str, "year": int})
