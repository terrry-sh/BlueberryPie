//! Parser golden tests: one-line AST snapshots for every grammar production
//! and error case, plus the `for ... in range(...)` lowering.

use applepie_lexer::lex;
use applepie_parser::{lower_for_loops, parse, ParseErrorKind};

fn parse_ok(src: &str) -> String {
    let tokens = lex(src).unwrap();
    parse(tokens).unwrap().to_string()
}

fn parse_err(src: &str) -> ParseErrorKind {
    let tokens = lex(src).unwrap();
    parse(tokens).unwrap_err().kind
}

fn parse_lowered(src: &str) -> String {
    let tokens = lex(src).unwrap();
    lower_for_loops(parse(tokens).unwrap()).to_string()
}

// -- literals & expressions --------------------------------------------------

#[test]
fn assignment_literals() {
    assert_eq!(parse_ok("x = 1"), "Assign(x, Int(1))");
    assert_eq!(parse_ok("x = 2.5"), "Assign(x, Float(2.5))");
    assert_eq!(parse_ok("x = \"hi\""), "Assign(x, Str(\"hi\"))");
    assert_eq!(parse_ok("x = True"), "Assign(x, Bool(true))");
    assert_eq!(parse_ok("x = False"), "Assign(x, Bool(false))");
    assert_eq!(parse_ok("x = None"), "Assign(x, None)");
    assert_eq!(parse_ok("x = y"), "Assign(x, Name(y))");
}

#[test]
fn arithmetic_precedence() {
    assert_eq!(
        parse_ok("x = 1 + 2 * 3"),
        "Assign(x, Add(Int(1), Mul(Int(2), Int(3))))"
    );
    assert_eq!(
        parse_ok("x = (1 + 2) * 3"),
        "Assign(x, Mul(Add(Int(1), Int(2)), Int(3)))"
    );
    assert_eq!(
        parse_ok("x = 1 + 2 - 3"),
        "Assign(x, Sub(Add(Int(1), Int(2)), Int(3)))"
    );
    assert_eq!(
        parse_ok("x = 8 / 2 * 4"),
        "Assign(x, Mul(Div(Int(8), Int(2)), Int(4)))"
    );
}

#[test]
fn unary_operators() {
    assert_eq!(
        parse_ok("x = -1 + 2"),
        "Assign(x, Add(Neg(Int(1)), Int(2)))"
    );
    assert_eq!(parse_ok("x = - -5"), "Assign(x, Neg(Neg(Int(5))))");
    assert_eq!(
        parse_ok("x = -a * b"),
        "Assign(x, Mul(Neg(Name(a)), Name(b)))"
    );
}

#[test]
fn not_binds_looser_than_comparison() {
    assert_eq!(
        parse_ok("not a == b"),
        "ExprStmt(Not(Eq(Name(a), Name(b))))"
    );
    assert_eq!(
        parse_ok("x = not not True"),
        "Assign(x, Not(Not(Bool(true))))"
    );
}

#[test]
fn boolean_operators() {
    assert_eq!(
        parse_ok("x = a or b and c"),
        "Assign(x, Or(Name(a), And(Name(b), Name(c))))"
    );
    assert_eq!(
        parse_ok("x = (a or b) and c"),
        "Assign(x, And(Or(Name(a), Name(b)), Name(c)))"
    );
    assert_eq!(
        parse_ok("x = a and not b"),
        "Assign(x, And(Name(a), Not(Name(b))))"
    );
    // `and` binds looser than comparison and tighter than `or`.
    assert_eq!(
        parse_ok("x = a < b and c < d"),
        "Assign(x, And(Lt(Name(a), Name(b)), Lt(Name(c), Name(d))))"
    );
}

#[test]
fn conditional_expressions() {
    assert_eq!(
        parse_ok("x = 1 if c else 2"),
        "Assign(x, IfExp(Name(c), Int(1), Int(2)))"
    );
    // else binds left-associative through the chain.
    assert_eq!(
        parse_ok("x = 1 if c else 2 if d else 3"),
        "Assign(x, IfExp(Name(c), Int(1), IfExp(Name(d), Int(2), Int(3))))"
    );
    // Conditional expression binds looser than `or`.
    assert_eq!(
        parse_ok("x = a or b if c else d"),
        "Assign(x, IfExp(Name(c), Or(Name(a), Name(b)), Name(d)))"
    );
}

