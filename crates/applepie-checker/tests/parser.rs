//! Checker parser tests: golden AST snapshots for the annotated subset
//! (annotations, classes, imports, unions, generics).

use applepie_checker::{
    ast::{CallArg, ParamKind, Stmt},
    parse_checked,
};

fn parse_ok(src: &str) -> String {
    parse_checked(src).unwrap().to_string()
}

#[test]
fn annotated_assign() {
    assert_eq!(parse_ok("x: int = 5"), "AnnAssign(x: int = Int(5))");
    assert_eq!(parse_ok("x: int"), "AnnAssign(x: int)");
    assert_eq!(
        parse_ok("x: int | str = 5"),
        "AnnAssign(x: int | str = Int(5))"
    );
}

#[test]
fn newly_admitted_comparisons_assignments_and_imports_parse() {
    assert_eq!(parse_ok("x is not None\n"), "ExprStmt(IsNot(x, None))");
    assert_eq!(
        parse_ok("1 < x < 5\n"),
        "ExprStmt(CompareChain(Int(1), Lt x, Lt Int(5)))"
    );
    assert_eq!(parse_ok("x = y = 1\n"), "ChainAssign([x, y], Int(1))");
    assert_eq!(parse_ok("x += 1\n"), "AugAssign(x, Add, Int(1))");
    assert_eq!(
        parse_ok("from typing import (\n    List,\n    Dict,\n)\n"),
        "FromImport(typing, [List, Dict])"
    );
}

#[test]
fn finite_statement_and_comprehension_forms_parse() {
    assert_eq!(parse_ok("pass\n"), "Pass");
    assert_eq!(
        parse_ok("a, b = 1, \"x\"\n"),
        "UnpackAssign([a, b], Tuple([Int(1), Str(\"x\")]))"
    );
    assert_eq!(
        parse_ok("(a, b) = (1, 2)\n"),
        "UnpackAssign([a, b], Tuple([Int(1), Int(2)]))"
    );
    assert_eq!(
        parse_ok("[a, b] = (1, 2)\n"),
        "UnpackAssign([a, b], Tuple([Int(1), Int(2)]))"
    );
    assert!(parse_checked("pass = 1\n").is_err());
    assert_eq!(
        parse_ok("a, *rest = (1, 2)\n"),
        "PatternAssign((a, *rest), Tuple([Int(1), Int(2)]))"
    );
    assert_eq!(
        parse_ok("a, (b, c) = (1, (2, 3))\n"),
        "PatternAssign((a, (b, c)), Tuple([Int(1), Tuple([Int(2), Int(3)])]))"
    );
    assert_eq!(
        parse_ok("if n := 1:\n    pass\n"),
        "If(NamedExpr(n, Int(1)), [Pass])"
    );
}

#[test]
fn loop_else_suites_parse() {
    assert_eq!(
        parse_ok("while False:\n    pass\nelse:\n    pass\n"),
        "While(Bool(false), [Pass], Else([Pass]))"
    );
    assert_eq!(
        parse_ok("for item in [1]:\n    pass\nelse:\n    pass\n"),
        "For(item, List([Int(1)]), [Pass], Else([Pass]))"
    );
}

#[test]
fn exception_and_context_suites_parse() {
    assert_eq!(
        parse_ok("raise ValueError('bad')\n"),
        "Raise(Call(ValueError, [Str(\"bad\")]))"
    );
    assert_eq!(parse_ok("raise\n"), "Raise()");
    assert!(parse_checked("raise ValueError('bad') from TypeError('cause')\n").is_ok());
    assert!(parse_checked("with manager as value:\n    pass\n").is_ok());
    assert_eq!(
        parse_ok("with manager as (first, second):\n    pass\n"),
        "With(manager as (first, second), [Pass])"
    );
    assert!(parse_checked("with manager as (only,):\n    pass\n").is_ok());
    assert!(
        parse_checked("with manager as (first, second), other as (third,):\n    pass\n").is_ok()
    );
    assert!(parse_checked("with manager as (first, (second, third)):\n    pass\n").is_ok());
    assert!(parse_checked("with manager as (first, *rest):\n    pass\n").is_ok());
    assert!(parse_checked("with manager as [first, second]:\n    pass\n").is_ok());
    assert!(parse_checked("with manager as *rest:\n    pass\n").is_err());
    assert!(parse_checked("try:\n    pass\nexcept ValueError as error:\n    pass\nelse:\n    pass\nfinally:\n    pass\n").is_ok());
    assert!(parse_checked("try:\n    pass\n").is_err());
}

