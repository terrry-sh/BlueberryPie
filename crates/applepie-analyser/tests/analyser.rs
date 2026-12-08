//! Analyser tests: the M2.md diagnostic list (`E1001`/`E1002`/`E1003`), the
//! hoisting and whole-module free-name rules, and slot/global assertions for
//! successful programs. Full pipeline: lex → parse → for-lowering → analyse.

use applepie_analyser::{
    analyse, analyse_with_bindings, Access, Analysis, DiagnosticCode, Symbols,
};
use applepie_lexer::lex;
use applepie_parser::{lower_for_loops, parse};

fn analyse_src(src: &str) -> Analysis {
    let tokens = lex(src).unwrap();
    let module = lower_for_loops(parse(tokens).unwrap());
    analyse(&module)
}

/// `(code, line, col)` for each diagnostic, in order.
fn diag_locs(src: &str) -> Vec<(DiagnosticCode, u32, u32)> {
    analyse_src(src)
        .diagnostics
        .iter()
        .map(|d| (d.code, d.span.line, d.span.col))
        .collect()
}

fn codes(src: &str) -> Vec<DiagnosticCode> {
    analyse_src(src)
        .diagnostics
        .iter()
        .map(|d| d.code)
        .collect()
}

fn assert_clean(src: &str) -> Symbols {
    let a = analyse_src(src);
    assert_eq!(
        a.diagnostics,
        Vec::new(),
        "expected clean analysis for {src:?}: {:?}",
        a.diagnostics
    );
    a.symbols
}

// -- E1001: unresolved names -------------------------------------------------

#[test]
fn bare_unbound_name() {
    assert_eq!(diag_locs("x"), [(DiagnosticCode::E1001, 1, 1)]);
}

#[test]
fn self_reference_rhs_is_unbound() {
    // The RHS is resolved before the target binds: module-level `x = x`.
    assert_eq!(diag_locs("x = x"), [(DiagnosticCode::E1001, 1, 5)]);
}

#[test]
fn builtin_resolves_but_argument_may_not() {
    assert_eq!(diag_locs("print(x)"), [(DiagnosticCode::E1001, 1, 7)]);
}

#[test]
fn module_load_after_binding_resolves() {
    assert_clean("x = 1\nprint(x)");
}

#[test]
fn function_free_name_unresolved() {
    assert_eq!(
        diag_locs("def f():\n    return missing"),
        [(DiagnosticCode::E1001, 2, 12)]
    );
}

#[test]
fn multiple_diagnostics_are_collected() {
    assert_eq!(
        diag_locs("print(a)\nprint(b)"),
        [(DiagnosticCode::E1001, 1, 7), (DiagnosticCode::E1001, 2, 7),]
    );
}

// -- E1002: duplicate parameters ---------------------------------------------

#[test]
fn duplicate_parameter() {
    // The later declaration is the primary span (col 10 in `def f(a, a):`).
    assert_eq!(
        diag_locs("def f(a, a):\n    return 1"),
        [(DiagnosticCode::E1002, 1, 10)]
    );
}

// -- E1003: read before assignment -------------------------------------------

#[test]
fn function_local_read_before_assignment() {
    // The RHS `x` (col 9) is read before the target binds.
    assert_eq!(
        diag_locs("def f():\n    x = x + 1"),
        [(DiagnosticCode::E1003, 2, 9)]
    );
}

#[test]
fn function_local_return_before_assignment() {
    assert_eq!(
        diag_locs("def f():\n    return x\n    x = 1"),
        [(DiagnosticCode::E1003, 2, 12)]
    );
}

#[test]
fn parameter_is_bound_at_entry() {
    assert_clean("def f(x):\n    return x");
}

#[test]
fn suite_assignment_counts_as_preceding_in_source_order() {
    // Flow-insensitive: an assignment inside a suite binds for what follows.
    assert_clean("def f():\n    if True:\n        x = 1\n    return x");
    // But not for a use that textually precedes the suite.
    assert_eq!(
        diag_locs("def f():\n    if True:\n        print(x)\n    x = 1"),
        [(DiagnosticCode::E1003, 3, 15)]
    );
}

// -- hoisting and whole-module free names ------------------------------------

#[test]
fn hoisted_function_resolves_forward_reference() {
    assert_clean("def f():\n    return g()\ndef g():\n    return 1");
}

#[test]
fn function_free_name_uses_whole_module() {
    // Order-insensitive: `x = 1` appears after the def yet is visible.
    assert_clean("def f():\n    return x\nx = 1");
}

#[test]
fn function_free_name_uses_builtin() {
    assert_clean("def f():\n    return len(x)\nx = 1");
}

#[test]
fn module_load_sees_hoisted_def() {
    assert_clean("print(f())\ndef f():\n    return 1");
}

// -- predeclared bindings (REPL) ---------------------------------------------

#[test]
fn predeclared_bindings_are_visible() {
    let tokens = lex("print(x)").unwrap();
    let module = lower_for_loops(parse(tokens).unwrap());
    let a = analyse(&module);
    assert_eq!(a.diagnostics.len(), 1);
    let b = analyse_with_bindings(&module, &["x".to_string()].into_iter().collect());
    assert_eq!(b.diagnostics, Vec::new());
}

// -- slot and global records for successful programs -------------------------

#[test]
fn module_level_names_are_globals() {
    let syms = assert_clean("x = 1\ny = 2\nprint(x + y)");
    assert_eq!(syms.module.globals, ["x", "y", "print"]);
    assert_eq!(syms.module.resolve("x"), Access::Global(0));
    assert_eq!(syms.module.resolve("print"), Access::Global(2));
    assert!(syms.functions.is_empty());
}

