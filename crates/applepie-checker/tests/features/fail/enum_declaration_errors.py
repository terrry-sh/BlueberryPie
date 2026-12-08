# Feature: Enum declarations use the strict M25 body profile (fail)
# expect: AP1011 AP2103

from enum import Enum


class Bad[T](Enum):
    DYNAMIC = make()
    annotated: int = 1