#[test]
fn subscript_assignment_parses() {
    assert_eq!(
        parse_ok("movie[\"year\"] = 1983"),
        "SubscriptAssign(movie[Str(\"year\")] = Int(1983))"
    );
    // A name-led subscript without `=` remains an expression statement.
    assert_eq!(
        parse_ok("movie[\"year\"]"),
        "ExprStmt(Subscript(movie, Str(\"year\")))"
    );
}

#[test]
fn pep695_type_alias_parses() {
    assert_eq!(
        parse_ok("type Pair[T] = tuple[T, T]"),
        "TypeAlias(Pair[T] = tuple[T, T])"
    );
}

#[test]
fn relative_import_keeps_level_separate_from_suffix() {
    let module = parse_checked(
        "from .point import Point\nfrom ..common.identifiers import Identifier\nfrom . import marker\n",
    )
    .unwrap();
    let Stmt::FromImport { import, .. } = &module.stmts[0] else {
        panic!("expected from import");
    };
    assert_eq!(import.level, 1);
    assert_eq!(import.module.as_deref(), Some("point"));
    let Stmt::FromImport { import, .. } = &module.stmts[1] else {
        panic!("expected from import");
    };
    assert_eq!(import.level, 2);
    assert_eq!(import.module.as_deref(), Some("common.identifiers"));
    let Stmt::FromImport { import, .. } = &module.stmts[2] else {
        panic!("expected from import");
    };
    assert_eq!(import.level, 1);
    assert_eq!(import.module, None);
}

#[test]
fn typed_function() {
    assert_eq!(
        parse_ok("def f(x: int, y: str) -> bool:\n    return True"),
        "Def(f, [x: int, y: str]) -> bool [Return(Bool(true))]"
    );
    // Return type may be omitted (the validator reports AP1003).
    assert_eq!(
        parse_ok("def f(x: int):\n    return x"),
        "Def(f, [x: int]) [Return(x)]"
    );
}

#[test]
fn dataclass_decorator_parses_with_factory_shape_preserved() {
    assert_eq!(
        parse_ok("@dataclass\nclass Point:\n    x: int\n"),
        "@dataclass Class(Point, [AnnAssign(x: int)])"
    );
    let module = parse_checked("@dataclass(frozen=True)\nclass Point:\n    x: int\n").unwrap();
    let Stmt::ClassDef { decorators, .. } = &module.stmts[0] else {
        panic!("expected class");
    };
    assert!(decorators[0].called);
    assert_eq!(decorators[0].args.len(), 1);
}

#[test]
fn complete_parameter_kinds_and_keyword_calls_parse() {
    let module = parse_checked(
        "def f(a: int, /, b: str = \"x\", *args: int, flag: bool, **kw: str) -> str:\n    return b\nf(1, flag=True, extra=\"v\")\n",
    )
    .unwrap();
    let Stmt::FunctionDef { params, .. } = &module.stmts[0] else {
        panic!("expected function");
    };
    assert_eq!(
        params.iter().map(|p| p.kind).collect::<Vec<_>>(),
        [
            ParamKind::PositionalOnly,
            ParamKind::PositionalOrKeyword,
            ParamKind::VarPositional,
            ParamKind::KeywordOnly,
            ParamKind::VarKeyword,
        ]
    );
    assert!(params[1].default.is_some());
    let Stmt::ExprStmt {
        expr: applepie_checker::ast::Expr::Call { args, .. },
        ..
    } = &module.stmts[1]
    else {
        panic!("expected call");
    };
    assert!(matches!(args[0], CallArg::Positional { .. }));
    assert!(matches!(&args[1], CallArg::Keyword { name, .. } if name == "flag"));
    assert!(matches!(&args[2], CallArg::Keyword { name, .. } if name == "extra"));
}

#[test]
fn finite_call_expansion_forms_parse() {
    let module = parse_checked("f(1, *positional, flag=True, **keywords)\n").unwrap();
    let Stmt::ExprStmt {
        expr: applepie_checker::ast::Expr::Call { args, .. },
        ..
    } = &module.stmts[0]
    else {
        panic!("expected call");
    };
    assert!(matches!(args[0], CallArg::Positional { .. }));
    assert!(matches!(args[1], CallArg::Starred { .. }));
    assert!(matches!(args[2], CallArg::Keyword { .. }));
    assert!(matches!(args[3], CallArg::KwStarred { .. }));
}

#[test]
fn invalid_parameter_ordering_and_duplicates_are_rejected() {
    for source in [
        "def f(/, x: int) -> None:\n    return None\n",
        "def f(x: int, /, /) -> None:\n    return None\n",
        "def f(*, *xs: int) -> None:\n    return None\n",
        "def f(**kw: str, x: int) -> None:\n    return None\n",
        "def f(*) -> None:\n    return None\n",
    ] {
        assert!(
            parse_checked(source).is_err(),
            "unexpectedly accepted {source:?}"
        );
    }
}