#[test]
fn comparisons() {
    assert_eq!(parse_ok("x = a < b"), "Assign(x, Lt(Name(a), Name(b)))");
    assert_eq!(parse_ok("x = a != b"), "Assign(x, NotEq(Name(a), Name(b)))");
    assert_eq!(parse_ok("x = a <= b"), "Assign(x, LtEq(Name(a), Name(b)))");
}

#[test]
fn calls() {
    assert_eq!(parse_ok("print(1)"), "ExprStmt(Call(print, [Int(1)]))");
    assert_eq!(
        parse_ok("print(1, \"x\")"),
        "ExprStmt(Call(print, [Int(1), Str(\"x\")]))"
    );
    assert_eq!(parse_ok("print()"), "ExprStmt(Call(print, []))");
    assert_eq!(parse_ok("len(x)"), "ExprStmt(Call(len, [Name(x)]))");
}

#[test]
fn range_is_not_a_regular_call() {
    assert_eq!(
        parse_err("x = range(3)"),
        ParseErrorKind::UnexpectedToken {
            expected: "expression".into(),
            found: applepie_token::TokenKind::Range,
        }
    );
}

// -- statements --------------------------------------------------------------

#[test]
fn expression_statement() {
    assert_eq!(parse_ok("x + 1"), "ExprStmt(Add(Name(x), Int(1)))");
}

#[test]
fn function_definitions() {
    assert_eq!(
        parse_ok("def f(a, b):\n    return a + b"),
        "Def(f, [a, b], [Return(Add(Name(a), Name(b)))])"
    );
    assert_eq!(parse_ok("def f():\n    return"), "Def(f, [], [Return()])");
}

#[test]
fn checked_annotations_lower_to_runtime_bindings() {
    assert_eq!(parse_ok("value: int = 2"), "Assign(value, Int(2))");
    assert_eq!(
        parse_ok("def add(x: int, y: list[int | None]) -> int:\n    return x"),
        "Def(add, [x, y], [Return(Name(x))])"
    );
    assert!(parse_err("value: int")
        .to_string()
        .contains("end of type annotation"));
    assert!(parse_err("def bad(x:):\n    return x")
        .to_string()
        .contains("type annotation"));
    assert!(parse_err("def defaulted(x: int = 1) -> int:\n    return x")
        .to_string()
        .contains("found Eq"));
}

#[test]
fn return_outside_function_is_rejected() {
    assert_eq!(parse_err("return 5"), ParseErrorKind::ReturnOutsideFunction);
    assert_eq!(parse_err("return"), ParseErrorKind::ReturnOutsideFunction);
}

#[test]
fn nested_function_parses() {
    assert_eq!(
        parse_ok("def f():\n    def g():\n        return 1\n    return g()"),
        "Def(f, [], [Def(g, [], [Return(Int(1))]), Return(Call(g, []))])"
    );
}

#[test]
fn lambda_expressions() {
    assert_eq!(parse_ok("x = lambda: 1"), "Assign(x, Lambda([], Int(1)))");
    assert_eq!(
        parse_ok("f = lambda x: x + 1"),
        "Assign(f, Lambda([x], Add(Name(x), Int(1))))"
    );
    assert_eq!(
        parse_ok("f = lambda a, b: a if a > b else b"),
        "Assign(f, Lambda([a, b], IfExp(Gt(Name(a), Name(b)), Name(a), Name(b))))"
    );
    assert_eq!(
        parse_ok("x = (lambda: lambda y: y)"),
        "Assign(x, Lambda([], Lambda([y], Name(y))))"
    );
}

#[test]
fn if_elif_else() {
    let src = "if a:\n    x = 1\nelif b:\n    x = 2\nelse:\n    x = 3";
    assert_eq!(
        parse_ok(src),
        "If(Name(a), [Assign(x, Int(1))], Elif(Name(b), [Assign(x, Int(2))]), Else([Assign(x, Int(3))]))"
    );
}