#[test]
fn function_params_and_locals() {
    let syms = assert_clean("def f(a, b):\n    x = a + b\n    return x");
    let f = syms.function("f").unwrap();
    assert_eq!(f.param_count, 2);
    assert_eq!(f.locals, ["a", "b", "x"]);
    assert!(f.globals.is_empty());
    assert_eq!(f.resolve("a"), Access::Local(0));
    assert_eq!(f.resolve("x"), Access::Local(2));
    assert_eq!(syms.module.globals, ["f"]);
}

#[test]
fn free_names_resolve_to_globals_when_bound() {
    let syms = assert_clean("def f():\n    return a + b\na = 1\nb = 2");
    let f = syms.function("f").unwrap();
    assert!(f.locals.is_empty());
    assert_eq!(f.globals, ["a", "b"]);
    assert_eq!(f.resolve("a"), Access::Global(0));
    assert_eq!(f.resolve("b"), Access::Global(1));
}

#[test]
fn nested_block_assignment_is_function_local() {
    let syms = assert_clean("def f():\n    if True:\n        x = 1\n    return x");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["x"]);
    assert_eq!(f.resolve("x"), Access::Local(0));
    assert!(f.globals.is_empty());
}

#[test]
fn per_function_local_counts() {
    let syms = assert_clean("def f(a):\n    x = 1\n    y = 2\ndef g():\n    z = 3");
    let f = syms.function("f").unwrap();
    let g = syms.function("g").unwrap();
    assert_eq!((f.param_count, f.local_count()), (1, 3));
    assert_eq!((g.param_count, g.local_count()), (0, 1));
    assert_eq!(syms.module.globals, ["f", "g"]);
}

#[test]
fn while_loop_names() {
    let syms = assert_clean("def f(n):\n    while n > 0:\n        n = n - 1\n    return n");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["n"]);
    assert!(f.globals.is_empty());
}

#[test]
fn call_names_and_args_are_uses() {
    let syms = assert_clean("def f():\n    print(len(x))\nx = 1");
    let f = syms.function("f").unwrap();
    assert_eq!(f.globals, ["print", "len", "x"]);
}

#[test]
fn module_for_loop_temps_are_globals() {
    let syms = assert_clean("for i in range(3):\n    print(i)");
    assert_eq!(syms.module.globals, ["_t0", "_t1", "_t2", "i", "print"]);
}

#[test]
fn function_for_loop_temps_are_locals() {
    let syms = assert_clean("def f():\n    for i in range(3):\n        x = i\n    return x");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["_t0", "_t1", "_t2", "i", "x"]);
    assert!(f.globals.is_empty());
}

#[test]
fn duplicate_bindings_are_deduplicated() {
    let syms = assert_clean("def f(x):\n    x = x + 1\n    return x");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["x"]);
    assert_eq!(f.local_count(), 1);
    assert!(f.globals.is_empty());
}

#[test]
fn display_snapshot() {
    let syms = assert_clean("def f(a):\n    return a + b\nb = 1\nx = 2\nprint(len(x))");
    let s = syms.to_string();
    assert!(
        s.contains("module: params=0 locals=[] upvalues=[] globals=[f, b, x, print, len]"),
        "{s}"
    );
    assert!(
        s.contains("fn f: params=1 locals=[a] upvalues=[] globals=[b]"),
        "{s}"
    );
}

#[test]
fn unknown_function_lookup_returns_none() {
    let syms = assert_clean("x = 1");
    assert!(syms.function("nope").is_none());
}

#[test]
fn analysis_continues_after_failure() {
    // Both the duplicate parameter and the unresolved return value surface.
    assert_eq!(
        codes("def f(a, a):\n    return missing"),
        [DiagnosticCode::E1002, DiagnosticCode::E1001]
    );
}

// -- M3: nested functions, lambdas, upvalues ----------------------------------

#[test]
fn nested_capture_is_upvalue() {
    let syms = assert_clean(
        "def outer():\n    x = 1\n    def inner():\n        return x\n    return inner",
    );
    // outer = functions[0]; inner = functions[1] (pre-order DFS).
    let outer = &syms.functions[0];
    let inner = &syms.functions[1];
    assert_eq!(outer.name.as_deref(), Some("outer"));
    assert_eq!(outer.parent, None);
    assert!(outer.upvalues.is_empty());
    assert_eq!(inner.name.as_deref(), Some("inner"));
    assert_eq!(inner.parent, Some(0));
    assert_eq!(inner.upvalues, ["x"]);
    assert!(inner.globals.is_empty());
}

#[test]
fn transitive_capture_through_silent_intermediate() {
    // `b` never mentions `x`, yet must forward it to `c`.
    let syms = assert_clean(
        "def a():\n    x = 1\n    def b():\n        def c():\n            return x\n        return c\n    return b",
    );
    assert_eq!(syms.functions[0].name.as_deref(), Some("a"));
    assert_eq!(syms.functions[1].name.as_deref(), Some("b"));
    assert_eq!(syms.functions[2].name.as_deref(), Some("c"));
    assert_eq!(syms.functions[2].parent, Some(1));
    assert_eq!(syms.functions[2].upvalues, ["x"]);
    // The silent intermediate gains the upvalue implicitly.
    assert_eq!(syms.functions[1].upvalues, ["x"]);
    assert!(syms.functions[0].upvalues.is_empty());
}

#[test]
fn nested_unresolved_name_reports_e1001() {
    assert_eq!(
        codes("def a():\n    def b():\n        return missing"),
        [DiagnosticCode::E1001]
    );
}

#[test]
fn nested_local_read_before_assignment_reports_e1003() {
    assert_eq!(
        codes("def a():\n    def b():\n        y = y + 1"),
        [DiagnosticCode::E1003]
    );
}

