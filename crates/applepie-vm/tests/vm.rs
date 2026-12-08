//! VM end-to-end tests: the full pipeline (lex → parse → lower → analyse →
//! compile → run) executed and checked against expected output or errors.

use applepie_analyser::analyse;
use applepie_compiler::compile;
use applepie_lexer::lex;
use applepie_parser::{lower_for_loops, parse};
use applepie_vm::{Value, Vm, VmError, VmErrorKind};

fn run(src: &str) -> Result<String, VmError> {
    let tokens = lex(src).unwrap();
    let module = lower_for_loops(parse(tokens).unwrap());
    let analysis = analyse(&module);
    let program = compile(&module, &analysis.symbols).unwrap();
    let mut vm = Vm::new();
    vm.run_module(&program)?;
    Ok(vm.output().to_string())
}

fn call(src: &str, name: &str, args: Vec<Value>) -> Result<Value, VmError> {
    let tokens = lex(src).unwrap();
    let module = lower_for_loops(parse(tokens).unwrap());
    let analysis = analyse(&module);
    let program = compile(&module, &analysis.symbols).unwrap();
    let mut vm = Vm::new();
    vm.run_module(&program)?;
    vm.call_function(name, args)
}

fn expect_error(src: &str, kind: VmErrorKind) {
    match run(src) {
        Err(VmError { kind: got, .. }) => assert_eq!(got, kind, "for {src:?}"),
        Ok(out) => panic!("expected error {kind:?}, got output {out:?} for {src:?}"),
    }
}

// -- arithmetic --------------------------------------------------------------

#[test]
fn integer_arithmetic() {
    assert_eq!(run("print(1 + 2)").unwrap(), "3\n");
    assert_eq!(run("print(10 - 3)").unwrap(), "7\n");
    assert_eq!(run("print(6 * 7)").unwrap(), "42\n");
}

#[test]
fn integer_modulo_uses_python_remainder_sign() {
    assert_eq!(run("print(7 % 3, -7 % 3, 7 % -3)").unwrap(), "1 2 -2\n");
    expect_error("print(7 % 0)", VmErrorKind::ZeroDivisionError);
}

#[test]
fn division_is_float() {
    assert_eq!(run("print(7 / 2)").unwrap(), "3.5\n");
    assert_eq!(run("print(8 / 4)").unwrap(), "2.0\n");
}

#[test]
fn mixed_int_float_promotion() {
    assert_eq!(run("print(1 + 2.5)").unwrap(), "3.5\n");
    assert_eq!(run("print(2.5 * 4)").unwrap(), "10.0\n");
    assert_eq!(run("print(10 - 2.5)").unwrap(), "7.5\n");
}

#[test]
fn unary_ops() {
    assert_eq!(run("print(-5)").unwrap(), "-5\n");
    assert_eq!(run("print(not 0)").unwrap(), "True\n");
    assert_eq!(run("print(not \"\")").unwrap(), "True\n");
    assert_eq!(run("print(not 5)").unwrap(), "False\n");
    assert_eq!(run("print(not None)").unwrap(), "True\n");
}

#[test]
fn string_concat() {
    assert_eq!(run("print(\"a\" + \"b\")").unwrap(), "ab\n");
    assert_eq!(run("print(len(\"hello\"))").unwrap(), "5\n");
    assert_eq!(run("print(len(\"é💡\"))").unwrap(), "2\n");
}

#[test]
fn integer_arithmetic_remains_exact_past_i64() {
    assert_eq!(
        run("x = 9223372036854775807 + 1\nprint(x, x * 2, -x, x % 3)").unwrap(),
        "9223372036854775808 18446744073709551616 -9223372036854775808 2\n"
    );
}

#[test]
fn integer_float_comparisons_do_not_round_the_integer() {
    assert_eq!(
        run("x = 9223372036854775807 + 1\ny = 9223372036854775807 + 0.0\nprint(x == y, 9223372036854775807 == y, x > y)").unwrap(),
        "True False False\n"
    );
}

#[test]
fn multiline_triple_quoted_string_runs() {
    assert_eq!(
        run("print('''first\nsecond''')").unwrap(),
        "first\nsecond\n"
    );
}

#[test]
fn print_format() {
    assert_eq!(
        run("print(\"a\", 1, 2.5, True, None)").unwrap(),
        "a 1 2.5 True None\n"
    );
    assert_eq!(run("print()").unwrap(), "\n");
}

// -- boolean operators & conditional expressions -----------------------------

#[test]
fn and_or_yield_operands() {
    assert_eq!(run("print(0 and 1)").unwrap(), "0\n");
    assert_eq!(run("print(1 and 2)").unwrap(), "2\n");
    assert_eq!(run("print(\"a\" and \"b\")").unwrap(), "b\n");
    assert_eq!(run("print(\"\" or \"fallback\")").unwrap(), "fallback\n");
    assert_eq!(run("print(1 or 2)").unwrap(), "1\n");
    assert_eq!(run("print(0 or \"d\")").unwrap(), "d\n");
    assert_eq!(run("print(None or 5)").unwrap(), "5\n");
}

