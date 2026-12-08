## Static analyzer and type checker

The checker defines the executable language specification. Checked
interpreter convergence is underway under [M49](M49.md), while the legacy
interpreter remains a separate execution path. The complete analyser
and LSP libraries must build for iOS device and simulator targets. Desktop
process adapters alone are exempt. See [README.md](README.md) for the current
architecture boundary and the `just check-apple` build gate.

ApplePie is both a language profile and a static-analysis tool. It parses ordinary Python source without executing user code, determines whether that source obeys the ApplePie subset, and type-checks all code accepted by the subset validator.

ApplePie is intentionally stricter than conventional gradual Python type checkers. It does not treat an unknown type as `Any`, does not silently skip unannotated code, and does not accept runtime behavior that cannot be modeled statically.

A program is ApplePie-compliant only when it:

- Parses as valid Python syntax.
- Uses only ApplePie-approved language constructs and imports.
- Resolves all names, member accesses, calls, and imported interfaces statically.
- Contains no `Any`, implicit `Any`, unresolved import, unchecked cast, type-ignore directive, or generic type with omitted parameters.
- Satisfies all declared type, flow, field-initialization, and protocol-conformance rules.
- Does not depend on reflection, runtime code generation, dynamic import mechanisms, monkey patching, implementation inheritance, or dynamic attribute mutation.

ApplePie reports three distinct failure classes:

| Outcome | Meaning |
|---|---|
| Compliant | The program obeys the ApplePie subset and type-checks successfully. |
| Non-compliant | The program is valid Python but uses a feature outside the ApplePie subset. |
| Ill-typed | The program uses supported ApplePie constructs but violates a static type rule. |
| Unanalyzable | The program depends on unresolved, generated, dynamically loaded, or otherwise unchecked code. This is an error, never an implicit `Any`. |

### Acceptance and dependency assumptions

[ACCEPTANCE.md](ACCEPTANCE.md) defines the required acceptance obligations,
the `.pyi` trust boundary, and the checker/CLI/LSP acceptance metadata.
`CheckedWithAssumptions` explicitly identifies unverified interface contracts.
M40 remains in progress: broader aliasing, predicate, runtime-protocol, and
error-type audits are tracked in [M40.md](M40.md), so passing the current
checks does not yet establish every obligation of that contract.

### Analysis pipeline

ApplePie analyzes source in ordered stages:

1. Parse Python source into an abstract syntax tree without importing or executing the analyzed program.
2. Resolve approved imports and build module-level symbol tables.
3. Validate conformance to the ApplePie subset before assigning type semantics.
4. Collect class, protocol, field, function, and method declarations.
5. Type-check expressions, assignments, calls, returns, control flow, and protocol conformance (structural checks run after inference so they see final method signatures).
6. Perform flow-sensitive checks such as definite field initialization and unreachable or missing return paths.
7. Monomorphise observed generic uses and verify that every resulting variable binding and function instance has a concrete type. Unused generic definitions remain checked templates; unresolved or unbounded instances cannot yield a clean result.
8. Emit stable diagnostics with error codes, source locations, and remediation guidance.

### No dynamic typing

ApplePie is fully statically typed. The following are errors:

```python
from typing import Any

value: Any
items: list[Any]
values: list
handler: Callable[..., int]
```

Function parameters must always be annotated, and class fields (dataclass-style
record members) must always declare their type. A function's **return type** may
be omitted when every return path produces the same specific type — the checker
infers it from the body (no returns, or only bare returns, infer `None`).
Variables at module or function scope may drop the annotation **only** when the
checker can infer one unambiguous, fully resolved type. Anything the checker
cannot resolve is an error, never an implicit `Any`:

```python
def parse(text):        # error: parameter (and its type) not declared
    return text

class Counter:
    value = 0           # error: class fields must stay annotated (AP1005)

def pick(x: int):       # error: returns `int` or `str` depending on x
    if x > 0:           # a union is not a single inferable type (AP2022)
        return 1
    return "one"

result = None           # error: `None` infers a type, but any later use that
                        # needs `int | None` would need the annotation
```