#[test]
fn if_without_else() {
    assert_eq!(
        parse_ok("if a:\n    x = 1"),
        "If(Name(a), [Assign(x, Int(1))])"
    );
}

#[test]
fn if_same_line_suite() {
    assert_eq!(parse_ok("if x: y = 1"), "If(Name(x), [Assign(y, Int(1))])");
}

#[test]
fn nested_blocks() {
    assert_eq!(
        parse_ok("if a:\n    if b:\n        c = 1"),
        "If(Name(a), [If(Name(b), [Assign(c, Int(1))])])"
    );
}

#[test]
fn while_loop() {
    assert_eq!(
        parse_ok("while x < 10:\n    x = x + 1"),
        "While(Lt(Name(x), Int(10)), [Assign(x, Add(Name(x), Int(1)))])"
    );
}

// -- for loops ---------------------------------------------------------------

#[test]
fn for_range_shapes() {
    assert_eq!(
        parse_ok("for i in range(3):\n    x = 1"),
        "For(i, Int(0), Int(3), [Assign(x, Int(1))])"
    );
    assert_eq!(
        parse_ok("for i in range(1, 3):\n    x = 1"),
        "For(i, Int(1), Int(3), [Assign(x, Int(1))])"
    );
    assert_eq!(
        parse_ok("for i in range(1, 3, 2):\n    x = 1"),
        "For(i, Int(1), Int(3), Int(2), [Assign(x, Int(1))])"
    );
}

#[test]
fn for_requires_range() {
    assert_eq!(
        parse_ok("for i in other(3):\n    x = 1"),
        "ForIn(i, Call(other, [Int(3)]), [Assign(x, Int(1))])"
    );
}

#[test]
fn for_range_arg_count() {
    assert_eq!(
        parse_err("for i in range():\n    x = 1"),
        ParseErrorKind::BadRangeArguments
    );
    assert_eq!(
        parse_err("for i in range(1, 2, 3, 4):\n    x = 1"),
        ParseErrorKind::BadRangeArguments
    );
}

#[test]
fn lowering_basic_for() {
    assert_eq!(
        parse_lowered("for i in range(3):\n    print(i)"),
        "Assign(_t0, Int(0))\n\
         Assign(_t1, Int(3))\n\
         Assign(_t2, Int(1))\n\
         Assign(i, Name(_t0))\n\
         While(Or(And(GtEq(Name(_t2), Int(0)), Lt(Name(i), Name(_t1))), \
         And(Lt(Name(_t2), Int(0)), Gt(Name(i), Name(_t1)))), \
         [ExprStmt(Call(print, [Name(i)])), Assign(i, Add(Name(i), Name(_t2)))])"
    );
}

#[test]
fn lowering_for_with_step() {
    assert_eq!(
        parse_lowered("for i in range(0, 10, 2):\n    x = i"),
        "Assign(_t0, Int(0))\n\
         Assign(_t1, Int(10))\n\
         Assign(_t2, Int(2))\n\
         Assign(i, Name(_t0))\n\
         While(Or(And(GtEq(Name(_t2), Int(0)), Lt(Name(i), Name(_t1))), \
         And(Lt(Name(_t2), Int(0)), Gt(Name(i), Name(_t1)))), \
         [Assign(x, Name(i)), Assign(i, Add(Name(i), Name(_t2)))])"
    );
}

#[test]
fn lowering_temps_avoid_name_collision() {
    assert_eq!(
        parse_lowered("_t0 = 5\nfor i in range(3):\n    x = 1"),
        "Assign(_t0, Int(5))\n\
         Assign(_t1, Int(0))\n\
         Assign(_t2, Int(3))\n\
         Assign(_t3, Int(1))\n\
         Assign(i, Name(_t1))\n\
         While(Or(And(GtEq(Name(_t3), Int(0)), Lt(Name(i), Name(_t2))), \
         And(Lt(Name(_t3), Int(0)), Gt(Name(i), Name(_t2)))), \
         [Assign(x, Int(1)), Assign(i, Add(Name(i), Name(_t3)))])"
    );
}