#[test]
fn and_or_short_circuit_avoids_rhs() {
    // The RHS would raise NameError; short-circuiting must skip it.
    assert_eq!(run("print(True or missing)").unwrap(), "True\n");
    assert_eq!(run("print(False and missing)").unwrap(), "False\n");
    assert_eq!(run("print(1 or missing)").unwrap(), "1\n");
    assert_eq!(run("print(0 and missing)").unwrap(), "0\n");
}

#[test]
fn and_or_precedence_with_comparison() {
    assert_eq!(run("print(1 < 2 and 2 < 3)").unwrap(), "True\n");
    assert_eq!(run("print(1 > 2 or 2 < 3)").unwrap(), "True\n");
    assert_eq!(run("print(1 and 0 and missing)").unwrap(), "0\n");
}

#[test]
fn conditional_expression() {
    assert_eq!(run("print(1 if True else 2)").unwrap(), "1\n");
    assert_eq!(run("print(1 if False else 2)").unwrap(), "2\n");
    assert_eq!(
        run("x = 10\nprint(\"big\" if x > 5 else \"small\")").unwrap(),
        "big\n"
    );
    assert_eq!(
        run("print(\"a\" if 1 else \"b\" if 0 else \"c\")").unwrap(),
        "a\n"
    );
    assert_eq!(
        run("print(\"a\" if 0 else \"b\" if 1 else \"c\")").unwrap(),
        "b\n"
    );
    assert_eq!(
        run("print(\"a\" if 0 else \"b\" if 0 else \"c\")").unwrap(),
        "c\n"
    );
}

#[test]
fn conditional_expression_selects_branch() {
    // The unselected branch must not be evaluated.
    assert_eq!(run("print(1 if True else missing)").unwrap(), "1\n");
    assert_eq!(run("print(missing if False else 2)").unwrap(), "2\n");
}

// -- comparisons & truthiness ------------------------------------------------

#[test]
fn comparisons() {
    assert_eq!(run("print(1 == 1.0)").unwrap(), "True\n");
    assert_eq!(run("print(1 < 2)").unwrap(), "True\n");
    assert_eq!(run("print(2 <= 2)").unwrap(), "True\n");
    assert_eq!(run("print(3 > 5)").unwrap(), "False\n");
    assert_eq!(run("print(\"a\" < \"b\")").unwrap(), "True\n");
    assert_eq!(run("print(1 != 2)").unwrap(), "True\n");
    assert_eq!(run("print(\"x\" == \"y\")").unwrap(), "False\n");
}

#[test]
fn truthiness_in_jumps() {
    assert_eq!(
        run("if 0:\n    print(\"bad\")\nelse:\n    print(\"zero\")\nif \"\":\n    print(\"bad\")\nelse:\n    print(\"empty\")\nif \"x\":\n    print(\"str\")\nif 0.0:\n    print(\"bad\")\nelse:\n    print(\"float\")")
            .unwrap(),
        "zero\nempty\nstr\nfloat\n"
    );
}

// -- control flow ------------------------------------------------------------

#[test]
fn if_elif_else_flow() {
    assert_eq!(
        run("x = 2\nif x == 1:\n    print(\"one\")\nelif x == 2:\n    print(\"two\")\nelse:\n    print(\"other\")")
            .unwrap(),
        "two\n"
    );
}

#[test]
fn while_loop() {
    assert_eq!(
        run("n = 0\ns = 0\nwhile n < 5:\n    s = s + n\n    n = n + 1\nprint(s)").unwrap(),
        "10\n"
    );
}

#[test]
fn for_loop() {
    assert_eq!(
        run("s = 0\nfor i in range(4):\n    s = s + i\nprint(s)").unwrap(),
        "6\n"
    );
}

#[test]
fn for_loop_negative_step() {
    assert_eq!(
        run("s = 0\nfor i in range(5, 0, -1):\n    s = s + i\nprint(s)").unwrap(),
        "15\n"
    );
}

#[test]
fn nested_loops() {
    assert_eq!(
        run("total = 0\nfor i in range(3):\n    for j in range(3):\n        total = total + 1\nprint(total)")
            .unwrap(),
        "9\n"
    );
}

#[test]
fn for_loop_with_step() {
    assert_eq!(
        run("s = 0\nfor i in range(0, 10, 2):\n    s = s + i\nprint(s)").unwrap(),
        "20\n"
    );
}

// -- functions ---------------------------------------------------------------

#[test]
fn recursion_factorial() {
    assert_eq!(
        run("def fact(n):\n    if n <= 1:\n        return 1\n    return n * fact(n - 1)\nprint(fact(5))")
            .unwrap(),
        "120\n"
    );
}

