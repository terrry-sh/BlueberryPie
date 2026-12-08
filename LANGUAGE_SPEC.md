# ApplePie language-rule index

Generated from `spec/rules/*.toml` by `just spec-doc`.
Rule descriptions are reviewed in the source catalogue.

| Rule | Profiles | Support | Planning | Normative source | Description |
|---|---|---|---|---|---|
| `AP-RULE-ALIAS-DIRECT-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#productive-recursive-alias-profile` (M41) | Module-level type-shaped assignments and PEP 695 type statements create statically transparent aliases with checked applications. |
| `AP-RULE-ALIAS-REC-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#productive-recursive-aliases` (M41) | Recursive aliases are admitted only when every cycle is productive through a finite constructor. |
| `AP-RULE-ANNOT-DEFERRED-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Quoted annotations, including quoted forward references and quoted type expressions, are explicitly excluded; all admitted annotations resolve from source syntax. |
| `AP-RULE-ANNOT-PARAM-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#no-dynamic-typing` (M41) | Every function and method parameter must carry a fully resolved static annotation; no implicit parameter Any is admitted. |
| `AP-RULE-ANNOT-RESOLVE-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#annotation-resolution` (M41) | Every annotation name resolves statically to a builtin, an admitted typing form, or a declared ApplePie type. |
| `AP-RULE-ANNOTATED-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Annotated[T, ...] is transparent for assignability while retaining only T as its static value type. |
| `AP-RULE-CALL-BIND-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#complete-call-signatures` (M41) | Calls use Python's complete fixed signature binding model, including keyword binding, defaults, and duplicate detection. |
| `AP-RULE-CALL-EXPAND-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-call-expansion` (M41) | Positional expansion admits fixed tuples and homogeneous lists or variable tuples, with unknown lengths bound at runtime; keyword expansion requires statically known TypedDict keys. |
| `AP-RULE-CALL-GENERIC-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#generic-type-parameters` (M41) | A generic collection function can call a callback using enclosing type parameters and infer those parameters from the supplied collection and callable. Conflicting bindings are rejected. |
| `AP-RULE-CALL-GRADUAL-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#explicit-callable-exclusions` (M41) | Callable[..., R] is valid Python but excluded because an unspecified parameter list would introduce unchecked gradual call behavior. |
| `AP-RULE-CALL-VARIADIC-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#complete-call-signatures` (M41) | Typed variadic parameters collect tuple or dictionary body values and check every unmatched call argument against their declared item type. |
| `AP-RULE-CALL-VARIANCE-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#complete-call-signatures` (M41) | Callable assignment is contravariant in parameter types and covariant in the return type for the admitted finite signature forms. |
| `AP-RULE-CLASS-OBJECT-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Writes through a class object are restricted to declared class-level state; instance fields require an instance receiver. |
| `AP-RULE-CLASS-TYPE-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | type[C] denotes class objects that construct values assignable to C; ordinary values are not class objects. |
| `AP-RULE-CLASSVAR-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | ClassVar members belong to the class object: reads through an instance are allowed, but writes through an instance or self are rejected. |
| `AP-RULE-CONSTRUCTOR-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Class construction reuses the central call binder against the declared or synthesized __init__ signature, including argument types and arity. |
| `AP-RULE-CONTAINER-MUTABLE-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Mutable list and dictionary values retain one invariant element, key, or value type; every literal element and write is checked against that slot. |
| `AP-RULE-DATACLASS-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#dataclass-records` (M41) | The admitted dataclass profile synthesizes a statically typed constructor from declared fields and enforces its arguments. |
| `AP-RULE-DIRECTIVE-CAST-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#current-chapter-matrix` (M41) | The cast helper is excluded because it can assert a type without a checked runtime or static proof. |
| `AP-RULE-DIRECTIVE-IGNORE-001` | 3.15 | excluded | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Type-ignore comments never suppress ApplePie diagnostics; the underlying source remains fully checked. |
| `AP-RULE-DIRECTIVE-INSPECT-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Static inspection helpers such as assert_type and reveal_type are excluded from checked source. |
| `AP-RULE-DIRECTIVE-TYPE-CHECKING-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#current-chapter-matrix` (M41) | TYPE_CHECKING branches are excluded so analysed declarations and runtime declarations cannot diverge. |
| `AP-RULE-ENUM-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#enum-singletons` (M41) | Enum members are nominal singleton values; undeclared members are rejected without dynamic lookup. |
| `AP-RULE-FIELD-ANNOT-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#no-dynamic-typing` (M41) | Class instance fields must declare a static type, and an optional field default must be assignable to that declaration. |
| `AP-RULE-FIELD-INIT-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#mutation-analysis` (M41) | Every declared instance field is initialized on every path through __init__ before use. |
| `AP-RULE-FINAL-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#mutation-analysis` (M41) | Final variables and fields are single-assignment slots after their permitted initialization point. |
| `AP-RULE-FLOW-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#place-facts-discriminants-and-invalidation` (M41) | A mutable projection fact expires when a call or write may change its object through an alias. |
| `AP-RULE-FLOW-DEFINITE-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#analysis-pipeline` (M41) | A local may be read only when it is definitely assigned on every live path reaching that read. |
| `AP-RULE-GENERIC-BOUND-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#generic-type-parameters` (M41) | PEP 695 type-parameter bounds, constraints, defaults, and inferred variance are resolved statically and enforced during call inference and assignment. |
| `AP-RULE-GENERIC-INVAR-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#generic-type-parameters` (M41) | Mutable user-defined generic instances are invariant in their type arguments. |
| `AP-RULE-GENERIC-PROTOCOL-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#generic-protocols` (M41) | Generic protocol requirements are substituted at each use site before structural member conformance is checked. |
| `AP-RULE-IMPORT-STATIC-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#static-import-boundary` (M41) | Imports resolve only through the allowlisted typing surface or an ApplePie project interface known to the analysis graph. |
| `AP-RULE-INFER-RETURN-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#no-dynamic-typing` (M41) | An omitted return annotation is inferred only when every live return path yields one specific type; ambiguous bodies require an explicit annotation. |
| `AP-RULE-INFER-VAR-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#no-dynamic-typing` (M41) | A module or local variable may omit its annotation only when its initializer has one unambiguous, fully resolved static type. |
| `AP-RULE-INTERFACE-CONTRACT-001` | 3.15 | supported | implemented | `ACCEPTANCE.md#required-obligations` (M41) | A paired implementation must satisfy its declared interface; mismatches identify both the implementation declaration and the originating interface contract. |
| `AP-RULE-ITERATION-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#analysis-pipeline` (M41) | For loops infer a statically known element type from admitted list, tuple, dictionary-key, and range iterables; scalar iteration is rejected. |
| `AP-RULE-LIST-MUTATION-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#mutation-analysis` (M44) | Direct list.append and finite list.extend check every inserted element against the receiver's invariant item type and invalidate aliased heap facts. |
| `AP-RULE-LITERAL-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#literal-equality-and-membership-narrowing` (M41) | Literal types retain exact admitted constants for calls and flow narrowing; a different constant of the same base type is rejected. |
| `AP-RULE-MEMBERSHIP-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#literal-equality-and-membership-narrowing` (M41) | Membership checks require the left operand to match a list element, dictionary key, tuple member, or string substring type and produce bool. |
| `AP-RULE-MUTATION-STATIC-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#mutation-analysis` (M41) | Writes to declared fields are checked statically, while runtime attribute mutation through setattr, getattr, or delattr is excluded. |
| `AP-RULE-NAMEDTUPLE-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#class-syntax-namedtuple-profile` (M41) | Class-syntax NamedTuple declarations synthesize immutable typed fields, tuple positions, and a checked constructor. |
| `AP-RULE-NARROW-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#advanced-strict-narrowing-profile` (M41) | A TypeIs or TypeGuard annotation narrows callers only when a checked body proves the runtime predicate. |
| `AP-RULE-NARROW-NONE-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#none-narrowing` (M41) | An explicit None comparison narrows an optional value on the proven branch; optional arithmetic without that proof is rejected. |
| `AP-RULE-NEVER-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Never and NoReturn are bottom types: they flow to every target, disappear from unions, and make a call site terminal; returning a value as Never is rejected. |
| `AP-RULE-NUMERIC-PROMOTION-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Integer values promote directionally to float, and mixed int/float arithmetic yields float; bool is not admitted as a numeric subtype. |
| `AP-RULE-PROTOCOL-INHERIT-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#protocol-inheritance` (M41) | Protocol inheritance composes requirements, and a derived protocol may redeclare an inherited member only with an equal type. |
| `AP-RULE-PROTOCOL-STRUCT-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#generic-protocols` (M41) | Concrete values satisfy protocols structurally, while explicit protocol subclasses must implement every required member. |
| `AP-RULE-RETURN-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#analysis-pipeline` (M41) | Every live return path must produce a value assignable to the declared return type, and non-None functions may not fall through. |
| `AP-RULE-SELF-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#annotation-resolution` (M41) | Self is valid only inside a class body and substitutes the concrete receiver, including its generic arguments, through method results. |
| `AP-RULE-SUBSCRIPT-001` | 3.15 | supported | implemented | `ACCEPTANCE.md#required-obligations` (M41) | Element subscripting checks the index or key against the container shape and returns the declared element, position, or value type. |
| `AP-RULE-SYNTAX-ASSERT-001` | 3.15 | partial | active | `TYPING_SPEC.md#policy` (M41) | Assert statements check a bool condition and an optional str message without establishing static narrowing. |
| `AP-RULE-SYNTAX-ASSIGN-EXPR-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#assignment-expressions` (post-M48) | Assignment expressions bind a checked name and yield the assigned value; short-circuit and conditional paths preserve definite-assignment obligations. |
| `AP-RULE-SYNTAX-ASYNC-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#policy` (M41) | Async functions and coroutine execution are valid Python but outside ApplePie's direct-call execution and static-flow model. |
| `AP-RULE-SYNTAX-BASE-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#analysis-pipeline` (M41) | Accepted source must parse as Python and as ApplePie's bounded checked grammar before semantic analysis begins. |
| `AP-RULE-SYNTAX-CHAIN-AUG-ASSIGN-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | Chained name assignments evaluate once; name, writable field, and mutable item augmented assignments check operators, result types, immutability, and alias invalidation. |
| `AP-RULE-SYNTAX-COMPARE-CHAIN-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | Chained comparisons check adjacent pairs with single evaluation and conditional later operands. |
| `AP-RULE-SYNTAX-CONDITIONAL-CALL-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | A conditional callee with one checked callable signature uses the ordinary argument binder. |
| `AP-RULE-SYNTAX-CONTEXT-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#checked-exception-and-context-suites` (post-M48) | With suites accept declared __enter__ and __exit__ methods with a finite checked signature; name, nested, list, and starred fixed-shape targets bind the typed enter result. |
| `AP-RULE-SYNTAX-DECORATOR-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#explicit-callable-exclusions` (M41) | Function and class decorators, including @final and @override, are excluded except for the exact finite dataclass and runtime-checkable protocol forms. |
| `AP-RULE-SYNTAX-DICT-COMP-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-syntax-additions` (post-M48) | Dictionary comprehensions use checked local iteration and filters, with scalar hashable keys and one concrete value type. |
| `AP-RULE-SYNTAX-EXCEPTION-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#checked-exception-and-context-suites` (post-M48) | Raise and finite try/except/else/finally suites use checked built-in exception classes and conservative exceptional flow. |
| `AP-RULE-SYNTAX-FSTRING-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#finite-f-strings` (post-M48) | F-strings admit literal text, escaped braces, checked str-typed expression fields, !s/!r/!a conversions on those fields, and multiline triple-quoted bodies; format specifications remain excluded. |
| `AP-RULE-SYNTAX-GENERATOR-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Yield expressions and generator functions are excluded from ApplePie's eager function and return-flow model. |
| `AP-RULE-SYNTAX-INT-MOD-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | Integer modulo has int operands and result, Python divisor-sign remainder, and zero-divisor failure. |
| `AP-RULE-SYNTAX-LIST-COMP-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#list-comprehensions` (post-M48) | List comprehensions use local name or flat fixed-shape targets, checked iterable element types, ordered nested for clauses and filters, and one concrete result element type. |
| `AP-RULE-SYNTAX-LOOP-CTRL-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-syntax-additions` (post-M48) | Break and continue are accepted within checked loops, with definite assignment and return flow following the corresponding loop edges. |
| `AP-RULE-SYNTAX-LOOP-ELSE-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-syntax-additions` (post-M48) | For and while else suites run on normal loop completion and are skipped on break; flow joins account for both exits. |
| `AP-RULE-SYNTAX-MULTI-IMPORT-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | Comma-separated direct imports resolve each explicit module and alias independently. |
| `AP-RULE-SYNTAX-NONE-IDENTITY-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | Identity comparisons with None, True, or False admit singleton narrowing; other identity comparisons are excluded. |
| `AP-RULE-SYNTAX-PAREN-IMPORT-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | Parenthesized from-import name lists accept multiline grouping and an optional trailing comma while retaining static import resolution. |
| `AP-RULE-SYNTAX-PASS-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-syntax-additions` (post-M48) | Pass is a no-op statement in any checked suite and has no type or flow effect. |
| `AP-RULE-SYNTAX-QUALIFIED-ANNOT-001` | 3.15 | partial | active | `STATIC_ANALYSER.md#finite-comparisons-imports-and-assignments` (post-M48) | Explicit typing and controlled project-module imports qualify checked annotation names without dynamic lookup. |
| `AP-RULE-SYNTAX-SCOPE-REBIND-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#lexical-scope-declarations` (M62) | Global declarations select module bindings; nonlocal declarations select existing enclosing function cells, including transitive captures. Declarations must precede reads and assignments and cannot conflict with parameters or each other. |
| `AP-RULE-SYNTAX-SET-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-syntax-additions` (post-M48) | Sets have one statically hashable element type, with typed literals, comprehensions, construction, iteration, membership, mutation, and set operators. |
| `AP-RULE-SYNTAX-SLICE-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#slice-expressions` (post-M48) | List and string slices preserve sequence kind; constant-bound fixed tuple slices retain their exact product type, dynamic homogeneous tuple slices retain their element type, and list slice writes check invariant element types. |
| `AP-RULE-SYNTAX-TRIPLE-STRING-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-f-strings` (post-M48) | Ordinary triple-quoted strings and docstrings have checked str values, including multiline bodies. |
| `AP-RULE-SYNTAX-UNPACK-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#finite-syntax-additions` (post-M48) | Flat and nested assignment, loop, and comprehension targets bind exact positions of a fixed tuple or NamedTuple; one starred remainder binds a homogeneous list. Homogeneous lists and variable tuples can be unpacked; arity errors raise ValueError when evaluated. |
| `AP-RULE-TDICT-FUNCTIONAL-001` | 3.15 | excluded | deferred | `TYPING_SPEC.md#finite-typeddict-profile` (post-M48) | Functional TypedDict definitions are explicitly excluded; only class-syntax declarations establish checked TypedDict types. |
| `AP-RULE-TDICT-SHAPE-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#finite-typeddict-profile` (M41) | TypedDict literals and item operations use a finite declared key set with requiredness and per-key value types checked exactly. |
| `AP-RULE-TDICT-UNION-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#finite-typeddict-profile` (M41) | A literal key shared by every arm of a TypedDict union can be read; a key missing from any arm is rejected, and equality on a distinct literal tag refines the arm. |
| `AP-RULE-TUPLE-PRODUCT-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | A fixed tuple is a positional product with independently checked element types and remains distinct from a mutable homogeneous list. |
| `AP-RULE-TUPLE-VARIADIC-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | A homogeneous tuple[T, ...] is covariant and accepts a fixed tuple only when every position is assignable to T. |
| `AP-RULE-TYPE-ANY-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#no-dynamic-typing` (M41) | Every admitted annotation resolves to a finite static type; Any is rejected even when imported or nested. |
| `AP-RULE-TYPE-ASSIGN-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#analysis-pipeline` (M41) | An annotated declaration accepts an initializer only when the inferred value type is assignable to the declared static type. |
| `AP-RULE-TYPE-FORM-COMPLETE-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#annotation-resolution` (M41) | Every admitted generic type form is fully parameterized and resolves to one finite static type; omitted generic arguments are rejected. |
| `AP-RULE-UNION-MEMBER-001` | 3.15 | supported | implemented | `STATIC_ANALYSER.md#place-facts-discriminants-and-invalidation` (M41) | A member read on a union is valid only when every current alternative provides a compatible declared member. |
| `AP-RULE-UNION-SPELLING-001` | 3.15 | supported | implemented | `TYPING_SPEC.md#current-chapter-matrix` (M41) | Modern infix unions and Optional or Union typing spellings resolve to the same normalized finite union type. |