#[test]
fn lowering_nested_fors() {
    // The inner loop is lowered first, so it claims _t0.._t2 and the outer
    // loop claims _t3.._t5; every temp stays unique.
    let lowered = parse_lowered("for i in range(2):\n    for j in range(2):\n        x = 1");
    assert_eq!(
        lowered,
        "Assign(_t3, Int(0))\n\
         Assign(_t4, Int(2))\n\
         Assign(_t5, Int(1))\n\
         Assign(i, Name(_t3))\n\
         While(Or(And(GtEq(Name(_t5), Int(0)), Lt(Name(i), Name(_t4))), \
         And(Lt(Name(_t5), Int(0)), Gt(Name(i), Name(_t4)))), \
         [Assign(_t0, Int(0)), Assign(_t1, Int(2)), Assign(_t2, Int(1)), Assign(j, Name(_t0)), \
         While(Or(And(GtEq(Name(_t2), Int(0)), Lt(Name(j), Name(_t1))), \
         And(Lt(Name(_t2), Int(0)), Gt(Name(j), Name(_t1)))), [Assign(x, Int(1)), Assign(j, Add(Name(j), Name(_t2)))]), \
         Assign(i, Add(Name(i), Name(_t5)))])"
    );
}

// -- M5: lists, dicts, subscripts, for-in -------------------------------------

#[test]
fn list_literals() {
    assert_eq!(parse_ok("x = []"), "Assign(x, List([]))");
    assert_eq!(
        parse_ok("x = [1, 2, 3]"),
        "Assign(x, List([Int(1), Int(2), Int(3)]))"
    );
    assert_eq!(parse_ok("x = [1, 2,]"), "Assign(x, List([Int(1), Int(2)]))");
    assert_eq!(
        parse_ok("x = [[1], [2]]"),
        "Assign(x, List([List([Int(1)]), List([Int(2)])]))"
    );
}

#[test]
fn dict_literals() {
    assert_eq!(parse_ok("d = {}"), "Assign(d, Dict([]))");
    assert_eq!(
        parse_ok("d = {\"a\": 1}"),
        "Assign(d, Dict([Str(\"a\"): Int(1)]))"
    );
    // Arbitrary key expressions are allowed.
    assert_eq!(
        parse_ok("d = {x + 1: y, 2: 3}"),
        "Assign(d, Dict([Add(Name(x), Int(1)): Name(y), Int(2): Int(3)]))"
    );
}

#[test]
fn subscript_read() {
    assert_eq!(
        parse_ok("y = x[0]"),
        "Assign(y, Subscript(Name(x), Int(0)))"
    );
    assert_eq!(
        parse_ok("y = x[i + 1]"),
        "Assign(y, Subscript(Name(x), Add(Name(i), Int(1))))"
    );
    // Chained subscripts.
    assert_eq!(
        parse_ok("y = m[0][1]"),
        "Assign(y, Subscript(Subscript(Name(m), Int(0)), Int(1)))"
    );
    // Subscript in a call argument and as a list element.
    assert_eq!(
        parse_ok("print(x[0])"),
        "ExprStmt(Call(print, [Subscript(Name(x), Int(0))]))"
    );
    assert_eq!(
        parse_ok("y = [x[0]]"),
        "Assign(y, List([Subscript(Name(x), Int(0))]))"
    );
}

#[test]
fn subscript_assignment() {
    assert_eq!(parse_ok("x[0] = 5"), "Assign(Name(x)[Int(0)], Int(5))");
    assert_eq!(
        parse_ok("d[\"k\"] = 1"),
        "Assign(Name(d)[Str(\"k\")], Int(1))"
    );
    assert_eq!(
        parse_ok("m[0][1] = 5"),
        "Assign(Subscript(Name(m), Int(0))[Int(1)], Int(5))"
    );
}

#[test]
fn for_in_parses() {
    assert_eq!(
        parse_ok("for i in [1, 2]:\n    x = i"),
        "ForIn(i, List([Int(1), Int(2)]), [Assign(x, Name(i))])"
    );
    assert_eq!(
        parse_ok("for k in d:\n    print(k)"),
        "ForIn(k, Name(d), [ExprStmt(Call(print, [Name(k)]))])"
    );
}