The equivalent compliant code is explicit or inferred-safely:

```python
def parse(text: str) -> str:
    return text

class Counter:
    value: int = 0

def pick(x: int) -> int | str:   # union returns need an explicit annotation
    if x > 0:
        return 1
    return "one"

def add_one(x: int):             # inferred as `int`
    return x + 1

count = 5               # inferred as `int` (specific, unambiguous)
result: int | None = None
```

Inference is allowed only when it produces one unambiguous, fully resolved type:

```python
def total(values: list[int]) -> int:
    result = 0
    for value in values:
        result = result + value
    return result
```

### Annotation resolution

Every annotation must resolve to a concrete checked type — a primitive, the typing surface (`List`, `Dict`, `Tuple`, `Optional`, `Union`, `Callable`, `Final`, `ClassVar`, `Annotated`, `Literal`, `Never`/`NoReturn`, `Self`, `Protocol`, `TypedDict`, and its finite `Unpack` forms), or a declared class. Conformance of this surface to the official Python typing spec — including every construct deliberately excluded from the subset — is tracked in TYPING_SPEC.md. Aliases bind local spellings (`from typing import List as L`) and resolve identically; implicit aliases (`Vector = list[int]`, `Opt = int | None`) bind fully resolved types for any annotation position. PEP 695 aliases may be productively recursive and generic as described below. An annotation that resolves to nothing is an unresolved-name error (`AP2001`), never an implicit `Any`; the same holds for freshly bound lambdas and builtin values, whose parameter types cannot be recovered without an explicit `Callable[...]` annotation.

### Productive recursive aliases

PEP 695 alias references are finite symbolic applications identified by the
defining module and declaration, not eagerly expanded syntax. Self and mutual
references therefore retain identity across imports, static `__all__`
re-exports, interface pairs, and configured local dependencies:

```python
type Json = None | bool | int | str | list[Json] | dict[str, Json]
type Tree[T] = T | tuple[Tree[T], Tree[T]]
```

The resolved alias graph is partitioned into strongly connected components.
Every recursive return must cross a concrete class, list, dict, fixed tuple,
or callable constructor, or belong to a union with a reachable finite branch.
Direct self-cycles, unguarded mutual cycles, arity-changing recursion, and
unresolved recursive applications are `AP2001`. Assignability, protocols,
interface verification, substitution, value operations, display, and hover
unfold applications through guarded relation pairs, so a recursive type is
always displayed concisely (`Json`, `Tree[int]`) and cannot overflow analysis.
Quoted annotations of every form, including quoted forward references and
quoted compound type expressions, remain excluded. Runtime alias construction
is also excluded.

### Finite call expansion

Calls use one parameter-kind, name, default, and type-aware binder for
functions, methods, constructors, callable protocols, and imported callable
interfaces. `*value` admits fixed tuples and homogeneous lists or variable
tuples. For an unknown length, every reachable positional parameter must
accept the element type; arity and possible dynamic collisions are checked at
runtime. Required keyword-only parameters remain statically checked.
`**value` is admitted only for a statically known TypedDict. `NotRequired`
TypedDict keys become optional keyword bindings, and `**kwargs: Unpack[TD]`
exposes the same normalized keyword signature. Other iterables and ordinary
keyword mappings fail at the expansion site with `AP1013`.

### Slice expressions

Reads of `list[T]` slices return `list[T]`; reads of `str` slices return `str`.
Fixed tuples admit only literal-integer start, stop, and step bounds (or omitted
bounds). The checker applies Python's clipping and step rules to select the
exact positional result type. Homogeneous `tuple[T, ...]` slices also accept
dynamic `int` bounds and retain `tuple[T, ...]`.
Each present start, stop, or step must have type `int`. A zero step raises
`ValueError` when evaluated for a homogeneous sequence. Bounds may be omitted.
NamedTuple slices follow the fixed tuple rules and return ordinary tuples.
Dynamic bounds on fixed heterogeneous tuples, dictionary slices, and slices
of other values remain excluded.

