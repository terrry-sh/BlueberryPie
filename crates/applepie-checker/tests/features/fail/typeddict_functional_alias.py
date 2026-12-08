# Feature: an imported alias cannot make functional TypedDict admissible.
# expect: AP1009
from typing import TypedDict as TD

Movie = TD("Movie", {"name": str})