#[test]
fn lowering_for_in() {
    // `for x in xs` lowers to the `keys()`/`len`/subscript while loop.
    assert_eq!(
        parse_lowered("for x in xs:\n    print(x)"),
        "Assign(_t0, Call(keys, [Name(xs)]))\n\
         Assign(_t1, Int(0))\n\
         While(Lt(Name(_t1), Call(len, [Name(_t0)])), \
         [Assign(x, Subscript(Name(_t0), Name(_t1))), \
         ExprStmt(Call(print, [Name(x)])), \
         Assign(_t1, Add(Name(_t1), Int(1)))])"
    );
}

#[test]
fn lowering_for_in_nested() {
    // Inner loop claims _t0.._t1, outer claims _t2.._t3.
    let lowered = parse_lowered("for i in xs:\n    for j in ys:\n        x = 1");
    assert_eq!(
        lowered,
        "Assign(_t2, Call(keys, [Name(xs)]))\n\
         Assign(_t3, Int(0))\n\
         While(Lt(Name(_t3), Call(len, [Name(_t2)])), \
         [Assign(i, Subscript(Name(_t2), Name(_t3))), \
         Assign(_t0, Call(keys, [Name(ys)])), Assign(_t1, Int(0)), \
         While(Lt(Name(_t1), Call(len, [Name(_t0)])), \
         [Assign(j, Subscript(Name(_t0), Name(_t1))), \
         Assign(x, Int(1)), \
         Assign(_t1, Add(Name(_t1), Int(1)))]), \
         Assign(_t3, Add(Name(_t3), Int(1)))])"
    );
}

// -- M6: tuples and unpacking -------------------------------------------------

#[test]
fn tuple_literals() {
    assert_eq!(parse_ok("x = (1, 2)"), "Assign(x, Tuple([Int(1), Int(2)]))");
    assert_eq!(parse_ok("x = (1,)"), "Assign(x, Tuple([Int(1)]))");
    assert_eq!(parse_ok("x = ()"), "Assign(x, Tuple([]))");
    assert_eq!(
        parse_ok("x = (1, 2,)"),
        "Assign(x, Tuple([Int(1), Int(2)]))"
    );
    assert_eq!(parse_ok("x = 1, 2"), "Assign(x, Tuple([Int(1), Int(2)]))");
    assert_eq!(
        parse_ok("x = ((1, 2), 3)"),
        "Assign(x, Tuple([Tuple([Int(1), Int(2)]), Int(3)]))"
    );
    // A parenthesized single expression is not a tuple.
    assert_eq!(parse_ok("x = (1)"), "Assign(x, Int(1))");
}

#[test]
fn tuple_unpacking_assignment() {
    assert_eq!(
        parse_ok("a, b = 1, 2"),
        "Assign((a, b), Tuple([Int(1), Int(2)]))"
    );
    assert_eq!(
        parse_ok("a, b = b, a"),
        "Assign((a, b), Tuple([Name(b), Name(a)]))"
    );
    assert_eq!(
        parse_ok("(a, b) = 1, 2"),
        "Assign((a, b), Tuple([Int(1), Int(2)]))"
    );
    assert_eq!(
        parse_ok("a, (b, c) = 1, (2, 3)"),
        "Assign((a, (b, c)), Tuple([Int(1), Tuple([Int(2), Int(3)])]))"
    );
    assert_eq!(parse_ok("x[0] = 1"), "Assign(Name(x)[Int(0)], Int(1))");
}

#[test]
fn multi_value_return() {
    assert_eq!(
        parse_ok("def f():\n    return 1, 2"),
        "Def(f, [], [Return(Tuple([Int(1), Int(2)]))])"
    );
    assert_eq!(
        parse_ok("def f():\n    return (1, 2)"),
        "Def(f, [], [Return(Tuple([Int(1), Int(2)]))])"
    );
}