#[test]
fn nested_def_name_is_enclosing_local() {
    let syms = assert_clean("def outer():\n    def inner():\n        return 1\n    return inner");
    let outer = &syms.functions[0];
    assert!(outer.locals.contains(&"inner".to_string()));
    assert!(outer.upvalues.is_empty());
    assert!(outer.globals.is_empty());
}

#[test]
fn nested_shadowing_is_own_local_not_upvalue() {
    let syms = assert_clean("def outer():\n    x = 1\n    def inner():\n        x = 2\n        return x\n    return inner");
    let inner = &syms.functions[1];
    assert_eq!(inner.locals, ["x"]);
    assert!(inner.upvalues.is_empty());
}

#[test]
fn lambda_captures_upvalue() {
    let syms = assert_clean("def outer():\n    x = 1\n    g = lambda: x\n    return g");
    let lam = &syms.functions[1];
    assert_eq!(lam.name.as_deref(), Some("<lambda>"));
    assert_eq!(lam.parent, Some(0));
    assert_eq!(lam.upvalues, ["x"]);
}

#[test]
fn lambda_duplicate_parameter_reports_e1002() {
    assert_eq!(
        diag_locs("f = lambda a, a: a"),
        [(DiagnosticCode::E1002, 1, 15)]
    );
}

#[test]
fn module_level_lambda_uses_globals() {
    let syms = assert_clean("f = lambda x: x + 1");
    let lam = &syms.functions[0];
    assert_eq!(lam.parent, None);
    assert!(lam.upvalues.is_empty());
    assert_eq!(lam.locals, ["x"]);
    assert_eq!(syms.module.children, [0]);
}

// -- M4: nonlocal/global declarations -----------------------------------------

#[test]
fn nonlocal_binds_enclosing_local_as_upvalue() {
    let syms = assert_clean("def f():\n    x = 1\n    def g():\n        nonlocal x\n        x = 2\n        return x\n    return g");
    let f = syms.function("f").unwrap();
    let g = syms.function("g").unwrap();
    assert_eq!(g.upvalues, ["x"]);
    assert_eq!(f.locals, ["x", "g"]);
    assert_eq!(f.upvalues, Vec::<String>::new());
}

#[test]
fn nonlocal_read_modify_write_is_not_e1003() {
    // The counter pattern: `nonlocal n` makes `n` an upvalue, so
    // `n = n + 1` reads a bound name (no E1003) and stores through the cell.
    assert_clean("def make():\n    n = 0\n    def bump():\n        nonlocal n\n        n = n + 1\n        return n\n    return bump");
}

#[test]
fn nonlocal_through_silent_intermediate() {
    // `middle` never mentions `x`; `inner`'s `nonlocal x` still binds to
    // `outer`'s local and forwards through `middle`.
    let syms = assert_clean(
        "def outer():\n    x = 1\n    def middle():\n        def inner():\n            nonlocal x\n            x = x + 1\n            return x\n        return inner\n    return middle",
    );
    let outer = syms.function("outer").unwrap();
    let middle = syms.function("middle").unwrap();
    let inner = syms.function("inner").unwrap();
    assert_eq!(inner.upvalues, ["x"]);
    assert_eq!(middle.upvalues, ["x"]);
    assert_eq!(outer.upvalues, Vec::<String>::new());
}

#[test]
fn nonlocal_no_enclosing_binding_is_e1004() {
    assert_eq!(
        diag_locs("def f():\n    nonlocal q\n"),
        [(DiagnosticCode::E1004, 2, 5)]
    );
}

#[test]
fn nonlocal_of_own_local_is_e1004() {
    assert_eq!(
        diag_locs("def f():\n    x = 1\n    nonlocal x\n"),
        [(DiagnosticCode::E1004, 3, 5)]
    );
}

#[test]
fn nonlocal_of_param_is_e1004() {
    assert_eq!(
        diag_locs("def f(x):\n    nonlocal x\n"),
        [(DiagnosticCode::E1004, 2, 5)]
    );
}

#[test]
fn nonlocal_of_module_global_is_e1004() {
    // Module bindings do not satisfy `nonlocal` (Python semantics).
    assert_eq!(
        diag_locs("x = 1\ndef f():\n    nonlocal x\n"),
        [(DiagnosticCode::E1004, 3, 5)]
    );
}

#[test]
fn global_declared_name_is_not_a_local() {
    let syms = assert_clean(
        "count = 0\ndef f():\n    global count\n    count = count + 1\n    return count",
    );
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, Vec::<String>::new());
    assert_eq!(f.globals, ["count"]);
    assert_eq!(f.upvalues, Vec::<String>::new());
}

#[test]
fn global_reads_write_module_global() {
    let syms = assert_clean("total = 0\ndef add(n):\n    global total\n    total = total + n\ndef read():\n    global total\n    return total");
    assert_eq!(syms.function("add").unwrap().globals, ["total"]);
    assert_eq!(syms.function("read").unwrap().globals, ["total"]);
}

#[test]
fn global_skips_enclosing_local() {
    // `global x` inside `inner` resolves to the module global, not `outer`'s
    // local `x`.
    let syms = assert_clean("x = 5\ndef outer():\n    x = 1\n    def inner():\n        global x\n        return x\n    return inner");
    let inner = syms.function("inner").unwrap();
    assert_eq!(inner.upvalues, Vec::<String>::new());
    assert_eq!(inner.globals, ["x"]);
}

#[test]
fn global_and_nonlocal_conflict_is_e1005() {
    assert_eq!(
        diag_locs("def f():\n    nonlocal q\n    global q\n"),
        [(DiagnosticCode::E1005, 3, 5)]
    );
}