Slice assignment is admitted only on `list[T]`. The replacement must have a
statically known iterable element type assignable to the invariant `T`, and
the write invalidates observations of aliased mutable contents. Stepped writes
are admitted; Python may raise `ValueError` at runtime if the replacement
length does not match the selected positions.

### List comprehensions

List comprehensions accept one or more ordered `for target in iterable` clauses
with optional `if` filters. Each iterable must have a statically known element
type from the existing checked iteration surface. The result expression must
have one concrete type `T`, producing `list[T]`. The first iterable is checked
in the enclosing scope; all targets, later iterables, filters, and the result
are checked in comprehension scope. Targets may shadow outer names but never
escape. A filter's proven facts apply to later clauses and the result, not to
code after the comprehension. An unpacking target may bind the exact
positions of a fixed tuple or NamedTuple element. Async comprehensions and
generator expressions remain excluded.

### Finite syntax additions

`pass` is accepted in checked suites as a no-op. It does not initialize a
field, bind a name, or make a return path terminal.

Unpacking targets (`a, b`, `(a, b)`, or `[a, b]`) retain positional types from
fixed tuples and NamedTuples, and element types from homogeneous lists and
variable tuples. Arity is checked at runtime, including nested failures and
partial target updates. One starred name may occur at each
sequence level; it binds the remaining positions as `list[T]` when they share
one concrete element type. An empty remainder has type `list[Never]`.
Every target follows ordinary reassignment and `Final` rules. Repeated names,
multiple starred names at one level, heterogeneous starred remainders, and
values without a checked sequence element type remain excluded.

The same target forms are accepted in `for` loops and list, set, and
dictionary comprehensions when each iterated element has a fixed tuple or
NamedTuple shape. Comprehension bindings stay local. `break` and `continue`
are accepted within loops and follow the corresponding flow edges.

`for ... else` and `while ... else` run the `else` suite after normal loop
completion, including zero iterations. A `break` exits directly past the
`else` suite. Definite-assignment analysis joins the normal and break exits;
the `else` suite cannot read a name assigned only by an optional iteration.

### Checked exception and context suites

`raise` accepts a value or class from the finite built-in family `Exception`,
`ValueError`, `TypeError`, `RuntimeError`, `KeyError`, `IndexError`,
`AssertionError`, and `ZeroDivisionError`. Constructors accept zero or one
checked `str` message argument. A `try` suite may have typed `except` handlers,
an optional `else`, and an optional `finally`; `finally` alone is also valid.
An `except` header may name one admitted class, a tuple of those classes, or
be bare as its last handler. An `as` binding has the selected exception type
inside its handler and is deleted afterward. A later read is admitted and
raises Python's `NameError` or `UnboundLocalError` when evaluated. Exception paths enter a
handler with only bindings known before the `try`, so a partial write inside
the `try` cannot be assumed in an `except` suite. Bare `raise` is admitted
inside a handler, and `raise ... from ...` accepts another checked exception
or `None` as its cause. Custom exception hierarchies and `except*` remain
outside this finite profile.

`with` accepts a declared class instance with an `__enter__(self) -> T`
method and an `__exit__` method with three `object` parameters after `self`
and a `bool` or `None` return. The optional `as` target binds `T` for the
body. A parenthesized flat tuple of names unpacks a fixed tuple or NamedTuple
enter result with the ordinary runtime arity, per-position type, duplicate-name,
and `Final` checks. Nested, starred, and list targets use the same fixed-shape
binding rules as assignment and loop targets.
`object` is a concrete top type for this signature: it accepts checked
values but supplies no unchecked members. Because `__exit__` may suppress a
body exception, assignments made only in the body are not definite after the
`with` suite. The checked grammar admits name and flat fixed-tuple targets and comma-separated
managers, while dynamic manager lookup and unchecked library managers remain
excluded. For multiple managers, a later `__enter__` may fail and an earlier
`__exit__` may suppress that failure, so only the first manager's `as` names are
definite after the suite.

