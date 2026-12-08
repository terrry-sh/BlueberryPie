# Feature: functional TypedDict declarations are explicitly excluded.
# expect: AP1009
from typing import TypedDict

Movie = TypedDict("Movie", {"name": str})