#[test]
fn global_param_conflict_is_e1005() {
    assert_eq!(
        diag_locs("def f(x):\n    global x\n"),
        [(DiagnosticCode::E1005, 2, 5)]
    );
}

#[test]
fn global_read_of_unbound_name_is_e1001() {
    assert_eq!(
        diag_locs("def f():\n    global y\n    return y\n"),
        [(DiagnosticCode::E1001, 3, 12)]
    );
}

#[test]
fn module_level_global_is_a_noop() {
    assert_clean("global x\nx = 1\nprint(x)");
}

#[test]
fn global_target_does_not_bind_a_local_slot() {
    // `x` is written via `global`, so `f` has no local `x`.
    let syms = assert_clean("x = 0\ndef f():\n    global x\n    x = 2");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, Vec::<String>::new());
    assert_eq!(f.globals, ["x"]);
}

// -- M5: lists, dicts, subscripts, for-in -------------------------------------

#[test]
fn subscript_assignment_resolves_target_but_binds_nothing() {
    // `a[0] = x` reads `a` (a use) and does not create a binding for it.
    let syms = assert_clean("a = [1]\na[0] = 2\nprint(a)");
    assert_eq!(syms.module.globals, ["a", "print"]);
}

#[test]
fn subscript_assignment_unbound_target_is_e1001() {
    assert_eq!(diag_locs("a[0] = 2"), [(DiagnosticCode::E1001, 1, 1)]);
}

#[test]
fn subscript_assignment_unbound_local_is_e1003() {
    assert_eq!(
        diag_locs("def f():\n    x = x[0] + 1"),
        [(DiagnosticCode::E1003, 2, 9)]
    );
}

#[test]
fn subscript_index_is_a_use() {
    // The index expression is read (a name use), not bound.
    let syms = assert_clean("a = [1]\ni = 0\nprint(a[i])");
    assert_eq!(syms.module.globals, ["a", "i", "print"]);
    assert_eq!(
        diag_locs("a = [1]\nprint(a[missing])"),
        [(DiagnosticCode::E1001, 2, 9)]
    );
}

#[test]
fn container_element_names_are_uses() {
    assert_eq!(diag_locs("x = [missing]"), [(DiagnosticCode::E1001, 1, 6)]);
    assert_eq!(
        diag_locs("d = {1: missing}"),
        [(DiagnosticCode::E1001, 1, 9)]
    );
    let syms = assert_clean("a = 1\nx = [a]\nd = {a: a}");
    assert_eq!(syms.module.globals, ["a", "x", "d"]);
}

#[test]
fn new_builtins_never_e1001() {
    // The builtin names themselves resolve (no E1001); only genuinely unbound
    // arguments are flagged.
    assert_clean("xs = []\nd = {}\npush(xs, 1)\npop(xs)\nget(d, \"k\")\nhas(xs, 1)\nkeys(d)");
    assert_eq!(
        diag_locs("push(missing, 1)"),
        [(DiagnosticCode::E1001, 1, 6)]
    );
}
#[test]
fn for_in_iterable_is_a_use() {
    let syms = assert_clean("xs = [1]\nfor x in xs:\n    print(x)");
    assert_eq!(
        syms.module.globals,
        ["xs", "_t0", "keys", "_t1", "len", "x", "print"]
    );
}

#[test]
fn for_in_target_binds_in_scope() {
    let syms = assert_clean("def f(xs):\n    for x in xs:\n        y = x\n    return y");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["xs", "_t0", "_t1", "x", "y"]);
    assert_eq!(f.globals, ["keys", "len"]);
}

// -- M6: tuples and unpacking -------------------------------------------------

#[test]
fn tuple_unpacking_binds_names() {
    let syms = assert_clean("a, b = 1, 2\nprint(a + b)");
    assert_eq!(syms.module.globals, ["a", "b", "print"]);
}

#[test]
fn tuple_unpacking_binds_nested_names() {
    let syms = assert_clean("a, (b, c) = 1, (2, 3)\nprint(a + b + c)");
    assert_eq!(syms.module.globals, ["a", "b", "c", "print"]);
}

#[test]
fn tuple_unpacking_is_function_local() {
    let syms = assert_clean("def f():\n    a, b = 1, 2\n    return a + b");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["a", "b"]);
    assert!(f.globals.is_empty());
}

#[test]
fn tuple_unpacking_rhs_resolves_first() {
    // `a, b = b, a`: the RHS `b, a` is a use before either binds.
    assert_eq!(
        diag_locs("def f():\n    a, b = b, a"),
        [
            (DiagnosticCode::E1003, 2, 12),
            (DiagnosticCode::E1003, 2, 15)
        ]
    );
}

#[test]
fn tuple_expression_names_are_uses() {
    assert_eq!(
        diag_locs("x = (missing, 1)"),
        [(DiagnosticCode::E1001, 1, 6)]
    );
    let syms = assert_clean("a = 1\nx = (a, a)");
    assert_eq!(syms.module.globals, ["a", "x"]);
}

#[test]
fn for_tuple_target_binds_names() {
    let syms = assert_clean("pairs = [(1, 2)]\nfor a, b in pairs:\n    print(a + b)");
    assert_eq!(
        syms.module.globals,
        ["pairs", "_t0", "keys", "_t1", "len", "a", "b", "print"]
    );
}

#[test]
fn subscript_in_tuple_target_is_a_load() {
    // `x[i], y = ...` is rejected at parse time, so the analyser never sees
    // it; a subscript *assignment* target still loads its obj/index.
    assert_eq!(
        diag_locs("a = [1]\nmissing[0] = 2"),
        [(DiagnosticCode::E1001, 2, 1)]
    );
}