### Finite f-strings

An `f` or `F` prefixed string may contain literal text, doubled braces, and
checked expression fields. Triple-quoted f-strings may span lines. Each field
must have type `str`; fields are checked in source order and evaluated once.
The result is `str`. The `!s`, `!r`, and `!a` conversions are admitted on these
checked string fields. Format specifications and nested fields remain outside
the checked grammar. The checker lowers admitted
fields to ordinary checked string concatenation, so no unchecked formatting
dispatch is introduced.

Ordinary single- and double-quoted triple strings also admit multiline bodies.
They have type `str` and use the same finite escape processing as ordinary
strings. A leading standalone triple string is an ordinary checked expression
statement, so docstrings require no special typing rule.

### Checked assertions

`assert condition` and `assert condition, message` accept a `bool` condition
and an optional `str` message. The message is evaluated only when the
condition is false. Assertions do not establish static narrowing, because
optimized Python execution may remove them entirely.

### Assignment expressions

A Python-valid `name := value` expression evaluates `value` once, checks it
with ordinary assignment and `Final` rules, binds `name` in the containing
scope, and has the value's type. Definite-assignment analysis follows evaluation
order. A binding in the right side of `and` or `or`, or in one arm of a
conditional expression, is available only on paths that execute that side.
Conditions can therefore use the new binding in a proven branch while a
possibly skipped binding remains an `AP2002` read after the condition.

Assignment expressions in comprehensions, lambdas, parameter defaults, and
class bodies remain excluded because their Python binding scopes differ from
the current checked scope model. `__all__` retains its direct constant
assignment requirement.

### Finite comparisons, imports, and assignments

`is None` and `is not None` check the `None` singleton and narrow the other
operand on the proven branch. `is True`, `is False`, and their negations use
boolean singleton facts. Other identity comparisons remain excluded.
Chained comparisons check each adjacent pair left to right, evaluate every
middle operand once, and skip later operands when an earlier comparison is
false. A binding made only in a skipped operand is not definite afterward.

Parenthesized `from ... import (...)` lists accept one or multiple lines and
an optional trailing comma. The names resolve through the ordinary static
import boundary; this form does not admit general line continuation.

Direct `import` statements accept comma-separated modules, with an optional
alias for each. Every module is resolved independently through the same
controlled import boundary. An explicitly imported `typing` module permits
qualified annotations such as `typing.List[int]` and `typing.Never`; its alias
may be used the same way. A checked project module may qualify exported
classes and aliases in annotations, for example `import model as m` followed
by `m.Point`. Explicit package imports may also qualify a nested name such as
`pkg.sub.Point`. Qualification retains the ordinary `Any` exclusion and rejects
missing or extra generic arguments; it does not load modules dynamically.

An integer remainder expression `a % b` checks both operands as `int` and has
type `int`. Runtime execution uses Python's divisor-sign remainder rule and
raises `ZeroDivisionError` for a zero divisor. Other `%` operand combinations
remain outside the checked arithmetic profile.

A conditional expression may be called directly when both branches have the
same finite checked callable signature. The chosen branch is evaluated once,
then the ordinary argument binder checks the call. Different branch signatures
remain excluded because their union does not supply one sound call signature.
Call results and container subscripts may also be called when their checked
type supplies one callable signature. String iteration binds each Unicode
code point as `str`, using the ordinary loop-target and flow rules.

