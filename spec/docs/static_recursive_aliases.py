type Json = None | bool | int | str | list[Json] | dict[str, Json]
type Tree[T] = T | tuple[Tree[T], Tree[T]]