#[test]
fn implicit_none_return() {
    assert_eq!(run("def f():\n    x = 1\nprint(f())").unwrap(), "None\n");
}

#[test]
fn local_shadowing_of_global() {
    assert_eq!(
        run("x = 10\ndef f():\n    x = 5\n    return x\nprint(x)\nprint(f())").unwrap(),
        "10\n5\n"
    );
}

#[test]
fn function_reads_global() {
    assert_eq!(
        run("x = 7\ndef f():\n    return x\nprint(f())").unwrap(),
        "7\n"
    );
}

#[test]
fn multi_param_call_via_api() {
    assert_eq!(
        call(
            "def add(a, b):\n    return a + b",
            "add",
            vec![Value::Int(3), Value::Int(4)]
        )
        .unwrap(),
        Value::Int(7)
    );
}

#[test]
fn nested_function_calls() {
    assert_eq!(
        run("def dbl(x):\n    return x * 2\ndef quad(x):\n    return dbl(dbl(x))\nprint(quad(5))")
            .unwrap(),
        "20\n"
    );
}

// -- errors ------------------------------------------------------------------

#[test]
fn name_error() {
    expect_error(
        "print(nope)",
        VmErrorKind::NameError {
            name: "nope".into(),
        },
    );
}

#[test]
fn type_error_mismatched_operands() {
    expect_error(
        "x = 1 + \"a\"",
        VmErrorKind::TypeError {
            message: "unsupported operand type(s) for +: Int(1) and Str(\"a\")".into(),
        },
    );
    expect_error(
        "x = \"a\" - \"b\"",
        VmErrorKind::TypeError {
            message: "unsupported operand type(s) for -: Str(\"a\") and Str(\"b\")".into(),
        },
    );
    expect_error(
        "x = len(5)",
        VmErrorKind::TypeError {
            message: "len() of a non-container object".into(),
        },
    );
}

#[test]
fn type_error_unorderable() {
    expect_error(
        "x = 1 < \"a\"",
        VmErrorKind::TypeError {
            message: "'<' not supported between instances of Int(1) and Str(\"a\")".into(),
        },
    );
}

#[test]
fn type_error_not_callable() {
    expect_error(
        "x = 5\nx()",
        VmErrorKind::TypeError {
            message: "object is not callable".into(),
        },
    );
}

#[test]
fn zero_division() {
    expect_error("x = 1 / 0", VmErrorKind::ZeroDivisionError);
    expect_error("x = 1 / 0.0", VmErrorKind::ZeroDivisionError);
}

#[test]
fn recursion_limit() {
    expect_error("def f():\n    return f()\nf()", VmErrorKind::RecursionError);
}

// -- end-to-end --------------------------------------------------------------

#[test]
fn complete_program() {
    let src = "\
def fib(n):
    if n < 2:
        return n
    return fib(n - 1) + fib(n - 2)
for i in range(8):
    print(fib(i))
total = 0
i = 0
while i < 100:
    total = total + i
    i = i + 1
print(total)";
    assert_eq!(run(src).unwrap(), "0\n1\n1\n2\n3\n5\n8\n13\n4950\n");
}

#[test]
fn call_function_argument_count_mismatch() {
    expect_error(
        "def f(a, b):\n    return a + b\nf(1)",
        VmErrorKind::TypeError {
            message: "f() takes 2 argument(s), got 1".into(),
        },
    );
}

// -- heap strings (M2 Phase 3) ------------------------------------------------

#[test]
fn string_constant_roundtrip() {
    assert_eq!(run("print(\"hello\")").unwrap(), "hello\n");
    assert_eq!(run("print(\"\")").unwrap(), "\n");
}

#[test]
fn string_concat_through_heap() {
    assert_eq!(run("print(\"apple\" + \"pie\")").unwrap(), "applepie\n");
    assert_eq!(
        run("greeting = \"hello\"\nname = \"world\"\nprint(greeting + \", \" + name)").unwrap(),
        "hello, world\n"
    );
}

#[test]
fn len_reads_through_heap() {
    assert_eq!(run("print(len(\"hello\"))").unwrap(), "5\n");
    assert_eq!(run("print(len(\"\"))").unwrap(), "0\n");
    assert_eq!(
        run("s = \"abc\"\nprint(len(s))\ns = s + \"def\"\nprint(len(s))").unwrap(),
        "3\n6\n"
    );
}

#[test]
fn string_comparisons_through_heap() {
    assert_eq!(run("print(\"a\" == \"a\")").unwrap(), "True\n");
    assert_eq!(run("print(\"a\" == \"b\")").unwrap(), "False\n");
    assert_eq!(run("print(\"a\" < \"b\")").unwrap(), "True\n");
    assert_eq!(run("print(\"b\" < \"a\")").unwrap(), "False\n");
    assert_eq!(run("s = \"x\"\nprint(s == \"x\")").unwrap(), "True\n");
}

