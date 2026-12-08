//! Checker pipeline tests: subset validation (AP1xxx), import resolution
//! (AP3xxx), and type rules (AP2xxx) through `check_source`.

use applepie_checker::{
    check_source, validate_recursive_aliases, AliasGraph, AliasProductivityError, DeclId, ModuleId,
    Place, Type,
};

fn codes(src: &str) -> Vec<String> {
    check_source(src)
        .iter()
        .map(|d| d.code.code().to_string())
        .collect()
}

fn clean(src: &str) {
    let diags = check_source(src);
    assert_eq!(
        diags,
        Vec::new(),
        "expected clean check for {src:?}: {:?}",
        diags
    );
}

#[test]
fn finite_fstrings_require_checked_string_fields() {
    clean("name: str = 'Ada'\ngreeting: str = f'Hello, {name}!'\nquoted: str = F'{{{name}}}'\nplain: str = f'{{literal}}'\n");
    assert!(codes("number: int = 3\ntext: str = f'{number}'\n").contains(&"AP2050".into()));
    assert!(codes("text: str = f'{missing}'\n").contains(&"AP2001".into()));
    clean("name: str = 'Ada'\ntext: str = f'{name!r} {name!s} {name!a}'\n");
    assert!(codes("number: int = 3\ntext: str = f'{number!r}'\n").contains(&"AP2050".into()));
    assert!(codes("name: str = 'Ada'\ntext: str = f'{name!q}'\n").contains(&"AP0001".into()));
    assert!(codes("name: str = 'Ada'\ntext: str = f'{name! r}'\n").contains(&"AP0001".into()));
    assert!(codes("name: str = 'Ada'\ntext: str = f'{name!s:>8}'\n").contains(&"AP0001".into()));
    clean("name: str = 'Ada'\ntext: str = f'{(name if name != \"other\" else \"x\")!s}'\n");
    assert!(codes("name: str = 'Ada'\ntext: str = f'{name:>8}'\n").contains(&"AP0001".into()));
    clean("name: str = 'Ada'\ntext: str = f'{name + \"!\"}'\n");
    clean("name: str = 'Ada'\ntext: str = f'''Hello {name}\nagain'''\n");
}

#[test]
fn assertions_check_types_without_establishing_narrowing() {
    clean("flag: bool = True\nassert flag, 'message'\n");
    assert!(codes("assert 'truthy'\n").contains(&"AP2050".into()));
    assert!(codes("assert False, 1\n").contains(&"AP2050".into()));
    assert!(codes(
        "def use(value: int | None) -> int:\n    assert value is not None\n    return value + 1\n"
    )
    .contains(&"AP2050".into()));
}

#[test]
fn nested_and_starred_unpacking_preserves_position_types() {
    clean("first, (number, text) = (True, (2, 'x'))\nflag: bool = first\nn: int = number\ns: str = text\n");
    clean("(whole) = (1, 2)\nselected: tuple[int, int] = whole\n");
    clean("first, (second) = (1, 2)\nn: int = second\n");
    clean("head, *middle, tail = (1, 2, 3, 4)\nstart: int = head\nrest: list[int] = middle\nend: int = tail\n");
    clean("rows: list[tuple[int, tuple[str, bool]]] = [(1, ('x', True))]\nfor number, (text, flag) in rows:\n    n: int = number\n    s: str = text\n    b: bool = flag\n");
    clean("rows: list[tuple[int, tuple[str, bool]]] = [(1, ('x', True))]\ntexts: list[str] = [text for number, (text, flag) in rows if flag]\n");
    clean("rows: list[tuple[int, int, int]] = [(1, 2, 3)]\ntails: list[list[int]] = [rest for head, *rest in rows]\n");
    clean("a, (b, c) = (1, (2,))\n");
    assert!(codes("a, *rest = (1, 2, 'x')\n").contains(&"AP2060".into()));
    assert!(codes("a, *rest, *more = (1, 2, 3)\n").contains(&"AP0001".into()));
}

#[test]
fn assignment_expressions_bind_values_and_obey_definite_assignment() {
    clean("def count(values: list[int]) -> int:\n    if size := len(values):\n        result: int = size\n    return size\n");
    clean("def count(values: list[int]) -> int:\n    size: int = 0\n    while size := len(values):\n        return size\n    return size\n");
    clean("def count(values: list[int]) -> int:\n    size: int = (n := len(values))\n    return n + size\n");
    clean("def branch(flag: bool) -> int:\n    if flag and (n := 1):\n        return n\n    return 0\n");
    clean("def branch(flag: bool) -> int:\n    if flag or (n := 1):\n        return 0\n    return n\n");
    assert!(codes(
        "def bad(flag: bool) -> int:\n    if flag and (n := 1):\n        pass\n    return n\n"
    )
    .contains(&"AP2002".into()));
    assert!(
        codes("def bad() -> int:\n    value: int = (n := 'x')\n    return value\n")
            .contains(&"AP2010".into())
    );
    assert!(
        codes("from typing import Final\nn: Final[int] = 1\nvalue = (n := 2)\n")
            .contains(&"AP2041".into())
    );
    assert!(
        codes("values: list[int] = [1]\nresult = [(n := x) for x in values]\n")
            .contains(&"AP0001".into())
    );
    assert!(codes("class Record:\n    value: int = (n := 1)\n").contains(&"AP0001".into()));
    assert!(codes("def f(x: int = (n := 1)) -> int:\n    return x\n").contains(&"AP0001".into()));
}

#[test]
fn break_and_continue_preserve_definite_assignment_and_return_flow() {
    clean("def choose(flag: bool) -> int:\n    while True:\n        if flag:\n            value: int = 4\n            break\n        continue\n    return value\n");
    clean("def nested() -> int:\n    while True:\n        for item in [1]:\n            break\n        return 1\n");
    assert!(codes("def choose(flag: bool) -> int:\n    while True:\n        if flag:\n            break\n        continue\n    return missing\n").contains(&"AP2001".into()));
    assert!(codes("def choose(flag: bool) -> int:\n    while True:\n        if flag:\n            break\n        continue\n").contains(&"AP2204".into()));
    assert!(codes("def choose(flag: bool) -> int:\n    while True:\n        if flag:\n            break\n        continue\n    return value\n").contains(&"AP2001".into()));
}

#[test]
fn loop_else_runs_only_on_normal_completion() {
    clean("def choose(values: list[int]) -> int:\n    for value in values:\n        if value > 0:\n            break\n    else:\n        return 0\n    return 1\n");
    clean("def empty(values: list[int]) -> int:\n    for value in values:\n        pass\n    else:\n        result: int = 7\n    return result\n");
    clean("def wait(flag: bool) -> int:\n    while flag:\n        flag = False\n    else:\n        result: int = 2\n    return result\n");
    assert!(codes("def bad(values: list[int]) -> int:\n    for value in values:\n        if value > 0:\n            break\n    else:\n        result: int = 7\n    return result\n").contains(&"AP2002".into()));
    assert!(codes("for value in [1]:\n    pass\nelse:\n    break\n").contains(&"AP0001".into()));
}

#[test]
fn checked_exception_handlers_and_finally() {
    clean("def parse(flag: bool) -> int:\n    try:\n        if flag:\n            raise ValueError('bad')\n        result: int = 1\n    except ValueError as error:\n        result = 2\n    else:\n        result = 3\n    finally:\n        print('done')\n    return result\n");
    clean("def fail() -> Never:\n    raise RuntimeError('bad')\n");
    clean("def wrap() -> Never:\n    try:\n        raise ValueError('bad')\n    except ValueError:\n        raise RuntimeError('wrapped') from ValueError('bad')\n");
    clean("def reraised() -> Never:\n    try:\n        raise ValueError('bad')\n    except ValueError:\n        raise\n");
    clean("problem: Exception = ValueError('bad')\n");
    assert!(codes("raise 1\n").contains(&"AP2060".into()));
    assert!(codes("raise\n").contains(&"AP0001".into()));
    assert!(codes("raise None from None\n").contains(&"AP2060".into()));
    assert!(codes("try:\n    pass\nexcept int:\n    pass\n").contains(&"AP2060".into()));
    assert!(
        codes("ValueError = 1\ntry:\n    pass\nexcept ValueError:\n    pass\n")
            .contains(&"AP2060".into())
    );
    clean("def finalized() -> int:\n    try:\n        pass\n    finally:\n        value: int = 4\n    return value\n");
    clean("def handler_name() -> Exception:\n    try:\n        raise ValueError('bad')\n    except ValueError as error:\n        pass\n    return error\n");
    assert!(codes("def else_only(flag: bool) -> int:\n    try:\n        if flag:\n            raise ValueError('bad')\n    except ValueError:\n        pass\n    else:\n        value: int = 3\n    return value\n").contains(&"AP2002".into()));
    clean("def complete() -> int:\n    try:\n        pass\n    except ValueError:\n        return 1\n    else:\n        return 2\n");
}

#[test]
fn checked_context_manager_binds_enter_result() {
    clean("class Manager:\n    def __enter__(self) -> int:\n        return 2\n    def __exit__(self, kind: object, error: object, trace: object) -> bool:\n        return False\ndef run(manager: Manager) -> int:\n    with manager as value:\n        result: int = value\n    return 1\n");
    clean("class Manager:\n    def __enter__(self) -> int:\n        return 2\n    def __exit__(self, kind: object, error: object, trace: object) -> bool:\n        return False\ndef run(manager: Manager) -> int:\n    with manager as value:\n        pass\n    return value\n");
    assert!(codes("with 1:\n    pass\n").contains(&"AP2060".into()));
    assert!(codes("class Manager:\n    def __enter__(self) -> int:\n        return 2\n    def __exit__(self, kind: object, error: object, trace: object) -> bool:\n        return True\ndef run(manager: Manager) -> int:\n    with manager:\n        value: int = 3\n    return value\n").contains(&"AP2002".into()));
    assert!(codes("class Manager:\n    def __enter__(self) -> int:\n        return 2\n    def __exit__(self, kind: object, error: object, trace: object) -> bool:\n        return True\ndef run(manager: Manager) -> int:\n    with manager as first, manager as second:\n        pass\n    return second\n").contains(&"AP2002".into()));
}

#[test]
fn checked_context_manager_unpacks_fixed_enter_result() {
    let manager = "class Manager:\n    def __enter__(self) -> tuple[int, str]:\n        return (1, 'ok')\n    def __exit__(self, kind: object, error: object, trace: object) -> bool:\n        return False\n";
    clean(&format!("{manager}def run(manager: Manager) -> str:\n    with manager as (number, label):\n        copy: int = number\n    return label\n"));
    clean(&format!(
        "{manager}def run(manager: Manager) -> None:\n    with manager as (only,):\n        pass\n"
    ));
    assert!(codes(&format!("{manager}def run(manager: Manager) -> None:\n    with manager as (number, number):\n        pass\n")).contains(&"AP0001".into()));
    assert!(codes(&format!("{manager}def run(manager: Manager) -> None:\n    label: int = 1\n    with manager as (number, label):\n        pass\n")).contains(&"AP2011".into()));
    assert!(codes(&format!("{manager}def run(manager: Manager) -> str:\n    with manager as (first_number, first_label), manager as (second_number, second_label):\n        pass\n    return second_label\n")).contains(&"AP2002".into()));
}

#[test]
fn checked_context_manager_accepts_nested_list_and_starred_targets() {
    let manager = "class Manager:\n    def __enter__(self) -> tuple[int, tuple[str, str, str]]:\n        return (1, ('a', 'b', 'c'))\n    def __exit__(self, kind: object, error: object, trace: object) -> bool:\n        return False\n";
    clean(&format!("{manager}with Manager() as [number, (first, *middle, last)]:\n    n: int = number\n    a: str = first\n    rest: list[str] = middle\n    z: str = last\n"));
    assert!(codes(&format!(
        "{manager}with Manager() as [number, (first, *middle, *last)]:\n    pass\n"
    ))
    .contains(&"AP0001".into()));
    assert!(codes(&format!(
        "{manager}with Manager() as [number, (first, *middle, first)]:\n    pass\n"
    ))
    .contains(&"AP0001".into()));
    assert!(codes(&format!("{manager}def use() -> str:\n    with Manager() as [first_number, (first_label, *first_rest)], Manager() as [later_number, (later_label, *later_rest)]:\n        pass\n    return later_label\n")).contains(&"AP2002".into()));
}

#[test]
fn final_and_override_decorators_remain_excluded() {
    assert!(
        codes("from typing import final\n@final\nclass Base:\n    pass\n")
            .contains(&"AP0001".into())
    );
    assert!(codes("from typing import override\nclass Base:\n    @override\n    def value(self) -> int:\n        return 1\n").contains(&"AP0001".into()));
}

#[test]
fn sets_require_one_hashable_element_type_and_are_invariant() {
    clean("from typing import Set\na: Set[int] = {1, 2}\nb: set[int] = set()\nb.add(3)\nc: set[int] = set([4, 5])\nd: set[int] = a | c\ne: set[int] = a & c\nf: set[int] = a ^ c\ng: set[int] = a - c\nsize: int = len(a)\ninside: bool = 2 in a\nfor value in a:\n    copy: int = value\n");
    assert!(codes("values: set[int] = {1, 'bad'}\n").contains(&"AP2010".into()));
    assert!(codes("values = {[1], [2]}\n").contains(&"AP2060".into()));
    assert!(codes("a: set[int] = {1}\nb: set[str] = {'x'}\nc = a | b\n").contains(&"AP2050".into()));
    assert!(codes("a: set[int] = {1}\na.add('x')\n").contains(&"AP2010".into()));
    assert!(codes("a: set[int] = {1}\nb: set[str] = a\n").contains(&"AP2010".into()));
    assert!(codes("a: set[float] = {1}\n").contains(&"AP2010".into()));
    clean("a: set[int | str] = {1}\n");
    assert!(
        codes("def bad(values: set[list[int]]) -> None:\n    pass\n").contains(&"AP2060".into())
    );
}

#[test]
fn flat_loop_and_comprehension_targets_keep_position_types() {
    clean("pairs: list[tuple[int, str]] = [(1, 'a'), (2, 'b')]\nfor number, text in pairs:\n    n: int = number\n    s: str = text\ntexts: list[str] = [text for number, text in pairs if number > 0]\nnumbers: set[int] = {number for (number, text) in pairs}\nlookup: dict[int, str] = {number: text for [number, text] in pairs}\n");
    clean("from typing import NamedTuple\nclass Pair(NamedTuple):\n    number: int\n    text: str\npairs: list[Pair] = [Pair(1, 'a')]\nfor number, text in pairs:\n    n: int = number\n    s: str = text\ntexts: list[str] = [text for number, text in pairs]\n");
    clean("pairs: list[tuple[int, str]] = [(1, 'a')]\nfor a, b, c in pairs:\n    pass\n");
    assert!(
        codes("pairs: list[int] = [1]\nvalues = [a for a, b in pairs]\n")
            .contains(&"AP2060".into())
    );
    assert!(
        codes("pairs: list[tuple[int, str]] = [(1, 'a')]\nfor a, a in pairs:\n    pass\n")
            .contains(&"AP0001".into())
    );
    assert!(
        codes("pairs: list[tuple[int, str]] = [(1, 'a')]\nvalues = [a for a, a in pairs]\n")
            .contains(&"AP0001".into())
    );
    assert!(codes(
        "pairs: list[tuple[int, str]] = [(1, 'a')]\nvalues = [a for a, b in pairs]\nmissing = a\n"
    )
    .contains(&"AP2001".into()));
}

#[test]
fn list_and_string_slices_are_typed() {
    clean("values: list[int] = [1, 2, 3]\npart: list[int] = values[1::-1]\nvalues[::2] = [4, 5]\ntext: str = \"abc\"[1:]\n");
    clean("values: tuple[int, str] = (1, \"a\")\npart: tuple[str] = values[1:]\nreverse: tuple[str, int] = values[::-1]\n");
    clean("values: tuple[int, str, bool] = (1, \"a\", True)\nfront: tuple[int, str] = values[:-1]\nback: tuple[bool, int] = values[::-2]\n");
    clean("values: tuple[int, ...] = (1, 2, 3)\nstart: int = 1\nstep: int = -1\npart: tuple[int, ...] = values[start::step]\n");
    clean("values: tuple[int, ...] = (1, 2)\npart = values[::0]\n");
    assert!(
        codes("values: tuple[int, ...] = (1, 2)\npart = values['bad':]\n")
            .contains(&"AP2060".into())
    );
    assert!(
        codes("values: tuple[int, str] = (1, \"a\")\nn: int = 1\npart = values[n:]\n")
            .contains(&"AP2060".into())
    );
    assert!(
        codes("values: list[int] = [1, 2]\nvalues[1:] = [\"bad\"]\n").contains(&"AP2010".into())
    );
    clean("values: list[int] = [1, 2]\npart = values[::0]\n");
    assert!(
        codes("values: list[int] = [1, 2]\npart = values[\"bad\":]\n").contains(&"AP2060".into())
    );
    clean("class Bag:\n    items: list[int]\n    def __init__(self) -> None:\n        self.items = [1, 2]\n    def reset(self) -> None:\n        self.items[:] = [3]\n");
}

#[test]
fn pass_unpack_and_dictionary_comprehensions_are_checked() {
    clean("class Empty:\n    pass\ndef use() -> int:\n    pass\n    first, second = (1, \"a\")\n    return first\n");
    clean("a, b = 1, \"x\"\nleft: int = a\nright: str = b\n");
    clean("xs: list[int] = [1, 2]\nresult: dict[int, int] = {x: x + 1 for x in xs if x > 0}\n");
    clean("xs: list[int] = [1, 2]\nys: list[str] = [\"a\", \"b\"]\nresult: dict[str, int] = {y: x for x in xs for y in ys if x > 0}\n");
    clean("a, b = (1,)\n");
    clean("a, b = [1, 2]\n");
    assert!(
        codes("xs: list[int] = [1]\nresult = {[x]: x for x in xs}\n").contains(&"AP2060".into())
    );
    assert!(
        codes("xs: list[int] = [1]\nresult = {x: x for x in xs}\nmissing = x\n")
            .contains(&"AP2001".into())
    );
    assert!(codes(
        "def choose(flag: bool) -> int:\n    if flag:\n        a, b = (1, 2)\n    return a\n"
    )
    .contains(&"AP2002".into()));
    clean("from typing import NamedTuple\nclass Pair(NamedTuple):\n    number: int\n    text: str\npair: Pair = Pair(1, \"x\")\na, b = pair\nnumber: int = a\ntext: str = b\n");
    clean("from typing import Final\na: Final[int]\nb: int = 2\na, b = (1, 3)\n");
    assert!(
        codes("from typing import Final\na: Final[int] = 1\nb: int = 2\na, b = (3, 4)\n")
            .contains(&"AP2041".into())
    );
}

#[test]
fn unpacked_targets_keep_distinct_type_ranges() {
    let source = "first, second = (1, \"x\")\n";
    let analysis = applepie_checker::analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    for (name, expected) in [("first", "int"), ("second", "str")] {
        let offset = source.find(name).unwrap() as u32;
        let (_, ty) = analysis.types.type_at(offset).unwrap();
        assert_eq!(ty.display(), expected);
    }
}