// -- accepted subset: literals and containers ----------------------------------

#[test]
fn scalar_literals_bind_no_names() {
    // Every literal kind the subset accepts; none of them is a name use.
    let syms = assert_clean("i = 1\nf = 1.5\ns = \"hi\"\nb = True\nn = None");
    assert_eq!(syms.module.globals, ["i", "f", "s", "b", "n"]);
}

#[test]
fn empty_and_nested_containers_are_self_contained() {
    let syms = assert_clean(
        "xs = []\nd = {}\ngrid = [[1, 2], [3]]\ncfg = {\"a\": {\"b\": 1}}\nx = grid[0][1]\ny = cfg[\"a\"][\"b\"]",
    );
    assert_eq!(syms.module.globals, ["xs", "d", "grid", "cfg", "x", "y"]);
}

#[test]
fn one_tuple_and_multi_tuple_bind_nothing_extra() {
    // `(1,)` is a tuple; `(x)` would not be (parser-level), so only the
    // trailing-comma form appears here.
    let syms = assert_clean("one = (1,)\ntwo = (1, 2)");
    assert_eq!(syms.module.globals, ["one", "two"]);
}

// -- accepted subset: operators -------------------------------------------------

#[test]
fn unary_operands_are_uses() {
    assert_eq!(diag_locs("neg = -missing"), [(DiagnosticCode::E1001, 1, 8)]);
    assert_eq!(
        diag_locs("flag = not missing"),
        [(DiagnosticCode::E1001, 1, 12)]
    );
    let syms = assert_clean("a = 1\nneg = -a\nflag = not a");
    assert_eq!(syms.module.globals, ["a", "neg", "flag"]);
}

#[test]
fn all_four_arithmetic_operators() {
    let syms = assert_clean("a = 1\nb = 2\ns = a + b\nd = a - b\np = a * b\nq = a / b");
    assert_eq!(syms.module.globals, ["a", "b", "s", "d", "p", "q"]);
}

#[test]
fn boolean_operands_are_uses_left_to_right() {
    assert_eq!(
        diag_locs("b = missing or a"),
        [
            (DiagnosticCode::E1001, 1, 5),
            (DiagnosticCode::E1001, 1, 16)
        ]
    );
    // `and` binds tighter than `or`: three operands, three uses.
    assert_eq!(
        diag_locs("b = c and missing or a"),
        [
            (DiagnosticCode::E1001, 1, 5),
            (DiagnosticCode::E1001, 1, 11),
            (DiagnosticCode::E1001, 1, 22)
        ]
    );
    let syms = assert_clean(
        "a = True\nb = False\nc = True\nboth = a and b\neither = a or b\ncombo = a and b or c",
    );
    assert_eq!(
        syms.module.globals,
        ["a", "b", "c", "both", "either", "combo"]
    );
}

#[test]
fn all_six_comparison_operators() {
    let syms = assert_clean(
        "a = 1\nb = 2\neq = a == b\nne = a != b\nlt = a < b\nle = a <= b\ngt = a > b\nge = a >= b",
    );
    assert_eq!(
        syms.module.globals,
        ["a", "b", "eq", "ne", "lt", "le", "gt", "ge"]
    );
}

#[test]
fn membership_tests_are_uses() {
    assert_eq!(diag_locs("ok = 1 in xs"), [(DiagnosticCode::E1001, 1, 11)]);
    assert_eq!(
        diag_locs("ok = 1 not in xs"),
        [(DiagnosticCode::E1001, 1, 15)]
    );
    let syms = assert_clean("xs = [1]\nok = 1 in xs\nmiss = 1 not in xs");
    assert_eq!(syms.module.globals, ["xs", "ok", "miss"]);
}

// -- conditional expression (`then if cond else else_`) --------------------------

#[test]
fn ifexp_parts_are_uses_in_cond_then_else_order() {
    // Walk order is condition first, then branches — hence flag@10 before
    // missing@20.
    assert_eq!(
        diag_locs("x = 1 if flag else missing"),
        [
            (DiagnosticCode::E1001, 1, 10),
            (DiagnosticCode::E1001, 1, 20)
        ]
    );
    let syms = assert_clean("flag = True\nm = 1 if flag else 2");
    assert_eq!(syms.module.globals, ["flag", "m"]);
}

#[test]
fn ifexp_rhs_resolves_before_target_binds() {
    // `v` inside the RHS is an unresolved load (the target has not bound
    // yet), reported after the condition's own failure.
    assert_eq!(
        diag_locs("v = v if flag else 0"),
        [
            (DiagnosticCode::E1001, 1, 10),
            (DiagnosticCode::E1001, 1, 5)
        ]
    );
}

// -- if / elif / else statements -------------------------------------------------

#[test]
fn module_elif_chain_bindings_visible_afterwards() {
    assert_clean("if True:\n    x = 1\nelif False:\n    x = 2\nelif False:\n    x = 3\nelse:\n    x = 4\nprint(x)");
}

#[test]
fn function_elif_chain_shares_one_local_across_arms() {
    let syms = assert_clean(
        "def grade(s):\n    if s >= 90:\n        g = \"A\"\n    elif s >= 80:\n        g = \"B\"\n    else:\n        g = \"F\"\n    return g",
    );
    let f = syms.function("grade").unwrap();
    assert_eq!(f.param_count, 1);
    assert_eq!(f.locals, ["s", "g"]);
    assert!(f.globals.is_empty());
}

// -- while statements -------------------------------------------------------------

#[test]
fn module_while_countdown_is_order_sensitive() {
    assert_clean("n = 3\nwhile n > 0:\n    n = n - 1\nprint(n)");
    // The body reads `n` twice before any binding: once in the condition,
    // once in the assignment's own RHS.
    assert_eq!(
        diag_locs("while n > 0:\n    n = n - 1"),
        [(DiagnosticCode::E1001, 1, 7), (DiagnosticCode::E1001, 2, 9)]
    );
}