#[test]
fn for_tuple_target() {
    assert_eq!(
        parse_ok("for a, b in pairs:\n    x = a"),
        "ForIn((a, b), Name(pairs), [Assign(x, Name(a))])"
    );
    assert_eq!(
        parse_ok("for (a, b) in pairs:\n    x = a"),
        "ForIn((a, b), Name(pairs), [Assign(x, Name(a))])"
    );
}

#[test]
fn for_range_tuple_target_rejected() {
    assert_eq!(
        parse_err("for a, b in range(3):\n    x = a"),
        ParseErrorKind::TupleRangeTarget
    );
}

#[test]
fn subscript_in_tuple_target_rejected() {
    assert_eq!(
        parse_err("a, b[0] = 1, 2"),
        ParseErrorKind::SubscriptInTupleTarget
    );
}

#[test]
fn lowering_for_tuple_target() {
    // The tuple target flows through the lowering as the assignment target.
    assert_eq!(
        parse_lowered("for a, b in pairs:\n    x = a"),
        "Assign(_t0, Call(keys, [Name(pairs)]))\n\
         Assign(_t1, Int(0))\n\
         While(Lt(Name(_t1), Call(len, [Name(_t0)])), \
         [Assign((a, b), Subscript(Name(_t0), Name(_t1))), \
         Assign(x, Name(a)), \
         Assign(_t1, Add(Name(_t1), Int(1)))])"
    );
}

// -- M7: in/not in operators --------------------------------------------------

#[test]
fn in_operator_parses() {
    assert_eq!(parse_ok("x in xs"), "ExprStmt(In(Name(x), Name(xs)))");
    assert_eq!(parse_ok("k in d"), "ExprStmt(In(Name(k), Name(d)))");
    assert_eq!(
        parse_ok("x not in ys"),
        "ExprStmt(NotIn(Name(x), Name(ys)))"
    );
    assert_eq!(
        parse_ok("2 in [1, 2, 3]"),
        "ExprStmt(In(Int(2), List([Int(1), Int(2), Int(3)])))"
    );
}

#[test]
fn in_operator_composes_with_other_ops() {
    // `not` binds looser than comparison, so `not x in y` is `not (x in y)`.
    assert_eq!(
        parse_ok("not x in y"),
        "ExprStmt(Not(In(Name(x), Name(y))))"
    );
    assert_eq!(parse_ok("x = a < b"), "Assign(x, Lt(Name(a), Name(b)))");
}

#[test]
fn chained_in_is_rejected() {
    assert_eq!(parse_err("a < b in c"), ParseErrorKind::ChainedComparison);
    assert_eq!(parse_err("x in y in z"), ParseErrorKind::ChainedComparison);
}

// -- error cases -------------------------------------------------------------

#[test]
fn chained_comparison_is_rejected() {
    assert_eq!(parse_err("a < b < c"), ParseErrorKind::ChainedComparison);
}

#[test]
fn missing_operand_is_unexpected_token() {
    assert_eq!(
        parse_err("x = 1 +"),
        ParseErrorKind::UnexpectedToken {
            expected: "expression".into(),
            found: applepie_token::TokenKind::Newline,
        }
    );
}

#[test]
fn trailing_tokens_rejected() {
    assert_eq!(
        parse_err("x = 1 2"),
        ParseErrorKind::UnexpectedToken {
            expected: "end of line".into(),
            found: applepie_token::TokenKind::Int(2),
        }
    );
}

#[test]
fn missing_colon_rejected() {
    assert_eq!(
        parse_err("for i in range(3)\nx = 1"),
        ParseErrorKind::UnexpectedToken {
            expected: "Colon".into(),
            found: applepie_token::TokenKind::Newline,
        }
    );
}

#[test]
fn missing_indent_rejected() {
    assert_eq!(
        parse_err("if x:"),
        ParseErrorKind::UnexpectedEof {
            expected: "indented block".into()
        }
    );
}

#[test]
fn unterminated_block_rejected() {
    assert_eq!(
        parse_err("if x:\n    if y:"),
        ParseErrorKind::UnexpectedToken {
            expected: "indented block".into(),
            found: applepie_token::TokenKind::Dedent(4),
        }
    );
}