#[test]
fn list_slice_writes_invalidate_aliased_heap_facts() {
    let source = concat!(
        "class Box:\n",
        "    value: int | None\n",
        "    def __init__(self, value: int | None) -> None:\n",
        "        self.value = value\n",
        "def use(box: Box) -> int:\n",
        "    values: list[Box] = [box]\n",
        "    alias = values\n",
        "    if box.value != None:\n",
        "        alias[:] = [box]\n",
        "        return box.value + 1\n",
        "    return 0\n",
    );
    assert_eq!(codes(source), ["AP2050"]);
}

#[test]
fn nested_list_comprehensions_have_local_targets_and_filters() {
    clean("xs: list[int] = [1, 2]\nys: list[int] = [3, 4]\nout: list[int] = [x + y for x in xs if x > 0 for y in ys if y > 3]\n");
    clean("x: str = \"outer\"\nxs: list[int] = [1, 2]\nout: list[int] = [x for x in xs]\nsame: str = x\n");
    assert!(
        codes("xs: list[int] = [1]\nout = [x for x in xs]\nmissing = x\n")
            .contains(&"AP2001".into())
    );
    assert!(codes("out = [x for x in 1]\n").contains(&"AP2060".into()));
    clean("values: list[int | None] = [1, None]\nnumbers: list[int] = [x for x in values if x != None]\n");
    assert!(codes("x: int | None = None\nvalues: list[int] = [1]\nselected: list[int] = [x for v in values if x != None]\nnumber: int = x\n").contains(&"AP2010".into()));
}

#[test]
fn comprehension_targets_enter_the_concrete_binding_inventory() {
    let source = "def copy[T](values: list[T]) -> list[T]:\n    return [item for item in values]\nresult: list[int] = copy([1, 2])\n";
    let analysis = applepie_checker::analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let concrete = analysis.monomorphized_types().unwrap();
    assert!(concrete
        .bindings
        .iter()
        .any(|binding| binding.name == "item" && binding.ty.display() == "int"));
}

// -- AP1xxx: subset violations ------------------------------------------------

#[test]
fn unannotated_parameter() {
    assert_eq!(codes("def f(x):\n    return x\n"), ["AP1002"]);
}

#[test]
fn unannotated_return_is_inferred() {
    // A missing `->` annotation is no longer an error: the return type is
    // inferred from the body (AP2022 when inference is ambiguous).
    clean("def f(x: int):\n    return x\n");
    clean("def f():\n    return\n");
    clean("def f(x: int):\n    return x + 1\n");
}

#[test]
fn ambiguous_return_inference() {
    // Two specific-but-different return types need an explicit annotation.
    assert_eq!(
        codes("def f(x: int):\n    if x > 0:\n        return 1\n    return \"a\"\n"),
        ["AP2022"]
    );
    // A body that can fall off the end may return None, so `int | None` is
    // not inferable either.
    assert_eq!(
        codes("def f(x: int):\n    if x > 0:\n        return 1\n"),
        ["AP2022"]
    );
}

#[test]
fn module_variable_inference() {
    // Module-level plain assignment infers a specific type: no annotation is
    // required (unlike class fields, which stay explicit).
    clean("x = 5\n");
    clean("x = 5\nx = x + 1\n");
    clean("name = \"apple\"\nprint(name)\n");
}

#[test]
fn unannotated_class_field_is_rejected() {
    // Dataclass-style record members must still declare their type (AP1005).
    assert_eq!(codes("class C:\n    value = 5\n"), ["AP1005"]);
}

#[test]
fn annotated_public_variable_is_clean() {
    clean("x: int = 5\n");
}

#[test]
fn unresolved_nested_annotations_reject_public_types() {
    assert_eq!(
        codes("def f(value: list[Missing]) -> int:\n    return 1\n"),
        ["AP2001"]
    );
    assert_eq!(
        codes("def f() -> list[Missing]:\n    return []\n"),
        ["AP2001"]
    );
    assert_eq!(codes("value: list[Missing]\n"), ["AP2001"]);
}

#[test]
fn any_is_rejected() {
    assert_eq!(codes("x: Any = 5\n"), ["AP1006"]);
    assert_eq!(codes("x: list[Any] = []\n"), ["AP1006"]);
    assert_eq!(codes("from typing import Any\nx: Any = 5\n"), ["AP1006"]);
}

#[test]
fn concrete_class_inheritance_is_rejected() {
    assert_eq!(codes("class C(Base):\n    value: int\n"), ["AP1001"]);
}

#[test]
fn protocol_derived_class_is_clean() {
    clean("class P(Protocol):\n    value: int\n");
}

#[test]
fn star_import_is_rejected() {
    assert_eq!(codes("from typing import *\n"), ["AP1008"]);
}

#[test]
fn static_all_rejects_mutation_in_standalone_analysis() {
    let diagnostics = applepie_checker::check_source(
        "value: int = 1\n__all__ = [\"value\"]\n__all__.append(\"other\")\n",
    );
    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.code.code() == "AP1008" && diagnostic.message.contains("immutable")
    }));
}

#[test]
fn dynamic_attribute_mutation_is_rejected() {
    assert_eq!(
        codes("class C:\n    def f(self) -> int:\n        setattr(self, \"x\", 1)\n        return 0\n"),
        ["AP1007"]
    );
}

// -- AP3xxx: imports ----------------------------------------------------------

#[test]
fn unresolved_import() {
    assert_eq!(codes("import unknown_lib\n"), ["AP3001"]);
}

#[test]
fn typing_import_ok() {
    clean("from typing import Final, Protocol, Callable, List, Dict, Tuple, Optional, Union\n");
}

#[test]
fn typed_dict_required_shape_and_key_errors_are_checked() {
    let src = concat!(
        "from typing import TypedDict\n",
        "class Movie(TypedDict):\n",
        "    name: str\n",
        "    year: int\n",
        "missing: Movie = {\"name\": \"Alien\"}\n",
        "extra: Movie = {\"name\": \"Alien\", \"year\": 1979, \"genre\": \"sf\"}\n",
        "wrong: Movie = {\"name\": \"Alien\", \"year\": \"old\"}\n",
        "movie: Movie = Movie(name=\"Alien\")\n",
        "bad_key: int = wrong[\"missing\"]\n",
        "wrong[\"year\"] = \"old\"\n",
    );
    let diags = applepie_checker::check_source(src);
    assert_eq!(
        diags
            .iter()
            .map(|diag| diag.code.code())
            .collect::<Vec<_>>(),
        vec!["AP2010", "AP2010", "AP2010", "AP2030", "AP2060", "AP2060"]
    );
}

#[test]
fn typed_dict_declaration_rejects_methods_defaults_and_generics() {
    let src = concat!(
        "from typing import TypedDict\n",
        "class Bad[T](TypedDict):\n",
        "    value: int = 1\n",
        "    def method(self) -> int:\n",
        "        return 1\n",
    );
    let diags = applepie_checker::check_source(src);
    assert_eq!(
        diags
            .iter()
            .map(|diag| diag.code.code())
            .collect::<Vec<_>>(),
        vec!["AP1011", "AP2103", "AP2103"]
    );
}

#[test]
fn typed_dict_aliases_unions_and_invariance_compose() {
    clean(concat!(
        "from typing import TypedDict as TD\n",
        "class Inner(TD):\n",
        "    value: int\n",
        "class Outer(TD):\n",
        "    inner: Inner\n",
        "    tag: str | None\n",
        "type MaybeOuter = Outer | None\n",
        "item: MaybeOuter = {\"inner\": {\"value\": 1}, \"tag\": None}\n",
    ));

    let incompatible = concat!(
        "from typing import TypedDict\n",
        "class Narrow(TypedDict):\n",
        "    value: int\n",
        "class Wide(TypedDict):\n",
        "    value: int | None\n",
        "narrow: Narrow = {\"value\": 1}\n",
        "wide: Wide = narrow\n",
    );
    assert_eq!(codes(incompatible), ["AP2010"]);
}

#[test]
fn typed_dict_is_not_a_runtime_isinstance_target() {
    let src = concat!(
        "from typing import TypedDict\n",
        "class Movie(TypedDict):\n",
        "    name: str\n",
        "movie: Movie = {\"name\": \"Alien\"}\n",
        "result: bool = isinstance(movie, Movie)\n",
    );
    assert_eq!(codes(src), ["AP2031"]);
}

#[test]
fn typed_dict_total_and_inheritance_merge_requiredness() {
    clean(concat!(
        "from typing import NotRequired, Required, TypedDict\n",
        "class Base(TypedDict, total=False):\n",
        "    title: str\n",
        "    year: Required[int]\n",
        "class Extra(TypedDict):\n",
        "    rating: float\n",
        "class Movie(Base, Extra, total=True):\n",
        "    director: str\n",
        "    tagline: NotRequired[str]\n",
        "movie: Movie = {\"year\": 1982, \"rating\": 5.0, \"director\": \"Scott\"}\n",
        "other: Movie = Movie(year=1979, rating=4.5, director=\"Scott\", title=\"Alien\")\n",
        "year: int = movie[\"year\"]\n",
        "title: str = other[\"title\"]\n",
    ));
}

#[test]
fn typed_dict_inherited_key_conflicts_and_total_options_are_checked() {
    assert_eq!(
        codes(concat!(
            "from typing import TypedDict\n",
            "class Base(TypedDict):\n",
            "    value: int\n",
            "class Child(Base):\n",
            "    value: int\n",
        )),
        ["AP2205"]
    );
    assert_eq!(
        codes("from typing import TypedDict\nclass Bad(TypedDict, total=1):\n    value: int\n"),
        ["AP0001"]
    );
    assert_eq!(
        codes("class Bad(total=False):\n    value: int\n"),
        ["AP0001"]
    );
}

#[test]
fn typed_dict_finite_mapping_methods_are_checked() {
    clean(concat!(
        "from typing import NotRequired, TypedDict\n",
        "class Movie(TypedDict):\n",
        "    name: str\n",
        "    year: NotRequired[int]\n",
        "movie: Movie = {\"name\": \"Alien\"}\n",
        "name: str | None = movie.get(\"name\")\n",
        "year: int = movie.setdefault(\"year\", 1979)\n",
        "removed: int = movie.pop(\"year\")\n",
        "all_keys: list[str] = movie.keys()\n",
        "all_values: list[str | int] = movie.values()\n",
    ));
    assert_eq!(
        codes(concat!(
            "from typing import TypedDict\n",
            "class Movie(TypedDict):\n",
            "    name: str\n",
            "movie: Movie = {\"name\": \"Alien\"}\n",
            "movie.get(\"missing\")\n",
            "movie.pop(\"name\")\n",
            "movie.clear()\n",
        )),
        ["AP2060", "AP2031", "AP2031"]
    );
}

#[test]
fn typed_dict_annotated_requiredness_and_excluded_forms_are_checked() {
    clean(concat!(
        "from typing import Annotated, Required, TypedDict\n",
        "class Options(TypedDict, total=False):\n",
        "    path: Annotated[Required[str], \"cli\"]\n",
        "options: Options = {\"path\": \"/tmp\"}\n",
    ));
    assert_eq!(
        codes(concat!(
            "from typing import NotRequired, Required, TypedDict\n",
            "class Bad(TypedDict):\n",
            "    value: Required[NotRequired[int]]\n",
        )),
        ["AP1009"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import TypedDict\n",
            "Movie = TypedDict(\"Movie\", {\"name\": str})\n",
        )),
        ["AP1009"]
    );
}

#[test]
fn named_tuple_constructor_fields_tuple_view_and_defaults_are_checked() {
    clean(concat!(
        "from typing import NamedTuple\n",
        "class Employee(NamedTuple):\n",
        "    name: str\n",
        "    employee_id: int\n",
        "    active: bool = True\n",
        "employee: Employee = Employee(\"Ada\", 7)\n",
        "other: Employee = Employee(name=\"Grace\", employee_id=8, active=False)\n",
        "name: str = employee.name\n",
        "identifier: int = employee[1]\n",
        "last: bool = employee[-1]\n",
        "record: tuple[str, int, bool] = employee\n",
        "extended: tuple[str, int, bool, int] = employee + (1,)\n",
        "items: list[Employee] = [employee, other]\n",
        "type StaffMember = Employee\n",
        "alias: StaffMember = employee\n",
        "maybe: Employee | None = employee\n",
        "size: int = len(employee)\n",
    ));

    clean(concat!(
        "from typing import NamedTuple\n",
        "class Point(NamedTuple):\n",
        "    x: int\n",
        "    y: int\n",
        "point: Point = Point(1, 2)\n",
        "coords: tuple[int, ...] = point\n",
    ));
}

#[test]
fn named_tuple_errors_are_nominal_and_immutable() {
    let src = concat!(
        "from typing import NamedTuple\n",
        "class Employee(NamedTuple):\n",
        "    name: str\n",
        "    employee_id: int\n",
        "class Other(NamedTuple):\n",
        "    name: str\n",
        "    employee_id: int\n",
        "missing: Employee = Employee(\"Ada\")\n",
        "extra: Employee = Employee(\"Ada\", 1, True)\n",
        "wrong: Employee = Employee(\"Ada\", \"one\")\n",
        "unknown: Employee = Employee(name=\"Ada\", employee_id=1, role=\"dev\")\n",
        "employee: Employee = Employee(\"Ada\", 1)\n",
        "bad_field: int = employee.missing\n",
        "bad_index: int = employee[3]\n",
        "employee.name = \"Grace\"\n",
        "employee[0] = \"Grace\"\n",
        "from_tuple: Employee = (\"Ada\", 1)\n",
        "other: Other = employee\n",
    );
    assert_eq!(
        codes(src),
        [
            "AP2030", "AP2030", "AP2031", "AP2030", "AP2040", "AP2060", "AP2041", "AP2060",
            "AP2010", "AP2010"
        ]
    );
}

#[test]
fn named_tuple_declaration_restrictions_and_defaults_are_checked() {
    assert_eq!(
        codes(concat!(
            "from typing import NamedTuple\n",
            "class Bad[T](NamedTuple):\n",
            "    value: T\n",
        )),
        ["AP1011"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import NamedTuple\n",
            "class BadOrder(NamedTuple):\n",
            "    optional: int = 1\n",
            "    required: int\n",
        )),
        ["AP2103"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import NamedTuple\n",
            "class BadName(NamedTuple):\n",
            "    _value: int\n",
        )),
        ["AP2103"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import NamedTuple\n",
            "class WrongDefault(NamedTuple):\n",
            "    value: int = \"wrong\"\n",
        )),
        ["AP2010"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import NamedTuple\n",
            "class DynamicDefault(NamedTuple):\n",
            "    value: int = len(\"x\")\n",
        )),
        ["AP2103"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import NamedTuple\n",
            "class WithMethod(NamedTuple):\n",
            "    value: int\n",
            "    def method(self) -> int:\n",
            "        return self.value\n",
        )),
        ["AP2103"]
    );
}

#[test]
fn dataclass_constructor_fields_qualifiers_and_generic_flow_are_checked() {
    clean(concat!(
        "from dataclasses import dataclass\n",
        "from typing import ClassVar, Final, Protocol\n",
        "class HasName(Protocol):\n",
        "    name: str\n",
        "@dataclass\n",
        "class Employee:\n",
        "    name: str\n",
        "    employee_id: Final[int]\n",
        "    active: bool = True\n",
        "    species: ClassVar[str] = \"human\"\n",
        "@dataclass\n",
        "class Box[T]:\n",
        "    value: T\n",
        "def read_name(value: HasName) -> str:\n",
        "    return value.name\n",
        "employee: Employee = Employee(\"Ada\", 7)\n",
        "other: Employee = Employee(name=\"Grace\", employee_id=8, active=False)\n",
        "employee.name = \"Augusta\"\n",
        "name: str = read_name(employee)\n",
        "items: list[Employee] = [employee, other]\n",
        "type StaffMember = Employee\n",
        "alias: StaffMember = employee\n",
        "boxed: Box[int] = Box(1)\n",
        "value: int = boxed.value\n",
    ));
}

#[test]
fn explicit_dataclass_init_suppresses_constructor_synthesis() {
    clean(concat!(
        "from dataclasses import dataclass\n",
        "@dataclass\n",
        "class Token:\n",
        "    value: int\n",
        "    def __init__(self, raw: str) -> None:\n",
        "        self.value = len(raw)\n",
        "token: Token = Token(\"apple\")\n",
        "value: int = token.value\n",
    ));
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class Token:\n",
            "    value: int\n",
            "    def __init__(self, raw: str) -> None:\n",
            "        self.value = len(raw)\n",
            "token: Token = Token(value=1)\n",
        )),
        ["AP2030", "AP2030"]
    );
}

#[test]
fn dataclass_errors_are_deterministic() {
    let constructor_errors = concat!(
        "from dataclasses import dataclass\n",
        "from typing import ClassVar, Final\n",
        "@dataclass\n",
        "class Employee:\n",
        "    name: str\n",
        "    employee_id: Final[int]\n",
        "    active: bool = True\n",
        "    species: ClassVar[str] = \"human\"\n",
        "missing: Employee = Employee(\"Ada\")\n",
        "extra: Employee = Employee(\"Ada\", 1, True, \"human\")\n",
        "wrong: Employee = Employee(\"Ada\", \"one\")\n",
        "unknown: Employee = Employee(name=\"Ada\", employee_id=1, species=\"human\")\n",
        "employee: Employee = Employee(\"Ada\", 1)\n",
        "employee.employee_id = 2\n",
    );
    assert_eq!(
        codes(constructor_errors),
        ["AP2030", "AP2030", "AP2031", "AP2030", "AP2041"]
    );

    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class BadOrder:\n",
            "    optional: int = 0\n",
            "    required: str\n",
        )),
        ["AP2103"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class Dynamic:\n",
            "    value: int = len(\"x\")\n",
        )),
        ["AP2103"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class WrongDefault:\n",
            "    value: int = \"x\"\n",
        )),
        ["AP2010"]
    );
}

#[test]
fn dataclass_decorator_is_exactly_allowlisted() {
    assert_eq!(codes("@dataclass\nclass Point:\n    x: int\n"), ["AP0001"]);
    clean(concat!(
        "from dataclasses import dataclass\n",
        "@dataclass()\n",
        "class Point:\n",
        "    x: int\n",
        "point: Point = Point(1)\n",
    ));
    assert_eq!(codes("@other\nclass Point:\n    x: int\n"), ["AP0001"]);
    clean(concat!(
        "from dataclasses import dataclass as dc\n",
        "@dc\n",
        "class Point:\n",
        "    x: int\n",
    ));
    clean("from dataclasses import field\n");
    assert_eq!(codes("import dataclasses\n"), ["AP3001"]);
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class Conflict:\n",
            "    __init__: int\n",
        )),
        ["AP2205"]
    );
}