// -- for ... in range(...) loops ---------------------------------------------------

#[test]
fn range_loop_forms_add_lowered_temps_and_bind_target() {
    let syms = assert_clean(
        "def f(n):\n    total = 0\n    for i in range(0, n, 2):\n        total = total + i\n    return total",
    );
    let f = syms.function("f").unwrap();
    // The lowering pass introduces `_t0.._t2`; the loop target joins them.
    assert_eq!(f.locals, ["n", "total", "_t0", "_t1", "_t2", "i"]);
    assert!(f.globals.is_empty());
}

#[test]
fn module_range_accumulator_needs_a_prior_binding() {
    // Module loads are order-sensitive, so the accumulator must be bound
    // before the loop reads it.
    assert_clean("total = 0\nfor i in range(3):\n    total = total + i\nprint(total)");
    assert_eq!(
        diag_locs("for i in range(3):\n    total = total + i"),
        [(DiagnosticCode::E1001, 2, 13)]
    );
}

// -- calls -------------------------------------------------------------------------

#[test]
fn unknown_call_name_and_args_report_separately() {
    assert_eq!(
        diag_locs("map(xs)"),
        [(DiagnosticCode::E1001, 1, 1), (DiagnosticCode::E1001, 1, 5)]
    );
}

#[test]
fn builtin_surface_is_exactly_the_seven_names() {
    assert_clean(
        "xs = []\nd = {}\nprint(len(xs))\npush(xs, 1)\npop(xs)\nget(d, \"k\")\nhas(d, \"k\")\nkeys(d)",
    );
}

#[test]
fn builtins_can_be_shadowed_at_module_level() {
    let syms = assert_clean("len = 5\nprint(len)");
    assert_eq!(syms.module.globals, ["len", "print"]);
}

#[test]
fn builtin_shadow_is_function_local() {
    let syms = assert_clean("def f(xs):\n    len = 3\n    return len(xs)");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["xs", "len"]);
    assert!(f.globals.is_empty());
}

#[test]
fn hoisted_def_satisfies_call_before_its_definition() {
    assert_clean("run()\ndef run():\n    print(1)");
}

// -- lambda extras -------------------------------------------------------------------

#[test]
fn lambda_can_capture_another_lambdas_binding() {
    let syms = assert_clean(
        "def compose():\n    inc = lambda x: x + 1\n    twice = lambda x: inc(inc(x))\n    return twice",
    );
    let outer = &syms.functions[0];
    let inc_lam = &syms.functions[1];
    let twice = &syms.functions[2];
    assert_eq!(
        (inc_lam.name.as_deref(), twice.name.as_deref()),
        (Some("<lambda>"), Some("<lambda>"))
    );
    assert_eq!(twice.parent, Some(0));
    assert_eq!(twice.upvalues, ["inc"]);
    assert_eq!(outer.locals, ["inc", "twice"]);
    assert!(outer.upvalues.is_empty());
}

#[test]
fn nested_lambda_forwards_upvalue_through_parent_lambda() {
    let syms = assert_clean("def outer():\n    x = 1\n    g = lambda: (lambda: x)\n    return g");
    let mid = &syms.functions[1];
    let inner = &syms.functions[2];
    assert_eq!(inner.parent, Some(1));
    assert_eq!(inner.upvalues, ["x"]);
    // The outer lambda never mentions `x` yet forwards it.
    assert_eq!(mid.upvalues, ["x"]);
    assert!(mid.locals.is_empty());
}

#[test]
fn lambda_param_shadows_enclosing_local() {
    let syms = assert_clean("def outer():\n    x = 1\n    g = lambda x: x + 1\n    return g");
    let lam = &syms.functions[1];
    assert_eq!(lam.locals, ["x"]);
    assert!(lam.upvalues.is_empty());
}

// -- upvalues are exempt from E1003 ----------------------------------------------------

#[test]
fn upvalue_read_before_any_textual_assignment_is_clean() {
    // E1003 applies only to a function's *own* locals; enclosing bindings are
    // visible regardless of source order (`x` is assigned after `inner`).
    let syms = assert_clean(
        "def outer():\n    def inner():\n        t = x\n        t = t * 2\n        return t\n    x = 1\n    return inner",
    );
    let inner = syms.function("inner").unwrap();
    assert_eq!(inner.upvalues, ["x"]);
    let outer = syms.function("outer").unwrap();
    assert_eq!(outer.locals, ["inner", "x"]);
}

// -- declaration lists -------------------------------------------------------------------

#[test]
fn global_and_nonlocal_lists_cover_every_name() {
    let syms = assert_clean(
        "a = 0\nb = 0\ndef f():\n    global a, b\n    a = a + b\ndef make():\n    x = 1\n    y = 2\n    def g():\n        nonlocal x, y\n        x = x + y\n        y = y + x\n        return x + y\n    return g",
    );
    assert_eq!(syms.function("f").unwrap().globals, ["a", "b"]);
    let g = syms.function("g").unwrap();
    assert_eq!(g.upvalues, ["x", "y"]);
}

// -- bare and multiple returns -----------------------------------------------------------

#[test]
fn bare_return_and_multiple_returns_are_accepted() {
    assert_clean("def sign(n):\n    if n < 0:\n        return -1\n    if n > 0:\n        return 1\n    return");
}

// -- subset boundaries enforced upstream of analysis --------------------------------------