## Functional cases

The desired result is the language contract. Strict expected failures record
the current checker result and fail if that result changes or begins to pass.

| Case | Profiles | State | Desired result | Current limitation |
|---|---|---|---|---|
| `aliases.direct-application-mismatch` | 3.15 | active | rejected |  |
| `aliases.nonproductive-cycle` | 3.15 | active | rejected |  |
| `aliases.productive-recursion` | 3.15 | active | accepted |  |
| `annotations.deferred-string-excluded` | 3.15 | active | rejected |  |
| `annotations.resolved-name` | 3.15 | active | accepted |  |
| `annotations.unannotated-parameter` | 3.15 | active | rejected |  |
| `annotations.unknown-name` | 3.15 | active | rejected |  |
| `callable.generic-mismatch` | 3.15 | active | rejected |  |
| `callable.generic-transform` | 3.15 | active | accepted |  |
| `calls.callable-assignment` | 3.15 | active | accepted |  |
| `calls.callable-variance-mismatch` | 3.15 | active | rejected |  |
| `calls.duplicate-binding` | 3.15 | active | rejected |  |
| `calls.finite-expansion` | 3.15 | active | accepted |  |
| `calls.gradual-callable-excluded` | 3.15 | active | rejected |  |
| `calls.keyword-binding` | 3.15 | active | accepted |  |
| `calls.typed-variadics` | 3.15 | active | accepted |  |
| `calls.unknown-expansion` | 3.15 | active | rejected |  |
| `calls.variadic-item-mismatch` | 3.15 | active | rejected |  |
| `classes.classvar-object-write` | 3.15 | active | accepted |  |
| `classes.instance-field-object-write` | 3.15 | active | rejected |  |
| `classes.type-object-mismatch` | 3.15 | active | rejected |  |
| `collections.list-append` | 3.15 | active | accepted |  |
| `collections.list-append-alias` | 3.15 | active | accepted |  |
| `collections.list-append-bad` | 3.15 | active | rejected |  |
| `collections.list-extend` | 3.15 | active | accepted |  |
| `collections.list-extend-alias` | 3.15 | active | accepted |  |
| `collections.list-extend-bad` | 3.15 | active | rejected |  |
| `collections.list-extend-tuple` | 3.15 | active | accepted |  |
| `collections.list-extend-unsupported` | 3.15 | active | rejected |  |
| `constructors.argument-mismatch` | 3.15 | active | rejected |  |
| `constructors.checked` | 3.15 | active | accepted |  |
| `containers.element-mismatch` | 3.15 | active | rejected |  |
| `containers.index-mismatch` | 3.15 | active | rejected |  |
| `containers.literal-subscript` | 3.15 | active | accepted |  |
| `directives.assert-type-excluded` | 3.15 | active | rejected |  |
| `directives.cast-excluded` | 3.15 | active | rejected |  |
| `directives.ignore-does-not-suppress` | 3.15 | active | rejected |  |
| `directives.reveal-type-excluded` | 3.15 | active | rejected |  |
| `directives.type-checking-excluded` | 3.15 | active | rejected |  |
| `docs.static-compliant` | 3.15 | active | accepted |  |
| `docs.static-enum` | 3.15 | active | accepted |  |
| `docs.static-final` | 3.15 | active | accepted |  |
| `docs.static-inference` | 3.15 | active | accepted |  |
| `docs.static-mutation` | 3.15 | active | accepted |  |
| `docs.static-none-narrowing` | 3.15 | active | accepted |  |
| `docs.static-recursive-aliases` | 3.15 | active | accepted |  |
| `feature.fail.decorator` | 3.15 | active | rejected |  |
| `feature.pass.never-noreturn` | 3.15 | active | accepted |  |
| `feature.pass.type-alias` | 3.15 | active | accepted |  |
| `feature.pass.type-alias-statement` | 3.15 | active | accepted |  |
| `feature.pass.typing-surface` | 3.15 | active | accepted |  |
| `feature.pass.unions` | 3.15 | active | accepted |  |
| `fields.annotated-default` | 3.15 | active | accepted |  |
| `fields.definite-initialization` | 3.15 | active | accepted |  |
| `fields.missing-initialization` | 3.15 | active | rejected |  |
| `fields.unannotated` | 3.15 | active | rejected |  |
| `flow.aliased-call` | 3.15 | active | rejected |  |
| `flow.definitely-assigned-local` | 3.15 | active | accepted |  |
| `flow.noniterable` | 3.15 | active | rejected |  |
| `flow.possibly-unassigned-local` | 3.15 | active | rejected |  |
| `flow.scalar-copy` | 3.15 | active | accepted |  |
| `flow.typed-iteration` | 3.15 | active | accepted |  |
| `generics.bound-mismatch` | 3.15 | active | rejected |  |
| `generics.bounds-defaults` | 3.15 | active | accepted |  |
| `generics.class-flow` | 3.15 | active | accepted |  |
| `generics.invariant-reassignment` | 3.15 | active | rejected |  |
| `imports.assumed-interface` | 3.15 | active | accepted |  |
| `imports.star-excluded` | 3.15 | active | rejected |  |
| `imports.typing-surface` | 3.15 | active | accepted |  |
| `imports.unresolved-module` | 3.15 | active | rejected |  |
| `inference.ambiguous-return` | 3.15 | active | rejected |  |
| `inference.ambiguous-variable` | 3.15 | active | rejected |  |
| `inference.specific-return` | 3.15 | active | accepted |  |
| `inference.specific-variable` | 3.15 | active | accepted |  |
| `literals.call-mismatch` | 3.15 | active | rejected |  |
| `literals.equality-narrowing` | 3.15 | active | accepted |  |
| `mutation.declared-field-write` | 3.15 | active | accepted |  |
| `mutation.dynamic-attribute` | 3.15 | active | rejected |  |
| `mutation.final-initialization` | 3.15 | active | accepted |  |
| `mutation.final-reassignment` | 3.15 | active | rejected |  |
| `narrowing.none-check` | 3.15 | active | accepted |  |
| `narrowing.optional-arithmetic` | 3.15 | active | rejected |  |
| `narrowing.unverified-body` | 3.15 | active | rejected |  |
| `narrowing.verified-builtin` | 3.15 | active | accepted |  |
| `operators.membership-mismatch` | 3.15 | active | rejected |  |
| `operators.typed-membership` | 3.15 | active | accepted |  |
| `protocols.generic-conformance` | 3.15 | active | accepted |  |
| `protocols.generic-mismatch` | 3.15 | active | rejected |  |
| `protocols.inheritance` | 3.15 | active | accepted |  |
| `protocols.missing-member` | 3.15 | active | rejected |  |
| `protocols.override-mismatch` | 3.15 | active | rejected |  |
| `protocols.structural-conformance` | 3.15 | active | accepted |  |
| `qualifiers.annotated-mismatch` | 3.15 | active | rejected |  |
| `qualifiers.classvar` | 3.15 | active | accepted |  |
| `qualifiers.classvar-instance-write` | 3.15 | active | rejected |  |
| `records.dataclass-construction` | 3.15 | active | accepted |  |
| `records.dataclass-missing-argument` | 3.15 | active | rejected |  |
| `records.enum-members` | 3.15 | active | accepted |  |
| `records.enum-missing-member` | 3.15 | active | rejected |  |
| `records.namedtuple-construction` | 3.15 | active | accepted |  |
| `records.namedtuple-missing-argument` | 3.15 | active | rejected |  |
| `returns.all-paths` | 3.15 | active | accepted |  |
| `returns.type-mismatch` | 3.15 | active | rejected |  |
| `semantics.dataclass-construction` | 3.15 | active | accepted |  |
| `semantics.local-import` | 3.15 | active | accepted |  |
| `semantics.verified-guard` | 3.15 | active | accepted |  |
| `special.bool-arithmetic` | 3.15 | active | rejected |  |
| `special.never-return-value` | 3.15 | active | rejected |  |
| `special.numeric-promotion` | 3.15 | active | accepted |  |
| `special.self-outside-class` | 3.15 | active | rejected |  |
| `special.self-return` | 3.15 | active | accepted |  |
| `syntax.assert-checked` | 3.15 | active | accepted |  |
| `syntax.assert-condition-type` | 3.15 | active | rejected |  |
| `syntax.assert-message-type` | 3.15 | active | rejected |  |
| `syntax.assignment-expression` | 3.15 | active | accepted |  |
| `syntax.assignment-expression-comprehension` | 3.15 | active | rejected |  |
| `syntax.assignment-expression-short-circuit` | 3.15 | active | rejected |  |
| `syntax.async-function-excluded` | 3.15 | active | rejected |  |
| `syntax.augmented-assignment` | 3.15 | active | accepted |  |
| `syntax.augmented-assignment-final` | 3.15 | active | rejected |  |
| `syntax.augmented-assignment-list-item` | 3.15 | active | rejected |  |
| `syntax.augmented-assignment-result` | 3.15 | active | rejected |  |
| `syntax.augmented-assignment-uninitialized` | 3.15 | active | rejected |  |
| `syntax.augmented-target-assignment` | 3.15 | active | accepted |  |
| `syntax.augmented-target-immutable` | 3.15 | active | rejected |  |
| `syntax.augmented-target-item-type` | 3.15 | active | rejected |  |
| `syntax.bool-identity` | 3.15 | active | accepted |  |
| `syntax.chained-assignment` | 3.15 | active | accepted |  |
| `syntax.chained-assignment-mismatch` | 3.15 | active | rejected |  |
| `syntax.chained-comparison` | 3.15 | active | accepted |  |
| `syntax.chained-comparison-conditional-binding` | 3.15 | active | rejected |  |
| `syntax.chained-comparison-type` | 3.15 | active | rejected |  |
| `syntax.conditional-call` | 3.15 | active | accepted |  |
| `syntax.conditional-call-signatures` | 3.15 | active | rejected |  |
| `syntax.context-manager-checked` | 3.15 | active | accepted |  |
| `syntax.context-manager-invalid` | 3.15 | active | rejected |  |
| `syntax.context-manager-nested-length` | 3.15 | active | accepted |  |
| `syntax.context-manager-nested-target` | 3.15 | active | accepted |  |
| `syntax.context-manager-tuple-binding` | 3.15 | active | rejected |  |
| `syntax.context-manager-tuple-duplicate` | 3.15 | active | rejected |  |
| `syntax.context-manager-tuple-later-manager` | 3.15 | active | rejected |  |
| `syntax.context-manager-tuple-length` | 3.15 | active | accepted |  |
| `syntax.context-manager-tuple-target` | 3.15 | active | accepted |  |
| `syntax.context-manager-tuple-type` | 3.15 | active | rejected |  |
| `syntax.dict-comprehension` | 3.15 | active | accepted |  |
| `syntax.dict-comprehension-key` | 3.15 | active | rejected |  |
| `syntax.except-non-exception` | 3.15 | active | rejected |  |
| `syntax.fstring-checked` | 3.15 | active | accepted |  |
| `syntax.fstring-conversion-type` | 3.15 | active | rejected |  |
| `syntax.fstring-conversions` | 3.15 | active | accepted |  |
| `syntax.fstring-expression` | 3.15 | active | accepted |  |
| `syntax.fstring-expression-type` | 3.15 | active | rejected |  |
| `syntax.fstring-format-excluded` | 3.15 | active | rejected |  |
| `syntax.generator-excluded` | 3.15 | active | rejected |  |
| `syntax.global-excluded` | 3.15 | active | accepted |  |
| `syntax.identity-general` | 3.15 | active | rejected |  |
| `syntax.integer-modulo` | 3.15 | active | accepted |  |
| `syntax.invalid-assignment` | 3.15 | active | rejected |  |
| `syntax.list-comprehension` | 3.15 | active | accepted |  |
| `syntax.list-comprehension-scalar` | 3.15 | active | rejected |  |
| `syntax.literal-forms` | 3.15 | active | accepted |  |
| `syntax.loop-control` | 3.15 | active | accepted |  |
| `syntax.loop-else` | 3.15 | active | accepted |  |
| `syntax.modulo-operand` | 3.15 | active | rejected |  |
| `syntax.multi-import` | 3.15 | active | accepted |  |
| `syntax.multi-import-unresolved` | 3.15 | active | rejected |  |
| `syntax.none-identity` | 3.15 | active | accepted |  |
| `syntax.nonlocal-excluded` | 3.15 | active | accepted |  |
| `syntax.parenthesized-import` | 3.15 | active | accepted |  |
| `syntax.pass` | 3.15 | active | accepted |  |
| `syntax.qualified-annotation` | 3.15 | active | accepted |  |
| `syntax.qualified-any` | 3.15 | active | rejected |  |
| `syntax.qualified-bare-generic` | 3.15 | active | rejected |  |
| `syntax.raise-checked` | 3.15 | active | accepted |  |
| `syntax.raise-non-exception` | 3.15 | active | rejected |  |
| `syntax.set-homogeneous` | 3.15 | active | accepted |  |
| `syntax.set-mixed-element` | 3.15 | active | rejected |  |
| `syntax.slice-excluded` | 3.15 | active | rejected |  |
| `syntax.slice-list-string` | 3.15 | active | accepted |  |
| `syntax.slice-list-write` | 3.15 | active | accepted |  |
| `syntax.slice-tuple-constant` | 3.15 | active | accepted |  |
| `syntax.slice-tuple-dynamic` | 3.15 | active | accepted |  |
| `syntax.slice-tuple-dynamic-bound` | 3.15 | active | rejected |  |
| `syntax.triple-string` | 3.15 | active | accepted |  |
| `syntax.try-checked` | 3.15 | active | accepted |  |
| `syntax.typeddict-functional-alias-excluded` | 3.15 | active | rejected |  |
| `syntax.typeddict-functional-excluded` | 3.15 | active | rejected |  |
| `syntax.typeddict-functional-qualified-excluded` | 3.15 | active | rejected |  |
| `syntax.unpack-fixed` | 3.15 | active | accepted |  |
| `syntax.unpack-length` | 3.15 | active | accepted |  |
| `syntax.unpack-loop` | 3.15 | active | accepted |  |
| `syntax.unpack-loop-length` | 3.15 | active | accepted |  |
| `syntax.unpack-nested` | 3.15 | active | accepted |  |
| `syntax.unpack-starred` | 3.15 | active | accepted |  |
| `syntax.unpack-starred-mixed` | 3.15 | active | rejected |  |
| `tuples.not-list` | 3.15 | active | rejected |  |
| `tuples.product` | 3.15 | active | accepted |  |
| `tuples.variadic-covariance` | 3.15 | active | accepted |  |
| `tuples.variadic-element-mismatch` | 3.15 | active | rejected |  |
| `typeddict.required-shape` | 3.15 | active | accepted |  |
| `typeddict.shape-errors` | 3.15 | active | rejected |  |
| `typeddict.union-missing-key` | 3.15 | active | rejected |  |
| `typeddict.union-tag` | 3.15 | active | accepted |  |
| `types.any-rejected` | 3.15 | active | rejected |  |
| `types.assignment-mismatch` | 3.15 | active | rejected |  |
| `types.bare-generic-excluded` | 3.15 | active | rejected |  |
| `types.resolved-annotations` | 3.15 | active | accepted |  |
| `unions.nonshared-member` | 3.15 | active | rejected |  |
| `unions.shared-member` | 3.15 | active | accepted |  |