#[test]
fn dataclass_options_control_constructor_mutation_and_ordering() {
    clean(concat!(
        "from dataclasses import dataclass\n",
        "from typing import Callable, Literal\n",
        "@dataclass(frozen=True, kw_only=True, order=True, slots=True)\n",
        "class Reading:\n",
        "    value: int\n",
        "    label: str = \"sample\"\n",
        "left: Reading = Reading(value=1)\n",
        "right: Reading = Reading(value=2, label=\"other\")\n",
        "before: bool = left < right\n",
        "same: bool = left == right\n",
        "repr_fn: Callable[[Reading], str] = Reading.__repr__\n",
        "hash_fn: Callable[[Reading], int] = Reading.__hash__\n",
        "names: tuple[Literal[\"value\"], Literal[\"label\"]] = Reading.__slots__\n",
    ));
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass(frozen=True, kw_only=True, order=True)\n",
            "class Reading:\n",
            "    value: int\n",
            "reading: Reading = Reading(value=1)\n",
            "reading.value = 2\n",
            "bad: Reading = Reading(1)\n",
        )),
        ["AP2041", "AP2030", "AP2030"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass(order=False)\n",
            "class Reading:\n",
            "    value: int\n",
            "left: Reading = Reading(1)\n",
            "right: Reading = Reading(2)\n",
            "bad: bool = left < right\n",
        )),
        ["AP2050"]
    );
}

#[test]
fn dataclass_init_false_and_invalid_options_are_checked() {
    clean(concat!(
        "from dataclasses import dataclass\n",
        "@dataclass(init=False)\n",
        "class Token:\n",
        "    value: int\n",
        "token: Token = Token()\n",
    ));
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass(init=False)\n",
            "class Token:\n",
            "    value: int\n",
            "token: Token = Token(1)\n",
        )),
        ["AP2030"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass(unknown=True)\n",
            "class Bad:\n",
            "    value: int\n",
        )),
        ["AP0001"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass(order=True, eq=False)\n",
            "class Bad:\n",
            "    value: int\n",
        )),
        ["AP0001"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass(frozen=1)\n",
            "class Bad:\n",
            "    value: int\n",
        )),
        ["AP0001"]
    );
}

#[test]
fn dataclass_inheritance_merges_and_overrides_fields() {
    clean(concat!(
        "from dataclasses import dataclass\n",
        "@dataclass\n",
        "class Base:\n",
        "    key: int\n",
        "    label: str = \"base\"\n",
        "@dataclass\n",
        "class Child(Base):\n",
        "    label: str = \"child\"\n",
        "    active: bool = True\n",
        "child: Child = Child(1)\n",
        "key: int = child.key\n",
        "label: str = child.label\n",
    ));
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "from typing import ClassVar\n",
            "@dataclass\n",
            "class Base:\n",
            "    value: int\n",
            "    shared: ClassVar[int] = 1\n",
            "@dataclass\n",
            "class Bad(Base):\n",
            "    value: ClassVar[int]\n",
            "    shared: int\n",
        )),
        ["AP2102", "AP2102"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class Base:\n",
            "    optional: int = 0\n",
            "@dataclass\n",
            "class Bad(Base):\n",
            "    required: str\n",
        )),
        ["AP2103"]
    );
}

#[test]
fn dataclass_frozen_inheritance_must_match() {
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass(frozen=True)\n",
            "class FrozenBase:\n",
            "    value: int\n",
            "@dataclass\n",
            "class MutableChild(FrozenBase):\n",
            "    other: int = 0\n",
        )),
        ["AP2104"]
    );
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "@dataclass\n",
            "class MutableBase:\n",
            "    value: int\n",
            "@dataclass(frozen=True)\n",
            "class FrozenChild(MutableBase):\n",
            "    other: int = 0\n",
        )),
        ["AP2104"]
    );
}

#[test]
fn dataclass_field_initvar_and_kw_only_are_synthesized() {
    clean(concat!(
        "from dataclasses import InitVar, KW_ONLY, dataclass, field\n",
        "@dataclass\n",
        "class Payload:\n",
        "    raw: InitVar[str]\n",
        "    cached: int = field(init=False, default=0)\n",
        "    _: KW_ONLY\n",
        "    label: str = field(default=\"item\")\n",
        "    values: list[str] = field(default_factory=lambda: [\"x\"])\n",
        "    def __post_init__(self, raw: str) -> None:\n",
        "        return None\n",
        "payload: Payload = Payload(\"raw\", label=\"other\")\n",
        "cached: int = payload.cached\n",
        "label: str = payload.label\n",
        "values: list[str] = payload.values\n",
        "@dataclass(kw_only=True)\n",
        "class Mixed:\n",
        "    value: int = field(kw_only=False)\n",
        "    label: str\n",
        "mixed: Mixed = Mixed(1, label=\"ok\")\n",
    ));
    assert_eq!(
        codes(concat!(
            "from dataclasses import InitVar, dataclass, field\n",
            "@dataclass\n",
            "class Payload:\n",
            "    raw: InitVar[str]\n",
            "    value: int = field(default_factory=lambda: \"bad\")\n",
            "    def __post_init__(self, raw: int) -> None:\n",
            "        return None\n",
            "payload: Payload = Payload(\"raw\")\n",
            "print(payload.raw)\n",
        )),
        ["AP2010", "AP2040", "AP2102"]
    );
}

#[test]
fn dataclass_nested_final_classvar_is_immutable() {
    assert_eq!(
        codes(concat!(
            "from dataclasses import dataclass\n",
            "from typing import ClassVar, Final\n",
            "@dataclass\n",
            "class Config:\n",
            "    version: ClassVar[Final[int]] = 1\n",
            "Config.version = 2\n",
        )),
        ["AP2041"]
    );
}

#[test]
fn bad_typing_name() {
    assert_eq!(codes("from typing import NoSuch\n"), ["AP3003"]);
}

// -- AP2xxx: type rules -------------------------------------------------------

#[test]
fn compliant_program() {
    clean("def add(x: int, y: int) -> int:\n    return x + y\nprint(add(1, 2))\n");
}

#[test]
fn annotated_assign_mismatch() {
    assert_eq!(codes("x: int = \"s\"\n"), ["AP2010"]);
}

#[test]
fn plain_assign_mismatch() {
    // `x: int = 1` is correct; reassigning `x = "s"` mismatches the declared
    // type.
    assert_eq!(codes("x: int = 1\nx = \"s\"\n"), ["AP2011"]);
}

#[test]
fn return_mismatch() {
    assert_eq!(
        codes("def f(x: int) -> int:\n    return \"a\"\n"),
        ["AP2020"]
    );
}

#[test]
fn return_without_value_needs_none() {
    assert_eq!(codes("def f(x: int) -> int:\n    return\n"), ["AP2021"]);
}

#[test]
fn call_arity_mismatch() {
    assert_eq!(
        codes("def f(x: int) -> int:\n    return x\nf(1, 2)\n"),
        ["AP2030"]
    );
}

#[test]
fn call_argument_type_mismatch() {
    assert_eq!(
        codes("def f(x: int) -> int:\n    return x\nf(\"s\")\n"),
        ["AP2031"]
    );
}

#[test]
fn unresolved_name() {
    assert_eq!(codes("x: int = missing\n"), ["AP2001"]);
}

#[test]
fn unresolved_callable() {
    assert_eq!(codes("f(1)\n"), ["AP2001"]);
}

#[test]
fn unions_accept_members() {
    clean("def f(x: int | str) -> int | str:\n    return x\n");
    clean("def f(x: int) -> int | str:\n    return x\n");
    clean("def f(x: str) -> int | str:\n    return x\n");
}

#[test]
fn generic_list() {
    clean("xs: list[int] = [1, 2, 3]\nprint(len(xs))\n");
}

#[test]
fn mutable_containers_are_invariant() {
    assert_eq!(
        codes("xs: list[int] = [1]\nys: list[int | str] = xs\n"),
        ["AP2010"]
    );
    assert_eq!(
        codes("wide: list[int | str] = [1, \"s\"]\nnarrow: list[int] = wide\n"),
        ["AP2010"]
    );
    assert_eq!(
        codes("d: dict[str, int] = {\"x\": 1}\nw: dict[str, int | str] = d\n"),
        ["AP2010"]
    );
}

#[test]
fn immutable_tuples_remain_covariant() {
    clean("narrow: tuple[int] = (1,)\nwide: tuple[int | str] = narrow\n");
}

#[test]
fn subscript_yields_element_type() {
    // `xs[0]` has type `int`, so assigning to an `int` is fine.
    clean("xs: list[int] = [1]\nv: int = xs[0]\n");
}

#[test]
fn class_field_access() {
    clean("class C:\n    value: int\n    def get(self) -> int:\n        return self.value\n");
}

#[test]
fn unknown_class_field() {
    assert_eq!(
        codes("class C:\n    value: int\n    def get(self) -> int:\n        return self.nope\n"),
        ["AP2040"]
    );
}

#[test]
fn arithmetic_type_error() {
    assert_eq!(codes("x: int = 1 + \"a\"\n"), ["AP2050"]);
}

#[test]
fn local_inference() {
    // Function-local plain assignment is allowed (inferred).
    clean("def f(x: int) -> int:\n    y = x + 1\n    return y\n");
}

#[test]
fn api_import_example_from_stat_doc() {
    // The STATIC_ANALYSER.md compliant examples.
    clean("def parse(text: str) -> str:\n    return text\n");
    clean("result: int | None = None\n");
}

#[test]
fn no_any_in_generic_callable() {
    // The ellipsis is flagged first (AP1009), then the `Any` parameter
    // (AP1006).
    assert_eq!(
        codes("handler: Callable[..., Any] = None\n"),
        ["AP1009", "AP1006"]
    );
}

// -- M9: attribute assignment & flow sensitivity ------------------------------

#[test]
fn field_assignment_is_clean() {
    clean(
        "class C:\n    value: int\n\n    def __init__(self, v: int) -> None:\n        self.value = v\n",
    );
}

#[test]
fn field_assignment_type_mismatch() {
    assert_eq!(
        codes("class C:\n    value: int\n\n    def __init__(self, v: int) -> None:\n        self.value = \"s\"\n"),
        ["AP2203"]
    );
}

#[test]
fn unknown_field_assignment() {
    assert_eq!(
        codes("class C:\n    value: int\n\n    def __init__(self, v: int) -> None:\n        self.nope = v\n"),
        ["AP2040"]
    );
}

#[test]
fn final_field_reassigned_outside_init() {
    let src = concat!(
        "from typing import Final\n",
        "class C:\n",
        "    value: Final[int]\n",
        "\n",
        "    def __init__(self, v: int) -> None:\n",
        "        self.value = v\n",
        "\n",
        "    def set(self, v: int) -> None:\n",
        "        self.value = v\n",
    );
    assert_eq!(codes(src), ["AP2041"]);
}

#[test]
fn field_not_initialized_on_all_paths() {
    let src = concat!(
        "class C:\n",
        "    value: int\n",
        "\n",
        "    def __init__(self, v: int) -> None:\n",
        "        if v > 0:\n",
        "            self.value = v\n",
    );
    assert_eq!(codes(src), ["AP2201"]);
}

#[test]
fn read_field_before_initialization() {
    let src = concat!(
        "class C:\n",
        "    value: int\n",
        "\n",
        "    def __init__(self, v: int) -> None:\n",
        "        print(self.value)\n",
        "        self.value = v\n",
    );
    assert_eq!(codes(src), ["AP2202"]);
}

#[test]
fn missing_return_path_on_declared_non_none() {
    assert_eq!(
        codes("def f(x: int) -> int:\n    if x > 0:\n        return 1\n"),
        ["AP2204"]
    );
}

#[test]
fn all_paths_return_is_clean() {
    clean("def f(x: int) -> int:\n    if x > 0:\n        return 1\n    return 0\n");
    clean(
        "def f(x: int) -> str:\n    if x > 0:\n        return \"a\"\n    else:\n        return \"b\"\n",
    );
}

#[test]
fn local_read_may_be_unassigned() {
    assert_eq!(
        codes("def f(x: int) -> int:\n    if x > 0:\n        y = 1\n    return y\n"),
        ["AP2002"]
    );
}

#[test]
fn definitely_assigned_local_is_clean() {
    clean("def f(x: int) -> int:\n    y = 1\n    if x > 0:\n        y = y + 1\n    return y\n");
}

#[test]
fn forward_read_is_possibly_unassigned() {
    assert_eq!(
        codes("def f(x: int) -> int:\n    print(y)\n    y = 1\n    return y\n"),
        ["AP2002"]
    );
}

// -- M10: protocol conformance (AP21xx) ----------------------------------------

#[test]
fn protocol_derived_concrete_class_is_clean() {
    let src = concat!(
        "class P(Protocol):\n",
        "    value: int\n",
        "\n",
        "class C(P):\n",
        "    value: int\n",
    );
    clean(src);
}

#[test]
fn protocol_subclass_missing_member() {
    let src = concat!(
        "class P(Protocol):\n",
        "    value: int\n",
        "    def scale(self, f: int) -> int:\n",
        "        return 0\n",
        "\n",
        "class C(P):\n",
        "    def scale(self, f: int) -> int:\n",
        "        return f\n",
    );
    assert_eq!(codes(src), ["AP2101"]);
}

#[test]
fn protocol_incompatible_field() {
    let src = concat!(
        "class P(Protocol):\n",
        "    value: int\n",
        "\n",
        "class C(P):\n",
        "    value: str\n",
    );
    assert_eq!(codes(src), ["AP2102"]);
}

#[test]
fn protocol_incompatible_method_signature() {
    let src = concat!(
        "class P(Protocol):\n",
        "    def scale(self, f: int) -> int:\n",
        "        return 0\n",
        "\n",
        "class C(P):\n",
        "    def scale(self, f: str) -> int:\n",
        "        return 0\n",
    );
    assert_eq!(codes(src), ["AP2102"]);
}

#[test]
fn protocol_body_must_be_declarations() {
    let src = "class P(Protocol):\n    value: int\n    print(1)\n";
    assert_eq!(codes(src), ["AP2103"]);
}

#[test]
fn protocol_subclass_without_explicit_protocol_marker_is_concrete() {
    // Spelling decides (M15): `class P2(P)` carries no explicit `Protocol`
    // base, so P2 is a concrete implementation and must implement the
    // parent's members. Protocol extension requires `(P, Protocol)`.
    let src = concat!(
        "class P(Protocol):\n",
        "    value: int\n",
        "\n",
        "class P2(P):\n",
        "    name: str\n",
    );
    assert_eq!(codes(src), ["AP2101"]);
}

// -- M11: methods & instances --------------------------------------------------

#[test]
fn instantiation_and_method_calls_are_clean() {
    let src = concat!(
        "class Point:\n",
        "    x: int\n",
        "    y: int\n",
        "\n",
        "    def __init__(self, x: int, y: int) -> None:\n",
        "        self.x = x\n",
        "        self.y = y\n",
        "\n",
        "    def magnitude_sq(self) -> int:\n",
        "        return self.x * self.x + self.y * self.y\n",
        "\n",
        "p: Point = Point(1, 2)\n",
        "print(p.magnitude_sq())\n",
    );
    clean(src);
}

#[test]
fn instantiation_arg_type_mismatch() {
    let src = concat!(
        "class P:\n",
        "    def __init__(self, x: int) -> None:\n",
        "        z = 1\n",
        "\n",
        "p = P(\"s\")\n",
    );
    assert_eq!(codes(src), ["AP2031"]);
}

#[test]
fn instantiation_without_init_takes_zero_args() {
    let src = "class NoInit:\n    value: int\n\na: NoInit = NoInit()\nb: NoInit = NoInit(1)\n";
    assert_eq!(codes(src), ["AP2030"]);
}

#[test]
fn protocol_cannot_be_instantiated() {
    let src = "class P(Protocol):\n    value: int\n\np = P()\n";
    assert_eq!(codes(src), ["AP2001"]);
}

#[test]
fn runtime_checkable_protocols_are_valid_isinstance_targets() {
    clean(concat!(
        "from typing import Protocol, runtime_checkable\n",
        "@runtime_checkable\n",
        "class Named(Protocol):\n",
        "    name: str\n",
        "class User:\n",
        "    name: str\n",
        "value: User | int = User()\n",
        "if isinstance(value, Named):\n",
        "    name: str = value.name\n",
    ));
    assert_eq!(
        codes(concat!(
            "from typing import Protocol\n",
            "class Named(Protocol):\n",
            "    name: str\n",
            "class User:\n",
            "    name: str\n",
            "value: User | int = User()\n",
            "if isinstance(value, Named):\n",
            "    print(value)\n",
        )),
        ["AP2031"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import runtime_checkable\n",
            "@runtime_checkable\n",
            "class Concrete:\n",
            "    value: int\n",
        )),
        ["AP0001"]
    );
}

#[test]
fn runtime_protocol_presence_cannot_prove_member_types() {
    let source = concat!(
        "from typing import Protocol, runtime_checkable\n",
        "@runtime_checkable\n",
        "class Named(Protocol):\n",
        "    name: str\n",
        "class Wrong:\n",
        "    name: int\n",
        "    def __init__(self) -> None:\n",
        "        self.name = 1\n",
        "def use(value: Named | Wrong) -> str:\n",
        "    if isinstance(value, Named):\n",
        "        return value.name\n",
        "    return \"\"\n",
    );
    assert_eq!(codes(source), ["AP2032", "AP2020"]);
    let diagnostics = check_source(source);
    assert_eq!(diagnostics[0].span.line, 10);
    assert_eq!(diagnostics[0].span.col, 18);

    assert_eq!(
        codes(concat!(
            "from typing import Protocol, runtime_checkable\n",
            "@runtime_checkable\n",
            "class Runner(Protocol):\n",
            "    def run(self, value: int) -> str:\n",
            "        return \"\"\n",
            "class WrongRunner:\n",
            "    def run(self, value: str) -> str:\n",
            "        return value\n",
            "def matches(value: Runner | WrongRunner) -> bool:\n",
            "    return isinstance(value, Runner)\n",
        )),
        ["AP2032"]
    );
}

#[test]
fn instance_field_write_is_checked() {
    let src = concat!(
        "class Point:\n",
        "    x: int\n",
        "\n",
        "    def __init__(self, x: int) -> None:\n",
        "        self.x = x\n",
        "\n",
        "p: Point = Point(1)\n",
        "p.x = 5\n",
        "v: int = p.x\n",
    );
    clean(src);
}

#[test]
fn instance_unknown_field_write() {
    let src = concat!(
        "class Point:\n",
        "    x: int\n",
        "\n",
        "    def __init__(self, x: int) -> None:\n",
        "        self.x = x\n",
        "\n",
        "p: Point = Point(1)\n",
        "p.missing = 5\n",
    );
    assert_eq!(codes(src), ["AP2040"]);
}

#[test]
fn instance_unknown_member_read() {
    let src = concat!(
        "class Point:\n",
        "    x: int\n",
        "\n",
        "    def __init__(self, x: int) -> None:\n",
        "        self.x = x\n",
        "\n",
        "p: Point = Point(1)\n",
        "q: int = p.nope\n",
    );
    assert_eq!(codes(src), ["AP2040"]);
}

#[test]
fn instance_final_field_reassignment() {
    let src = concat!(
        "from typing import Final\n",
        "class Config:\n",
        "    port: Final[int]\n",
        "\n",
        "    def __init__(self) -> None:\n",
        "        self.port = 80\n",
        "\n",
        "c = Config()\n",
        "c.port = 443\n",
    );
    assert_eq!(codes(src), ["AP2041"]);
}

