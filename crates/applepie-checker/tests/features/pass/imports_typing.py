# Feature: typing imports
# The approved typing surface is importable: Protocol, Final, Callable, List,
# Dict, Tuple, Optional, Union. `Any` is deliberately excluded (AP1006; see
# fail/any_use.py), and unknown names are AP3003.
# expect: ok
from typing import Protocol, Final, Callable, List, Dict, Tuple, Optional, Union