#[test]
fn string_truthiness_through_heap() {
    assert_eq!(run("print(\"\" and \"x\")").unwrap(), "\n");
    assert_eq!(run("print(\"hi\" and \"x\")").unwrap(), "x\n");
    assert_eq!(run("print(not \"\")").unwrap(), "True\n");
    assert_eq!(run("print(not \"hi\")").unwrap(), "False\n");
}

#[test]
fn gc_runs_during_string_program() {
    // Building strings past the collector threshold exercises mark-and-sweep
    // mid-execution; output must be unaffected.
    let src = "x = \"a\"\ny = \"\"\nwhile len(y) < 2000:\n    y = y + x\nprint(len(y))\n";
    assert_eq!(run(src).unwrap(), "2000\n");
}

#[test]
fn string_conditional_expression_selects_branch() {
    assert_eq!(run("print(\"yes\" if 1 < 2 else \"no\")").unwrap(), "yes\n");
    assert_eq!(run("print(\"yes\" if 1 > 2 else \"no\")").unwrap(), "no\n");
}

// -- M3: closures and first-class functions -----------------------------------

#[test]
fn nested_def_is_first_class_value() {
    assert_eq!(run("def outer():\n    def inner():\n        return 5\n    return inner\ni = outer()\nprint(i())").unwrap(), "5\n");
}

#[test]
fn closure_outlives_its_frame() {
    // The upvalue closes on `make`'s frame exit; `get` still reads 42.
    assert_eq!(
        run("def make():\n    x = 42\n    def get():\n        return x\n    return get\ng = make()\nprint(g())").unwrap(),
        "42\n"
    );
}

#[test]
fn closures_share_an_upvalue_and_see_mutations() {
    // `a` and `b` share the cell for `x`; the enclosing frame's later
    // assignment writes through the same slot both closures read.
    assert_eq!(
        run("def make():\n    x = 0\n    def a():\n        return x\n    def b():\n        return x\n    x = 1\n    return a() + b()\nprint(make())").unwrap(),
        "2\n"
    );
}

#[test]
fn transitive_capture_through_silent_intermediate() {
    // `middle` never mentions `x` but forwards it to `inner`.
    assert_eq!(
        run("def outer():\n    x = 10\n    def middle():\n        def inner():\n            return x\n        return inner\n    return middle\nm = outer()\ni = m()\nprint(i())").unwrap(),
        "10\n"
    );
}

#[test]
fn lambda_calling() {
    assert_eq!(
        run("f = lambda a, b: a + b\nprint(f(2, 3))").unwrap(),
        "5\n"
    );
    assert_eq!(run("g = lambda: 1\nprint(g())").unwrap(), "1\n");
}

#[test]
fn lambda_captures_upvalue() {
    assert_eq!(
        run("def outer():\n    n = 0\n    g = lambda: n\n    n = 7\n    return g\nf = outer()\nprint(f())").unwrap(),
        "7\n"
    );
}

#[test]
fn nested_def_uses_upvalue_assignment_to_local() {
    // An inner def that assigns a name shadowed as its own local stays local.
    assert_eq!(
        run("def outer():\n    x = 1\n    def inner():\n        x = 2\n        return x\n    return inner\ni = outer()\nprint(i())\n").unwrap(),
        "2\n"
    );
}

#[test]
fn closure_truthiness_and_identity() {
    // Closures are truthy; two closures from different executions differ.
    assert_eq!(run("def make():\n    def f():\n        return 1\n    return f\nif make():\n    print(\"t\")\nprint(make() == make())\n").unwrap(), "t\nFalse\n");
}

// -- M4: nonlocal/global -------------------------------------------------------

#[test]
fn nonlocal_counter_closure() {
    // The M3.md counter pattern is now legal: `nonlocal` mutates the shared
    // cell, so successive calls see increments.
    assert_eq!(
        run("def make():\n    n = 0\n    def bump():\n        nonlocal n\n        n = n + 1\n        return n\n    return bump\nc = make()\nprint(c())\nprint(c())\nprint(c())\n").unwrap(),
        "1\n2\n3\n"
    );
}

#[test]
fn nonlocal_shared_state_between_closures() {
    // Two closures over the same cell see each other's `nonlocal` writes.
    assert_eq!(
        run("def make():\n    x = 0\n    def add(v):\n        nonlocal x\n        x = x + v\n        return x\n    def get():\n        nonlocal x\n        return x\n    add(5)\n    add(7)\n    return get()\nprint(make())\n").unwrap(),
        "12\n"
    );
}

#[test]
fn nonlocal_through_silent_intermediate() {
    assert_eq!(
        run("def outer():\n    x = 10\n    def middle():\n        def inner():\n            nonlocal x\n            x = x + 1\n            return x\n        return inner\n    m = middle()\n    i = m()\n    return i\nprint(outer())\n").unwrap(),
        "11\n"
    );
}