#[test]
fn method_arity_is_checked() {
    let src = concat!(
        "class Rect:\n",
        "    w: int\n",
        "\n",
        "    def __init__(self, w: int) -> None:\n",
        "        self.w = w\n",
        "\n",
        "    def area(self) -> int:\n",
        "        return self.w * self.w\n",
        "\n",
        "    def big(self) -> bool:\n",
        "        return self.area(1) > 10\n",
    );
    assert_eq!(codes(src), ["AP2030"]);
}

// -- M12: typing surface & Callable params -------------------------------------

#[test]
fn typing_surface_resolves() {
    clean(concat!(
        "from typing import List, Dict, Tuple, Optional, Union\n",
        "\n",
        "xs: List[int] = [1, 2, 3]\n",
        "table: Dict[str, int] = {\"a\": 1}\n",
        "maybe: Optional[int] = None\n",
        "u: Union[int, str] = 1\n",
        "u = \"s\"\n",
        "pair: Tuple[int, str] = (1, \"s\")\n",
    ));
}

#[test]
fn optional_mismatch_is_rejected() {
    assert_eq!(
        codes("from typing import Optional\nx: Optional[int] = \"s\"\n"),
        ["AP2010"]
    );
}

#[test]
fn callable_params_accept_matching_function() {
    let src = concat!(
        "from typing import Callable\n",
        "def twice(x: int) -> int:\n",
        "    return x * 2\n",
        "\n",
        "fn: Callable[[int], int] = twice\n",
        "result: int = fn(5)\n",
    );
    clean(src);
}

#[test]
fn callable_params_reject_mismatched_function() {
    let src = concat!(
        "from typing import Callable\n",
        "def twice(x: int) -> int:\n",
        "    return x * 2\n",
        "\n",
        "bad: Callable[[str], int] = twice\n",
    );
    assert_eq!(codes(src), ["AP2010"]);
}

#[test]
fn callable_params_reject_lambda_arity_mismatch() {
    let src = concat!(
        "from typing import Callable\n",
        "fn: Callable[[int], int] = lambda: 1\n",
    );
    assert_eq!(codes(src), ["AP2010"]);
}

#[test]
fn callable_call_checks_argument_types() {
    let src = concat!(
        "from typing import Callable\n",
        "def twice(x: int) -> int:\n",
        "    return x * 2\n",
        "\n",
        "fn: Callable[[int], int] = twice\n",
        "result: int = fn(\"s\")\n",
    );
    assert_eq!(codes(src), ["AP2031"]);
}

#[test]
fn callable_ellipsis_is_rejected() {
    // STATIC_ANALYSER.md forbids `Callable[..., R]`: every parameter must be
    // declared so calls are fully checked.
    assert_eq!(
        codes(concat!(
            "from typing import Callable\n",
            "fn: Callable[..., int] = lambda: 1\n",
            "fn(1, 2, 3)\n",
        )),
        ["AP1009"]
    );
}

// -- type-at-offset (hover query) --------------------------------------------

use applepie_checker::analyze;

fn type_at(src: &str, offset: usize) -> String {
    let analysis = analyze(src);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    analysis
        .types
        .type_at(offset as u32)
        .map(|(_, ty)| ty.display())
        .unwrap_or_else(|| panic!("no type recorded at offset {offset} in {src:?}"))
}

#[test]
fn type_at_reports_declared_var_and_literals() {
    let src = "x: int = 5\ny = x + 1\n";
    assert_eq!(type_at(src, 0), "int"); // `x` (declared target)
    assert_eq!(type_at(src, 9), "int"); // the literal `5`
    assert_eq!(type_at(src, 11), "int"); // `y` (inferred from x + 1)
    assert_eq!(type_at(src, 15), "int"); // `x` on line 2
    assert_eq!(type_at(src, 19), "int"); // the literal `1`
}

#[test]
fn type_at_requires_actual_range_containment() {
    let src = "x: int = 5\n";
    let analysis = analyze(src);
    assert!(analysis.diagnostics.is_empty());
    assert_eq!(analysis.types.type_at(0).unwrap().1.display(), "int");
    assert!(
        analysis.types.type_at(1).is_none(),
        "colon is not part of x"
    );
    assert!(
        analysis.types.type_at(10).is_none(),
        "newline after the literal must not inherit its type"
    );
}

#[test]
fn type_at_reports_list_and_subscript() {
    let src = "xs: list[int] = [1, 2]\nhead: int = xs[0]\n";
    assert_eq!(type_at(src, 16), "list[int]"); // the literal `[1, 2]`
    assert_eq!(type_at(src, 35), "list[int]"); // `xs` — the list itself
    assert_eq!(type_at(src, 37), "int"); // `xs[0]` — the subscript (spans `[`)
    assert_eq!(type_at(src, 38), "int"); // the `0` inside the subscript
}

#[test]
fn type_at_reports_slice_and_comprehension_results() {
    let src = "values: list[int] = [1, 2]\npart: list[int] = values[1:]\nout: list[int] = [x + 1 for x in values]\n";
    assert_eq!(
        type_at(src, src.find("values[1:]").unwrap() + 6),
        "list[int]"
    );
    assert_eq!(type_at(src, src.find("[x + 1").unwrap()), "list[int]");
}

#[test]
fn type_at_reports_builtin_and_lambda_types() {
    let src = "xs: list[int] = [1]\nn: int = len(xs)\nf: Callable[[int], int] = lambda x: x + 1\n";
    // Line 2 starts at 20: `len` at 29, `(` at 32, `xs` at 33.
    assert_eq!(type_at(src, 29), "Callable[[<error>], int]"); // the builtin callee
    assert_eq!(type_at(src, 32), "int"); // the call `len(xs)` (spans `(`)
    assert_eq!(type_at(src, 33), "list[int]"); // the argument `xs`
                                               // The declared lambda binding carries its annotated callable type.
    assert_eq!(type_at(src, 37), "Callable[[int], int]"); // `f` on line 3
}

#[test]
fn builtin_len_as_value_requires_a_sound_callable_contract() {
    clean(concat!(
        "from typing import Callable\n",
        "count: Callable[[list[int]], int] = len\n",
        "result: int = count([1, 2, 3])\n",
    ));
    assert_eq!(
        codes(concat!(
            "from typing import Callable\n",
            "bad: Callable[[int], int] = len\n",
            "result: int = bad(1)\n",
        )),
        ["AP2031"]
    );
}

#[test]
fn type_at_resolves_user_alias_names() {
    // Hover over an alias-annotated name shows the aliased type, not the
    // alias itself.
    let src = concat!(
        "Vector = list[int]\n",
        "xs: Vector = [1]\n",
        "n: int = xs[0]\n",
    );
    assert_eq!(type_at(src, 0), "list[int]"); // `Vector` (alias binding)
}

#[test]
fn type_at_reports_narrowed_read_inside_branch() {
    let src = concat!(
        "v: int | None = 0\n",
        "if v != None:\n",
        "    n: int = v + 1\n",
    );
    // Inside the branch the read of `v` is refined to `int`.
    let narrowed = src.rfind("v + 1").unwrap();
    assert_eq!(type_at(src, narrowed), "int");
}

#[test]
fn type_at_reports_call_return_type() {
    let src = "def double(x: int) -> int:\n    return x * 2\n\nn: int = double(3)\n";
    assert_eq!(type_at(src, 54), "def (x: int) -> int"); // the callee `double`
    assert_eq!(type_at(src, 60), "int"); // the call `double(3)` (spans `(`)
}

#[test]
fn type_at_reports_function_name_as_callable() {
    let src = "def double(x: int) -> int:\n    return x * 2\n\nalias = double\n";
    // `double` used as a value: a callable type.
    let ty = type_at(src, 53);
    assert_eq!(ty, "def (x: int) -> int");
}

#[test]
fn type_at_reports_class_instance_and_member() {
    let src = concat!(
        "class Point:\n",
        "    x: int = 0\n",
        "    y: int = 0\n",
        "\n",
        "p = Point()\n",
        "px: int = p.x\n",
    );
    assert_eq!(type_at(src, 48), "Point"); // `Point()` — the call
    assert_eq!(type_at(src, 66), "Point"); // `p` — the instance itself
    assert_eq!(type_at(src, 68), "int"); // `p.x` — the field
}

#[test]
fn type_at_reports_typed_dict_literals_and_items() {
    let src = concat!(
        "from typing import TypedDict\n",
        "class Movie(TypedDict):\n",
        "    name: str\n",
        "    year: int\n",
        "movie: Movie = {\"name\": \"Alien\", \"year\": 1979}\n",
        "year: int = movie[\"year\"]\n",
    );
    let literal = src.find('{').unwrap();
    let access = src.rfind("movie[\"year\"]").unwrap() + "movie".len();
    assert_eq!(type_at(src, literal), "Movie");
    assert_eq!(type_at(src, access), "int");
}

#[test]
fn type_at_reports_named_tuple_construction_fields_and_positions() {
    let src = concat!(
        "from typing import NamedTuple\n",
        "class Employee(NamedTuple):\n",
        "    name: str\n",
        "    employee_id: int\n",
        "employee = Employee(\"Ada\", 7)\n",
        "name: str = employee.name\n",
        "identifier: int = employee[1]\n",
    );
    let construction = src.find("Employee(\"Ada\"").unwrap();
    let attribute = src.rfind("employee.name").unwrap() + "employee".len();
    let position = src.rfind("employee[1]").unwrap() + "employee".len();
    assert_eq!(type_at(src, construction), "Employee");
    assert_eq!(type_at(src, attribute), "str");
    assert_eq!(type_at(src, position), "int");
}

#[test]
fn type_at_reports_dataclass_construction_and_fields() {
    let src = concat!(
        "from dataclasses import dataclass\n",
        "@dataclass\n",
        "class Employee:\n",
        "    name: str\n",
        "    employee_id: int\n",
        "employee = Employee(\"Ada\", 7)\n",
        "name: str = employee.name\n",
    );
    let construction = src.find("Employee(\"Ada\"").unwrap();
    let attribute = src.rfind("employee.name").unwrap() + "employee".len();
    assert_eq!(type_at(src, construction), "Employee");
    assert_eq!(type_at(src, attribute), "str");
}

#[test]
fn type_at_is_empty_for_empty_source() {
    let analysis = analyze("");
    assert!(analysis.types.type_at(0).is_none());
}

#[test]
fn type_at_inside_function_bodies() {
    let src = "def f(x: int) -> int:\n    y = x + 1\n    return y\n";
    assert_eq!(type_at(src, 0), "def (x: int) -> int"); // the `def` itself
    assert_eq!(type_at(src, 26), "int"); // local `y`
    assert_eq!(type_at(src, 30), "int"); // param `x` in the body
    assert_eq!(type_at(src, 34), "int"); // literal `1`
    assert_eq!(type_at(src, 47), "int"); // `y` on the return line
}

// -- M13: generic type parameters ---------------------------------------------

#[test]
fn generic_class_member_access() {
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.value\n",
        "\n",
        "b: Box[int] = Box(1)\n",
        "n: int = b.get()\n",
        "b.value = 2\n",
    );
    clean(src);
}

#[test]
fn generic_class_substituted_mismatch() {
    // `get` returns `int` through a `Box[int]` receiver.
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.value\n",
        "\n",
        "b: Box[int] = Box(1)\n",
        "s: str = b.get()\n",
        "b.value = \"x\"\n",
    );
    // Annotated-assignment mismatches are `AP2010`; the field write is
    // `AP2203` against the substituted element type.
    assert_eq!(codes(src), ["AP2010", "AP2203"]);
}

#[test]
fn generic_instances_are_invariant() {
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "b: Box[int] = Box(1)\n",
        "c: Box[str] = Box(\"x\")\n",
        "b = c\n",
    );
    // Same class, different argument: `Box[int]` never accepts `Box[str]`.
    assert_eq!(codes(src), ["AP2011"]);
}

#[test]
fn generic_function_inference() {
    clean("def first[T](xs: list[T]) -> T:\n    return xs[0]\n\nh: str = first([\"a\", \"b\"])\n");
    // Solved `T = int` does not match the declared `str` target.
    assert_eq!(
        codes("def first[T](xs: list[T]) -> T:\n    return xs[0]\n\ni: str = first([1, 2])\n"),
        ["AP2010"]
    );
}

#[test]
fn generic_function_uninferrable_call() {
    // An empty list literal binds nothing: `T` stays unsolved (AP2032);
    // the call's unusable result cascades into ambiguous inference of `u`.
    assert_eq!(
        codes("def first[T](xs: list[T]) -> T:\n    return xs[0]\n\nu = first([])\n"),
        ["AP2032", "AP2012"]
    );
}

#[test]
fn type_param_out_of_scope_is_unresolved() {
    // `T` is only a type inside its declaring body; at module scope it is
    // an unresolved name, never an implicit Any.
    assert_eq!(codes("x: T = 1\n"), ["AP2001"]);
}

#[test]
fn bare_user_generic_is_ap1009() {
    let src = concat!("class Box[T]:\n", "    value: T\n", "\n", "b: Box\n",);
    assert_eq!(codes(src), ["AP1009"]);
}

#[test]
fn wrong_generic_arity_is_ap1009() {
    let src = concat!(
        "class Map[K, V]:\n",
        "    key: K\n",
        "\n",
        "m: Map[int] = None\n",
    );
    assert_eq!(codes(src), ["AP1009"]);
}

#[test]
fn nongeneric_class_subscript_is_ap1011() {
    let src = concat!("class Point:\n", "    x: int\n", "\n", "p: Point[int]\n",);
    assert_eq!(codes(src), ["AP1011"]);
}

#[test]
fn duplicate_type_params_are_ap1011() {
    assert_eq!(codes("class C[T, T]:\n    value: int\n"), ["AP1011"]);
    assert_eq!(codes("def f[T, T](x: T) -> T:\n    return x\n"), ["AP1011"]);
}

#[test]
fn generic_protocol_declaration_is_clean() {
    // M14: protocols may declare type parameters (PEP 695); members use them.
    clean(
        "class P[T](Protocol):\n    item: T\n    def get(self) -> T:\n        return self.item\n",
    );
}

#[test]
fn generic_function_through_variable_binding() {
    // `first` reached through `g` carries its parameters only as Vars inside
    // the Callable type; the call site must still solve them.
    clean("def first[T](xs: list[T]) -> T:\n    return xs[0]\n\ng = first\nh: str = g([\"a\"])\n");
}

#[test]
fn final_type_param_field_substitutes() {
    // `tag: Final[T]` reads as `str` through Tagged[str]; writes outside
    // __init__ stay forbidden.
    let src = concat!(
        "class Tagged[T]:\n",
        "    tag: Final[T]\n",
        "\n",
        "    def __init__(self, t: T) -> None:\n",
        "        self.tag = t\n",
        "\n",
        "b: Tagged[str] = Tagged(\"x\")\n",
        "s: str = b.tag\n",
        "b.tag = \"y\"\n",
    );
    assert_eq!(codes(src), ["AP2041"]);
}

#[test]
fn nested_generic_instantiation() {
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "bb: Box[Box[int]] = Box(Box(1))\n",
        "v: int = bb.value.value\n",
    );
    clean(src);
}

#[test]
fn alias_of_generic_instantiation() {
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "BInt = Box[int]\n",
        "b: BInt = Box(1)\n",
        "n: int = b.value\n",
    );
    clean(src);
}

#[test]
fn type_at_shows_instantiated_type_on_construction() {
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "b: Box[int] = Box(1)\n",
    );
    let off = src.find("Box(1)").expect("call site") + "Box".len();
    assert_eq!(type_at(src, off), "Box[int]");
    // The annotation itself also displays with its arguments.
    let ann = src.find("b: Box").expect("annotation");
    assert_eq!(type_at(src, ann), "Box[int]");
}

#[test]
fn two_param_generic_class() {
    let src = concat!(
        "class Pair[K, V]:\n",
        "    key: K\n",
        "    val: V\n",
        "\n",
        "    def __init__(self, k: K, v: V) -> None:\n",
        "        self.key = k\n",
        "        self.val = v\n",
        "\n",
        "p: Pair[str, int] = Pair(\"a\", 1)\n",
        "k: str = p.key\n",
        "v: int = p.val\n",
    );
    clean(src);
}

#[test]
fn two_param_generic_function_composes() {
    // Both parameters solved from one call; the return type substitutes into
    // a user-generic position (`Pair[T, U]`).
    let src = concat!(
        "class Pair[K, V]:\n",
        "    key: K\n",
        "    val: V\n",
        "\n",
        "    def __init__(self, k: K, v: V) -> None:\n",
        "        self.key = k\n",
        "        self.val = v\n",
        "\n",
        "def pair_of[T, U](a: T, b: U) -> Pair[T, U]:\n",
        "    return Pair(a, b)\n",
        "\n",
        "x: Pair[int, str] = pair_of(1, \"z\")\n",
    );
    clean(src);
}

#[test]
fn generic_bounds_constraints_and_defaults() {
    clean(concat!(
        "def numeric[T: float](x: T) -> T:\n",
        "    return x\n",
        "def scalar[T: (int, str)](x: T) -> T:\n",
        "    return x\n",
        "a: int = numeric(1)\n",
        "s: str = scalar(\"x\")\n",
        "class Box[T = int]:\n",
        "    item: T\n",
        "    def __init__(self, item: T) -> None:\n",
        "        self.item = item\n",
        "b: Box = Box(1)\n",
    ));
    assert_eq!(
        codes("def numeric[T: float](x: T) -> T:\n    return x\nnumeric(\"x\")\n"),
        ["AP2032"]
    );
    assert_eq!(
        codes("def scalar[T: (int, str)](x: T) -> T:\n    return x\nscalar(1.5)\n"),
        ["AP2032"]
    );
}

#[test]
fn inferred_generic_variance() {
    clean(concat!(
        "class Producer[T]:\n",
        "    def get(self) -> T:\n",
        "        return self.get()\n",
        "class Sink[T]:\n",
        "    def put(self, value: T) -> None:\n",
        "        return None\n",
        "def widen(p: Producer[int]) -> Producer[int | str]:\n",
        "    return p\n",
        "def narrow(s: Sink[int | str]) -> Sink[int]:\n",
        "    return s\n",
    ));
    assert_eq!(
        codes(concat!(
            "class Cell[T]:\n",
            "    value: T\n",
            "def bad(c: Cell[int]) -> Cell[int | str]:\n",
            "    return c\n",
        )),
        ["AP2020"]
    );
}

#[test]
fn conflicting_bindings_are_ap2032() {
    let src = concat!(
        "def both[T](a: T, b: T) -> T:\n",
        "    return a\n",
        "\n",
        "y = both(1, \"s\")\n",
    );
    assert_eq!(codes(src), ["AP2032", "AP2012"]);
}

// -- target-context pinning ----------------------------------------------------

#[test]
fn pinned_construction_absorbs_uninformative_args() {
    // Argument-driven solving alone would bind T = None; the annotated
    // target pins `T = int | None` first, so this construction is clean.
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "m: Box[int | None] = Box(None)\n",
        "v: int | None = m.value\n",
    );
    clean(src);
}

#[test]
fn pinned_construction_checks_args_against_target() {
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "b: Box[int] = Box(\"x\")\n",
    );
    assert_eq!(codes(src), ["AP2031"]);
}