## Checked runtime cases

Controlled single-file outcomes are registered in `spec/runtime/*/*/case.toml`.
`just runtime-check` compares stdout and exception class with exact CPython
3.15.0 and checks ApplePie error locations. Capability and admission errors
must produce no user output. The host Rust suite checks the same expectations.
Registration records the required outcome; it does not certify a release gate.

| Source | Checker | Execution outcome |
|---|---|---|
| [spec/runtime/admission/rejected_call/main.py](spec/runtime/admission/rejected_call/main.py) | Rejected | Admission error; no output |
| [spec/runtime/admission/return_outside/main.py](spec/runtime/admission/return_outside/main.py) | Rejected | Admission error; no output |
| [spec/runtime/admission/type_mismatch/main.py](spec/runtime/admission/type_mismatch/main.py) | Rejected | Admission error; no output |
| [spec/runtime/admission/unresolved_name/main.py](spec/runtime/admission/unresolved_name/main.py) | Rejected | Admission error; no output |
| [spec/runtime/assignments/assignment_order/main.py](spec/runtime/assignments/assignment_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/assignments/augmented_targets/main.py](spec/runtime/assignments/augmented_targets/main.py) | Accepted | Recorded stdout |
| [spec/runtime/assignments/dynamic_unpack/main.py](spec/runtime/assignments/dynamic_unpack/main.py) | Accepted | Recorded stdout |
| [spec/runtime/assignments/partial_target_update/main.py](spec/runtime/assignments/partial_target_update/main.py) | Accepted | Recorded stdout |
| [spec/runtime/assignments/source_order/main.py](spec/runtime/assignments/source_order/main.py) | Accepted | NameError (line 2) and recorded stdout |
| [spec/runtime/capabilities/bytecode_arity/main.py](spec/runtime/capabilities/bytecode_arity/main.py) | Accepted | Unsupported: container, call, or unpack arity over 255 (line 4) |
| [spec/runtime/capabilities/dataclass_inheritance/main.py](spec/runtime/capabilities/dataclass_inheritance/main.py) | Accepted | Recorded stdout |
| [spec/runtime/capabilities/preflight_branch/main.py](spec/runtime/capabilities/preflight_branch/main.py) | Accepted | Unsupported: container, call, or unpack arity over 255 (line 3) |
| [spec/runtime/capabilities/preflight_comprehension/main.py](spec/runtime/capabilities/preflight_comprehension/main.py) | Accepted | Unsupported: container, call, or unpack arity over 255 (line 2) |
| [spec/runtime/capabilities/preflight_default/main.py](spec/runtime/capabilities/preflight_default/main.py) | Accepted | Unsupported: container, call, or unpack arity over 255 (line 3) |
| [spec/runtime/capabilities/preflight_method/main.py](spec/runtime/capabilities/preflight_method/main.py) | Accepted | Unsupported: container, call, or unpack arity over 255 (line 5) |
| [spec/runtime/capabilities/unsupported_branch/main.py](spec/runtime/capabilities/unsupported_branch/main.py) | Accepted | Recorded stdout |
| [spec/runtime/capabilities/unsupported_comprehension/main.py](spec/runtime/capabilities/unsupported_comprehension/main.py) | Accepted | Recorded stdout |
| [spec/runtime/capabilities/unsupported_dataclass_factory/main.py](spec/runtime/capabilities/unsupported_dataclass_factory/main.py) | Accepted | Recorded stdout |
| [spec/runtime/capabilities/unsupported_dataclass_options/main.py](spec/runtime/capabilities/unsupported_dataclass_options/main.py) | Accepted | Recorded stdout |
| [spec/runtime/capabilities/unsupported_default/main.py](spec/runtime/capabilities/unsupported_default/main.py) | Accepted | Recorded stdout |
| [spec/runtime/capabilities/unsupported_nested/main.py](spec/runtime/capabilities/unsupported_nested/main.py) | Accepted | Recorded stdout |
| [spec/runtime/capabilities/unsupported_replacement/main.py](spec/runtime/capabilities/unsupported_replacement/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/collection_order/main.py](spec/runtime/collections/collection_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/dict_methods/main.py](spec/runtime/collections/dict_methods/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/dict_mutation/main.py](spec/runtime/collections/dict_mutation/main.py) | Accepted | RuntimeError (line 2) and recorded stdout |
| [spec/runtime/collections/dict_value_alias/main.py](spec/runtime/collections/dict_value_alias/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/dict_variants/main.py](spec/runtime/collections/dict_variants/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/empty_slice_error/main.py](spec/runtime/collections/empty_slice_error/main.py) | Accepted | ValueError (line 2) and recorded stdout |
| [spec/runtime/collections/list_methods/main.py](spec/runtime/collections/list_methods/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/list_transforms/main.py](spec/runtime/collections/list_transforms/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/nested_aliases/main.py](spec/runtime/collections/nested_aliases/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/numeric_key_cross_type/main.py](spec/runtime/collections/numeric_key_cross_type/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/set_error/main.py](spec/runtime/collections/set_error/main.py) | Accepted | KeyError (line 3) and recorded stdout |
| [spec/runtime/collections/set_methods/main.py](spec/runtime/collections/set_methods/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/set_self_alias/main.py](spec/runtime/collections/set_self_alias/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/sets/main.py](spec/runtime/collections/sets/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/slice_error/main.py](spec/runtime/collections/slice_error/main.py) | Accepted | ValueError (line 3) and recorded stdout |
| [spec/runtime/collections/slice_variants/main.py](spec/runtime/collections/slice_variants/main.py) | Accepted | Recorded stdout |
| [spec/runtime/collections/slice_zero/main.py](spec/runtime/collections/slice_zero/main.py) | Accepted | ValueError (line 4) and recorded stdout |
| [spec/runtime/collections/tuple_immutable/main.py](spec/runtime/collections/tuple_immutable/main.py) | Rejected | Admission error; no output |
| [spec/runtime/collections/tuple_variants/main.py](spec/runtime/collections/tuple_variants/main.py) | Accepted | Recorded stdout |
| [spec/runtime/comprehensions/comprehensions/main.py](spec/runtime/comprehensions/comprehensions/main.py) | Accepted | Recorded stdout |
| [spec/runtime/comprehensions/failure_paths/main.py](spec/runtime/comprehensions/failure_paths/main.py) | Accepted | Recorded stdout |
| [spec/runtime/comprehensions/filter_failure/main.py](spec/runtime/comprehensions/filter_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/comprehensions/iterable_failure/main.py](spec/runtime/comprehensions/iterable_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/comprehensions/matrix/main.py](spec/runtime/comprehensions/matrix/main.py) | Accepted | Recorded stdout |
| [spec/runtime/comprehensions/mutation_failure/main.py](spec/runtime/comprehensions/mutation_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/comprehensions/order_capture/main.py](spec/runtime/comprehensions/order_capture/main.py) | Accepted | Recorded stdout |
| [spec/runtime/contexts/with_binding_failure/main.py](spec/runtime/contexts/with_binding_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/contexts/with_context/main.py](spec/runtime/contexts/with_context/main.py) | Accepted | Recorded stdout |
| [spec/runtime/contexts/with_failure/main.py](spec/runtime/contexts/with_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/contexts/with_first_entry_failure/main.py](spec/runtime/contexts/with_first_entry_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/contexts/with_loop/main.py](spec/runtime/contexts/with_loop/main.py) | Accepted | Recorded stdout |
| [spec/runtime/contexts/with_return/main.py](spec/runtime/contexts/with_return/main.py) | Accepted | Recorded stdout |
| [spec/runtime/control/branch_loop_matrix/main.py](spec/runtime/control/branch_loop_matrix/main.py) | Accepted | Recorded stdout |
| [spec/runtime/control/empty_and_mutated_loops/main.py](spec/runtime/control/empty_and_mutated_loops/main.py) | Accepted | Recorded stdout |
| [spec/runtime/control/iterator_early_exit/main.py](spec/runtime/control/iterator_early_exit/main.py) | Accepted | Recorded stdout |
| [spec/runtime/control/iterator_matrix/main.py](spec/runtime/control/iterator_matrix/main.py) | Accepted | Recorded stdout |
| [spec/runtime/control/loop_control/main.py](spec/runtime/control/loop_control/main.py) | Accepted | Recorded stdout |
| [spec/runtime/control/nested_loops/main.py](spec/runtime/control/nested_loops/main.py) | Accepted | Recorded stdout |
| [spec/runtime/control/set_invalidation/main.py](spec/runtime/control/set_invalidation/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/active_restoration/main.py](spec/runtime/exceptions/active_restoration/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/assert_error/main.py](spec/runtime/exceptions/assert_error/main.py) | Accepted | AssertionError (line 4) and recorded stdout |
| [spec/runtime/exceptions/assert_lazy/main.py](spec/runtime/exceptions/assert_lazy/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/assert_success/main.py](spec/runtime/exceptions/assert_success/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/cause_failure/main.py](spec/runtime/exceptions/cause_failure/main.py) | Accepted | TypeError (line 3) and recorded stdout |
| [spec/runtime/exceptions/cause_order/main.py](spec/runtime/exceptions/cause_order/main.py) | Accepted | ValueError (line 6) and recorded stdout |
| [spec/runtime/exceptions/cause_suppressed/main.py](spec/runtime/exceptions/cause_suppressed/main.py) | Accepted | RuntimeError (line 5) and recorded stdout |
| [spec/runtime/exceptions/else_error/main.py](spec/runtime/exceptions/else_error/main.py) | Accepted | ValueError (line 6) and recorded stdout |
| [spec/runtime/exceptions/else_skips_transfer/main.py](spec/runtime/exceptions/else_skips_transfer/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/finally_continue/main.py](spec/runtime/exceptions/finally_continue/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/finally_replaces_error/main.py](spec/runtime/exceptions/finally_replaces_error/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/finally_replaces_transfer/main.py](spec/runtime/exceptions/finally_replaces_transfer/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/handler_binding_lifetime/main.py](spec/runtime/exceptions/handler_binding_lifetime/main.py) | Accepted | NameError (line 6) and recorded stdout |
| [spec/runtime/exceptions/handler_order/main.py](spec/runtime/exceptions/handler_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/handler_tuple/main.py](spec/runtime/exceptions/handler_tuple/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/nested_cleanup/main.py](spec/runtime/exceptions/nested_cleanup/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/partial_output/main.py](spec/runtime/exceptions/partial_output/main.py) | Accepted | ZeroDivisionError (line 2) and recorded stdout |
| [spec/runtime/exceptions/raise_cause/main.py](spec/runtime/exceptions/raise_cause/main.py) | Accepted | RuntimeError (line 5) and recorded stdout |
| [spec/runtime/exceptions/raise_error/main.py](spec/runtime/exceptions/raise_error/main.py) | Accepted | ValueError (line 2) and recorded stdout |
| [spec/runtime/exceptions/reraise/main.py](spec/runtime/exceptions/reraise/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/try_except/main.py](spec/runtime/exceptions/try_except/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/try_finally/main.py](spec/runtime/exceptions/try_finally/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/try_transfer/main.py](spec/runtime/exceptions/try_transfer/main.py) | Accepted | Recorded stdout |
| [spec/runtime/exceptions/unmatched_handler/main.py](spec/runtime/exceptions/unmatched_handler/main.py) | Accepted | TypeError (line 3) and recorded stdout |
| [spec/runtime/expressions/compare_chain/main.py](spec/runtime/expressions/compare_chain/main.py) | Accepted | Recorded stdout |
| [spec/runtime/expressions/comparison_ops/main.py](spec/runtime/expressions/comparison_ops/main.py) | Accepted | Recorded stdout |
| [spec/runtime/expressions/conditional/main.py](spec/runtime/expressions/conditional/main.py) | Accepted | Recorded stdout |
| [spec/runtime/expressions/finite_syntax/main.py](spec/runtime/expressions/finite_syntax/main.py) | Accepted | Recorded stdout |
| [spec/runtime/expressions/fstring_alias/main.py](spec/runtime/expressions/fstring_alias/main.py) | Accepted | Recorded stdout |
| [spec/runtime/expressions/short_circuit/main.py](spec/runtime/expressions/short_circuit/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/call_order/main.py](spec/runtime/functions/call_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/duplicate_argument/main.py](spec/runtime/functions/duplicate_argument/main.py) | Rejected | Admission error; no output |
| [spec/runtime/functions/dynamic_binding_failure/main.py](spec/runtime/functions/dynamic_binding_failure/main.py) | Accepted | TypeError (line 5) and recorded stdout |
| [spec/runtime/functions/dynamic_expansion/main.py](spec/runtime/functions/dynamic_expansion/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/excess_argument/main.py](spec/runtime/functions/excess_argument/main.py) | Rejected | Admission error; no output |
| [spec/runtime/functions/expanded_order/main.py](spec/runtime/functions/expanded_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/functions/main.py](spec/runtime/functions/functions/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/global_rebind/main.py](spec/runtime/functions/global_rebind/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/missing_argument/main.py](spec/runtime/functions/missing_argument/main.py) | Rejected | Admission error; no output |
| [spec/runtime/functions/nested_scopes/main.py](spec/runtime/functions/nested_scopes/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/ordinary_calls/main.py](spec/runtime/functions/ordinary_calls/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/parameter_modes/main.py](spec/runtime/functions/parameter_modes/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/scope_capture/main.py](spec/runtime/functions/scope_capture/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/scope_declarations/main.py](spec/runtime/functions/scope_declarations/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/static_types/main.py](spec/runtime/functions/static_types/main.py) | Accepted | Recorded stdout |
| [spec/runtime/functions/unexpected_keyword/main.py](spec/runtime/functions/unexpected_keyword/main.py) | Rejected | Admission error; no output |
| [spec/runtime/functions/variadic_calls/main.py](spec/runtime/functions/variadic_calls/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/class_creation_order/main.py](spec/runtime/objects/class_creation_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/classes/main.py](spec/runtime/objects/classes/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/construction_failure/main.py](spec/runtime/objects/construction_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/generic_box/main.py](spec/runtime/objects/generic_box/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/instance_checks/main.py](spec/runtime/objects/instance_checks/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/instance_state/main.py](spec/runtime/objects/instance_state/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/protocol_classes/main.py](spec/runtime/objects/protocol_classes/main.py) | Accepted | Recorded stdout |
| [spec/runtime/objects/protocol_rejection/main.py](spec/runtime/objects/protocol_rejection/main.py) | Rejected | Admission error; no output |
| [spec/runtime/objects/saved_methods/main.py](spec/runtime/objects/saved_methods/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/aliased_special_classes/main.py](spec/runtime/records/aliased_special_classes/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass/main.py](spec/runtime/records/dataclass/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_classvar/main.py](spec/runtime/records/dataclass_classvar/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_empty_options/main.py](spec/runtime/records/dataclass_empty_options/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_factory/main.py](spec/runtime/records/dataclass_factory/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_factory_error/main.py](spec/runtime/records/dataclass_factory_error/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_field_default/main.py](spec/runtime/records/dataclass_field_default/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_frozen_write/main.py](spec/runtime/records/dataclass_frozen_write/main.py) | Accepted | FrozenInstanceError (line 9) and recorded stdout |
| [spec/runtime/records/dataclass_hash_failure/main.py](spec/runtime/records/dataclass_hash_failure/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_inherited_fields/main.py](spec/runtime/records/dataclass_inherited_fields/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_init_false/main.py](spec/runtime/records/dataclass_init_false/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_initialization_order/main.py](spec/runtime/records/dataclass_initialization_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_initvar/main.py](spec/runtime/records/dataclass_initvar/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_kw_only/main.py](spec/runtime/records/dataclass_kw_only/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_contracts/main.py](spec/runtime/records/dataclass_option_contracts/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_eq_false/main.py](spec/runtime/records/dataclass_option_eq_false/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_frozen_true/main.py](spec/runtime/records/dataclass_option_frozen_true/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_init_false/main.py](spec/runtime/records/dataclass_option_init_false/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_match_args_false/main.py](spec/runtime/records/dataclass_option_match_args_false/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_order_true/main.py](spec/runtime/records/dataclass_option_order_true/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_repr_false/main.py](spec/runtime/records/dataclass_option_repr_false/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_slots_true/main.py](spec/runtime/records/dataclass_option_slots_true/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/dataclass_option_unsafe_hash/main.py](spec/runtime/records/dataclass_option_unsafe_hash/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/enum_identity/main.py](spec/runtime/records/enum_identity/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/enum_values/main.py](spec/runtime/records/enum_values/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/marker_aliases/main.py](spec/runtime/records/marker_aliases/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/named_tuple/main.py](spec/runtime/records/named_tuple/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/namedtuple_immutable/main.py](spec/runtime/records/namedtuple_immutable/main.py) | Rejected | Admission error; no output |
| [spec/runtime/records/namedtuple_iteration/main.py](spec/runtime/records/namedtuple_iteration/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/namedtuple_operations/main.py](spec/runtime/records/namedtuple_operations/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/namedtuple_slice/main.py](spec/runtime/records/namedtuple_slice/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/object_lifetime/main.py](spec/runtime/records/object_lifetime/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/typed_dict_kwargs/main.py](spec/runtime/records/typed_dict_kwargs/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/typeddict_argument_order/main.py](spec/runtime/records/typeddict_argument_order/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/typeddict_dataclass/main.py](spec/runtime/records/typeddict_dataclass/main.py) | Accepted | Recorded stdout; known gap: capability_error |
| [spec/runtime/records/typeddict_duplicate_arg/main.py](spec/runtime/records/typeddict_duplicate_arg/main.py) | Rejected | Admission error; no output |
| [spec/runtime/records/typeddict_methods/main.py](spec/runtime/records/typeddict_methods/main.py) | Accepted | Recorded stdout |
| [spec/runtime/records/typeddict_missing_key/main.py](spec/runtime/records/typeddict_missing_key/main.py) | Rejected | Admission error; no output |
| [spec/runtime/records/typeddict_optional/main.py](spec/runtime/records/typeddict_optional/main.py) | Accepted | Recorded stdout |
| [spec/runtime/scenarios/aggregation/main.py](spec/runtime/scenarios/aggregation/main.py) | Accepted | Recorded stdout |
| [spec/runtime/scenarios/closure_callback/main.py](spec/runtime/scenarios/closure_callback/main.py) | Accepted | Recorded stdout |
| [spec/runtime/scenarios/resource/main.py](spec/runtime/scenarios/resource/main.py) | Accepted | Recorded stdout |
| [spec/runtime/scenarios/stateful/main.py](spec/runtime/scenarios/stateful/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/builtin_object/main.py](spec/runtime/values/builtin_object/main.py) | Accepted | Recorded stdout; known gap: capability_error |
| [spec/runtime/values/core_values/main.py](spec/runtime/values/core_values/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/float_overflow/main.py](spec/runtime/values/float_overflow/main.py) | Accepted | OverflowError (line 7) and recorded stdout |
| [spec/runtime/values/integer_edges/main.py](spec/runtime/values/integer_edges/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/large_float_boundary/main.py](spec/runtime/values/large_float_boundary/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/none_dictionary_key/main.py](spec/runtime/values/none_dictionary_key/main.py) | Accepted | Recorded stdout; known gap: runtime_error |
| [spec/runtime/values/nonprinting_unicode/main.py](spec/runtime/values/nonprinting_unicode/main.py) | Accepted | Recorded stdout; known gap: success |
| [spec/runtime/values/numeric_interactions/main.py](spec/runtime/values/numeric_interactions/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/numeric_keys/main.py](spec/runtime/values/numeric_keys/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/print_shapes/main.py](spec/runtime/values/print_shapes/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/string_boundaries/main.py](spec/runtime/values/string_boundaries/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/string_index/main.py](spec/runtime/values/string_index/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/string_repr_escapes/main.py](spec/runtime/values/string_repr_escapes/main.py) | Accepted | Recorded stdout |
| [spec/runtime/values/string_slice_zero/main.py](spec/runtime/values/string_slice_zero/main.py) | Accepted | ValueError (line 3) and recorded stdout |
| [spec/runtime/values/zero_division_variants/main.py](spec/runtime/values/zero_division_variants/main.py) | Accepted | Recorded stdout |