#[test]
fn nonlocal_closure_outlives_frame_with_mutation() {
    assert_eq!(
        run("def make():\n    n = 0\n    def bump():\n        nonlocal n\n        n = n + 2\n        return n\n    return bump\nc = make()\nprint(c())\nprint(c())\n").unwrap(),
        "2\n4\n"
    );
}

#[test]
fn global_counter_across_functions() {
    assert_eq!(
        run("count = 0\ndef inc():\n    global count\n    count = count + 1\ndef show():\n    global count\n    return count\ninc()\ninc()\nprint(show())\n").unwrap(),
        "2\n"
    );
}

#[test]
fn global_mutation_visible_to_module() {
    assert_eq!(
        run("total = 1\ndef add(n):\n    global total\n    total = total + n\nadd(5)\nadd(7)\nprint(total)\n").unwrap(),
        "13\n"
    );
}

// -- M5: lists, dicts, subscripts, builtins -----------------------------------

#[test]
fn list_literal_and_index() {
    assert_eq!(
        run("x = [10, 20, 30]\nprint(x[0])\nprint(x[2])").unwrap(),
        "10\n30\n"
    );
}

#[test]
fn list_negative_indices() {
    assert_eq!(
        run("x = [10, 20, 30]\nprint(x[-1])\nprint(x[-3])").unwrap(),
        "30\n10\n"
    );
}

#[test]
fn list_index_out_of_range() {
    expect_error(
        "x = [1, 2]\nprint(x[5])",
        VmErrorKind::IndexError {
            message: "list index out of range".into(),
        },
    );
    expect_error(
        "x = [1, 2]\nprint(x[-3])",
        VmErrorKind::IndexError {
            message: "list index out of range".into(),
        },
    );
}

#[test]
fn list_subscript_assignment() {
    assert_eq!(
        run("x = [1, 2, 3]\nx[0] = 9\nx[-1] = 7\nprint(x)").unwrap(),
        "[9, 2, 7]\n"
    );
}

#[test]
fn list_index_assignment_out_of_range() {
    expect_error(
        "x = [1]\nx[3] = 5",
        VmErrorKind::IndexError {
            message: "list assignment index out of range".into(),
        },
    );
}

#[test]
fn nested_container_access() {
    assert_eq!(
        run("m = [[1, 2], [3, 4]]\nprint(m[1][0])\nm[0][1] = 9\nprint(m)").unwrap(),
        "3\n[[1, 9], [3, 4]]\n"
    );
}

#[test]
fn dict_literal_and_lookup() {
    assert_eq!(
        run("d = {\"a\": 1, \"b\": 2}\nprint(d[\"a\"])\nprint(d[\"b\"])").unwrap(),
        "1\n2\n"
    );
}

#[test]
fn dict_assign_new_and_existing_keys() {
    assert_eq!(
        run("d = {\"a\": 1}\nd[\"b\"] = 2\nd[\"a\"] = 10\nprint(d[\"a\"])\nprint(d[\"b\"])")
            .unwrap(),
        "10\n2\n"
    );
}

#[test]
fn dict_missing_key_is_key_error() {
    expect_error(
        "d = {\"a\": 1}\nprint(d[\"b\"])",
        VmErrorKind::KeyError {
            message: "key Str(\"b\")".into(),
        },
    );
}

#[test]
fn push_pop_builtins() {
    assert_eq!(
        run("xs = [1, 2]\npush(xs, 3)\nprint(xs)\nv = pop(xs)\nprint(v)\nprint(xs)").unwrap(),
        "[1, 2, 3]\n3\n[1, 2]\n"
    );
}

#[test]
fn pop_empty_list_is_index_error() {
    expect_error(
        "xs = []\npop(xs)",
        VmErrorKind::IndexError {
            message: "pop from empty list".into(),
        },
    );
}

#[test]
fn get_has_keys_builtins() {
    assert_eq!(
        run("d = {\"x\": 10, \"y\": 20}\nprint(get(d, \"x\"))\nprint(get(d, \"z\"))\nprint(has(d, \"x\"))\nprint(has(d, \"z\"))")
            .unwrap(),
        "10\nNone\nTrue\nFalse\n"
    );
    assert_eq!(
        run("xs = [1, 2]\nprint(has(xs, 2))\nprint(has(xs, 5))").unwrap(),
        "True\nFalse\n"
    );
    assert_eq!(
        run("print(has(\"hello\", \"ell\"))\nprint(has(\"hello\", \"xyz\"))").unwrap(),
        "True\nFalse\n"
    );
}

#[test]
fn keys_builtin_returns_list() {
    assert_eq!(
        run("d = {\"b\": 2, \"a\": 1}\nprint(keys(d))").unwrap(),
        "['b', 'a']\n"
    );
    assert_eq!(
        run("d = {\"b\": 2, \"a\": 1}\nd[\"b\"] = 3\nprint(d, keys(d))").unwrap(),
        "{'b': 3, 'a': 1} ['b', 'a']\n"
    );
    assert_eq!(
        run("xs = [1, 2, 3]\nprint(keys(xs))").unwrap(),
        "[1, 2, 3]\n"
    );
}