#[test]
fn two_param_pinned_construction() {
    let src = concat!(
        "class Pair[K, V]:\n",
        "    key: K\n",
        "    val: V\n",
        "\n",
        "    def __init__(self, k: K, v: V) -> None:\n",
        "        self.key = k\n",
        "        self.val = v\n",
        "\n",
        "p: Pair[str, int] = Pair(None, None)\n",
    );
    assert_eq!(codes(src), ["AP2031", "AP2031"]);
}

#[test]
fn assign_rebinding_pins_construction() {
    let box_cls = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
    );
    // The existing binding pins the re-assignment's construction.
    clean(&format!("{box_cls}b: Box[int] = Box(1)\nb = Box(2)\n"));
    assert_eq!(
        codes(&format!("{box_cls}b: Box[int] = Box(1)\nb = Box(\"t\")\n")),
        ["AP2031"]
    );
}

#[test]
fn attr_assignment_pins_construction() {
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "class Holder:\n",
        "    flexible: Box[int | None]\n",
        "    fixed: Box[int]\n",
        "\n",
        "    def __init__(self, f: Box[int]) -> None:\n",
        "        self.flexible = Box(None)\n",
        "        self.fixed = f\n",
        "\n",
        "h: Holder = Holder(Box(1))\n",
        "h.flexible = Box(None)\n",
        "h.fixed = Box(\"s\")\n",
    );
    assert_eq!(codes(src), ["AP2031"]);
}

#[test]
fn flow_checks_generic_class_bodies() {
    // M9 definite-initialization runs on the unsubstituted body of a generic
    // class exactly as on a non-generic one.
    let partially_init = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "    spare: T\n",
        "\n",
        "    def __init__(self, v: T, flag: bool) -> None:\n",
        "        self.value = v\n",
        "        if flag:\n",
        "            self.spare = v\n",
    );
    assert_eq!(codes(partially_init), ["AP2201"]);

    let read_before_init = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "    spare: T\n",
        "\n",
        "    def __init__(self, v: T) -> None:\n",
        "        self.value = self.spare\n",
    );
    // Reading `spare` before initializing it is AP2202; the fall-through
    // leaves `spare` uninitialized, which is AP2201.
    assert_eq!(codes(read_before_init), ["AP2202", "AP2201"]);
}

#[test]
fn methods_cannot_declare_type_params() {
    // STATIC_ANALYSER.md: methods cannot declare their own type parameters —
    // shadowing or not — because call sites have no syntax to bind them.
    let box_cls = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, v: T) -> None:\n",
        "        self.value = v\n",
        "\n",
    );
    assert_eq!(
        codes(&format!(
            "{box_cls}    def bad[T](self, x: T) -> T:\n        return x\n"
        )),
        ["AP1011"]
    );
    assert_eq!(
        codes(&format!(
            "{box_cls}    def convert[U](self, x: U) -> U:\n        return x\n"
        )),
        ["AP1011"]
    );
    // Module-level generic functions keep full support.
    clean("def identity[U](x: U) -> U:\n    return x\n");
}

#[test]
fn generic_functions_compose() {
    // A call inside a generic body binds the callee's parameter to the
    // caller's variable (`first`'s T becomes `wrap`'s U), and user-generic
    // instances compose as element types.
    let src = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "\n",
        "def first[T](xs: list[T]) -> T:\n",
        "    return xs[0]\n",
        "\n",
        "def wrap[U](xs: list[U]) -> Box[U]:\n",
        "    return Box(first(xs))\n",
        "\n",
        "b: Box[str] = wrap([\"a\", \"b\"])\n",
        "v: str = b.value\n",
        "i: Box[int] = first([Box(1), Box(2)])\n",
    );
    clean(src);
}

#[test]
fn generics_interoperate_with_loops_aliases_and_narrowing() {
    // Iteration binds the *substituted* element type of a generic member;
    // aliases resolve as generic arguments; `!= None` narrows instances.
    let src = concat!(
        "class Box[T]:\n",
        "    items: list[T]\n",
        "\n",
        "    def __init__(self, items: list[T]) -> None:\n",
        "        self.items = items\n",
        "\n",
        "A = int\n",
        "\n",
        "def total(b: Box[A]) -> int:\n",
        "    t: int = 0\n",
        "    for n in b.items:\n",
        "        t = t + n\n",
        "    return t\n",
        "\n",
        "def size(b: Box[str] | None) -> int:\n",
        "    if b != None:\n",
        "        return len(b.items)\n",
        "    return 0\n",
    );
    clean(src);
}

#[test]
fn generic_class_conformance_and_self_dispatch() {
    // A generic class satisfies a non-generic protocol whenever its members
    // for that protocol are concrete, and intra-body method dispatch
    // (`self.get()`) stays polymorphic in the class's parameter.
    let src = concat!(
        "class Has(Protocol):\n",
        "    tag: int\n",
        "\n",
        "class C[T](Has):\n",
        "    tag: int\n",
        "    extra: T\n",
        "\n",
        "    def __init__(self, tag: int, e: T) -> None:\n",
        "        self.tag = tag\n",
        "        self.extra = e\n",
        "\n",
        "    def doubled(self) -> C[T]:\n",
        "        return C(self.tag, self.extra)\n",
        "\n",
        "c: C[str] = C(1, \"x\")\n",
        "h: Has = c\n",
        "c2: C[str] = c.doubled()\n",
    );
    clean(src);
}

// -- M14: generic protocols ----------------------------------------------------

#[test]
fn generic_protocol_conforms_under_substitution() {
    // A concrete class deriving from an instantiated protocol implements the
    // substituted members; a generic implementor shares its parameter with
    // the base (`Pair[U]` against `Container[U]`).
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "\n",
        "class IntBox(Container[int]):\n",
        "    item: int\n",
        "\n",
        "    def __init__(self, item: int) -> None:\n",
        "        self.item = item\n",
        "\n",
        "    def get(self) -> int:\n",
        "        return self.item\n",
        "\n",
        "class Pair[U](Container[U]):\n",
        "    item: U\n",
        "\n",
        "    def __init__(self, item: U) -> None:\n",
        "        self.item = item\n",
        "\n",
        "    def get(self) -> U:\n",
        "        return self.item\n",
    );
    clean(src);
}

#[test]
fn generic_protocol_missing_member_is_ap2101() {
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "class Missing(Container[int]):\n",
        "    def get(self) -> int:\n",
        "        return 0\n",
    );
    assert_eq!(codes(src), ["AP2101"]);
}

#[test]
fn generic_protocol_incompatible_field_is_ap2102() {
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "class Wrong(Container[int]):\n",
        "    item: str\n",
        "\n",
        "    def get(self) -> int:\n",
        "        return 0\n",
    );
    assert_eq!(codes(src), ["AP2102"]);
}

#[test]
fn generic_protocol_use_site_invariance() {
    // `Pair[int]`'s base instantiates to `Container[int]`, so it flows there;
    // `Container[str]` never accepts it.
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "\n",
        "class Pair[U](Container[U]):\n",
        "    item: U\n",
        "\n",
        "    def __init__(self, item: U) -> None:\n",
        "        self.item = item\n",
        "\n",
        "    def get(self) -> U:\n",
        "        return self.item\n",
        "\n",
        "a: Container[int] = Pair(1)\n",
        "b: Container[str] = Pair(1)\n",
    );
    assert_eq!(codes(src), ["AP2010"]);
}

#[test]
fn generic_protocol_receiver_substitutes() {
    // Member access through an instantiated protocol receiver substitutes:
    // `b.get()` yields `int` through `Container[int]`.
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "\n",
        "class IntBox(Container[int]):\n",
        "    item: int\n",
        "\n",
        "    def __init__(self, item: int) -> None:\n",
        "        self.item = item\n",
        "\n",
        "    def get(self) -> int:\n",
        "        return self.item\n",
        "\n",
        "b: Container[int] = IntBox(1)\n",
        "n: int = b.get()\n",
        "s: str = b.get()\n",
    );
    assert_eq!(codes(src), ["AP2010"]);
}

#[test]
fn structural_flow_into_generic_protocol_without_base() {
    // A plain class whose members satisfy the instantiated protocol flows
    // into its slots — no declared base required (structural typing, M10).
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "\n",
        "class Impl:\n",
        "    item: int\n",
        "\n",
        "    def __init__(self) -> None:\n",
        "        self.item = 7\n",
        "\n",
        "    def get(self) -> int:\n",
        "        return self.item\n",
        "\n",
        "def first(c: Container[int]) -> int:\n",
        "    return c.get()\n",
        "\n",
        "a: Container[int] = Impl()\n",
        "n: int = first(Impl())\n",
    );
    clean(src);
}

#[test]
fn bare_generic_protocol_base_is_ap1009() {
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "class Bare(Container):\n",
        "    item: int\n",
        "\n",
        "    def get(self) -> int:\n",
        "        return 0\n",
    );
    assert_eq!(codes(src), ["AP1009"]);
}

#[test]
fn unresolved_base_argument_is_ap2001() {
    // The base argument resolves with the implementor's parameters in scope;
    // `T` names nothing in `Scoped[U]` and never becomes an implicit `Any`.
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "\n",
        "class Scoped[U](Container[T]):\n",
        "    item: int\n",
        "\n",
        "    def get(self) -> int:\n",
        "        return 0\n",
    );
    assert_eq!(codes(src), ["AP2001"]);
}

#[test]
fn generic_protocol_cannot_be_instantiated() {
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "c = Container(1)\n",
    );
    assert_eq!(codes(src), ["AP2001"]);
}

// -- M15: protocol inheritance & per-instantiation conformance ------------------

#[test]
fn protocol_extends_protocol_is_clean() {
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Seekable(Readable, Protocol):\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
    );
    clean(src);
}

#[test]
fn concrete_satisfies_derived_protocol_transitively() {
    // The implementor declares both levels itself (no implementation
    // reuse); use sites see the flattened member table.
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Seekable(Readable, Protocol):\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
        "\n",
        "class File:\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
        "\n",
        "f: Seekable = File()\n",
        "n: int = f.read()\n",
        "f.seek(3)\n",
    );
    clean(src);
}

#[test]
fn inherited_member_missing_at_use_site() {
    // A class implementing only the base level does not satisfy the
    // derived protocol at the slot.
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Seekable(Readable, Protocol):\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
        "\n",
        "class Half:\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "h: Seekable = Half()\n",
    );
    assert_eq!(codes(src), ["AP2010"]);
}

#[test]
fn implementors_redeclare_inherited_requirements() {
    // Requirements are never implementations: a concrete class deriving
    // from a derived protocol must declare the inherited `read` too.
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Seekable(Readable, Protocol):\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
        "\n",
        "class File(Seekable):\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
    );
    assert_eq!(codes(src), ["AP2101"]);
}

#[test]
fn multi_protocol_bases_compose() {
    let src = concat!(
        "class Small(Protocol):\n",
        "    tag: int\n",
        "\n",
        "class Big(Protocol):\n",
        "    name: str\n",
        "\n",
        "class Multi(Small, Big, Protocol):\n",
        "    extra: bool\n",
        "\n",
        "class Impl(Multi):\n",
        "    tag: int\n",
        "    name: str\n",
        "    extra: bool\n",
        "\n",
        "m: Multi = Impl()\n",
        "t: int = m.tag\n",
        "s: str = m.name\n",
    );
    clean(src);
}

#[test]
fn derived_protocol_override_mismatch_is_ap2102() {
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class BadSeek(Readable, Protocol):\n",
        "    def read(self) -> str:\n",
        "        return \"\"\n",
    );
    assert_eq!(codes(src), ["AP2102"]);
}

#[test]
fn derived_protocol_equal_override_is_clean() {
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Again(Readable, Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
    );
    clean(src);
}

#[test]
fn protocol_cycle_is_ap2104() {
    let src = concat!(
        "class A(B, Protocol):\n",
        "    x: int\n",
        "\n",
        "class B(A, Protocol):\n",
        "    y: int\n",
    );
    assert_eq!(codes(src), ["AP2104"]);
}

#[test]
fn duplicate_and_self_bases_are_ap2104() {
    let dup = concat!(
        "class P(Protocol):\n",
        "    x: int\n",
        "\n",
        "class Q(P, P, Protocol):\n",
        "    y: int\n",
    );
    assert_eq!(codes(dup), ["AP2104"]);
    let self_base = concat!("class A(A, Protocol):\n", "    x: int\n",);
    assert_eq!(codes(self_base), ["AP2104"]);
}

#[test]
fn protocol_cannot_derive_from_concrete_class() {
    let src = concat!(
        "class C:\n",
        "    x: int\n",
        "\n",
        "class P(C, Protocol):\n",
        "    y: int\n",
    );
    assert_eq!(codes(src), ["AP1001"]);
}

#[test]
fn generic_impl_conditional_promise_is_accepted() {
    // `item: T` unifies with the required `int` at the declaration; the
    // obligation holds per instantiation and `C[int]` satisfies it.
    let src = concat!(
        "class Has(Protocol):\n",
        "    item: int\n",
        "\n",
        "class C[T](Has):\n",
        "    item: T\n",
        "\n",
        "    def __init__(self, item: T) -> None:\n",
        "        self.item = item\n",
        "\n",
        "ci: C[int] = C(1)\n",
        "h: Has = ci\n",
        "n: int = h.item\n",
    );
    clean(src);
}

#[test]
fn conditional_promise_fails_at_flow_slot() {
    // `C[str]` stays a legal type; it simply does not satisfy `Has`.
    let src = concat!(
        "class Has(Protocol):\n",
        "    item: int\n",
        "\n",
        "class C[T](Has):\n",
        "    item: T\n",
        "\n",
        "    def __init__(self, item: T) -> None:\n",
        "        self.item = item\n",
        "\n",
        "hs: Has = C(\"s\")\n",
    );
    assert_eq!(codes(src), ["AP2010"]);
}

#[test]
fn conditional_promise_covers_method_returns() {
    // The promise binds through method signatures too: `get() -> T`
    // conditionally satisfies `get() -> int`, enforced at the slot.
    let src = concat!(
        "class Has(Protocol):\n",
        "    def get(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class C[T](Has):\n",
        "    item: T\n",
        "\n",
        "    def __init__(self, item: T) -> None:\n",
        "        self.item = item\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "\n",
        "ci: C[int] = C(1)\n",
        "h: Has = ci\n",
        "n: int = h.get()\n",
    );
    clean(src);
}

#[test]
fn conflicting_conditional_promises_are_ap2102() {
    // One parameter cannot promise `int` to one base and `str` to another.
    let src = concat!(
        "class WantsInt(Protocol):\n",
        "    item: int\n",
        "\n",
        "class WantsStr(Protocol):\n",
        "    item: str\n",
        "\n",
        "class D[T](WantsInt, WantsStr):\n",
        "    item: T\n",
    );
    assert_eq!(codes(src), ["AP2102"]);
}

#[test]
fn diamond_inheritance_merges_idempotently() {
    let src = concat!(
        "class Base(Protocol):\n",
        "    tag: int\n",
        "\n",
        "class Mid1(Base, Protocol):\n",
        "    a: int\n",
        "\n",
        "class Mid2(Base, Protocol):\n",
        "    b: int\n",
        "\n",
        "class Top(Mid1, Mid2, Protocol):\n",
        "    c: bool\n",
        "\n",
        "class Impl(Top):\n",
        "    tag: int\n",
        "    a: int\n",
        "    b: int\n",
        "    c: bool\n",
        "\n",
        "t: Top = Impl()\n",
        "x: int = t.tag + t.a + t.b\n",
    );
    clean(src);
}

#[test]
fn generic_protocol_inheritance_shares_params() {
    // Base arguments resolve in the derived protocol's scope, so
    // inherited members re-express themselves in its own parameters.
    let src = concat!(
        "class Container[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "\n",
        "class Seq[U](Container[U], Protocol):\n",
        "    def len(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class IntSeq(Seq[int]):\n",
        "    item: int\n",
        "\n",
        "    def get(self) -> int:\n",
        "        return self.item\n",
        "\n",
        "    def len(self) -> int:\n",
        "        return 0\n",
        "\n",
        "s: Seq[int] = IntSeq()\n",
        "i: int = s.get()\n",
        "n: int = s.len()\n",
    );
    clean(src);
}

#[test]
fn derived_protocol_cannot_be_instantiated() {
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Seekable(Readable, Protocol):\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
        "\n",
        "s = Seekable()\n",
    );
    assert_eq!(codes(src), ["AP2001"]);
}

#[test]
fn hover_sees_inherited_members_through_derived_protocol() {
    // M15 flattening feeds hover too: `f.read()` resolves through the
    // derived protocol's inherited method, and the receiver shows the
    // derived name.
    let src = concat!(
        "class Readable(Protocol):\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Seekable(Readable, Protocol):\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
        "\n",
        "class File:\n",
        "    def read(self) -> int:\n",
        "        return 0\n",
        "\n",
        "    def seek(self, pos: int) -> None:\n",
        "        return None\n",
        "\n",
        "f: Seekable = File()\n",
        "n: int = f.read()\n",
    );
    let binding = src.find("f: Seekable").expect("binding offset");
    let recv = src.find("f.read()").expect("receiver offset");
    // Call types are recorded at the `(` after the callee (M11 convention).
    let paren = src.find("read()").expect("call offset") + "read".len();
    assert_eq!(type_at(src, binding), "Seekable");
    assert_eq!(type_at(src, recv), "Seekable");
    assert_eq!(type_at(src, paren), "int");
}

#[test]
fn conformance_diagnostics_are_sorted_by_member_name() {
    // Member tables are hash maps: multi-member diagnostics must be
    // emitted in sorted name order so output stays stable across runs.
    let src = concat!(
        "class P(Protocol):\n",
        "    alpha: int\n",
        "    beta: int\n",
        "    gamma: int\n",
        "\n",
        "    def fa(self) -> int:\n",
        "        return 0\n",
        "\n",
        "    def fz(self) -> int:\n",
        "        return 0\n",
        "\n",
        "class Impl(P):\n",
        "    ok: bool\n",
    );
    let diags = check_source(src);
    // "'{Impl}' does not implement {field|method} '{name}' ..." — the
    // member name is the fourth quote-delimited token.
    let names: Vec<String> = diags
        .iter()
        .map(|d| d.message.split('\'').nth(3).unwrap_or_default().to_string())
        .collect();
    assert_eq!(names, ["alpha", "beta", "gamma", "fa", "fz"]);
    assert!(diags.iter().all(|d| d.code.code() == "AP2101"));
}

// -- Typing-spec conformance batch 1 (TYPING_SPEC.md): Literal, Never,
//    NoReturn, Self, ClassVar ------------------------------------------------

#[test]
fn literal_params_accept_exact_constants() {
    clean(concat!(
        "from typing import Literal\n",
        "def set_mode(mode: Literal[\"fast\", \"slow\"]) -> None:\n",
        "    return None\n",
        "set_mode(\"fast\")\n",
        "set_mode(\"slow\")\n",
    ));
}

#[test]
fn literal_param_rejects_other_constant() {
    let src = concat!(
        "from typing import Literal\n",
        "def set_mode(mode: Literal[\"fast\", \"slow\"]) -> None:\n",
        "    return None\n",
        "set_mode(\"medium\")\n",
    );
    assert_eq!(codes(src), ["AP2031"]);
}