#[test]
fn range_outside_for_header_never_reaches_the_analyser() {
    // `range` is restricted to `for` headers at parse time; it is therefore
    // deliberately absent from the analyser's builtin set.
    let tokens = lex("x = range(3)").unwrap();
    assert!(parse(tokens).is_err());
}

#[test]
fn chained_comparisons_never_reach_the_analyser() {
    let tokens = lex("1 < x < 9").unwrap();
    assert!(parse(tokens).is_err());
}

#[test]
fn module_level_return_and_nonlocal_never_reach_the_analyser() {
    assert!(parse(lex("return 1").unwrap()).is_err());
    assert!(parse(lex("nonlocal q").unwrap()).is_err());
}

#[test]
fn no_attribute_access_or_method_calls() {
    // Calls are name-only: `obj.method()` has no grammar rule.
    assert!(parse(lex("obj.method()").unwrap()).is_err());
}

#[test]
fn no_augmented_assignment_operators() {
    // `+=` and friends do not exist; write `x = x + 1`.
    assert!(parse(lex("x = 1\nx += 1").unwrap()).is_err());
}

#[test]
fn no_del_import_class_try_statements() {
    assert!(parse(lex("x = 1\ndel x").unwrap()).is_err());
    assert!(parse(lex("import os").unwrap()).is_err());
    assert!(parse(lex("from os import path").unwrap()).is_err());
    assert!(parse(lex("class C:\n    x = 1").unwrap()).is_err());
    assert!(parse(lex("try:\n    x = 1\nexcept:\n    x = 2").unwrap()).is_err());
}

#[test]
fn no_keyword_default_or_star_parameters() {
    // Parameters are plain identifiers: no defaults, keywords, or varargs.
    assert!(parse(lex("def f(a=1):\n    return a").unwrap()).is_err());
    assert!(parse(lex("print(x=1)").unwrap()).is_err());
    assert!(parse(lex("def f(*args):\n    return args").unwrap()).is_err());
}

#[test]
fn no_comprehensions_or_fstrings() {
    assert!(parse(lex("ys = [x for x in xs]").unwrap()).is_err());
    // An f-string lexes as a plain Str token (body taken verbatim), but the
    // leading `f` identifier is not part of the grammar.
    assert!(parse(lex("s = f\"{x}\"").unwrap()).is_err());
}

#[test]
fn no_statement_separators() {
    // One statement per line: `;` is rejected by the lexer itself.
    assert!(lex("a = 1;b = 2").is_err());
}

#[test]
fn loop_control_is_rejected_by_the_runtime_parser() {
    // The shared lexer recognizes loop control for the checked subset. The
    // runtime parser still rejects it; `pass` remains an unresolved name.
    let tokens = lex("if True:\n    pass").unwrap();
    let module = lower_for_loops(parse(tokens).unwrap());
    let a = analyse(&module);
    assert_eq!(
        a.diagnostics
            .iter()
            .map(|d| (d.code, d.span.line, d.span.col))
            .collect::<Vec<_>>(),
        [(DiagnosticCode::E1001, 2, 5)]
    );
    assert!(parse(lex("while True:\n    break").unwrap()).is_err());
    assert!(parse(lex("while True:\n    continue").unwrap()).is_err());
}

// -- accepted surface: lexical trivia and literal forms --------------------------------------

#[test]
fn empty_and_comment_only_programs_are_clean() {
    let syms = assert_clean("");
    assert!(syms.module.globals.is_empty());
    assert!(syms.functions.is_empty());
    let syms = assert_clean("# nothing here\n# still nothing");
    assert!(syms.module.globals.is_empty());
}

#[test]
fn float_literal_forms_are_accepted() {
    let syms = assert_clean("a = 1e5\nb = 1.\nc = .5");
    assert_eq!(syms.module.globals, ["a", "b", "c"]);
}

#[test]
fn integer_forms_beyond_decimal_are_accepted() {
    // Hex, binary, octal, and `_` separators follow Python's lexical
    // grammar (typing-spec conformance tests use `0x` forms throughout).
    assert!(parse(lex("x = 0x10").unwrap()).is_ok());
    assert!(parse(lex("x = 1_000").unwrap()).is_ok());
    assert!(parse(lex("x = 0b101").unwrap()).is_ok());
    assert!(parse(lex("x = 0o17").unwrap()).is_ok());
}

#[test]
fn string_escapes_and_string_arithmetic_are_accepted() {
    let syms = assert_clean("s = \"a\\nb\\\"c\"\nt = \"\"\nu = s + t\nv = s * 3");
    assert_eq!(syms.module.globals, ["s", "t", "u", "v"]);
}

#[test]
fn identifiers_are_ascii_only() {
    assert!(lex("café = 1").is_err());
}

#[test]
fn accepted_expression_shorthands() {
    // Empty tuple, negative literal index, parenthesized grouping, tuple
    // dict keys, trailing comma in a call, truthy (non-comparison)
    // conditions, and `elif` without `else`.
    assert_clean("t = ()");
    assert_clean("xs = [1]\ny = xs[-1]");
    assert_clean("a = 1\nb = 2\nc = (a + b) * 2");
    assert_clean("d = {(1, 2): \"a\"}");
    assert_clean("print(1,)");
    assert_clean("flag = True\nif flag:\n    x = 1\nelif False:\n    x = 2");
}

// -- rejected operators and syntax (lexer level) -----------------------------------------------

#[test]
fn modulo_is_arithmetic_but_bitwise_operators_are_not() {
    // Integer modulo is admitted. The shared lexer recognizes set operators
    // for the checked subset, but the runtime parser rejects them.
    assert_clean("x = 7 % 2");
    assert!(parse(lex("x = 1 ^ 2").unwrap()).is_err());
    assert!(parse(lex("x = 1 & 2").unwrap()).is_err());
    assert!(parse(lex("x = 1 | 2").unwrap()).is_err());
}