#[test]
fn for_in_over_list() {
    assert_eq!(
        run("total = 0\nfor x in [1, 2, 3, 4]:\n    total = total + x\nprint(total)").unwrap(),
        "10\n"
    );
}

#[test]
fn for_in_over_dict_iterates_keys() {
    assert_eq!(
        run("d = {\"a\": 1, \"b\": 2}\nfor k in d:\n    print(k)").unwrap(),
        "a\nb\n"
    );
}

#[test]
fn len_of_containers() {
    assert_eq!(run("print(len([1, 2, 3]))").unwrap(), "3\n");
    assert_eq!(run("print(len([]))").unwrap(), "0\n");
    assert_eq!(run("print(len({\"a\": 1}))").unwrap(), "1\n");
    assert_eq!(run("print(len({}))").unwrap(), "0\n");
}

#[test]
fn container_truthiness() {
    assert_eq!(
        run("if []:\n    print(\"bad\")\nelse:\n    print(\"empty\")\nif [1]:\n    print(\"one\")\nif {}:\n    print(\"bad\")\nelse:\n    print(\"dict\")")
            .unwrap(),
        "empty\none\ndict\n"
    );
}

#[test]
fn container_deep_equality() {
    assert_eq!(run("print([1, 2] == [1, 2])").unwrap(), "True\n");
    assert_eq!(run("print([1, 2] == [2, 1])").unwrap(), "False\n");
    assert_eq!(run("print([1, [2]] == [1, [2]])").unwrap(), "True\n");
    assert_eq!(run("print({\"a\": 1} == {\"a\": 1})").unwrap(), "True\n");
    assert_eq!(run("print([1, 2] != [1, 3])").unwrap(), "True\n");
    assert_eq!(run("print([1] == [1, 2])").unwrap(), "False\n");
}

#[test]
fn print_renders_containers() {
    assert_eq!(
        run("print([])\nprint({})\nprint([1, \"a\", True, None])\nprint({\"k\": [1, {\"x\": 2}]})")
            .unwrap(),
        "[]\n{}\n[1, 'a', True, None]\n{'k': [1, {'x': 2}]}\n"
    );
}

#[test]
fn subscript_on_non_container_is_type_error() {
    expect_error(
        "x = 5\nprint(x[0])",
        VmErrorKind::TypeError {
            message: "'int' object is not subscriptable".into(),
        },
    );
}

#[test]
fn subscript_string_uses_unicode_positions_and_reports_invalid_indices() {
    assert_eq!(run("print(\"aé🦊\"[0], \"aé🦊\"[-1])").unwrap(), "a 🦊\n");
    expect_error(
        "print(\"abc\"[\"0\"])",
        VmErrorKind::TypeError {
            message: "string indices must be integers".into(),
        },
    );
    expect_error(
        "print(\"\"[0])",
        VmErrorKind::IndexError {
            message: "string index out of range".into(),
        },
    );
}

#[test]
fn container_gc_during_program() {
    // Building many transient lists forces collection mid-execution.
    let src = "total = 0\nfor i in range(1000):\n    xs = [i, i + 1]\n    total = total + xs[0]\nprint(total)\n";
    assert_eq!(run(src).unwrap(), "499500\n");
}

// -- M6: tuples and unpacking -------------------------------------------------

#[test]
fn tuple_literal_and_index() {
    assert_eq!(
        run("t = (10, 20, 30)\nprint(t[0])\nprint(t[2])").unwrap(),
        "10\n30\n"
    );
    assert_eq!(run("t = (1, 2)\nprint(len(t))").unwrap(), "2\n");
    assert_eq!(run("print(len(()))").unwrap(), "0\n");
    assert_eq!(run("print((1,)[0])").unwrap(), "1\n");
}

#[test]
fn tuple_negative_indices() {
    assert_eq!(
        run("t = (10, 20, 30)\nprint(t[-1])\nprint(t[-3])").unwrap(),
        "30\n10\n"
    );
}

#[test]
fn tuple_index_out_of_range() {
    expect_error(
        "t = (1, 2)\nprint(t[5])",
        VmErrorKind::IndexError {
            message: "tuple index out of range".into(),
        },
    );
    expect_error(
        "t = (1, 2)\nprint(t[-3])",
        VmErrorKind::IndexError {
            message: "tuple index out of range".into(),
        },
    );
}

#[test]
fn tuple_is_immutable() {
    expect_error(
        "t = (1, 2)\nt[0] = 9",
        VmErrorKind::TypeError {
            message: "'tuple' object does not support item assignment".into(),
        },
    );
}