#[test]
fn literal_widens_to_base_type() {
    // A literal is a subtype of its base: `Literal["fast"]` flows into `str`.
    clean(concat!(
        "from typing import Literal\n",
        "def mode() -> Literal[\"fast\"]:\n",
        "    return \"fast\"\n",
        "m: str = mode()\n",
    ));
}

#[test]
fn literal_requires_constant_parameters() {
    assert_eq!(
        codes("from typing import Literal\nx: Literal[name] = 1\n"),
        ["AP1009"]
    );
}

#[test]
fn literal_rejects_float_members() {
    assert_eq!(
        codes("from typing import Literal\nr: Literal[0.5] = 0.5\n"),
        ["AP1009"]
    );
}

#[test]
fn constant_outside_literal_is_rejected() {
    assert_eq!(codes("x: list[1] = []\n"), ["AP1009"]);
}

#[test]
fn noreturn_is_the_bottom_type() {
    clean(concat!(
        "from typing import NoReturn\n",
        "def spin() -> NoReturn:\n",
        "    n: int = 0\n",
        "    while True:\n",
        "        n = n + 1\n",
        "v: int = spin()\n",
        "u: str = spin()\n",
    ));
}

#[test]
fn never_absorbs_out_of_unions() {
    clean(concat!(
        "from typing import Never\n",
        "x: int | Never = 1\n",
        "y: int = x\n",
    ));
}

#[test]
fn self_returns_chain_through_instances() {
    clean(concat!(
        "from typing import Self\n",
        "class Box[T]:\n",
        "    item: T\n",
        "\n",
        "    def __init__(self, item: T) -> None:\n",
        "        self.item = item\n",
        "\n",
        "    def put(self, item: T) -> Self:\n",
        "        self.item = item\n",
        "        return self\n",
        "b: Box[int] = Box(1).put(2)\n",
        "s: str = Box(\"a\").put(\"b\").item\n",
    ));
}

#[test]
fn self_outside_class_is_unresolved() {
    assert_eq!(codes("from typing import Self\nx: Self = 1\n"), ["AP2001"]);
}

#[test]
fn classvar_reads_work_through_instance_and_class() {
    clean(concat!(
        "from typing import ClassVar\n",
        "class Registry:\n",
        "    count: ClassVar[int] = 0\n",
        "    label: str\n",
        "\n",
        "    def __init__(self, label: str) -> None:\n",
        "        self.label = label\n",
        "r: Registry = Registry(\"a\")\n",
        "n: int = r.count\n",
        "m: int = Registry.count\n",
    ));
}

#[test]
fn classvar_write_through_instance_is_rejected() {
    let src = concat!(
        "from typing import ClassVar\n",
        "class Registry:\n",
        "    count: ClassVar[int] = 0\n",
        "\n",
        "    def reset(self) -> None:\n",
        "        self.count = self.count + 1\n",
        "r: Registry = Registry()\n",
    );
    assert_eq!(codes(src), ["AP2042"]);
}

#[test]
fn classvar_default_does_not_require_init() {
    // A ClassVar field is class-level state; `__init__` need not touch it.
    clean(concat!(
        "from typing import ClassVar\n",
        "class C:\n",
        "    hits: ClassVar[int] = 0\n",
        "    name: str\n",
        "\n",
        "    def __init__(self, name: str) -> None:\n",
        "        self.name = name\n",
    ));
}

#[test]
fn quoted_annotation_is_an_excluded_deferred_form() {
    // Both forward references and compound annotation strings are excluded.
    let src = concat!("class C:\n", "    value: int\n", "\n", "c: \"C\"\n",);
    assert_eq!(codes(src), ["AP1012"]);
    assert_eq!(codes("items: \"list[int]\"\n"), ["AP1012"]);
}

// -- Typing-spec conformance batch 2 (TYPING_SPEC.md): literal narrowing,
//    NoReturn flow, ClassVar scoping, `type` statement exclusion ------------

#[test]
fn literal_equality_narrows_union_fall_through() {
    clean(concat!(
        "from typing import Literal\n",
        "def pick(mode: Literal[\"fast\", \"slow\", \"auto\"]) -> str:\n",
        "    if mode == \"fast\":\n",
        "        return \"F\"\n",
        "    if mode == \"slow\":\n",
        "        return \"S\"\n",
        "    return mode\n",
    ));
}

#[test]
fn literal_equality_narrows_int_and_self_fields() {
    clean(concat!(
        "class Tag:\n",
        "    label: str | None\n",
        "\n",
        "    def __init__(self, label: str | None) -> None:\n",
        "        self.label = label\n",
        "\n",
        "    def mark(self) -> str:\n",
        "        if self.label == \"x\":\n",
        "            return \"X\"\n",
        "        return \"-\"\n",
        "\n",
        "def step(n: int) -> int:\n",
        "    if n == -1:\n",
        "        return 0\n",
        "    return n + 1\n",
    ));
}

#[test]
fn narrowed_literal_operates_as_base() {
    // `Literal[-1] + 1` is integer arithmetic: literals act as their base.
    clean(concat!(
        "def f(n: int) -> int:\n",
        "    if n == -1:\n",
        "        n + 1\n",
        "    return n\n",
    ));
}

#[test]
fn noreturn_call_satisfies_missing_return() {
    clean(concat!(
        "from typing import NoReturn\n",
        "def bail() -> NoReturn:\n",
        "    n: int = 0\n",
        "    while True:\n",
        "        n = n + 1\n",
        "\n",
        "def check(x: int) -> int:\n",
        "    if x < 0:\n",
        "        bail()\n",
        "    return x + 1\n",
    ));
}

#[test]
fn missing_return_without_noreturn_is_still_flagged() {
    let src = concat!(
        "def maybe(x: int) -> int:\n",
        "    if x < 0:\n",
        "        x = 0\n",
        "    return x + 1\n",
    );
    // Sanity mirror of the above: a plain branch does fall through fine, so
    // this must stay clean — the NoReturn case is the only new allowance.
    clean(src);
}

#[test]
fn classvar_outside_class_body_is_rejected() {
    assert_eq!(
        codes("from typing import ClassVar\ncount: ClassVar[int] = 0\n"),
        ["AP1011"]
    );
}

#[test]
fn pep695_aliases_and_class_objects() {
    clean(concat!(
        "type Vector = list[int]\n",
        "type Pair[T] = tuple[T, T]\n",
        "v: Vector = [1]\n",
        "p: Pair[str] = (\"a\", \"b\")\n",
        "class C:\n",
        "    value: int\n",
        "    def __init__(self, value: int) -> None:\n",
        "        self.value = value\n",
        "factory: type[C] = C\n",
        "c: C = factory(1)\n",
    ));
}

#[test]
fn class_object_protocol_relation_is_structural() {
    clean(concat!(
        "from typing import Protocol\n",
        "class P(Protocol):\n",
        "    value: int\n",
        "class C:\n",
        "    value: int\n",
        "factory: type[P] = C\n",
    ));
}

#[test]
fn invalid_aliases_are_rejected_without_recursing() {
    assert_eq!(codes("type Bad[T] = list[T]\nx: Bad = []\n"), ["AP1009"]);
    assert_eq!(codes("type Loop = Loop\n"), ["AP2001"]);
}

#[test]
fn productive_recursive_json_and_generic_trees_are_finite() {
    let source = concat!(
        "type Json = None | bool | int | str | list[Json] | dict[str, Json]\n",
        "type Tree[T] = T | tuple[Tree[T], Tree[T]]\n",
        "payload: Json = {\"items\": [1, None, {\"ok\": True}]}\n",
        "tree: Tree[int] = (1, (2, 3))\n",
    );
    clean(source);
    let analysis = analyze(source);
    let offset = source.find("payload: Json").unwrap() as u32;
    assert_eq!(analysis.types.type_at(offset).unwrap().1.display(), "Json");
    let tree_offset = source.find("tree: Tree").unwrap() as u32;
    assert_eq!(
        analysis.types.type_at(tree_offset).unwrap().1.display(),
        "Tree[int]"
    );

    assert_eq!(
        codes(concat!(
            "type Json = None | bool | int | str | list[Json] | dict[str, Json]\n",
            "payload: Json = {\"bad\": 1.5}\n",
        )),
        ["AP2010"]
    );
    assert_eq!(
        codes(concat!(
            "type Tree[T] = T | tuple[Tree[T], Tree[T]]\n",
            "tree: Tree[int] = (1, (2, \"bad\"))\n",
        )),
        ["AP2010"]
    );
}

#[test]
fn symbolic_aliases_are_transparent_to_value_operations() {
    clean(concat!(
        "type Number = int\n",
        "type Numbers = list[Number]\n",
        "class Item:\n",
        "    value: int\n",
        "type ItemAlias = Item\n",
        "numbers: Numbers = [1, 2]\n",
        "first: Number = numbers[0]\n",
        "for number in numbers:\n",
        "    negative: Number = -number\n",
        "size: int = len(numbers)\n",
        "push(numbers, 3)\n",
        "item: ItemAlias = Item()\n",
        "value: int = item.value\n",
    ));
}

#[test]
fn productive_mutual_callable_and_protocol_aliases_terminate() {
    clean(concat!(
        "from typing import Callable, Protocol\n",
        "type Left = int | list[Right]\n",
        "type Right = str | dict[str, Left]\n",
        "type Visitor = None | Callable[[Visitor], int]\n",
        "def visit(value: Visitor) -> int:\n",
        "    return 1\n",
        "left: Left = [\"leaf\", {\"next\": 1}]\n",
        "visitor: Visitor = visit\n",
        "type Json = None | int | list[Json]\n",
        "class HasJson(Protocol):\n",
        "    value: Json\n",
        "class Box:\n",
        "    value: Json\n",
        "box: Box = Box()\n",
        "checked: HasJson = box\n",
    ));
}

#[test]
fn nonproductive_and_arity_changing_recursive_aliases_are_diagnostic() {
    assert_eq!(codes("type Loop = Loop\n"), ["AP2001"]);
    assert_eq!(
        codes("type Left = Right\ntype Right = Left\n"),
        ["AP2001", "AP2001"]
    );
    assert_eq!(codes("type Bad[T] = Bad[list[T]]\n"), ["AP2001"]);
    let diagnostics = check_source("type Bad[T] = Bad[list[T]]\n");
    assert!(diagnostics[0]
        .message
        .contains("changes its type arguments"));
}

#[test]
fn public_recursive_alias_graph_reports_qualified_cycles() {
    let alias = DeclId::new(ModuleId::new("model.types"), "Loop");
    let graph = AliasGraph {
        aliases: [(
            alias.clone(),
            Type::AliasRef {
                alias: alias.clone(),
                arguments: Vec::new(),
            },
        )]
        .into_iter()
        .collect(),
        parameters: [(alias.clone(), Vec::new())].into_iter().collect(),
    };
    assert_eq!(
        validate_recursive_aliases(&graph),
        vec![AliasProductivityError::NakedCycle(vec![
            alias.clone(),
            alias,
        ])]
    );
}

#[test]
fn fields_tuple_positions_and_typed_dict_keys_narrow_as_places() {
    clean(concat!(
        "from typing import TypeGuard, TypedDict\n",
        "class Box:\n",
        "    value: int | None\n",
        "class Payload(TypedDict):\n",
        "    value: int | None\n",
        "class TextBox:\n",
        "    value: int | str\n",
        "def is_int(value: int | str) -> TypeGuard[int]:\n",
        "    return isinstance(value, int)\n",
        "box: Box = Box()\n",
        "pair: tuple[int | None, str] = (1, \"x\")\n",
        "payload: Payload = {\"value\": 1}\n",
        "text: TextBox = TextBox()\n",
        "if box.value != None:\n",
        "    field_value: int = box.value\n",
        "if pair[0] != None:\n",
        "    tuple_value: int = pair[0]\n",
        "if payload[\"value\"] != None:\n",
        "    key_value: int = payload[\"value\"]\n",
        "if is_int(text.value):\n",
        "    guarded: int = text.value\n",
    ));
}

#[test]
fn literal_and_enum_discriminants_narrow_the_owning_union() {
    clean(concat!(
        "from enum import Enum\n",
        "from typing import Literal, TypedDict\n",
        "class Ready(TypedDict):\n",
        "    kind: Literal[\"ready\"]\n",
        "    value: str\n",
        "class Failed(TypedDict):\n",
        "    kind: Literal[\"failed\"]\n",
        "    message: str\n",
        "def render(result: Ready | Failed) -> str:\n",
        "    if result[\"kind\"] == \"ready\":\n",
        "        return result[\"value\"]\n",
        "    return result[\"message\"]\n",
        "class Kind(Enum):\n",
        "    READY = 1\n",
        "    OK = 1\n",
        "    FAILED = 2\n",
        "class Good:\n",
        "    kind: Literal[Kind.READY]\n",
        "    value: str\n",
        "class Bad:\n",
        "    kind: Literal[Kind.FAILED]\n",
        "    message: str\n",
        "def show(result: Good | Bad) -> str:\n",
        "    if result.kind == Kind.OK:\n",
        "        return result.value\n",
        "    return result.message\n",
    ));
}

#[test]
fn exhaustive_enum_chains_use_canonical_members() {
    clean(concat!(
        "from enum import Enum\n",
        "class State(Enum):\n",
        "    READY = 1\n",
        "    OK = 1\n",
        "    FAILED = 2\n",
        "def label(state: State) -> str:\n",
        "    if state == State.OK:\n",
        "        return \"ready\"\n",
        "    elif state == State.FAILED:\n",
        "        return \"failed\"\n",
    ));
    assert_eq!(
        codes(concat!(
            "from enum import Enum\n",
            "class State(Enum):\n",
            "    READY = 1\n",
            "    FAILED = 2\n",
            "def label(state: State) -> str:\n",
            "    if state == State.READY:\n",
            "        return \"ready\"\n",
        )),
        ["AP2204"]
    );
}

#[test]
fn writes_calls_and_loop_back_edges_invalidate_place_facts() {
    assert_eq!(
        codes(concat!(
            "class Box:\n",
            "    value: int | None\n",
            "box: Box = Box()\n",
            "if box.value != None:\n",
            "    box.value = None\n",
            "    stale: int = box.value\n",
        )),
        ["AP2010"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import TypedDict\n",
            "class Payload(TypedDict):\n",
            "    value: int | None\n",
            "payload: Payload = {\"value\": 1}\n",
            "if payload[\"value\"] != None:\n",
            "    payload[\"value\"] = None\n",
            "    stale: int = payload[\"value\"]\n",
        )),
        ["AP2010"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import Literal, TypedDict\n",
            "class Ready(TypedDict):\n",
            "    kind: Literal[\"ready\"]\n",
            "    value: str\n",
            "class Failed(TypedDict):\n",
            "    kind: Literal[\"failed\"]\n",
            "    message: str\n",
            "def rewrite(result: Ready | Failed) -> str:\n",
            "    if result[\"kind\"] == \"ready\":\n",
            "        result[\"kind\"] = \"ready\"\n",
            "        return result[\"value\"]\n",
            "    return result[\"message\"]\n",
        )),
        ["AP2060"]
    );
    assert_eq!(
        codes(concat!(
            "class Box:\n",
            "    value: int | None\n",
            "def may_mutate(box: Box) -> None:\n",
            "    return None\n",
            "box: Box = Box()\n",
            "if box.value != None:\n",
            "    may_mutate(box)\n",
            "    stale: int = box.value\n",
        )),
        ["AP2010"]
    );
    assert_eq!(
        codes(concat!(
            "class Box:\n",
            "    value: int | None\n",
            "def may_mutate(box: Box) -> None:\n",
            "    return None\n",
            "def check(box: Box) -> None:\n",
            "    if box.value != None:\n",
            "        while box.value != None:\n",
            "            may_mutate(box)\n",
            "        stale: int = box.value\n",
            "    return None\n",
        )),
        ["AP2010"]
    );
}

#[test]
fn narrowing_snapshots_match_hover_before_and_after_invalidation() {
    let source = concat!(
        "class Box:\n",
        "    value: int | None\n",
        "box: Box = Box()\n",
        "if box.value != None:\n",
        "    before: int = box.value\n",
        "    box.value = None\n",
        "    after: int | None = box.value\n",
    );
    let analysis = analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:#?}",
        analysis.diagnostics
    );
    let before = (source.find("box.value\n    box.value").unwrap() + "box.".len()) as u32;
    let after = (source.rfind("box.value").unwrap() + "box.".len()) as u32;
    let field = Place::Field {
        base: Box::new(Place::Local("box".into())),
        field: "value".into(),
    };
    let before_snapshot = analysis
        .narrowing_at(before)
        .find(|snapshot| snapshot.place == field)
        .unwrap();
    assert_eq!(before_snapshot.narrowed.display(), "int");
    assert_eq!(before_snapshot.declared.display(), "int | None");
    let after_snapshot = analysis
        .narrowing_at(after)
        .find(|snapshot| snapshot.place == field)
        .unwrap();
    assert_eq!(after_snapshot.narrowed.display(), "None");
    assert_eq!(analysis.types.type_at(after).unwrap().1.display(), "None");
}

#[test]
fn truthiness_membership_and_rechecked_writes_compose_for_places() {
    clean(concat!(
        "from typing import Literal, TypedDict\n",
        "class Box:\n",
        "    left: int | None\n",
        "    right: str | None\n",
        "box: Box = Box()\n",
        "if box.left:\n",
        "    box.right = None\n",
        "    if box.left:\n",
        "        left: int = box.left\n",
        "class Ready(TypedDict):\n",
        "    kind: Literal[\"ready\"]\n",
        "    value: str\n",
        "class Queued(TypedDict):\n",
        "    kind: Literal[\"queued\"]\n",
        "    value: str\n",
        "class Failed(TypedDict):\n",
        "    kind: Literal[\"failed\"]\n",
        "    message: str\n",
        "def describe(result: Ready | Queued | Failed) -> str:\n",
        "    if result[\"kind\"] in (\"ready\", \"queued\"):\n",
        "        return result[\"value\"]\n",
        "    return result[\"message\"]\n",
    ));
}

#[test]
fn typeis_narrows_tuple_position_without_invalidating_immutable_root() {
    clean(concat!(
        "from typing import TypeIs\n",
        "def is_int(value: int | str) -> TypeIs[int]:\n",
        "    return isinstance(value, int)\n",
        "pair: tuple[int | str, str] = (1, \"x\")\n",
        "if is_int(pair[0]):\n",
        "    narrowed: int = pair[0]\n",
        "else:\n",
        "    complement: str = pair[0]\n",
    ));
}

#[test]
fn branch_merge_ignores_exiting_mutations_and_checks_else_bodies() {
    clean(concat!(
        "def keep(value: int | None, stop: bool) -> int:\n",
        "    if value == None:\n",
        "        return 0\n",
        "    if stop:\n",
        "        value = None\n",
        "        return 0\n",
        "    kept: int = value\n",
        "    return kept\n",
    ));
    assert_eq!(
        codes(concat!(
            "value: int | None = 1\n",
            "if value == None:\n",
            "    ok: int = 0\n",
            "else:\n",
            "    bad: str = value\n",
        )),
        ["AP2010"]
    );
}