Chained name assignment evaluates the right-hand expression once and checks
each name from right to left against its own declaration. Augmented assignment
accepts name targets and the checked `+`, `-`, `*`, `/`, `|`, `&`, and `^`
operators. Its receiver must already be assigned, the result must fit its
declared type, and `Final` names cannot be updated. List `+=` extends the
existing list with checked iterable elements; set update operators mutate the
existing set. These writes invalidate facts about aliased mutable contents.
Augmented assignment also accepts a writable declared instance field or a
mutable list, dictionary, or TypedDict item. It reads the target once, checks
the operator result against the target type, rejects immutable fields, and
invalidates observations of the mutated place and its aliases. Slice targets
remain excluded.

`set[T]` and `typing.Set[T]` hold one statically hashable element type.
Set literals, comprehensions, construction from a checked iterable, membership,
iteration, size, checked mutation methods, and union/intersection/difference
operators preserve that type. Mutable set values use invariant assignment.

Dictionary comprehensions use the same ordered local `for` clauses and `if`
filters as list comprehensions. Keys must be statically hashable scalar values
(`int`, `float`, `bool`, or `str`), and values must have one concrete type.
The result is `dict[K, V]`; comprehension targets do not escape their scope.

### None narrowing

`== None` / `!= None` conditions refine a union-typed variable inside the matching branch, and the refinement survives past the statement:

```python
def fill(v: int | None) -> int:
    if v == None:
        v = 0          # rebinding inside the branch updates the view
    return v           # v is `int` here on every path

def unwrap(v: int | None) -> int:
    if v == None:
        return 0       # an always-exiting branch contributes nothing
    return v           # so `v` is `int` below the statement
```

Member and method access through a narrowed variable resolves against the refined type (`pass/narrowed_member_access.py`). M33 attaches the same facts to structural places: declared fields (including `self` fields), fixed tuple positions, and literal TypedDict keys (`pass/advanced_place_narrowing.py`). Later `elif` arms inherit the false side of earlier conditions (`pass/elif_none_narrowing.py`), and an `or`-guarded early return refines every tested place on its fall-through path (`pass/or_condition_narrowing.py`); `while` conditions narrow the loop body (`pass/while_none_narrowing.py`) and conditional expressions narrow their operands (`pass/ifexp_none_narrowing.py`). Compound conditions work too: an `and` chain composes facts, a `not` flips the test's sides, and assignments inside a narrowed branch update the view. Facts still do not correlate distinct places across nesting levels (`fail/nested_guard_correlation.py`), and computed indexes are not places. Reads outside any refinement stay conservative.

### Literal equality and membership narrowing

Comparisons against constants refine the same views: the equality side pins the exact literal (`pass/literal_equality_narrowing.py`, `fail/membership_narrowed_call.py` shows the pinned view in action) and each failed test drops its literal from a union, so a fall-through path knows what remains (`pass/literal_types.py`). Membership against constant collections behaves like chained equality (`mode in ("fast", "slow")`, `pass/membership_narrowing.py`). Operations on narrowed literals act as their base values — literals are subtypes of their bases. The full narrowing surface is specified in TYPING_SPEC.md.

### Place facts, discriminants, and invalidation

A field or literal TypedDict key whose union alternatives carry distinct
literal or enum singleton types is a discriminant. Equality or finite
membership tests narrow both that projection and the owning union, so variant
members are available only in the matching branch. An `if`/`elif` chain over
all canonical members of a finite enum is exhaustive; duplicate-value aliases
refer to the same case.

Facts are invalidated by writes to their place or an ancestor, by imprecise
container writes, and conservatively by calls or writes that may affect an
aliased heap object. Independent local binding facts may survive. Loop back edges
and branch joins retain only facts valid on every live incoming edge. The
checker records public narrowing snapshots at expression spans, and LSP hover
uses the same expression type map, so it shows a branch-local type before
invalidation and the widened type afterward. See
`pass/advanced_place_narrowing.py`, `fail/narrowing_invalidation.py`, and the
focused checker, project, CLI, and LSP tests.