#[test]
fn tuple_unpacking_exact() {
    assert_eq!(run("a, b = (1, 2)\nprint(a)\nprint(b)").unwrap(), "1\n2\n");
    assert_eq!(run("a, b = [7, 8]\nprint(a + b)").unwrap(), "15\n");
    assert_eq!(run("a, b = 1, 2\nprint(a)\nprint(b)").unwrap(), "1\n2\n");
}

#[test]
fn swap_idiom() {
    assert_eq!(
        run("a = 1\nb = 2\na, b = b, a\nprint(a)\nprint(b)").unwrap(),
        "2\n1\n"
    );
}

#[test]
fn nested_unpacking() {
    assert_eq!(
        run("a, (b, c) = 1, (2, 3)\nprint(a, b, c)").unwrap(),
        "1 2 3\n"
    );
}

#[test]
fn unpacking_too_many_values() {
    expect_error(
        "a, b = 1, 2, 3",
        VmErrorKind::ValueError {
            message: "too many values to unpack (expected 2)".into(),
        },
    );
}

#[test]
fn unpacking_not_enough_values() {
    expect_error(
        "a, b, c = 1, 2",
        VmErrorKind::ValueError {
            message: "not enough values to unpack (expected 3, got 2)".into(),
        },
    );
}

#[test]
fn unpacking_non_sequence_is_type_error() {
    expect_error(
        "a, b = 5",
        VmErrorKind::TypeError {
            message: "cannot unpack non-sequence int".into(),
        },
    );
}

#[test]
fn multi_value_return_and_unpack() {
    assert_eq!(
        run("def f():\n    return 1, 2\na, b = f()\nprint(a)\nprint(b)").unwrap(),
        "1\n2\n"
    );
    // A bare call returning a tuple prints as a tuple.
    assert_eq!(
        run("def f():\n    return 1, 2\nprint(f())").unwrap(),
        "(1, 2)\n"
    );
}

#[test]
fn for_in_over_tuple() {
    assert_eq!(
        run("total = 0\nfor x in (1, 2, 3):\n    total = total + x\nprint(total)").unwrap(),
        "6\n"
    );
}

#[test]
fn for_in_with_tuple_target() {
    assert_eq!(
        run("total = 0\nfor a, b in [(1, 2), (3, 4)]:\n    total = total + a * b\nprint(total)")
            .unwrap(),
        "14\n"
    );
}

#[test]
fn tuple_dict_keys() {
    assert_eq!(run("d = {(1, 2): \"a\"}\nprint(d[(1, 2)])").unwrap(), "a\n");
    assert_eq!(
        run("d = {}\nd[(1, (2, \"x\"))] = 5\nprint(d[(1, (2, \"x\"))])").unwrap(),
        "5\n"
    );
    assert_eq!(run("print(has({(1, 2): 1}, (1, 2)))").unwrap(), "True\n");
    assert_eq!(run("print(keys({(1, 2): 1}))").unwrap(), "[(1, 2)]\n");
}

#[test]
fn unhashable_tuple_key_is_type_error() {
    expect_error(
        "d = {([1],): \"x\"}",
        VmErrorKind::TypeError {
            message: "unhashable type".into(),
        },
    );
}

#[test]
fn tuple_deep_equality() {
    assert_eq!(run("print((1, 2) == (1, 2))").unwrap(), "True\n");
    assert_eq!(run("print((1, 2) == (2, 1))").unwrap(), "False\n");
    assert_eq!(run("print((1, (2, 3)) == (1, (2, 3)))").unwrap(), "True\n");
    assert_eq!(run("print((1,) == [1])").unwrap(), "False\n");
    assert_eq!(run("print((1, 2) != (1, 3))").unwrap(), "True\n");
}

#[test]
fn tuple_truthiness() {
    assert_eq!(
        run(
            "if ():\n    print(\"bad\")\nelse:\n    print(\"empty\")\nif (1,):\n    print(\"one\")"
        )
        .unwrap(),
        "empty\none\n"
    );
}

#[test]
fn print_renders_tuples() {
    assert_eq!(run("print((1, 2))").unwrap(), "(1, 2)\n");
    assert_eq!(run("print((1,))").unwrap(), "(1,)\n");
    assert_eq!(run("print(())").unwrap(), "()\n");
    assert_eq!(run("print((1, \"a\", [2]))").unwrap(), "(1, 'a', [2])\n");
    assert_eq!(run("print({\"k\": (1, 2)})").unwrap(), "{'k': (1, 2)}\n");
}

#[test]
fn has_membership_on_tuple() {
    assert_eq!(run("print(has((1, 2, 3), 2))").unwrap(), "True\n");
    assert_eq!(run("print(has((1, 2), 9))").unwrap(), "False\n");
}

#[test]
fn tuple_gc_during_program() {
    let src = "total = 0\nfor i in range(1000):\n    t = (i, i + 1)\n    total = total + t[0]\nprint(total)\n";
    assert_eq!(run(src).unwrap(), "499500\n");
}

// -- M7: in/not in, ordering, concatenation -----------------------------------