// -- rejected operators and syntax (parser level) ------------------------------------------------

#[test]
fn no_slice_power_floordiv_shift_is_walrus() {
    // Each has a dedicated rejection point in the grammar.
    assert!(parse(lex("xs = [1]\ny = xs[0:2]").unwrap()).is_err()); // slice
    assert!(parse(lex("x = 2 ** 8").unwrap()).is_err()); // power
    assert!(parse(lex("x = 7 // 2").unwrap()).is_err()); // floor division
    assert!(parse(lex("x = 1 << 2").unwrap()).is_err()); // shift
    assert!(parse(lex("b = 1 is 1").unwrap()).is_err()); // identity
    assert!(parse(lex("if (n := 1) > 0:\n    n = 2").unwrap()).is_err()); // walrus
}

#[test]
fn no_set_literals_or_chained_assignment() {
    // `{1}` is not a set: braces require key/value pairs.
    assert!(parse(lex("s = {1}").unwrap()).is_err());
    // Assignment targets are exactly one per statement.
    assert!(parse(lex("x = y = 1").unwrap()).is_err());
}

#[test]
fn keywords_cannot_be_names() {
    // Literals and statement keywords cannot be assigned, used as parameter
    // names, or used as plain variables.
    assert!(parse(lex("True = 1").unwrap()).is_err());
    assert!(parse(lex("None = 1").unwrap()).is_err());
    assert!(parse(lex("def f(lambda):\n    return lambda").unwrap()).is_err());
    assert!(parse(lex("global = 1").unwrap()).is_err());
}

// -- scope edges: hoisting inside suites, rebinding, shadowing ------------------------------

#[test]
fn def_inside_module_suite_is_still_hoisted() {
    // Hoisting collects `def` names through if/while suites, so the call
    // below resolves even though the def is conditional.
    assert_clean("if True:\n    def f():\n        return 1\nprint(f())");
}

#[test]
fn def_name_can_be_rebound_as_a_variable() {
    assert_clean("def f():\n    return 1\nf = 2\nprint(f)");
}

#[test]
fn duplicate_def_names_are_accepted_first_wins_lookup() {
    // The analyser does not reject a redefinition; `Symbols::function` finds
    // the first scope registered under that name.
    let syms = assert_clean("def f():\n    return 1\ndef f():\n    return 2");
    assert_eq!(syms.functions.len(), 2);
    assert_eq!(syms.function("f").unwrap().param_count, 0);
}

#[test]
fn local_assignment_shadows_a_global_without_registering_it() {
    let syms = assert_clean("x = 1\ndef f():\n    x = 2\n    return x");
    let f = syms.function("f").unwrap();
    assert_eq!(f.locals, ["x"]);
    assert!(f.globals.is_empty());
}

// -- deeper closure shapes -------------------------------------------------------------------

#[test]
fn three_level_capture_with_silent_middle_still_resolves() {
    let syms = assert_clean(
        "def o():\n    x = 1\n    def m():\n        def i():\n            return x\n        return i()\n    return m",
    );
    assert_eq!(syms.functions[1].upvalues, ["x"]);
    assert_eq!(syms.functions[2].upvalues, ["x"]);
    assert!(syms.functions[0].upvalues.is_empty());
}

#[test]
fn sibling_def_capture_is_an_upvalue_of_the_capturer_only() {
    // `main` captures its sibling `helper` — an upvalue for `main`, nothing
    // extra for `helper`.
    let syms = assert_clean(
        "def outer():\n    def helper():\n        return 1\n    def main():\n        return helper()\n    return main",
    );
    let outer = &syms.functions[0];
    let helper = &syms.functions[1];
    let main = &syms.functions[2];
    assert_eq!(main.upvalues, ["helper"]);
    assert!(helper.upvalues.is_empty());
    assert_eq!(outer.locals, ["helper", "main"]);
}

#[test]
fn triple_duplicate_parameters_report_each_extra() {
    assert_eq!(
        diag_locs("def f(a, a, a):\n    return a"),
        [
            (DiagnosticCode::E1002, 1, 10),
            (DiagnosticCode::E1002, 1, 13)
        ]
    );
}

#[test]
fn lambda_inside_container_literal_is_a_child_scope() {
    let syms = assert_clean("fs = [lambda x: x]\ndef g():\n    h = fs[0]\n    return h(1)");
    let lam = &syms.functions[0];
    assert_eq!(lam.name.as_deref(), Some("<lambda>"));
    assert_eq!(lam.parent, None); // defined at module level
    assert_eq!(lam.locals, ["x"]);
}

#[test]
fn double_negation_and_not_not_are_accepted() {
    assert_clean("x = 1\ny = --x\nz = not not x");
}

#[test]
fn comments_and_blank_lines_do_not_affect_analysis() {
    assert_clean("# hi\n\n\nx = 1  # trailing\n\nprint(x)");
}

// -- the whole accepted surface at once -----------------------------------------------------

// -- the whole accepted surface at once -----------------------------------------------------

#[test]
fn kitchen_sink_program_is_clean() {
    // Dict literal + subscript store, name-only calls over the seven
    // builtins, closures reading module globals, while, lowered for-in, and
    // a conditional expression in one compliant program.
    assert_clean(
        "limit = 3\ncounts = {\"a\": 0}\n\ndef bump(name):\n    counts[name] = get(counts, name) + 1\n\ndef label(n):\n    return \"high\" if n >= limit else \"low\"\n\ni = 0\nwhile i < limit:\n    bump(\"a\")\n    i = i + 1\n\nfor k in keys(counts):\n    print(k, label(counts[k]))",
    );
}