### Generic type parameters

User-defined generics use PEP 695 declaration syntax on classes and
functions. Inside the declaring body the parameter names are types;
outside it, every mention is instantiated and must match the declared
arity exactly (`AP1009` otherwise). Members read through an instantiated
receiver substitute the receiver's arguments for the parameters:

```python
class Box[T]:
    value: T

    def __init__(self, value: T) -> None:
        self.value = value

    def get(self) -> T:
        return self.value

b: Box[int] = Box(1)
n: int = b.get()     # `get` returns `int` through this receiver
b.value = "x"        # error: the field is `int` here
```

A generic function's type parameter is solved from the call arguments
(direct positions plus list/dict slots); a parameter left unsolved or
bound to conflicting types is `AP2032`, never an implicit `Any`. When an
assignment's expected type is a generic instance — an annotated
declaration, a re-assignment of an instance-typed name, or a write to a
generic-instance field — the expected arguments pin the construction
first, so `m: Box[int | None] = Box(None)` checks cleanly while
`b: Box[int] = Box("x")` fails at the call (`AP2031`). Type
arguments compare invariantly, matching the built-in containers.
Type parameters scope to their declaring class or function — using one
elsewhere is an unresolved-name error (`AP2001`). Bounds, constraints,
defaults, and inferred variance are checked. Explicit variance declarations,
variadic parameters, `ParamSpec`, and methods declaring their own type
parameters remain excluded.

### Generic protocols

Protocols may declare type parameters (`class Container[T](Protocol):`),
and concrete classes derive from *instantiated* protocol bases
(`class IntBox(Container[int]):`). Base arguments resolve with the
implementor's own type parameters in scope, so a generic implementor can
share them (`class Pair[U](Container[U]):`). Conformance checks the
protocol's members substituted with the declared arguments — a missing
member is `AP2101`, an incompatible member shows what the instantiated
protocol requires (`AP2102`). At use sites, structural assignability
substitutes both sides with their own arguments, so instances flow into
protocol-typed slots only when the arguments line up:

```python
class Container[T](Protocol):
    item: T

    def get(self) -> T:
        return self.item

class IntBox(Container[int]):
    item: int

    def get(self) -> int:
        return self.item

b: Container[int] = IntBox(1)
n: int = b.get()     # get returns int through this receiver
x: Container[str] = IntBox(1)   # error: str never accepts int
```

Instantiated bases follow the annotation rules: a bare or wrong-arity base
is `AP1009`, parameterizing a non-generic class is `AP1011`, and a base
argument that does not resolve in the implementor's scope is `AP2001`.

### Protocol inheritance

A protocol extends other protocols by listing them alongside the explicit
`Protocol` marker; spelling decides, so a subclass without the marker stays
a concrete implementation. Classes may declare several bases, and a
concrete class must satisfy every protocol it derives from. Inherited
members flatten into the derived protocol's table at collection (re-expressed
through the derived protocol's own parameters), and every consumer —
conformance, structural assignability at slots, receiver member access —
sees the flattened set. A redeclaration in a derived protocol must be
type-equal; requirements are inherited, never implementations.

```python
class Readable(Protocol):
    def read(self) -> int:
        return 0

class Seekable(Readable, Protocol):
    def seek(self, pos: int) -> None:
        return None

f: Seekable = File()   # File declares read and seek itself
n: int = f.read()
```

A generic implementor may satisfy a concrete requirement *through* its type
parameter (`item: T` against a required `int`): the declaration is accepted
when the requirement unifies with the parameter (first-binding-wins; a
conflicting second requirement is rejected at the class), but nothing is
pinned globally — an instantiation whose arguments break the promise fails
wherever it flows into a protocol-typed slot. Invalid inheritance graphs —
cycles among protocols, self-bases, duplicated bases — are `AP2104`.