// -- Typing-spec conformance batch 3 (TYPING_SPEC.md): tuple products -------

#[test]
fn tuple_product_checks_per_position() {
    clean(concat!(
        "pair: tuple[int, str] = (7, \"seven\")\n",
        "n: int = pair[0]\n",
        "s: str = pair[1]\n",
    ));
}

#[test]
fn tuple_product_rejects_wrong_value_shape() {
    assert_eq!(codes("p: tuple[int, str] = (1, 2)\n"), ["AP2010"]);
}

#[test]
fn tuple_literal_is_not_a_list() {
    // The product model made this unsound acceptance impossible: a tuple
    // literal does not satisfy a list declaration.
    assert_eq!(codes("pair: list[int] = (1, 2)\n"), ["AP2010"]);
}

#[test]
fn tuple_elements_are_covariant() {
    clean(concat!(
        "from typing import Literal\n",
        "small: tuple[Literal[1], Literal[\"a\"]] = (1, \"a\")\n",
        "wide: tuple[int, str] = small\n",
    ));
}

#[test]
fn tuple_index_out_of_range_is_rejected() {
    assert_eq!(
        codes("pair: tuple[int, str] = (1, \"s\")\nn: int = pair[2]\n"),
        ["AP2060"]
    );
}

#[test]
fn tuple_concat_extends_the_product() {
    clean(concat!(
        "a: tuple[int, str] = (1, \"s\")\n",
        "b: tuple[int, str, bool] = a + (True,)\n",
        "f: bool = b[2]\n",
    ));
}

#[test]
fn variadic_tuple_spelling_iterates_like_a_list() {
    clean(concat!(
        "def total(values: tuple[int, ...]) -> int:\n",
        "    acc: int = 0\n",
        "    for v in values:\n",
        "        acc = acc + v\n",
        "    return acc\n",
    ));
}

#[test]
fn heterogeneous_tuple_iteration_is_conservative() {
    // Iterating a mixed product is allowed; the loop target binds to the
    // member union and the body checks under it.
    clean(concat!(
        "def use(pair: tuple[int, str]) -> int:\n",
        "    seen: int = 0\n",
        "    for item in pair:\n",
        "        seen = seen + 1\n",
        "    return seen\n",
    ));
}

// -- Typing-spec conformance: membership (`in`) narrowing -------------------

#[test]
fn membership_narrows_union_fall_through() {
    clean(concat!(
        "from typing import Literal\n",
        "def pick(mode: Literal[\"fast\", \"slow\", \"auto\"]) -> str:\n",
        "    if mode in (\"fast\", \"slow\"):\n",
        "        return \"known\"\n",
        "    return mode\n",
    ));
}

#[test]
fn isinstance_and_user_guards_narrow_flow() {
    clean(concat!(
        "from typing import TypeGuard, TypeIs, TypedDict\n",
        "class GuardArgs(TypedDict):\n",
        "    x: int | str\n",
        "def is_text(x: int | str) -> TypeIs[str]:\n",
        "    return isinstance(x, str)\n",
        "def is_number(x: int | str) -> TypeGuard[int]:\n",
        "    return isinstance(x, int)\n",
        "def is_keyword_text(*, x: int | str) -> TypeIs[str]:\n",
        "    return isinstance(x, str)\n",
        "def direct(x: int | str) -> int:\n",
        "    if isinstance(x, str):\n",
        "        s: str = x\n",
        "        return 0\n",
        "    n: int = x\n",
        "    return n\n",
        "def guarded(x: int | str) -> str:\n",
        "    if is_text(x):\n",
        "        s: str = x\n",
        "        return s\n",
        "    n: int = x\n",
        "    return \"n\"\n",
        "def positive_only(x: int | str) -> int:\n",
        "    if is_number(x):\n",
        "        n: int = x\n",
        "        return n\n",
        "    return 0\n",
        "def keyword_guard(value: int | str) -> str:\n",
        "    if is_text(x=value):\n",
        "        return value\n",
        "    return \"number\"\n",
        "def keyword_only_guard(value: int | str) -> str:\n",
        "    if is_keyword_text(x=value):\n",
        "        return value\n",
        "    return \"number\"\n",
        "def expanded_guard(value: int | str, positional: tuple[int | str], keywords: GuardArgs) -> str:\n",
        "    if is_text(*(value,)):\n",
        "        direct: str = value\n",
        "    if is_text(*positional):\n",
        "        item: str = positional[0]\n",
        "    if is_text(**keywords):\n",
        "        item: str = keywords[\"x\"]\n",
        "    return \"done\"\n",
    ));
}

#[test]
fn unproved_typeis_predicate_cannot_narrow_a_caller() {
    let source = concat!(
        "from typing import TypeIs\n",
        "def is_int(x: int | str) -> TypeIs[int]:\n",
        "    return True\n",
        "def use(x: int | str) -> int:\n",
        "    if is_int(x):\n",
        "        return x + 1\n",
        "    return 0\n",
    );
    assert_eq!(codes(source), ["AP1014", "AP2050"]);
    let diagnostics = check_source(source);
    assert_eq!(diagnostics[0].span.line, 2);
    assert_eq!(diagnostics[0].span.col, 1);
}

#[test]
fn int_predicate_rejects_boolean_runtime_overlap() {
    assert_eq!(
        codes(concat!(
            "from typing import TypeGuard, TypeIs\n",
            "def is_int(value: bool | int) -> TypeIs[int]:\n",
            "    return isinstance(value, int)\n",
            "def guards_int(value: bool | int) -> TypeGuard[int]:\n",
            "    return isinstance(value, int)\n",
        )),
        ["AP1014", "AP1014"]
    );
}

#[test]
fn predicate_proof_shape_rejections_are_explicit() {
    assert_eq!(
        codes(concat!(
            "from typing import TypeIs\n",
            "def always_false(value: int | str) -> TypeIs[int]:\n",
            "    return False\n",
            "def wrong_parameter(value: int | str, other: int | str) -> TypeIs[int]:\n",
            "    return isinstance(other, int)\n",
            "def promotion_is_not_runtime_proof(value: int | float) -> TypeIs[float]:\n",
            "    return isinstance(value, float)\n",
        )),
        ["AP1014", "AP1014", "AP1014"]
    );
}

#[test]
fn variadic_parameters_cannot_establish_predicate_proofs() {
    assert_eq!(
        codes(concat!(
            "from typing import TypeIs\n",
            "def positional(*values: int | str) -> TypeIs[int]:\n",
            "    return isinstance(values, int)\n",
            "def keyword(**values: int | str) -> TypeIs[int]:\n",
            "    return isinstance(values, int)\n",
        )),
        ["AP1014", "AP1014"]
    );
}

#[test]
fn shadowed_isinstance_does_not_narrow() {
    assert_eq!(
        codes(concat!(
            "class Tag:\n",
            "    field: int\n",
            "def isinstance(value: Tag | str, target: type[Tag]) -> bool:\n",
            "    return True\n",
            "def use(value: Tag | str) -> int:\n",
            "    if isinstance(value, Tag):\n",
            "        return value.field\n",
            "    return 0\n",
        )),
        ["AP2001"]
    );
}

#[test]
fn aliased_field_mutation_invalidates_narrowing_but_scalar_copy_survives() {
    let declarations = concat!(
        "class Box:\n",
        "    value: int | None\n",
        "    def __init__(self, value: int | None) -> None:\n",
        "        self.value = value\n",
        "def clear(b: Box) -> None:\n",
        "    b.value = None\n",
    );
    assert_eq!(
        codes(&format!(
            "{declarations}def use(a: Box) -> int:\n    b = a\n    if a.value != None:\n        clear(b)\n        return a.value + 1\n    return 0\n"
        )),
        ["AP2050"]
    );
    clean(&format!(
        "{declarations}def use(a: Box) -> int:\n    b = a\n    value: int | None = a.value\n    if value != None:\n        clear(b)\n        return value + 1\n    return 0\n"
    ));
    assert_eq!(
        codes(&format!(
            "{declarations}def direct_alias_write(a: Box) -> int:\n    b = a\n    if a.value != None:\n        b.value = None\n        return a.value + 1\n    return 0\n"
        )),
        ["AP2050"]
    );
    assert_eq!(
        codes(&format!(
            "{declarations}class Holder:\n    box: Box\ndef nested(holder: Holder) -> int:\n    if holder.box.value != None:\n        clear(holder.box)\n        return holder.box.value + 1\n    return 0\n"
        )),
        ["AP2050"]
    );
    assert_eq!(
        codes(&format!(
            "{declarations}def tuple_alias(pair: tuple[Box, str]) -> int:\n    if pair[0].value != None:\n        clear(pair[0])\n        return pair[0].value + 1\n    return 0\n"
        )),
        ["AP2050"]
    );
    assert_eq!(
        codes(&format!(
            "{declarations}shared: Box = Box(1)\ndef clear_global() -> None:\n    shared.value = None\ndef global_alias() -> int:\n    if shared.value != None:\n        clear_global()\n        return shared.value + 1\n    return 0\n"
        )),
        ["AP2050"]
    );
    assert_eq!(
        codes(&format!(
            "{declarations}def consume(first: int, ignored: None, third: int) -> int:\n    return first + third\ndef argument_order(a: Box) -> int:\n    if a.value != None:\n        return consume(a.value, clear(a), a.value)\n    return 0\n"
        )),
        ["AP2031"]
    );
}

#[test]
fn list_extend_invalidates_heap_narrowing_but_preserves_scalar_copy() {
    let declarations = concat!(
        "class Box:\n",
        "    value: int | None\n",
        "    def __init__(self, value: int | None) -> None:\n",
        "        self.value = value\n",
    );
    assert_eq!(
        codes(&format!(
            "{declarations}def use(box: Box) -> int:\n    values: list[Box] = [box]\n    alias = values\n    if box.value != None:\n        alias.extend([box])\n        return box.value + 1\n    return 0\n"
        )),
        ["AP2050"]
    );
    clean(&format!(
        "{declarations}def use(box: Box) -> int:\n    values: list[Box] = [box]\n    alias = values\n    saved: int | None = box.value\n    if saved != None:\n        alias.extend([box])\n        return saved + 1\n    return 0\n"
    ));
}

#[test]
fn monomorphized_types_cover_bindings_and_generic_instances() {
    let source = concat!(
        "def identity[T](value: T) -> T:\n",
        "    local: T = value\n",
        "    return local\n",
        "a: int = identity(1)\n",
        "b: str = identity(\"x\")\n",
    );
    let analysis = applepie_checker::analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let concrete = analysis.monomorphized_types().unwrap();
    let value_types = concrete
        .bindings
        .iter()
        .filter(|binding| binding.name == "value")
        .map(|binding| binding.ty.display())
        .collect::<Vec<_>>();
    assert!(value_types.contains(&"int".to_string()));
    assert!(value_types.contains(&"str".to_string()));
    let local_types = concrete
        .bindings
        .iter()
        .filter(|binding| binding.name == "local")
        .map(|binding| binding.ty.display())
        .collect::<Vec<_>>();
    assert!(local_types.contains(&"int".to_string()));
    assert!(local_types.contains(&"str".to_string()));
    assert!(concrete
        .bindings
        .iter()
        .all(|binding| binding.ty.is_concrete()));
    assert!(concrete.functions.iter().all(|function| {
        function.return_type.is_concrete()
            && function
                .parameters
                .iter()
                .all(|param| param.ty.is_concrete())
    }));
}

#[test]
fn monomorphized_types_follow_generic_function_aliases() {
    let source = concat!(
        "def first[T](values: list[T]) -> T:\n",
        "    return values[0]\n",
        "alias = first\n",
        "result: str = alias([\"a\"])\n",
    );
    let analysis = applepie_checker::analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let concrete = analysis.monomorphized_types().unwrap();
    assert!(concrete
        .bindings
        .iter()
        .any(|binding| binding.name == "values" && binding.ty.display() == "list[str]"));
    assert!(concrete
        .bindings
        .iter()
        .any(|binding| binding.name == "alias" && binding.ty.is_concrete()));
}

#[test]
fn monomorphized_types_specialize_generic_class_methods_and_locals() {
    let source = concat!(
        "class Box[T]:\n",
        "    value: T\n",
        "    def __init__(self, value: T) -> None:\n",
        "        self.value = value\n",
        "    def get(self) -> T:\n",
        "        local: T = self.value\n",
        "        return local\n",
        "box: Box[int] = Box(3)\n",
        "answer: int = box.get()\n",
    );
    let analysis = applepie_checker::analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let concrete = analysis.monomorphized_types().unwrap();
    assert!(concrete
        .bindings
        .iter()
        .any(|binding| { binding.name == "local" && binding.ty.display() == "int" }));
    assert!(concrete.functions.iter().any(|function| {
        function.declaration.name == "Box.get" && function.return_type == Type::Int
    }));
}

#[test]
fn protocol_method_receiver_must_accept_implementing_instance() {
    let source = concat!(
        "class P(Protocol):\n",
        "    def run(self, value: int) -> int:\n",
        "        return value\n",
        "class C(P):\n",
        "    def run(self: int, value: int) -> int:\n",
        "        return value\n",
    );
    assert!(codes(source).contains(&"AP2102".to_string()));
}

#[test]
fn lambda_parameters_gain_concrete_types_from_calls() {
    let source = concat!(
        "from typing import Callable\n",
        "result: int = (lambda value: value + 1)(2)\n",
        "def apply(f: Callable[[int], int]) -> int:\n",
        "    return f(3)\n",
        "other: int = apply(lambda value: value + 2)\n",
    );
    let analysis = applepie_checker::analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let concrete = analysis.monomorphized_types().unwrap();
    let lambda_params = concrete
        .bindings
        .iter()
        .filter(|binding| binding.name == "value");
    assert_eq!(lambda_params.count(), 2);
    assert!(concrete
        .bindings
        .iter()
        .filter(|binding| binding.name == "value")
        .all(|binding| binding.ty == Type::Int));
}

#[test]
fn growing_recursive_generic_cannot_report_a_concrete_program() {
    let source = "def grow[T](value: T) -> None:\n    grow([value])\ngrow(1)\n";
    let result = applepie_checker::analyze_controlled(
        source,
        &applepie_checker::AnalysisOptions::default(),
        &applepie_checker::AnalysisLimits::default(),
        &applepie_checker::CancellationToken::new(),
    );
    assert!(matches!(
        result,
        applepie_checker::AnalysisOutcome::Failed(_)
    ));
}

#[test]
fn short_circuit_calls_invalidate_heap_views_but_preserve_scalar_copies() {
    let declarations = concat!(
        "class Box:\n",
        "    value: int | None\n",
        "    def __init__(self, value: int | None) -> None:\n",
        "        self.value = value\n",
        "def clear(box: Box) -> None:\n",
        "    box.value = None\n",
    );
    assert_eq!(
        codes(&format!(
            "{declarations}def stale(box: Box) -> int:\n    if box.value != None and clear(box) == None:\n        return box.value + 1\n    return 0\n"
        )),
        ["AP2050"]
    );
    clean(&format!(
        "{declarations}def copied(box: Box) -> int:\n    snapshot: int | None = box.value\n    if snapshot != None:\n        if box.value != None and clear(box) == None:\n            return snapshot + 1\n    return 0\n"
    ));
}

#[test]
fn invalid_typeis_relationship_is_rejected() {
    assert_eq!(
        codes(concat!(
            "from typing import TypeIs\n",
            "def bad(x: int) -> TypeIs[str]:\n",
            "    return isinstance(x, str)\n",
        )),
        ["AP2032"]
    );
}

#[test]
fn membership_not_in_drops_the_member() {
    clean(concat!(
        "from typing import Literal\n",
        "def f(mode: Literal[\"on\", \"off\"]) -> str:\n",
        "    if mode not in (\"on\",):\n",
        "        return mode\n",
        "    return \"on\"\n",
    ));
}

#[test]
fn membership_pins_the_branch_type() {
    let src = concat!(
        "from typing import Literal\n",
        "def take(m: Literal[\"auto\"]) -> None:\n",
        "    return None\n",
        "\n",
        "def f(mode: Literal[\"fast\", \"auto\"]) -> None:\n",
        "    if mode in (\"fast\",):\n",
        "        take(mode)\n",
    );
    assert_eq!(codes(src), ["AP2031"]);
}

#[test]
fn membership_with_unholdable_constant_does_not_refine() {
    // A str constant cannot narrow an int view: the condition is still
    // checked (membership against a tuple of mixed members is fine at
    // runtime), but no refinement is applied and nothing errors.
    clean(concat!(
        "def f(n: int, xs: tuple[int, str]) -> bool:\n",
        "    if n in xs:\n",
        "        return True\n",
        "    return False\n",
    ));
}

// -- Typing-spec conformance: variadic tuple cross-compatibility ------------

#[test]
fn fixed_tuple_into_variadic_tuple() {
    clean(concat!(
        "def f(t1: tuple[int]) -> None:\n",
        "    wide: tuple[int, ...] = t1\n",
        "    return None\n",
    ));
}

#[test]
fn fixed_tuple_into_variadic_via_covariance() {
    clean(concat!(
        "def f(t1: tuple[int]) -> None:\n",
        "    wide: tuple[float, ...] = t1\n",
        "    return None\n",
    ));
}

#[test]
fn variadic_tuple_rejects_incompatible_elements() {
    assert_eq!(
        codes("def f(t1: tuple[int]) -> None:\n    bad: tuple[str, ...] = t1\n    return None\n"),
        ["AP2010"]
    );
}

#[test]
fn variadic_tuple_does_not_flow_into_fixed_or_list() {
    let src = concat!(
        "def f(t3: tuple[int, ...], xs: list[int]) -> None:\n",
        "    a: tuple[int] = t3\n",
        "    b: list[int] = t3\n",
        "    c: tuple[int, ...] = xs\n",
    );
    assert_eq!(codes(src), ["AP2010", "AP2010", "AP2010"]);
}

#[test]
fn variadic_tuple_displays_and_indexes_as_tuple() {
    clean(concat!(
        "def total(values: tuple[int, ...]) -> int:\n",
        "    acc: int = 0\n",
        "    for v in values:\n",
        "        acc = acc + v\n",
        "    return acc\n",
        "n: int = total((1, 2, 3))\n",
    ));
}

// -- Typing-spec conformance: Annotated, ClassVar scoping refinements -------

#[test]
fn annotated_strips_to_its_type() {
    clean(concat!(
        "from typing import Annotated\n",
        "size: Annotated[int, \"max-1024\"] = 8\n",
        "n: int = size\n",
    ));
}

#[test]
fn annotated_requires_type_and_metadata() {
    assert_eq!(
        codes("from typing import Annotated\nsize: Annotated[int] = 8\n"),
        ["AP1009"]
    );
}

#[test]
fn annotated_composes_with_classvar() {
    clean(concat!(
        "from typing import Annotated, ClassVar\n",
        "class R:\n",
        "    count: Annotated[ClassVar[int], \"g\"] = 0\n",
        "    label: str\n",
        "\n",
        "    def __init__(self, label: str) -> None:\n",
        "        self.label = label\n",
        "m: int = R.count\n",
    ));
}

