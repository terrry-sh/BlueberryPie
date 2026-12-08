# ApplePie and the Python typing specification

ApplePie measures its static checker against the [Python typing specification](https://typing.python.org/en/latest/spec/) and the [`python/typing` conformance methodology](https://github.com/python/typing/blob/main/conformance/README.md). The machine-readable source of truth is [`conformance/typing-spec.toml`](conformance/typing-spec.toml).

The upstream inventory is pinned to [`python/typing` commit `44f42629`](https://github.com/python/typing/commit/44f42629df028aebb783917a393172e4234ad2e7). The pin contains 144 non-helper conformance test files. ApplePie does not follow `main` and does not vendor the suite.

Python 3.15 is the sole supported syntax profile. Its features are admitted individually; a construct is not supported merely because CPython parses it.

## Policy

ApplePie is deliberately fully static rather than gradual. A typing construct must either have specification-compatible behavior in the supported ApplePie subset or be rejected as part of the ApplePie language restriction. Rejection must be deterministic and should use a stable `APxxxx` diagnostic. Unsupported syntax never silently becomes `Any`.

The profile excludes `Any`, implicit `Any`, ignores, casts, reflection, runtime class synthesis, unchecked decorators, and runtime-generated typing forms. These are product decisions, not claims that the Python typing specification excludes them.

Quoted annotations are explicitly excluded, including quoted forward
references and quoted compound type expressions. Their text is never evaluated
as a type expression; admitted annotations use source-level type syntax and
resolve statically. Functional `TypedDict` definitions are likewise excluded;
the class-syntax form is the only declaration form in this profile. The
`@final` and `@override` decorators are explicitly excluded: neither adds
class or method guarantees in this profile. These three syntax exclusions
remain in force alongside checked fixed-shape `with ... as` targets.

Two independent status vocabularies are used:

| Scope | Status | Meaning |
|---|---|---|
| ApplePie chapter profile | `Supported` | The section is implemented for all syntax admitted by the ApplePie restriction. |
| ApplePie chapter profile | `Partial` | A named, useful subset is implemented and the remaining constructs are explicitly rejected or scheduled. |
| ApplePie chapter profile | `Excluded` | The entire section is outside the current ApplePie restriction and has diagnostic evidence. |
| Official conformance file | `Pass` | Every mandatory `# E`, `# E?`, and tagged-error case in that pinned file is satisfied. |
| Official conformance file | `Partial` | ApplePie satisfies adapted cases but has at least one known mandatory divergence or deliberate exclusion. |
| Official conformance file | `Unsupported` | The file's subject is not implemented in the current ApplePie profile. |

`Pass` is intentionally conservative. A locally successful example is not
sufficient: every mandatory range in the pinned file must name runnable,
exact-diagnostic adapted evidence.

## Current chapter matrix

This summary is derived from the 26 `[[sections]]` entries in the manifest. The manifest carries the evidence paths, stable diagnostic, and detailed note for each row.

<!-- BEGIN GENERATED: CHAPTER SUMMARY -->
| Specification chapter | ApplePie profile | Catalogue rules | Current boundary |
|---|---|---|---|
| Type system | Partial | `AP-RULE-TYPE-ASSIGN-001`<br>`AP-RULE-RETURN-001`<br>`AP-RULE-SUBSCRIPT-001`<br>`AP-RULE-ITERATION-001`<br>`AP-RULE-MEMBERSHIP-001` | Core static type relations are implemented, but the full specification is broader than ApplePie’s restricted language. |
| Specification meta | Partial | — | The normative vocabulary is used by the ledger; not every upstream typing feature is in the ApplePie profile. |
| Concepts | Partial | `AP-RULE-CONTAINER-MUTABLE-001`<br>`AP-RULE-GENERIC-INVAR-001`<br>`AP-RULE-TUPLE-VARIADIC-001`<br>`AP-RULE-CALL-VARIANCE-001`<br>`AP-RULE-UNION-MEMBER-001` | Assignability and unions are implemented in the restricted profile; mutable containers and user generics are invariant while tuples and callables use their specification variance. |
| Annotations | Partial | `AP-RULE-ANNOT-RESOLVE-001`<br>`AP-RULE-ANNOT-PARAM-001`<br>`AP-RULE-FIELD-ANNOT-001`<br>`AP-RULE-ANNOT-DEFERRED-001` | Direct annotations and method annotations are supported; deferred strings and several expression forms are excluded. |
| Type forms | Partial | `AP-RULE-TYPE-FORM-COMPLETE-001`<br>`AP-RULE-ANNOTATED-001`<br>`AP-RULE-CLASS-TYPE-001`<br>`AP-RULE-UNION-SPELLING-001` | ApplePie accepts an allowlisted set of statically decidable type forms and rejects reflective TypeForm facilities. |
| Special types | Partial | `AP-RULE-TYPE-ANY-001`<br>`AP-RULE-NEVER-001`<br>`AP-RULE-SELF-001`<br>`AP-RULE-CLASS-TYPE-001`<br>`AP-RULE-NUMERIC-PROMOTION-001` | None, Never, NoReturn, type[C], class objects, and numeric promotion are supported; Any and sentinels are excluded. |
| Generics | Partial | `AP-RULE-GENERIC-BOUND-001`<br>`AP-RULE-GENERIC-INVAR-001`<br>`AP-RULE-CALL-GENERIC-001` | PEP 695 generics support bounds, constraints, defaults, and inferred variance; ParamSpec, TypeVarTuple, and higher-kinded parameters remain excluded. |
| Qualifiers | Partial | `AP-RULE-ANNOTATED-001`<br>`AP-RULE-CLASSVAR-001`<br>`AP-RULE-FINAL-001` | Annotated, ClassVar, and variable/field Final forms are supported; decorator-based finality is excluded. |
| Class compatibility | Partial | `AP-RULE-CLASSVAR-001`<br>`AP-RULE-CLASS-OBJECT-001` | ClassVar rules are supported in the restricted class model; override decorators are excluded. |
| Aliases | Partial | `AP-RULE-ALIAS-DIRECT-001`<br>`AP-RULE-ALIAS-REC-001` | Simple assignment aliases and productive PEP 695 generic recursive aliases are supported with qualified finite identity; TypeAliasType, NewType, quoted forward references, and variadic aliases remain excluded. |
| Literal types | Partial | `AP-RULE-LITERAL-001`<br>`AP-RULE-ENUM-001` | Literal values, enum-member singletons, and equality/membership narrowing are supported; LiteralString is excluded. |
| Protocols | Partial | `AP-RULE-PROTOCOL-STRUCT-001`<br>`AP-RULE-GENERIC-PROTOCOL-001`<br>`AP-RULE-PROTOCOL-INHERIT-001`<br>`AP-RULE-SELF-001` | Structural, generic, callable, inherited, class-object, Self-aware, runtime-checkable, and immutable controlled-module protocols are supported; the general Python module ecosystem remains excluded. |
| Callables | Partial | `AP-RULE-CALL-BIND-001`<br>`AP-RULE-CALL-EXPAND-001`<br>`AP-RULE-CALL-VARIADIC-001`<br>`AP-RULE-CALL-VARIANCE-001`<br>`AP-RULE-CALL-GRADUAL-001`<br>`AP-RULE-CALL-GENERIC-001` | Named parameter kinds, defaults, variadics, finite tuple/TypedDict expansion, binding, subtyping, constructors, and callable protocols are supported; gradual and ParamSpec forms remain excluded. |
| Constructors | Partial | `AP-RULE-CONSTRUCTOR-001` | __init__ calls reuse the central argument binder; metaclass, __new__, type[], and dynamic construction semantics are excluded. |
| Overloads | Excluded | `AP-RULE-SYNTAX-DECORATOR-001` | Overload sets are outside the first static profile and decorators are rejected. |
| Exceptions | Partial | `AP-RULE-SYNTAX-EXCEPTION-001`<br>`AP-RULE-SYNTAX-CONTEXT-001` | Finite raise, try/except/else/finally, and checked context-manager suites are supported; custom exception hierarchies and open-ended context-manager dispatch remain excluded. |
| Dataclasses | Partial | `AP-RULE-DATACLASS-001` | Direct @dataclass supports inherited fields, field(), InitVar, KW_ONLY, frozen and ordering rules, generated constructors/comparisons/hash/reflection, Final and ClassVar, generics, protocols, and project interfaces; descriptors and dataclass_transform remain excluded. |
| Typed dictionaries | Partial | `AP-RULE-TDICT-SHAPE-001`<br>`AP-RULE-TDICT-UNION-001`<br>`AP-RULE-CALL-EXPAND-001` | Finite class-syntax TypedDict shapes support inheritance, total=True/False, Required and NotRequired through Annotated, literals, keyword construction, invariant structural flow, literal-key reads/writes, finite mapping methods, and Unpack keyword signatures; read-only keys, functional syntax, and open-ended extra items remain excluded. |
| Tuples | Partial | `AP-RULE-TUPLE-PRODUCT-001`<br>`AP-RULE-TUPLE-VARIADIC-001` | Fixed and homogeneous variadic tuples support exact constant-bound fixed slices, dynamic homogeneous slices, and fixed-length assignment unpacking; variadic type-unpacking forms remain excluded. |
| Named tuples | Partial | `AP-RULE-NAMEDTUPLE-001` | Class-syntax NamedTuple declarations synthesize ordered constructors, typed attributes and positional items, immutable nominal records, covariant tuple views, and fixed-length assignment unpacking; functional and generic forms, subclassing, methods, reflection, slices, and variadic unpacking remain excluded. |
| Enums | Partial | `AP-RULE-ENUM-001` | Direct class-syntax enum.Enum declarations support constant members, duplicate-value aliases, nominal singleton types, Literal forms, equality and membership narrowing, hover, and project interfaces; functional construction, mixins, reflection, methods, iteration, lookup, and metaclass behavior remain excluded. |
| Narrowing | Partial | `AP-RULE-NARROW-001`<br>`AP-RULE-FLOW-001`<br>`AP-RULE-NARROW-NONE-001`<br>`AP-RULE-LITERAL-001`<br>`AP-RULE-TDICT-UNION-001` | Structural place facts, literal and enum discriminants, finite enum exhaustiveness, truthiness, equality, membership, isinstance, TypeGuard, TypeIs, sound invalidation, and boolean-flow joins are supported in the strict runtime-type subset. |
| Directives | Excluded | `AP-RULE-DIRECTIVE-CAST-001`<br>`AP-RULE-DIRECTIVE-INSPECT-001`<br>`AP-RULE-DIRECTIVE-TYPE-CHECKING-001`<br>`AP-RULE-DIRECTIVE-IGNORE-001` | Casts, ignores, reveal/assert helpers, TYPE_CHECKING branches, and unchecked directives are outside the fully static profile. |
| Distributing type information | Partial | `AP-RULE-IMPORT-STATIC-001`<br>`AP-RULE-INTERFACE-CONTRACT-001` | Qualified immutable module objects, initializer-backed packages, relative imports, static __all__ re-exports, strict applepie.toml manifests, direct local path dependencies, declaration-only ApplePie .pyi files, and verified sibling implementation contracts are supported; namespace packages, registries, third-party stub search paths, packaging metadata, site-packages, and general typeshed syntax remain excluded. |
| Historical and deprecated features | Partial | `AP-RULE-UNION-SPELLING-001` | Modern union and optional spellings are supported; type comments and legacy positional-only conventions are excluded. |
| Glossary | Partial | — | Terms apply where their referenced feature is in the ApplePie profile; feature decisions live in the chapter entries. |
<!-- END GENERATED: CHAPTER SUMMARY -->

Manifest totals: 22 `Partial` and 4 `Excluded` chapter decisions.

## Official conformance inventory

The manifest has exactly one `[[tests]]` entry for each non-helper `.py` file at the pin:

<!-- BEGIN GENERATED: CONFORMANCE SUMMARY -->
| Official result | Files | Interpretation |
|---|---:|---|
| `Pass` | 29 | Complete mandatory-case coverage at the pin. |
| `Partial` | 53 | Adapted behavior exists, but a mandatory case or deliberate exclusion remains. |
| `Unsupported` | 62 | The file primarily exercises an excluded feature. |
| Total | 144 | Must exactly match the pinned checkout. |
<!-- END GENERATED: CONFORMANCE SUMMARY -->

Every `Partial` and `Unsupported` row includes notes and local fixture evidence. The offline manifest test rejects duplicate entries, missing chapters, invalid status values, missing evidence paths, count drift, and the string `Unaudited`. The explicit conformance workflow additionally compares the ledger's filenames with the pinned upstream checkout and checks its Git revision.

## Complete call signatures

ApplePie now uses one structured callable signature for functions, methods, constructors, lambdas, callable values, and protocol `__call__` members. Public checker APIs expose `ParamKind`, `CallArg`, `CallableParam`, and structured `Type::Callable` signatures.

Supported declaration parameter kinds are:

| Kind | Example | Binding rule |
|---|---|---|
| Positional-only | `x: T, /` | Positional arguments only; the name is ignored for assignability. |
| Positional-or-keyword | `x: T` | A positional argument or one keyword with the same name. |
| Variadic positional | `*xs: T` | Zero or more unmatched positional arguments. |
| Keyword-only | `*, x: T` | One keyword with the declared name. |
| Variadic keyword | `**items: T` | Zero or more unmatched keywords. |

The parser and validator enforce Python parameter ordering, unique names, required/default ordering, bare `*`, `/`, and typed variadics. ApplePie's no-implicit-`Any` rule requires annotations on `*args` and `**kwargs`. Their body types are respectively `tuple[T, ...]` and `dict[str, T]`.

Non-ellipsis defaults are checked in the defining scope against the declared parameter type. `= ...` is accepted only as a protocol declaration's default marker. An omitted default does not contribute a constraint when generic arguments are solved.

The central argument binder is shared by ordinary calls, method calls, and `__init__` constructor calls. It diagnoses missing arguments, duplicate bindings, unexpected keywords, positional-only parameters passed by keyword, and keyword-only parameters passed positionally. Ordinary named keyword arguments are supported.

Callable assignability follows the specification rules for the admitted signature forms:

- Parameter types are contravariant and return types are covariant.
- A source signature must accept every call admitted by the target signature.
- Positional-only names are ignored; keyword-capable names are preserved.
- Keyword-only order is irrelevant.
- Variadic parameters cover unmatched target parameters only when their item type accepts the target argument type.
- A source signature cannot add a required argument that a target caller may omit.
- Numeric promotion is directional: `int` is assignable to `float`, not the reverse.

A function or lambda can satisfy a protocol consisting solely of a compatible `__call__`. A protocol-typed callable value can be invoked. A plain function does not satisfy a protocol that also requires other members.

Anonymous positional-only signatures retain the compact display `Callable[[T, ...], R]`. A signature whose names, parameter kinds, defaults, or variadics affect compatibility displays as `def (...) -> R`.

### Explicit callable exclusions

| Construct | Decision | Diagnostic |
|---|---|---|
| `Callable[..., R]` | Excluded as unchecked gradual typing. | `AP1009` |
| `ParamSpec` and `Concatenate` | Excluded from the typing allowlist/profile. | `AP3003` / declaration diagnostic |
| Overloads | Excluded. | decorator/syntax diagnostic |
| Decorators | Function decorators and class decorators other than the finite `@dataclass` and Protocol `@runtime_checkable` forms are excluded, including `@final` and `@override`. | `AP0001` |
| Unknown-shape `*value` and `**value` | Arbitrary iterables and mappings fail closed; fixed tuples and TypedDicts expand exactly. | `AP1013` |

The adapted evidence for `callables_annotation.py`, `callables_protocol.py`, and `callables_subtyping.py` covers supported annotation forms, callback protocols, subtyping sections 1–6, default arguments, fixed tuple expansion, TypedDict keyword expansion, and `Unpack[TypedDict]`. ParamSpec, overload, gradual-callable, and broader dynamic cases keep those official files at `Partial` as recorded in the ledger.

## Productive recursive alias profile

M32 represents every PEP 695 alias application as its defining module's
qualified declaration identity plus a finite type-argument vector. Alias
bodies may refer to themselves or to mutually recursive aliases without
quoted annotations. Bodies are unfolded only when a value operation or type
relation needs their outer shape, so hover remains concise (`Json`,
`Tree[int]`) and imports or re-exports never manufacture a new identity.

The resolved alias graph is partitioned into strongly connected components
and checked for productivity. A recursive return is accepted when it crosses
a concrete class, list, dict, fixed tuple, or callable boundary, or when a
union supplies a finite nonrecursive alternative. Naked self-cycles,
unguarded mutual cycles, changing generic applications, wrong arity, and
unresolved applications are `AP2001`; none degrade to `Any` or an opaque
accepted type.

Assignability, callable comparison, protocol conformance, interface contract
verification, substitution, display, and value-shape inspection use guarded
finite alias applications. This includes recursive aliases from local
dependency `.pyi` files and package re-exports. Runtime `TypeAliasType`,
`NewType`, quoted forward references, ParamSpec, TypeVarTuple, arbitrary
variadic aliases, and runtime alias introspection remain excluded. The pinned
`aliases_recursive.py` row is therefore `Partial`, not `Pass`.

## Finite TypedDict profile

ApplePie admits finite class-syntax `TypedDict` declarations with single or
multiple TypedDict inheritance and literal `total=True` or `total=False`.
`Required[T]` and `NotRequired[T]` override the declaration default, including
through transparent `Annotated` wrappers. Instances preserve their record
identity instead of degrading to `dict[str, object]`. Inherited keys are merged
and cannot be redeclared.

TypedDict value flow is structural: a source may carry additional declared
keys when it flows through a narrower target shape, but every target key must
exist and mutable value types are invariant. A direct dictionary literal is
closed against its expected shape, so extra literal keys are rejected even
though a wider named TypedDict value may flow to a narrower shape. TypedDicts
do not flow to ordinary mutable `dict` types and cannot be used as runtime
`isinstance` targets.

The checker validates dictionary literals and keyword construction, gives
string-literal key reads their declared result type, and checks writes against
the corresponding mutable slot. Finite `get`, `keys`, `values`, `pop`, and
`setdefault` method calls retain declared key/value types; destructive
operations on required keys are rejected.

M31 expands a TypedDict value at a call site into its finite keyword set and
normalizes `**kwargs: Unpack[TD]` into required and default-capable keyword-only
parameters. Duplicate, missing, unexpected, and incompatible expanded keys use
the same binder as explicit arguments, constructors, and callable protocols.

The strict profile explicitly excludes functional `TypedDict` definitions such
as `Movie = TypedDict("Movie", {"name": str})`. Only class-syntax declarations
establish TypedDict types. It also excludes `ReadOnly`, open-ended extra-item
extensions, generic declarations, computed keys, and open-ended mapping
operations. M39 closes the pinned core case maps while keeping those excluded
families separately visible in the ranked backlog.

## Class-syntax NamedTuple profile

M23 admits a non-generic class that derives only from `NamedTuple`. Its body is
an ordered sequence of annotated fields with optional scalar constant
defaults; required fields must precede defaulted fields, and field names cannot
begin with an underscore. The checker synthesizes a positional-or-keyword
constructor from that order and validates its arity, keyword binding, defaults,
and argument types.

Instances retain their nominal declaration type for assignments, aliases,
attributes, containers, unions, hover, and project-module interfaces. Named
attribute reads and positive or negative constant positional indices expose the
corresponding field type; iteration, membership, length, and concatenation use
the same fixed-tuple view. Fields and positions are immutable. A named tuple may
flow covariantly to a compatible fixed or homogeneous variadic tuple target,
but a plain tuple cannot flow back to the named type, and separate named-tuple
declarations remain distinct.

The strict M23 profile excludes functional declarations, generic named tuples,
methods and custom `__new__`, subclassing and mixins, conditional fields,
slices, deletion, starred or nested tuple-unpacking syntax, keyword-only fields, reflection,
and generated helpers such as `_fields`, `_field_defaults`, `_asdict`, and
`_replace`. The applicable pinned official files remain `Partial`; the wholly
functional-syntax file remains `Unsupported`.

## Dataclass profile

M37 extends direct `@dataclass` declarations with literal boolean options,
single dataclass inheritance, `field(...)`, `InitVar`, and `KW_ONLY`. Ordered
annotated fields synthesize positional or keyword-only `__init__` parameters;
defaults and factories make parameters optional. Required-after-default rules
apply across inherited positional fields. An explicit `__init__` still
replaces synthesis and retains ordinary definite-initialization checks.

Dataclass instances remain nominal class records. `frozen=True` prevents
instance mutation and must agree across inheritance; `order`, equality,
representation, hashing, `__match_args__`, and slots expose their generated
static surface. Fields preserve their types through aliases, generics,
protocol flow, hover, and project interfaces. `Final` uses the existing write
restriction, while `ClassVar` remains class-level and never joins `__init__`.

The strict profile still excludes descriptor-driven fields, conditional field
declarations, and `dataclass_transform`. Those capabilities remain separate
backlog entries rather than being folded into dataclass core.

## Enum singleton profile

M25 admits a class that derives only from a directly imported, optionally aliased
`enum.Enum`. Its body is an ordered set of member assignments whose values are
statically known `int`, `str`, `bool`, or recursively constant tuples. A member
has a nominal singleton type such as `Literal[Color.RED]`, is assignable to its
owning `Color`, and never widens to the underlying constant type. Separate enum
declarations remain incompatible even when their values are equal.

Duplicate values are aliases of the first-declared member, so
`Literal[Color.CRIMSON]` and `Literal[Color.RED]` share identity when both names
carry the same value. Enum singletons compose through aliases, unions,
containers, function signatures, hover, and project-module interfaces.
Equality and constant tuple/list membership conditions reuse the ordinary
literal narrowing engine, including boolean composition and early-return
fall-through.

The strict M25 profile excludes `IntEnum`, `StrEnum`, flags, `auto()`, mixins,
functional construction, value lookup calls, custom methods and metaclasses,
iteration, indexing, `.name`/`.value` reflection, bare-enum exhaustive
expansion, and pattern matching. The applicable pinned definition and member
files remain `Partial`; reflection-, lookup-, expansion-, and behavior-focused
files remain `Unsupported`.

## Advanced strict narrowing profile

M33 gives each local, declared field, fixed tuple position, and literal
TypedDict key a structural place identity. None, literal and enum equality,
finite membership, truthiness, `isinstance`, `TypeGuard`, and `TypeIs` facts
compose over those places through `and`, `or`, `not`, early returns, and
`if`/`elif` fallthrough. Computed indexes and reflective expressions do not
become places and never introduce `Any`.

When a field or TypedDict-key projection has a distinct literal or enum
singleton in every union alternative, testing it also narrows the owning
union. Complete `if`/`elif` chains over a finite enum have no live
fallthrough; duplicate-value aliases use their canonical member and do not
create extra cases.

Assignment and container writes invalidate the written place and dependent
projections. Calls invalidate projections rooted in mutable receivers and
arguments unless the callee is a known read-only builtin; immutable tuple
roots and unpassed objects retain their facts. Loop headers and branch joins
keep only facts valid on every live edge, excluding branches that always
exit. Public `NarrowingSnapshot` values and ordinary expression types are
recorded from this same state, so diagnostics and hover agree before and after
invalidation.

The affected alias, callable, protocol, narrowing, and distribution evidence
was re-audited without changing the upstream pin. The official files remain
`Partial` or `Unsupported` wherever their mandatory behavior exceeds this
strict subset.

## Diagnostic contract

Typing exclusions use stable codes where a dedicated boundary exists. Important profile codes include:

| Code | Boundary |
|---|---|
| `AP1006` | Explicit or implicit `Any` is forbidden. |
| `AP1008` | Deferred/string annotation form is excluded. |
| `AP1009` | Invalid, bare, gradual, or otherwise excluded type application. |
| `AP1011` | Unsupported generic declaration form. |
| `AP1012` | Excluded type-alias/deferred type mechanism. |
| `AP1013` | A call expansion is not a fixed tuple or statically known TypedDict. |
| `AP2030` | Call argument binding or arity failure. |
| `AP2031` | Bound call argument is not assignable to its parameter type. |
| `AP2032` | Generic call constraints cannot be solved consistently. |
| `AP3003` | A typing name is outside the allowlist. |

The feature fixture harness requires exact coverage for every emitted `APxxxx` code, including `AP1013`.

## Workflows

Ordinary development remains offline:

```sh
cargo test -p applepie-checker
just check
```

The opt-in workflow is the only path that fetches upstream. It initializes a temporary Git checkout, fetches only the pinned commit, validates the exact 144-file inventory, runs the offline ledger checks, and runs ApplePie's adapted checker evidence:

```sh
just typing-conformance
```

CPython syntax fixtures use `APPLEPIE_PYTHON` when explicitly supplied. The selected interpreter must be Python 3.15 or the test fails clearly. Without the variable, the test discovers `python3.15`; it skips if that interpreter is unavailable.

```sh
APPLEPIE_PYTHON=python3.15 \
  cargo test -p applepie-checker --test features fixtures_are_valid_cpython_python
```

## Roadmap and feature selection

[M40](M40.md) through [M43](M43.md) established the acceptance contract,
versioned executable specification, bounded embedded analysis, and reference
libraries. See [README.md](README.md) for the checker sequence and current
validation status. The checker feature set is basically complete for this
phase; [M49](M49.md) is the current interpreter-convergence plan. The analyser
and LSP libraries must keep building for iOS, and M49 extends that requirement
to the checked compiler and VM libraries. This priority change does not alter
the supported typing profile or conformance results.

Soundness and rule evidence take priority over improving upstream totals.
The gap table below is an audit inventory for candidate selection, including
deliberate exclusions. Its numerical ranking does not mandate implementation.

M39 is the latest completed milestone. The M27–M33 roadmap batch covers
local library graphs, module objects and re-exports, controlled interfaces,
module protocols, strict call expansion, productive recursive aliases, and
advanced strict narrowing. Each milestone remains documented in its `M27.md`
through `M33.md` plan and completion record.

M34–M36 add the pinned case-map audit, complete the Partial and Unsupported
inventories, and derive the implementation backlog without changing language
semantics.

M37–M39 implement the first three audit-ranked feature milestones: dataclass
core closure, protocol closure (including runtime-checkable narrowing), and
finite TypedDict core closure.

These plans preserve ApplePie's permanent ecosystem boundary: valid ApplePie
is valid Python 3.15, but valid Python need not be valid ApplePie. Libraries
and interfaces must be authored under user control for the ApplePie subset.
General standard-library support, third-party packages and stubs, typeshed,
Python packaging metadata, virtual environments, `site-packages`, registries,
lockfiles, and remote dependency acquisition remain out of scope. Only local
path dependencies are supported. The upstream conformance revision remains
pinned, and planning a milestone does not change a manifest result.

Publishing ApplePie results in the upstream repository is a later external contribution, after the local ledger and pinned runner remain stable.

## Audited conformance gaps

M34–M36 bind every official file to a checked-in, source-hashed case map.
`just typing-report` validates the adapted evidence and prints either the whole
inventory or case-level detail for one upstream filename. A result is derived
from mandatory cases rather than assigned manually; optional `# E?` cases do
not block a pass.

<!-- BEGIN GENERATED: CONFORMANCE GAPS -->
| Capability gap | Blocked files | Blocked scenarios |
|---|---:|---:|
| `generics-typevartuple` | 8 | 80 |
| `aliases` | 7 | 95 |
| `constructors` | 6 | 51 |
| `enums` | 6 | 37 |
| `generics-paramspec` | 5 | 104 |
| `dataclass-transform` | 5 | 51 |
| `typeddict-readonly` | 5 | 40 |
| `generics-self` | 5 | 36 |
| `overloads` | 4 | 68 |
| `namedtuple-core` | 4 | 41 |
| `literals` | 4 | 39 |
| `callables` | 3 | 80 |
| `narrowing` | 2 | 24 |
| `typeddict-extra-items` | 1 | 54 |
| `qualifiers-final-annotation` | 1 | 49 |
| `tuples-type-compat` | 1 | 39 |
| `generics-variance-inference` | 1 | 33 |
| `generics-syntax-infer-variance` | 1 | 29 |
| `generics-basic` | 1 | 27 |
| `generics-variance` | 1 | 27 |
| `qualifiers-final-decorator` | 1 | 27 |
| `classes-classvar` | 1 | 25 |
| `generics-scoping` | 1 | 24 |
| `directives-deprecated` | 1 | 21 |
| `annotations-generators` | 1 | 20 |
| `generics-syntax-declarations` | 1 | 20 |
| `classes-override` | 1 | 17 |
| `directives-disjoint-base` | 1 | 17 |
| `generics-syntax-scoping` | 1 | 14 |
| `typeforms-typeform` | 1 | 14 |
| `generics-defaults` | 1 | 13 |
| `specialtypes-type` | 1 | 13 |
| `generics-defaults-referential` | 1 | 12 |
| `generics-base-class` | 1 | 11 |
| `annotations-forward-refs` | 1 | 10 |
| `directives-version-platform` | 1 | 10 |
| `qualifiers-annotated` | 1 | 10 |
| `typeddict-functional` | 1 | 10 |
| `historical-positional` | 1 | 9 |
| `tuples-type-form` | 1 | 9 |
| `generics-upper-bound` | 1 | 8 |
| `tuples-unpacked` | 1 | 8 |
| `specialtypes-sentinels` | 1 | 7 |
| `directives-assert-type` | 1 | 6 |
| `generics-defaults-specialization` | 1 | 6 |
| `generics-type-erasure` | 1 | 6 |
| `directives-no-type-check` | 1 | 5 |
| `generics-mixed-variance-inference` | 1 | 5 |
| `specialtypes-never` | 1 | 5 |
| `specialtypes-none` | 1 | 5 |
| `generics-syntax-compatibility` | 1 | 4 |
| `directives-reveal-type` | 1 | 3 |
| `annotations-methods` | 1 | 2 |
| `annotations-typeexpr` | 1 | 2 |
| `directives-cast` | 1 | 2 |
| `directives-type-ignore` | 1 | 2 |
| `directives-type-ignore-file2` | 1 | 2 |
| `specialtypes-promotions` | 1 | 2 |
| `annotations-coroutines` | 1 | 1 |
| `dataclass-descriptors` | 1 | 1 |
| `directives-type-checking` | 1 | 1 |
| `directives-type-ignore-file1` | 1 | 1 |
| `exceptions-context-managers` | 1 | 1 |
| `specialtypes-any` | 1 | 1 |
<!-- END GENERATED: CONFORMANCE GAPS -->

The ranking above measures gaps against the pinned upstream inventory. The
proposed M40–M43 batch supersedes using that ranking as an automatic
implementation queue. The three original recommendations no longer appear
as blockers; descriptor and transform dataclasses, read-only/open-ended
TypedDict extensions, and functional TypedDict syntax remain distinct,
explicit boundaries pending a justified profile decision.