#[test]
fn generic_and_union_types() {
    assert_eq!(
        parse_ok("x: list[int] = []"),
        "AnnAssign(x: list[int] = List([]))"
    );
    assert_eq!(
        parse_ok("f: Callable[..., int] = None"),
        "AnnAssign(f: Callable[..., int] = None)"
    );
    assert_eq!(
        parse_ok("x: int | str | float = 1"),
        "AnnAssign(x: int | str | float = Int(1))"
    );
}

#[test]
fn class_def() {
    assert_eq!(
        parse_ok("class C:\n    value: int\n"),
        "Class(C, [AnnAssign(value: int)])"
    );
    assert_eq!(
        parse_ok("class P(Protocol):\n    value: int\n"),
        "Class(P(Protocol), [AnnAssign(value: int)])"
    );
}

#[test]
fn imports() {
    assert_eq!(parse_ok("import typing"), "Import(typing)");
    assert_eq!(
        parse_ok("from typing import Final, Protocol"),
        "FromImport(typing, [Final, Protocol])"
    );
    assert_eq!(
        parse_ok("from typing import Final as F"),
        "FromImport(typing, [Final as F])"
    );
}

#[test]
fn aliased_module_import_preserves_the_alias() {
    let module = parse_checked("import storage.backend as backend\n").unwrap();
    let Stmt::Import { names, .. } = &module.stmts[0] else {
        panic!("expected module import");
    };
    assert_eq!(
        names,
        &vec![("storage.backend".into(), Some("backend".into()))]
    );
}

#[test]
fn comma_separated_module_imports_keep_each_binding() {
    assert_eq!(
        parse_ok("import storage as s, storage.backend as backend"),
        "Import(storage as s, storage.backend as backend)"
    );
}

#[test]
fn attribute_access_in_expression() {
    assert_eq!(
        parse_ok("x: int = self.value"),
        "AnnAssign(x: int = Attr(self, value))"
    );
}

#[test]
fn control_flow_parses() {
    let src = "def f(x: int) -> int:\n    if x > 0:\n        return x\n    return 0\n";
    assert_eq!(
        parse_ok(src),
        "Def(f, [x: int]) -> int [If(Gt(x, Int(0)), [Return(x)]); Return(Int(0))]"
    );
}

#[test]
fn lambda_parses() {
    assert_eq!(
        parse_ok("g: Callable[..., int] = lambda x: x + 1"),
        "AnnAssign(g: Callable[..., int] = Lambda([x], Add(x, Int(1))))"
    );
}

#[test]
fn attribute_assignment_parses() {
    assert_eq!(
        parse_ok("class C:\n    value: int\n\n    def __init__(self, v: int) -> None:\n        self.value = v\n"),
        concat!(
            "Class(C, [AnnAssign(value: int); ",
            "Def(__init__, [self, v: int]) -> None ",
            "[AttrAssign(self.value = v)]])"
        )
    );
    // A bare `self.value` expression is not an attribute assignment.
    assert_eq!(
        parse_ok(
            "class C:\n    value: int\n    def get(self) -> int:\n        return self.value\n"
        ),
        "Class(C, [AnnAssign(value: int); Def(get, [self]) -> int [Return(Attr(self, value))]])"
    );
    // Instance targets parse too (M11); resolution is the type checker's job.
    assert_eq!(parse_ok("p.x = 1\n"), "AttrAssign(p.x = Int(1))");
}

#[test]
fn callable_param_list_parses() {
    assert_eq!(
        parse_ok("fn: Callable[[int, str], bool] = None\n"),
        "AnnAssign(fn: Callable[[int, str], bool] = None)"
    );
}

#[test]
fn generic_class_decl_parses() {
    assert_eq!(
        parse_ok("class Box[T]:\n    value: T\n"),
        "Class(Box[T], [AnnAssign(value: T)])"
    );
    assert_eq!(
        parse_ok("class Map[K, V](Protocol):\n    key: K\n"),
        "Class(Map[K, V](Protocol), [AnnAssign(key: K)])"
    );
}

#[test]
fn generic_function_decl_parses() {
    assert_eq!(
        parse_ok("def first[T](xs: list[T]) -> T:\n    return xs[0]"),
        "Def(first[T], [xs: list[T]]) -> T [Return(Subscript(xs, Int(0)))]"
    );
}