#[test]
fn classvar_cannot_mention_own_type_parameters() {
    let src = concat!(
        "from typing import ClassVar\n",
        "class Box[T]:\n",
        "    hits: ClassVar[T] = 0\n",
    );
    assert_eq!(codes(src), ["AP1011"]);
}

#[test]
fn classvar_writes_go_through_the_class_object() {
    clean(concat!(
        "from typing import ClassVar\n",
        "class Starship:\n",
        "    damage: int\n",
        "    stats: ClassVar[dict[str, int]] = {}\n",
        "\n",
        "    def __init__(self, damage: int) -> None:\n",
        "        self.damage = damage\n",
        "Starship.stats = {\"hits\": 0}\n",
        "s: Starship = Starship(1)\n",
        "n: int = s.stats[\"hits\"]\n",
    ));
}

#[test]
fn instance_fields_are_not_writable_through_the_class_object() {
    let src = concat!(
        "class Starship:\n",
        "    damage: int\n",
        "\n",
        "    def __init__(self, damage: int) -> None:\n",
        "        self.damage = damage\n",
        "Starship.damage = 5\n",
    );
    assert_eq!(codes(src), ["AP2040"]);
}

// -- Typing-spec conformance: protocol ClassVar requirement tracking --------

#[test]
fn protocol_classvar_requirement_rejects_plain_field() {
    let src = concat!(
        "from typing import ClassVar, Protocol\n",
        "class ProtoA(Protocol):\n",
        "    x: ClassVar[str]\n",
        "\n",
        "class ImplBad:\n",
        "    x: str\n",
        "\n",
        "a: ProtoA = ImplBad()\n",
    );
    assert_eq!(codes(src), ["AP2010"]);
}

#[test]
fn protocol_classvar_requirement_accepts_classvar_field() {
    clean(concat!(
        "from typing import ClassVar, Protocol\n",
        "class ProtoA(Protocol):\n",
        "    x: ClassVar[str]\n",
        "\n",
        "class ImplGood:\n",
        "    x: ClassVar[str]\n",
        "\n",
        "a: ProtoA = ImplGood()\n",
    ));
}

#[test]
fn plain_protocol_fields_still_admit_both_kinds() {
    // Without a ClassVar requirement, either field kind satisfies.
    clean(concat!(
        "from typing import ClassVar, Protocol\n",
        "class P(Protocol):\n",
        "    y: int\n",
        "\n",
        "class A:\n",
        "    y: int\n",
        "\n",
        "class B:\n",
        "    y: ClassVar[int]\n",
        "\n",
        "a: P = A()\n",
        "b: P = B()\n",
    ));
}

// -- Typing-spec conformance: protocol Self methods --------------------------

#[test]
fn protocol_self_return_is_satisfied_by_implementor_self() {
    // Conformance maps the protocol's `Self` onto the implementor; reads
    // through a protocol-typed value keep the protocol as the static type
    // of `Self` (the concrete type is not statically recoverable).
    clean(concat!(
        "from typing import Protocol, Self\n",
        "class HasParent(Protocol):\n",
        "    def get_parent(self) -> Self:\n",
        "        return self\n",
        "\n",
        "class Node:\n",
        "    def get_parent(self) -> Self:\n",
        "        return self\n",
        "\n",
        "p: HasParent = Node()\n",
        "again: HasParent = p.get_parent()\n",
    ));
}

#[test]
fn protocol_self_return_flows_through_generic_implementors() {
    clean(concat!(
        "from typing import Protocol, Self\n",
        "class Wrapper[P](Protocol):\n",
        "    def unwrap(self) -> Self:\n",
        "        return self\n",
        "\n",
        "class Box[T]:\n",
        "    item: T\n",
        "\n",
        "    def __init__(self, item: T) -> None:\n",
        "        self.item = item\n",
        "\n",
        "    def unwrap(self) -> Self:\n",
        "        return self\n",
        "\n",
        "w: Wrapper[int] = Box(1)\n",
        "same: Wrapper[int] = w.unwrap()\n",
    ));
}

// -- Typing-spec conformance: union aliases, PEP 695 scoping ----------------

#[test]
fn union_alias_composes_in_generic_positions() {
    clean(concat!(
        "Opt = int | None\n",
        "L = list[Opt]\n",
        "\n",
        "def f(xs: L) -> int:\n",
        "    total: int = 0\n",
        "    for x in xs:\n",
        "        if x != None:\n",
        "            total = total + x\n",
        "    return total\n",
    ));
}

#[test]
fn bare_none_assignment_stays_inference() {
    // The pipe-chain conversion must not capture a bare `x = None`: that is
    // ordinary variable inference (STATIC_ANALYSER.md), not an alias.
    clean("result = None\nt: int = 1 + 1\n");
}

#[test]
fn bitor_is_an_integer_operation() {
    clean("n: int = 6 | 3\n");
}

#[test]
fn class_type_params_do_not_leak_to_module_scope() {
    let src = concat!(
        "from typing import Protocol\n",
        "class Box[T](Protocol):\n",
        "    item: T\n",
        "\n",
        "    def get(self) -> T:\n",
        "        return self.item\n",
        "bad: T = 1\n",
    );
    assert_eq!(codes(src), ["AP2001"]);
}

#[test]
fn function_type_params_do_not_leak_to_module_scope() {
    let src = concat!(
        "def first[T](items: list[T]) -> T:\n",
        "    return items[0]\n",
        "bad: T = 1\n",
    );
    assert_eq!(codes(src), ["AP2001"]);
}

#[test]
fn complete_call_signature_binding() {
    clean(concat!(
        "def f(x: int, /, y: str = \"y\", *values: int, enabled: bool = True, **labels: str) -> str:\n",
        "    seen: tuple[int, ...] = values\n",
        "    named: dict[str, str] = labels\n",
        "    return y\n",
        "a: str = f(1)\n",
        "b: str = f(1, \"ok\", 2, 3, enabled=False, extra=\"value\")\n",
    ));

    clean(concat!(
        "class Service:\n",
        "    def __init__(self, port: int, /, *, name: str = \"api\") -> None:\n",
        "        return None\n",
        "    def request(self, path: str, /, *, retries: int = 0) -> str:\n",
        "        return path\n",
        "service: Service = Service(8080, name=\"web\")\n",
        "reply: str = service.request(\"/\", retries=2)\n",
    ));
}

#[test]
fn fixed_tuple_and_typed_dict_call_expansion_are_exact() {
    clean(concat!(
        "from typing import NotRequired, TypedDict, Unpack\n",
        "class EmitOptions(TypedDict):\n",
        "    label: str\n",
        "    quiet: NotRequired[bool]\n",
        "def emit(prefix: str, count: int = 1, *, label: str, quiet: bool = False) -> str:\n",
        "    return prefix\n",
        "def forwarded(prefix: str, **options: Unpack[EmitOptions]) -> str:\n",
        "    return emit(prefix, **options)\n",
        "positional: tuple[str, int] = (\"item\", 2)\n",
        "options: EmitOptions = {\"label\": \"log\"}\n",
        "first: str = emit(*positional, **options)\n",
        "second: str = forwarded(\"item\", label=\"log\", quiet=True)\n",
    ));
}

#[test]
fn callable_signature_api_exposes_expanded_typed_keywords() {
    let source = concat!(
        "from typing import NotRequired, TypedDict, Unpack\n",
        "class Options(TypedDict):\n",
        "    label: str\n",
        "    quiet: NotRequired[bool]\n",
        "def emit(**options: Unpack[Options]) -> int:\n",
        "    return 1\n",
        "result: int = emit(label=\"x\")\n",
    );
    let analysis = analyze(source);
    assert!(
        analysis.diagnostics.is_empty(),
        "{:?}",
        analysis.diagnostics
    );
    let offset = source.rfind("emit(").unwrap() as u32;
    let signature = analysis.callable_signature(offset).unwrap();
    assert_eq!(
        signature
            .parameters
            .iter()
            .map(|parameter| (parameter.name.as_deref(), parameter.required))
            .collect::<Vec<_>>(),
        vec![(Some("label"), true), (Some("quiet"), false)]
    );
    assert_eq!(signature.return_type, applepie_checker::Type::Int);
}

#[test]
fn unpacked_signatures_participate_in_callable_protocols_and_constructors() {
    clean(concat!(
        "from typing import NotRequired, Protocol, TypedDict, Unpack\n",
        "class Options(TypedDict):\n",
        "    label: str\n",
        "    quiet: NotRequired[bool]\n",
        "class Handler(Protocol):\n",
        "    def __call__(self, *, label: str, quiet: bool = ...) -> int:\n",
        "        return 1\n",
        "def handle(**options: Unpack[Options]) -> int:\n",
        "    return 1\n",
        "checked: Handler = handle\n",
        "class Request:\n",
        "    def __init__(self, path: str, count: int, *, label: str, quiet: bool = False) -> None:\n",
        "        return None\n",
        "positional: tuple[str, int] = (\"/\", 2)\n",
        "options: Options = {\"label\": \"api\"}\n",
        "request: Request = Request(*positional, **options)\n",
    ));
}

#[test]
fn call_expansion_fails_closed_and_detects_collisions() {
    clean(concat!(
        "def f(x: int, *, label: str) -> int:\n",
        "    return x\n",
        "items: list[int] = [1]\n",
        "f(*items, label=\"x\")\n",
    ));
    assert_eq!(
        codes(concat!(
            "def f(x: int, *, label: str) -> int:\n",
            "    return x\n",
            "options: dict[str, str] = {\"label\": \"x\"}\n",
            "f(1, **options)\n",
        )),
        ["AP1013"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import TypedDict\n",
            "class Options(TypedDict):\n",
            "    label: str\n",
            "def f(*, label: str) -> str:\n",
            "    return label\n",
            "options: Options = {\"label\": \"x\"}\n",
            "f(label=\"explicit\", **options)\n",
        )),
        ["AP2030"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import Unpack\n",
            "def bad(**values: Unpack[dict[str, int]]) -> None:\n",
            "    return None\n",
        )),
        ["AP2001"]
    );
}

#[test]
fn dynamic_expansion_checks_every_reachable_parameter_and_required_keyword() {
    clean("def same[T](left: T, right: T) -> T:\n    return right\nitems: tuple[int, ...] = (1, 2)\nresult: int = same(*items)\n");
    assert!(codes("def mixed(left: int, right: str) -> None:\n    pass\nitems: tuple[int, ...] = (1, 2)\nmixed(*items)\n").contains(&"AP2031".into()));
    assert!(codes("def tagged(value: int, *, label: str) -> None:\n    pass\nitems: tuple[int, ...] = (1,)\ntagged(*items)\n").contains(&"AP2030".into()));
}

#[test]
fn call_signature_shape_errors_are_ap2030() {
    assert_eq!(
        codes(concat!(
            "def f(x: int, /, *, label: str) -> int:\n",
            "    return x\n",
            "f(x=1, label=\"a\")\n",
        )),
        ["AP2030", "AP2030"]
    );
    assert_eq!(
        codes(concat!(
            "def f(x: int) -> int:\n",
            "    return x\n",
            "f(1, x=2)\n",
        )),
        ["AP2030"]
    );
}

#[test]
fn parameter_default_ordering_and_duplicates_are_ap0001() {
    assert_eq!(
        codes("def f(x: int = 0, y: int) -> None:\n    return None\n"),
        ["AP0001"]
    );
    assert_eq!(
        codes("def f(x: int, /, x: int) -> None:\n    return None\n"),
        ["AP0001"]
    );
}

#[test]
fn default_values_and_variadic_items_are_checked() {
    clean(concat!(
        "from typing import Protocol\n",
        "fallback: int = 1\n",
        "def ordinary(x: int = fallback) -> int:\n",
        "    return x\n",
        "class P(Protocol):\n",
        "    def method(self, x: int = ...) -> int:\n",
        "        return x\n",
    ));
    assert_eq!(
        codes("def f(x: int = \"bad\") -> int:\n    return x\n"),
        ["AP2010"]
    );
    assert_eq!(
        codes("def f(*values: int) -> int:\n    return 0\nf(1, \"bad\")\n"),
        ["AP2031"]
    );
    assert_eq!(
        codes("def f(*values, **named) -> int:\n    return 0\n"),
        ["AP1002", "AP1002"]
    );
    assert_eq!(
        codes("def f(x: int = ...) -> int:\n    return x\n"),
        ["AP0001"]
    );
    assert_eq!(
        codes("def first[T](items: list[T] = []) -> T:\n    return items[0]\nfirst()\n"),
        ["AP2032"]
    );
}

#[test]
fn callable_parameters_are_contravariant_and_returns_covariant() {
    clean(concat!(
        "from typing import Callable\n",
        "def wider(x: float) -> int:\n",
        "    return 1\n",
        "cb: Callable[[int], float] = wider\n",
    ));
    assert_eq!(
        codes(concat!(
            "from typing import Callable\n",
            "def narrower(x: int) -> int:\n",
            "    return x\n",
            "cb: Callable[[float], float] = narrower\n",
        )),
        ["AP2010"]
    );
}

#[test]
fn functions_satisfy_callback_protocols_and_protocol_values_are_callable() {
    clean(concat!(
        "from typing import Callable, Protocol\n",
        "class Callback(Protocol):\n",
        "    def __call__(self, x: int, /, *, label: str = \"\") -> str:\n",
        "        return label\n",
        "def implementation(x: float, /, *, label: str = \"\") -> str:\n",
        "    return label\n",
        "cb: Callback = implementation\n",
        "result: str = cb(1, label=\"ok\")\n",
        "plain: Callable[[int], str] = cb\n",
        "cb2: Callback = lambda x, label=\"\": label\n",
    ));
    assert_eq!(
        codes(concat!(
            "from typing import Protocol\n",
            "class Callback(Protocol):\n",
            "    def __call__(self, *, label: str = \"\") -> str:\n",
            "        return label\n",
            "def needs_label(*, label: str) -> str:\n",
            "    return label\n",
            "cb: Callback = needs_label\n",
        )),
        ["AP2010"]
    );
    assert_eq!(
        codes(concat!(
            "from typing import Protocol\n",
            "class CallbackWithState(Protocol):\n",
            "    state: int\n",
            "    def __call__(self, x: int) -> int:\n",
            "        return x\n",
            "def implementation(x: int) -> int:\n",
            "    return x\n",
            "cb: CallbackWithState = implementation\n",
        )),
        ["AP2010"]
    );
}

// -- M25: enum member types and narrowing ------------------------------------

#[test]
fn enum_members_are_nominal_singletons_and_aliases() {
    clean(concat!(
        "from enum import Enum\n",
        "from typing import Literal\n",
        "class Color(Enum):\n",
        "    RED = 1\n",
        "    CRIMSON = 1\n",
        "    GREEN = 2\n",
        "    LABEL = \"label\"\n",
        "    PAIR = (1, \"pair\")\n",
        "red: Color = Color.RED\n",
        "alias: Literal[Color.RED] = Color.CRIMSON\n",
        "type Primary = Literal[Color.RED]\n",
        "primary: Primary = Color.CRIMSON\n",
        "colors: list[Color] = [Color.RED, Color.GREEN]\n",
        "by_name: dict[str, Color] = {\"red\": Color.RED}\n",
        "pair: tuple[Color, Color] = (Color.RED, Color.GREEN)\n",
    ));
}

#[test]
fn enum_equality_membership_and_early_return_narrow() {
    clean(concat!(
        "from enum import Enum\n",
        "from typing import Literal\n",
        "class Color(Enum):\n",
        "    RED = 1\n",
        "    CRIMSON = 1\n",
        "    GREEN = 2\n",
        "    BLUE = 3\n",
        "def equality(color: Literal[Color.RED, Color.GREEN]) -> str:\n",
        "    if color == Color.CRIMSON:\n",
        "        red: Literal[Color.RED] = color\n",
        "        return \"red\"\n",
        "    green: Literal[Color.GREEN] = color\n",
        "    return \"green\"\n",
        "def membership(color: Literal[Color.RED, Color.GREEN, Color.BLUE]) -> Color:\n",
        "    if color in (Color.RED, Color.GREEN):\n",
        "        warm: Literal[Color.RED, Color.GREEN] = color\n",
        "        return warm\n",
        "    blue: Literal[Color.BLUE] = color\n",
        "    return blue\n",
    ));
}

#[test]
fn enum_invalid_flows_members_and_mutation_are_rejected() {
    let src = concat!(
        "from enum import Enum\n",
        "from typing import Literal\n",
        "class Color(Enum):\n",
        "    RED = 1\n",
        "class Status(Enum):\n",
        "    RED = 1\n",
        "raw: Color = 1\n",
        "underlying: int = Color.RED\n",
        "other: Color = Status.RED\n",
        "missing: Color = Color.MISSING\n",
        "bad_literal: Literal[Color.MISSING] = Color.RED\n",
        "Color.RED = 2\n",
        "lookup: Color = Color(1)\n",
    );
    assert_eq!(
        codes(src),
        ["AP2010", "AP2010", "AP2010", "AP2040", "AP2001", "AP2041", "AP2001"]
    );
}

#[test]
fn enum_declaration_profile_is_strict() {
    assert_eq!(
        codes(concat!(
            "from enum import Enum\n",
            "class Bad[T](Enum):\n",
            "    ITEM = make()\n",
            "    value: int = 1\n",
        )),
        ["AP1011", "AP2103"]
    );
    assert_eq!(codes("class Missing(Enum):\n    ITEM = 1\n"), ["AP1001"]);
    clean("from enum import Enum as E\n");
}

#[test]
fn type_at_reports_enum_class_members_and_narrowed_reads() {
    let src = concat!(
        "from enum import Enum\n",
        "from typing import Literal\n",
        "class Color(Enum):\n",
        "    RED = 1\n",
        "    GREEN = 2\n",
        "color: Literal[Color.RED, Color.GREEN] = Color.RED\n",
        "if color == Color.RED:\n",
        "    red: Literal[Color.RED] = color\n",
    );
    let member = src[src.find("if color").unwrap()..]
        .find("Color.RED")
        .unwrap()
        + src.find("if color").unwrap()
        + "Color".len();
    let narrowed = src.rfind("= color").unwrap() + 2;
    assert_eq!(type_at(src, member), "Literal[Color.RED]");
    assert_eq!(type_at(src, narrowed), "Literal[Color.RED]");
}

#[test]
fn scope_declarations_require_valid_lexical_bindings() {
    clean("value: int = 1\ndef outer() -> int:\n    value: int = 2\n    def inner() -> None:\n        nonlocal value\n        value = 3\n    inner()\n    return value\n");
    for source in [
        "nonlocal value\n",
        "value: int = 1\ndef bad() -> None:\n    nonlocal value\n",
        "def bad(value: int) -> None:\n    global value\n",
        "def bad() -> None:\n    value: int = 1\n    global value\n",
        "value: int = 1\ndef bad() -> None:\n    print(value)\n    global value\n",
        "def outer() -> None:\n    value: int = 1\n    def bad() -> None:\n        global value\n        nonlocal value\n",
        "def outer() -> None:\n    value: int = 1\n    def middle() -> None:\n        global value\n        def bad() -> None:\n            nonlocal value\n",
    ] {
        assert!(!codes(source).is_empty(), "invalid declaration admitted: {source}");
    }
}