#[test]
fn in_operator_on_containers() {
    assert_eq!(run("print(2 in [1, 2, 3])").unwrap(), "True\n");
    assert_eq!(run("print(5 in [1, 2, 3])").unwrap(), "False\n");
    assert_eq!(run("print(2 in (1, 2, 3))").unwrap(), "True\n");
    assert_eq!(run("print(2 not in [1, 2, 3])").unwrap(), "False\n");
    assert_eq!(run("print(5 not in [1, 2, 3])").unwrap(), "True\n");
}

#[test]
fn in_operator_deep_membership() {
    assert_eq!(run("print([1, 2] in [[1, 2], [3]])").unwrap(), "True\n");
    assert_eq!(run("print((1, 2) in [(1, 2)])").unwrap(), "True\n");
    assert_eq!(run("print([1] in [[1, 2]])").unwrap(), "False\n");
}

#[test]
fn in_operator_on_dict_and_string() {
    assert_eq!(run("print(\"a\" in {\"a\": 1})").unwrap(), "True\n");
    assert_eq!(run("print(\"z\" in {\"a\": 1})").unwrap(), "False\n");
    assert_eq!(run("print(\"ell\" in \"hello\")").unwrap(), "True\n");
    assert_eq!(run("print(\"x\" in \"hello\")").unwrap(), "False\n");
    assert_eq!(run("print(\"x\" not in \"hello\")").unwrap(), "True\n");
}

#[test]
fn in_operator_type_error() {
    expect_error(
        "print(5 in 5)",
        VmErrorKind::TypeError {
            message: "unsupported type for membership test".into(),
        },
    );
}

#[test]
fn list_lexicographic_ordering() {
    assert_eq!(run("print([1, 2] < [1, 3])").unwrap(), "True\n");
    assert_eq!(run("print([1, 3] < [1, 2])").unwrap(), "False\n");
    assert_eq!(run("print([1, 2] < [1, 2, 0])").unwrap(), "True\n");
    assert_eq!(run("print([1, 2, 0] < [1, 2])").unwrap(), "False\n");
    assert_eq!(run("print([2] > [1, 9, 9])").unwrap(), "True\n");
    assert_eq!(run("print([1, 2] <= [1, 2])").unwrap(), "True\n");
    assert_eq!(run("print([1, 2] >= [1, 2])").unwrap(), "True\n");
    assert_eq!(run("print([1] < [1, 2])").unwrap(), "True\n");
}

#[test]
fn tuple_lexicographic_ordering() {
    assert_eq!(run("print((1, 2) < (1, 3))").unwrap(), "True\n");
    assert_eq!(run("print((1, 2) < (1, 2, 0))").unwrap(), "True\n");
    assert_eq!(run("print((2,) > (1, 9))").unwrap(), "True\n");
    assert_eq!(run("print((1, 2) <= (1, 2))").unwrap(), "True\n");
}

#[test]
fn nested_lexicographic_ordering() {
    assert_eq!(run("print([1, [2, 3]] < [1, [2, 4]])").unwrap(), "True\n");
    assert_eq!(run("print([(1, 2)] < [(1, 3)])").unwrap(), "True\n");
}

#[test]
fn ordering_incomparable_is_type_error() {
    expect_error(
        "print([1] < [\"a\"])",
        VmErrorKind::TypeError {
            message: "'<' not supported between instances of Int(1) and Str(\"a\")".into(),
        },
    );
}

#[test]
fn list_concatenation() {
    assert_eq!(run("print([1, 2] + [3, 4])").unwrap(), "[1, 2, 3, 4]\n");
    assert_eq!(run("print([] + [1])").unwrap(), "[1]\n");
    assert_eq!(run("print([1] + [])").unwrap(), "[1]\n");
    assert_eq!(run("print([1] + [2])").unwrap(), "[1, 2]\n");
}

#[test]
fn tuple_concatenation() {
    assert_eq!(run("print((1,) + (2, 3))").unwrap(), "(1, 2, 3)\n");
    assert_eq!(run("print(() + (1,))").unwrap(), "(1,)\n");
    assert_eq!(run("print((1, 2) + ())").unwrap(), "(1, 2)\n");
}

#[test]
fn cross_type_concatenation_is_type_error() {
    expect_error(
        "print([1] + (2,))",
        VmErrorKind::TypeError {
            message: "unsupported operand type(s) for +: List([Int(1)]) and Tuple(Int(2))".into(),
        },
    );
    expect_error(
        "print((1,) + [2])",
        VmErrorKind::TypeError {
            message: "unsupported operand type(s) for +: Tuple(Int(1)) and List([Int(2)])".into(),
        },
    );
}

#[test]
fn concatenation_gc_during_program() {
    let src = "total = 0\nfor i in range(500):\n    xs = [i] + [i + 1]\n    total = total + xs[0]\nprint(total)\n";
    assert_eq!(run(src).unwrap(), "124750\n");
}