### Mutation analysis

ApplePie uses only valid Python syntax and does not require custom decorators,
pseudo-keywords, or runtime marker objects to declare mutation. Mutation is
inferred statically from the method body. The one allowlisted synthesized-class
form, a directly imported bare `@dataclass`, declares ordinary mutable fields
unless a field uses `Final`.

```python
class Counter:
    value: int

    def __init__(self, initial: int) -> None:
        self.value = initial

    def increment(self) -> int:
        self.value = self.value + 1
        return self.value
```

ApplePie infers that `increment` mutates `self` because it assigns to a declared instance field. It verifies that `value` exists, has the declared type `int`, and is initialized on every successful constructor path.

Direct `list[T].append(value)` accepts exactly one positional value assignable
to `T` and returns `None`. The call invalidates heap-derived narrowing facts
that could be affected through aliases. Direct `list[T].extend(values)` also
returns `None`: `values` must be a statically typed list or tuple, and each
element must be assignable to `T`. Its mutation uses the same alias-aware
invalidation. Other list methods remain outside this finite method rule.

The analyzer rejects dynamic or undeclared state changes:

```python
class Counter:
    value: int

    def __init__(self, initial: int) -> None:
        self.value = initial

    def set_named(self, name: str, value: int) -> None:
        setattr(self, name, value)  # error: dynamic attribute mutation is prohibited
```

ApplePie may use `typing.Final` as an optional, standard-Python typing construct for fields — and for module or local variables — that must not be reassigned after initialization. Reassignment is rejected wherever it applies (`AP2041`):

```python
from typing import Final

class Configuration:
    port: Final[int]

    def __init__(self, port: int) -> None:
        self.port = port
```

### Dataclass records

The checker admits a narrow standard-library dataclass profile without
executing the decorator:

```python
from dataclasses import dataclass
from typing import ClassVar, Final

@dataclass
class Employee:
    name: str
    employee_id: Final[int]
    active: bool = True
    species: ClassVar[str] = "human"

employee = Employee("Ada", 7)
employee.name = "Augusta"       # allowed: ordinary mutable field
employee.employee_id = 8        # AP2041: Final field
```

The synthesized constructor uses the ordinary call binder. A dataclass may
inherit from one checked dataclass base, including an imported base. Inherited
fields come before new fields, and an overridden field retains its position.
`ClassVar` members are excluded, and an explicit `__init__` suppresses
synthesis. The checked interpreter supports literal boolean
`init`, `repr`, `eq`, `frozen`, `kw_only`, `order`, `unsafe_hash`, `match_args`,
and `slots` options. `field(default=...)`, `default_factory`, `init=False`,
field keyword-only overrides, `KW_ONLY`, and `InitVar` are supported. Defaults
are evaluated at class creation; factories run for each omitted argument and
for fields excluded from initialization. Factory exceptions use ordinary
exception unwinding. `__post_init__` receives the initialization-only values
after stored fields have been initialized.

Generated representations exclude `InitVar` and `ClassVar`; equality and
ordering compare stored fields in declaration order. Disabling generation
leaves any inherited method available. Frozen
initialization bypasses the write restriction; subsequent generated
`__setattr__` calls raise `FrozenInstanceError`. Direct frozen field writes
remain checker errors. Generated hashes use the tuple of stored field values,
including recursive hashability checks. String hashes are implementation
specific. `__match_args__` includes positional initialization fields;
`__slots__` includes stored fields that do not already have an inherited slot.
A slotted subclass retains an instance dictionary if a base provides one.
`repr(value)` exposes the interpreter's existing value formatting and
`hasattr(value, name)` observes available runtime attributes without introducing
flow narrowing or dynamic attribute reads. Ordinary dictionary/set keys still
have the existing finite scalar/tuple runtime surface.

Arbitrary decorators, metaclasses, dynamic reflection, and
`dataclass_transform` remain outside checked execution.