#[test]
fn bounded_constrained_and_defaulted_type_params_parse() {
    let module = parse_checked(concat!(
        "class Box[T: float = int]:\n",
        "    value: T\n",
        "def choose[T: (int, str)](x: T) -> T:\n",
        "    return x\n",
    ))
    .unwrap();
    let Stmt::ClassDef {
        type_param_specs, ..
    } = &module.stmts[0]
    else {
        panic!("expected class")
    };
    assert!(type_param_specs[0].bound.is_some());
    assert!(type_param_specs[0].default.is_some());
    let Stmt::FunctionDef {
        type_param_specs, ..
    } = &module.stmts[1]
    else {
        panic!("expected function")
    };
    assert_eq!(type_param_specs[0].constraints.len(), 2);
}

#[test]
fn attribute_calls_parse() {
    assert_eq!(
        parse_ok("class C:\n    value: int\n    def scale(self, f: int) -> int:\n        return f\n    def go(self) -> int:\n        return self.scale(2)\n"),
        concat!(
            "Class(C, [AnnAssign(value: int); ",
            "Def(scale, [self, f: int]) -> int [Return(f)]; ",
            "Def(go, [self]) -> int [Return(Call(Attr(self, scale), [Int(2)]))]])"
        )
    );
    assert_eq!(
        parse_ok("p: Point = Point(1, 2)\nprint(p.move(3, 4))\n"),
        concat!(
            "AnnAssign(p: Point = Call(Point, [Int(1), Int(2)]))\n",
            "ExprStmt(Call(print, [Call(Attr(p, move), [Int(3), Int(4)])]))"
        )
    );
}

#[test]
fn generic_protocol_and_instantiated_base_parse() {
    // M14: a generic protocol declaration and an instantiated base with its
    // type arguments.
    assert_eq!(
        parse_ok("class P[T](Protocol):\n    item: T\n"),
        "Class(P[T](Protocol), [AnnAssign(item: T)])"
    );
    assert_eq!(
        parse_ok("class Box(P[int]):\n    item: int\n"),
        "Class(Box(P[int]), [AnnAssign(item: int)])"
    );
    assert_eq!(
        parse_ok("class Pair[U](Container[U]):\n    item: U\n"),
        "Class(Pair[U](Container[U]), [AnnAssign(item: U)])"
    );
    // Multiple base arguments keep their order.
    assert_eq!(
        parse_ok("class M(Map[int, str]):\n    item: int\n"),
        "Class(M(Map[int, str]), [AnnAssign(item: int)])"
    );
}

#[test]
fn multi_base_lists_parse() {
    // M15: a comma-separated base list; a protocol extends another protocol
    // with the explicit `Protocol` marker alongside it.
    assert_eq!(
        parse_ok("class Seekable(Readable, Protocol):\n    x: int\n"),
        "Class(Seekable(Readable, Protocol), [AnnAssign(x: int)])"
    );
    assert_eq!(
        parse_ok("class Impl(Small, Big):\n    x: int\n"),
        "Class(Impl(Small, Big), [AnnAssign(x: int)])"
    );
    assert_eq!(
        parse_ok("class Seq[U](Container[U], Protocol):\n    x: U\n"),
        "Class(Seq[U](Container[U], Protocol), [AnnAssign(x: U)])"
    );
    // Several instantiated bases keep their argument lists.
    assert_eq!(
        parse_ok("class T(P[int], Q[str, int]):\n    x: int\n"),
        "Class(T(P[int], Q[str, int]), [AnnAssign(x: int)])"
    );
}

fn nested_suite(count: usize, tail: &str) -> String {
    let mut source = String::new();
    for level in 0..count {
        source.push_str(&format!("{}if True:\n", "    ".repeat(level)));
    }
    source.push_str(&format!("{}{tail}\n", "    ".repeat(count)));
    source
}

