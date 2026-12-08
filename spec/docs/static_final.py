from typing import Final

class Configuration:
    port: Final[int]

    def __init__(self, port: int) -> None:
        self.port = port