### Enum singletons

The checker also models a strict standard-library enum profile without
executing `EnumType`:

```python
from enum import Enum
from typing import Literal

class Color(Enum):
    RED = 1
    CRIMSON = 1
    GREEN = 2

red: Color = Color.RED
alias: Literal[Color.RED] = Color.CRIMSON
```

Members are immutable nominal singleton values. Equal constants create aliases
of the first member, and equality or membership tests narrow explicit unions of
enum literals. Raw constants cannot flow into the enum type, and members do not
flow to their underlying value type. M25 excludes functional construction,
lookup calls, mixins, custom methods, reflection, iteration, and metaclass
execution.

### Static import boundary

Every import must resolve to one of the following:

- An ApplePie-checked module.
- A compiler-provided and versioned prelude.
- A trusted interface declaration with a complete ApplePie type signature.

ApplePie does not permit star imports, unchecked third-party modules, import hooks, runtime import selection, or a generic “ignore missing imports” escape hatch.

An imported module is an immutable typed value whose members come only from
its authoritative export table. It may satisfy an ordinary structural
protocol: exported functions are callable fields, exported classes are
`type[C]` values, constants are typed fields, and exported modules compose
recursively. Protocol methods use their normal bound-`self` view while a
module function never receives an implicit `self`. The relation is cycle-safe,
preserves each declaration's qualified identity, and works through controlled
interfaces, re-exports, and direct local dependencies.

```python
from app.geometry import Point  # allowed when ApplePie-checkable
from typing import Protocol     # allowed standard typing surface
from dataclasses import dataclass  # allowed exact synthesized-record marker
from enum import Enum           # allowed exact enum declaration marker

from unknown_library import api  # error unless a trusted interface is supplied
```

Multiple locally controlled ApplePie roots are composed explicitly with a
strict `applepie.toml`; the checker never searches the ambient Python
installation:

```toml
[project]
name = "orchard"
source-root = "src"

[dependencies]
geometry = { path = "../geometry" }
```

The project name is its canonical import root. Dependency paths are relative
and local, dependency keys must match the dependency manifest's project name,
and only direct dependencies are visible to a source project. Manifests are
discovered by walking upward from a requested file or directory, or selected
explicitly with `applepie check --manifest PATH FILE|DIR`. There are no
registries, versions, lockfiles, downloads, virtual-environment lookups,
`site-packages`, or typeshed fallback.

### Diagnostics

ApplePie diagnostics use stable codes:

| Code range | Category |
|---|---|
| `AP1xxx` | Subset violations, such as prohibited dynamic behavior or concrete inheritance |
| `AP2xxx` | Type errors, including assignments, calls, returns, and member access |
| `AP21xx` | Protocol definition and conformance errors |
| `AP22xx` | Field-layout, initialization, and mutation-safety errors |
| `AP3xxx` | Import and module-boundary errors |

For example:

```text
src/ui.py:12:9: AP1001 concrete class inheritance is forbidden:
'Button' may inherit only from Protocol-derived bases; 'Widget' is concrete.
```

### Command-line contract

The initial command-line interface is:

```bash
applepie check src/
applepie check --manifest ./applepie.toml src/orchard/main.py
```

A successful run means that the checked source is both valid ApplePie and type-correct. A nonzero exit status indicates either a subset violation, a type error, an unresolved dependency, or a tool failure.

### Lexical scope declarations

Nested functions capture mutable lexical cells, including through an
intermediate function. Escaping closures from separate calls retain separate
cells. A `global` declaration selects the module binding, bypassing enclosing
locals; `nonlocal` selects an existing binding in an enclosing function.
Declarations must precede reads and assignments, cannot name a parameter, and
cannot declare the same name both global and nonlocal. An intermediate global
declaration stops nonlocal lookup. Invalid declarations are rejected before
execution. Captured cells and their values remain GC roots while reachable.
