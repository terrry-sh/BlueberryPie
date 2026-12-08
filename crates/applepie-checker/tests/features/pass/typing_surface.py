# Feature: Full typing surface (ok)
# The `typing.X` spellings resolve like their lowercase builtins: List, Dict,
# Tuple (list-shaped), Optional (T | None), and Union.
# expect: ok
from typing import List, Dict, Tuple, Optional, Union

xs: List[int] = [1, 2, 3]
table: Dict[str, int] = {"a": 1}
maybe: Optional[int] = None
u: Union[int, str] = 1
u = "s"
pair: Tuple[int, str] = (1, "s")