#[test]
fn default_depth_limits_are_fixed_and_recover_for_normal_input() {
    // These are public behavior boundaries, not values derived from defaults.
    for nesting in [14, 15] {
        assert!(parse_checked(&format!("{}1{}", "(".repeat(nesting), ")".repeat(nesting))).is_ok());
        assert!(parse_checked(&nested_suite(nesting, "1")).is_ok());
    }
    for source in [
        format!("{}1{}", "(".repeat(16), ")".repeat(16)),
        nested_suite(16, "1"),
    ] {
        let diagnostic = parse_checked(&source).unwrap_err().into_diagnostic();
        assert_eq!(diagnostic.code.code(), "AP0001");
        assert_eq!(
            diagnostic.message,
            "parser depth limit exceeded: syntax nesting exceeds 16"
        );
    }
    for depth in [31, 32] {
        assert!(parse_checked(&vec!["1"; depth].join(" + ")).is_ok());
        assert!(parse_checked(&format!("x{}", ".a".repeat(depth - 1))).is_ok());
        assert!(parse_checked(&format!("x: {}", vec!["int"; depth].join(" | "))).is_ok());
    }
    let diagnostic = parse_checked(&vec!["1"; 33].join(" + "))
        .unwrap_err()
        .into_diagnostic();
    assert_eq!(diagnostic.code.code(), "AP0001");
    assert_eq!(
        diagnostic.message,
        "parser depth limit exceeded: expression AST depth exceeds 32"
    );
    assert_eq!(diagnostic.span.line, 1);
    assert_eq!(diagnostic.span.col, 127);
    assert_eq!(diagnostic.span.offset, 126);
    assert!(parse_checked(&nested_suite(15, &["1"; 8].join(" + "))).is_ok());
    let diagnostic = parse_checked(&nested_suite(15, &["1"; 9].join(" + ")))
        .unwrap_err()
        .into_diagnostic();
    assert_eq!(diagnostic.code.code(), "AP0001");
    assert_eq!(
        diagnostic.message,
        "parser depth limit exceeded: combined syntax/expression AST depth exceeds 40"
    );
    assert!(applepie_checker::analyze("value: int = 1 + 2\n")
        .diagnostics
        .is_empty());
}

#[test]
fn depth_limits_survive_a_small_stack_subprocess() {
    const PROBE: &str = "APPLEPIE_PARSER_DEPTH_PROBE";
    if std::env::var_os(PROBE).is_some() {
        std::thread::Builder::new()
            .name("parser-depth-probe".into())
            .stack_size(512 * 1024)
            .spawn(|| {
                let excessive = [
                    format!("{}1{}", "(".repeat(4000), ")".repeat(4000)),
                    vec!["1"; 4000].join(" + "),
                    format!("x{}", ".value".repeat(4000)),
                    format!("f{}", "()".repeat(4000)),
                    format!("x{}", "[0]".repeat(4000)),
                    format!("{}1", "-".repeat(4000)),
                    format!("{}True", "not ".repeat(4000)),
                    format!("{}1", "lambda: ".repeat(4000)),
                    format!("{}1", "1 if True else ".repeat(4000)),
                    format!("x: {}int{}", "list[".repeat(4000), "]".repeat(4000)),
                    format!("x: {}", vec!["int"; 4000].join(" | ")),
                    nested_suite(128, "1"),
                    // A full chain encountered in an already nested suite.
                    nested_suite(14, &vec!["1"; 4000].join(" + ")),
                    nested_suite(15, &vec!["1"; 32].join(" + ")),
                    nested_suite(15, &format!("value: {} = 1", vec!["int"; 32].join(" | "))),
                ];
                for (case, source) in excessive.into_iter().enumerate() {
                    eprintln!("excessive parser case {case}");
                    let analysis = applepie_checker::analyze(&source);
                    assert_eq!(analysis.diagnostics.len(), 1);
                    assert_eq!(analysis.diagnostics[0].code.code(), "AP0001");
                    assert!(analysis.diagnostics[0]
                        .message
                        .starts_with("parser depth limit exceeded:"));
                }
                // Exercise validation, checking, flow, and destruction for
                // accepted inputs right at the limits on the same small stack.
                for (case, source) in [
                    format!("value: int = {}1{}\n", "(".repeat(15), ")".repeat(15)),
                    format!("value: int = {}\n", vec!["1"; 32].join(" + ")),
                    nested_suite(15, &["1"; 8].join(" + ")),
                    format!("value: {} = 1\n", vec!["int"; 32].join(" | ")),
                    "value: int = 1 + 2\n".into(),
                    "values: list[int] = [1, 2, 3]\npart: list[int] = values[1:]\n".into(),
                    "values: list[int] = [1, 2]\nout: list[int] = [x for x in values if x > 0]\n"
                        .into(),
                ]
                .into_iter()
                .enumerate()
                {
                    eprintln!("accepted parser case {case}");
                    let analysis = applepie_checker::analyze(&source);
                    assert!(
                        analysis.diagnostics.is_empty(),
                        "{:?}",
                        analysis.diagnostics
                    );
                }
            })
            .unwrap()
            .join()
            .unwrap();
        return;
    }
    // A stack overflow aborts the child process; it is never caught with
    // catch_unwind and cannot terminate the rest of the regression suite.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "depth_limits_survive_a_small_stack_subprocess",
            "--nocapture",
        ])
        .env(PROBE, "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "probe failed: {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
