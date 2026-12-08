//! Compiler golden tests: full pipeline (lex → parse → lower → analyse →
//! emit) checked against disassembled bytecode snapshots.

use applepie_analyser::analyse;
use applepie_ast::{AssignTarget, Expr, Module, Stmt, UnaryOp};
use applepie_bytecode::disassemble;
use applepie_compiler::{compile, CompileError, MAX_EXPR_DEPTH};
use applepie_lexer::lex;
use applepie_parser::{lower_for_loops, parse};
use applepie_token::Span;

fn compile_src(src: &str) -> applepie_bytecode::Program {
    let tokens = lex(src).unwrap();
    let module = lower_for_loops(parse(tokens).unwrap());
    // Snapshot helper: bytecode emission shape is what's under test, so it
    // compiles with the analysis resolutions regardless of diagnostics. The
    // CLI is where the gate lives (refuses to compile when any exist).
    let analysis = analyse(&module);
    compile(&module, &analysis.symbols).unwrap()
}

fn disassemble_module(src: &str) -> String {
    disassemble(&compile_src(src).module)
}

fn disassemble_fn(src: &str, name: &str) -> String {
    let prog = compile_src(src);
    let f = prog
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no function `{name}`"));
    disassemble(f)
}

#[test]
fn module_assign_and_print() {
    assert_eq!(
        disassemble_module("x = 5\ny = x + 1\nprint(y)"),
        concat!(
            "   0  LOAD_CONST 0 (5)\n",
            "   1  STORE_GLOBAL 0 (x)\n",
            "   2  LOAD_GLOBAL 0 (x)\n",
            "   3  LOAD_CONST 1 (1)\n",
            "   4  BINARY_ADD\n",
            "   5  STORE_GLOBAL 1 (y)\n",
            "   6  LOAD_GLOBAL 2 (print)\n",
            "   7  LOAD_GLOBAL 1 (y)\n",
            "   8  CALL_FUNCTION 1\n",
            "   9  POP_TOP\n",
        )
    );
}

#[test]
fn literal_kinds_and_constants() {
    let prog = compile_src("a = True\nb = None\nc = 2.5");
    assert_eq!(
        prog.module.constants,
        [
            applepie_bytecode::Constant::Bool(true),
            applepie_bytecode::Constant::None_,
            applepie_bytecode::Constant::Float(2.5),
        ]
    );
    assert_eq!(
        disassemble(&prog.module),
        concat!(
            "   0  LOAD_CONST 0 (true)\n",
            "   1  STORE_GLOBAL 0 (a)\n",
            "   2  LOAD_CONST 1 (None)\n",
            "   3  STORE_GLOBAL 1 (b)\n",
            "   4  LOAD_CONST 2 (2.5)\n",
            "   5  STORE_GLOBAL 2 (c)\n",
        )
    );
}

#[test]
fn unary_neg() {
    assert_eq!(
        disassemble_module("x = -5"),
        concat!(
            "   0  LOAD_CONST 0 (5)\n",
            "   1  UNARY_NEG\n",
            "   2  STORE_GLOBAL 0 (x)\n",
        )
    );
}

#[test]
fn if_elif_else() {
    assert_eq!(
        disassemble_module("if a:\n    x = 1\nelif b:\n    x = 2\nelse:\n    x = 3"),
        concat!(
            "   0  LOAD_GLOBAL 0 (a)\n",
            "   1  JUMP_IF_FALSE 6\n",
            "   2  POP_TOP\n",
            "   3  LOAD_CONST 0 (1)\n",
            "   4  STORE_GLOBAL 1 (x)\n",
            "   5  JUMP 16\n",
            "   6  POP_TOP\n",
            "   7  LOAD_GLOBAL 2 (b)\n",
            "   8  JUMP_IF_FALSE 13\n",
            "   9  POP_TOP\n",
            "  10  LOAD_CONST 1 (2)\n",
            "  11  STORE_GLOBAL 1 (x)\n",
            "  12  JUMP 16\n",
            "  13  POP_TOP\n",
            "  14  LOAD_CONST 2 (3)\n",
            "  15  STORE_GLOBAL 1 (x)\n",
        )
    );
}

#[test]
fn if_without_else() {
    // The taken path jumps over the fail-label POP_TOP; the false path pops
    // the condition there and falls through to the end.
    assert_eq!(
        disassemble_module("if a: b = 1"),
        concat!(
            "   0  LOAD_GLOBAL 0 (a)\n",
            "   1  JUMP_IF_FALSE 6\n",
            "   2  POP_TOP\n",
            "   3  LOAD_CONST 0 (1)\n",
            "   4  STORE_GLOBAL 1 (b)\n",
            "   5  JUMP 7\n",
            "   6  POP_TOP\n",
        )
    );
}

#[test]
fn while_loop() {
    assert_eq!(
        disassemble_module("n = 0\nwhile n < 10:\n    n = n + 1"),
        concat!(
            "   0  LOAD_CONST 0 (0)\n",
            "   1  STORE_GLOBAL 0 (n)\n",
            "   2  LOAD_GLOBAL 0 (n)\n",
            "   3  LOAD_CONST 1 (10)\n",
            "   4  COMPARE_OP <\n",
            "   5  JUMP_IF_FALSE 12\n",
            "   6  POP_TOP\n",
            "   7  LOAD_GLOBAL 0 (n)\n",
            "   8  LOAD_CONST 2 (1)\n",
            "   9  BINARY_ADD\n",
            "  10  STORE_GLOBAL 0 (n)\n",
            "  11  JUMP 2\n",
            "  12  POP_TOP\n",
        )
    );
}

#[test]
fn function_body_uses_local_slots() {
    assert_eq!(
        disassemble_fn("def f(a, b):\n    return a + b", "f"),
        concat!(
            "   0  LOAD_FAST 0 (a)\n",
            "   1  LOAD_FAST 1 (b)\n",
            "   2  BINARY_ADD\n",
            "   3  RETURN_VALUE\n",
        )
    );
}

#[test]
fn module_def_emits_nothing() {
    let prog = compile_src("def f():\n    return 1");
    assert_eq!(prog.module.instructions.len(), 0);
    assert_eq!(prog.functions.len(), 1);
    assert_eq!(prog.functions[0].name, "f");
    assert_eq!(prog.functions[0].param_count, 0);
    assert_eq!(prog.functions[0].local_count, 0);
    assert_eq!(
        disassemble(&prog.functions[0]),
        concat!("   0  LOAD_CONST 0 (1)\n", "   1  RETURN_VALUE\n",)
    );
}

#[test]
fn unary_not() {
    assert_eq!(
        disassemble_fn("def f(x):\n    return not x", "f"),
        concat!(
            "   0  LOAD_FAST 0 (x)\n",
            "   1  UNARY_NOT\n",
            "   2  RETURN_VALUE\n",
        )
    );
}

#[test]
fn nested_calls() {
    assert_eq!(
        disassemble_module("print(len(\"hi\"))"),
        concat!(
            "   0  LOAD_GLOBAL 0 (print)\n",
            "   1  LOAD_GLOBAL 1 (len)\n",
            "   2  LOAD_CONST 0 (\"hi\")\n",
            "   3  CALL_FUNCTION 1\n",
            "   4  CALL_FUNCTION 1\n",
            "   5  POP_TOP\n",
        )
    );
}

#[test]
fn multi_arg_call() {
    assert_eq!(
        disassemble_module("print(1, 2)"),
        concat!(
            "   0  LOAD_GLOBAL 0 (print)\n",
            "   1  LOAD_CONST 0 (1)\n",
            "   2  LOAD_CONST 1 (2)\n",
            "   3  CALL_FUNCTION 2\n",
            "   4  POP_TOP\n",
        )
    );
}

#[test]
fn for_loop_lowering_through_compiler() {
    // The lowered `while` condition is Or(And(step>=0, i<stop), And(step<0,
    // i>stop)) with temps _t0.._t2. Since M2, `and`/`or` are operand-yielding
    // and conditional jumps peek, so no synthetic booleans are emitted.
    assert_eq!(
        disassemble_fn("def f():\n    for i in range(3):\n        print(i)", "f"),
        concat!(
            "   0  LOAD_CONST 0 (0)\n",
            "   1  STORE_FAST 0 (_t0)\n",
            "   2  LOAD_CONST 1 (3)\n",
            "   3  STORE_FAST 1 (_t1)\n",
            "   4  LOAD_CONST 2 (1)\n",
            "   5  STORE_FAST 2 (_t2)\n",
            "   6  LOAD_FAST 0 (_t0)\n",
            "   7  STORE_FAST 3 (i)\n",
            "   8  LOAD_FAST 2 (_t2)\n",
            "   9  LOAD_CONST 0 (0)\n",
            "  10  COMPARE_OP >=\n",
            "  11  JUMP_IF_FALSE 16\n",
            "  12  POP_TOP\n",
            "  13  LOAD_FAST 3 (i)\n",
            "  14  LOAD_FAST 1 (_t1)\n",
            "  15  COMPARE_OP <\n",
            "  16  JUMP_IF_TRUE 26\n",
            "  17  POP_TOP\n",
            "  18  LOAD_FAST 2 (_t2)\n",
            "  19  LOAD_CONST 0 (0)\n",
            "  20  COMPARE_OP <\n",
            "  21  JUMP_IF_FALSE 26\n",
            "  22  POP_TOP\n",
            "  23  LOAD_FAST 3 (i)\n",
            "  24  LOAD_FAST 1 (_t1)\n",
            "  25  COMPARE_OP >\n",
            "  26  JUMP_IF_FALSE 37\n",
            "  27  POP_TOP\n",
            "  28  LOAD_GLOBAL 0 (print)\n",
            "  29  LOAD_FAST 3 (i)\n",
            "  30  CALL_FUNCTION 1\n",
            "  31  POP_TOP\n",
            "  32  LOAD_FAST 3 (i)\n",
            "  33  LOAD_FAST 2 (_t2)\n",
            "  34  BINARY_ADD\n",
            "  35  STORE_FAST 3 (i)\n",
            "  36  JUMP 8\n",
            "  37  POP_TOP\n",
        )
    );
}

#[test]
fn and_or_short_circuit_shape() {
    // `and`: jump past the RHS when the LHS is falsy, leaving the LHS value.
    assert_eq!(
        disassemble_module("x = a and b"),
        concat!(
            "   0  LOAD_GLOBAL 1 (a)\n",
            "   1  JUMP_IF_FALSE 4\n",
            "   2  POP_TOP\n",
            "   3  LOAD_GLOBAL 2 (b)\n",
            "   4  STORE_GLOBAL 0 (x)\n",
        )
    );
    // `or`: jump past the RHS when the LHS is truthy, leaving the LHS value.
    assert_eq!(
        disassemble_module("x = a or b"),
        concat!(
            "   0  LOAD_GLOBAL 1 (a)\n",
            "   1  JUMP_IF_TRUE 4\n",
            "   2  POP_TOP\n",
            "   3  LOAD_GLOBAL 2 (b)\n",
            "   4  STORE_GLOBAL 0 (x)\n",
        )
    );
}

#[test]
fn if_exp_shape() {
    assert_eq!(
        disassemble_module("print(1 if c else 2)"),
        concat!(
            "   0  LOAD_GLOBAL 0 (print)\n",
            "   1  LOAD_GLOBAL 1 (c)\n",
            "   2  JUMP_IF_FALSE 6\n",
            "   3  POP_TOP\n",
            "   4  LOAD_CONST 0 (1)\n",
            "   5  JUMP 8\n",
            "   6  POP_TOP\n",
            "   7  LOAD_CONST 1 (2)\n",
            "   8  CALL_FUNCTION 1\n",
            "   9  POP_TOP\n",
        )
    );
}

#[test]
fn comparison_ops() {
    // The store target is recorded first, so the module's global table is
    // [x, a, b]: the value's operands come after the target.
    assert_eq!(
        disassemble_module("x = a == b"),
        concat!(
            "   0  LOAD_GLOBAL 1 (a)\n",
            "   1  LOAD_GLOBAL 2 (b)\n",
            "   2  COMPARE_OP ==\n",
            "   3  STORE_GLOBAL 0 (x)\n",
        )
    );
}

#[test]
fn expression_depth_guard() {
    let s = Span::new(1, 1, 0);
    let chain = |count: usize| {
        let mut e = Expr::Int(1);
        for _ in 0..count {
            e = Expr::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(e),
                span: s,
            };
        }
        e
    };

    let ok = Module {
        stmts: vec![Stmt::Assign {
            target: AssignTarget::Name("x".into()),
            value: chain(MAX_EXPR_DEPTH - 1),
            span: s,
        }],
    };
    let ok_symbols = analyse(&ok).symbols;
    assert!(compile(&ok, &ok_symbols).is_ok());

    let too_deep = Module {
        stmts: vec![Stmt::Assign {
            target: AssignTarget::Name("x".into()),
            value: chain(MAX_EXPR_DEPTH + 5),
            span: s,
        }],
    };
    assert_eq!(
        compile(&too_deep, &analyse(&too_deep).symbols),
        Err(CompileError::ExpressionTooDeep { span: s })
    );
}

// -- M3: closures and first-class functions -----------------------------------

#[test]
fn nested_def_emits_make_closure_and_store() {
    assert_eq!(
        disassemble_fn(
            "def outer():\n    x = 1\n    def inner():\n        return x\n    return inner",
            "outer"
        ),
        concat!(
            "   0  LOAD_CONST 0 (1)\n",
            "   1  STORE_FAST 0 (x)\n",
            "   2  MAKE_CLOSURE 0 (inner)\n",
            "   3  STORE_FAST 1 (inner)\n",
            "   4  LOAD_FAST 1 (inner)\n",
            "   5  RETURN_VALUE\n",
        )
    );
}

#[test]
fn nested_code_object_carries_upvalue_descriptor() {
    let prog = compile_src(
        "def outer():\n    x = 1\n    def inner():\n        return x\n    return inner",
    );
    let inner = prog.functions[0].nested[0].as_ref();
    assert_eq!(inner.name, "inner");
    assert_eq!(inner.upvalues.len(), 1);
    assert_eq!(inner.upvalues[0].name, "x");
    assert_eq!(
        inner.upvalues[0].kind,
        applepie_bytecode::UpvalueKind::Local(0)
    );
    assert_eq!(
        disassemble(inner),
        concat!("   0  GET_UPVALUE 0 (x)\n", "   1  RETURN_VALUE\n",)
    );
}

#[test]
fn transitive_capture_forwards_parent_upvalue() {
    let prog = compile_src(
        "def a():\n    x = 1\n    def b():\n        def c():\n            return x\n        return c\n    return b",
    );
    let b = prog.functions[0].nested[0].as_ref();
    let c = b.nested[0].as_ref();
    // `b` captures `x` from `a`'s slot 0...
    assert_eq!(b.upvalues[0].kind, applepie_bytecode::UpvalueKind::Local(0));
    // ...and `c` forwards `b`'s upvalue 0 rather than opening its own cell.
    assert_eq!(
        c.upvalues[0].kind,
        applepie_bytecode::UpvalueKind::Upvalue(0)
    );
}

#[test]
fn module_lambda_emits_make_closure() {
    let prog = compile_src("f = lambda x: x + 1");
    assert_eq!(
        disassemble(&prog.module),
        concat!(
            "   0  MAKE_CLOSURE 0 (<lambda>)\n",
            "   1  STORE_GLOBAL 0 (f)\n",
        )
    );
    assert_eq!(prog.functions.len(), 1);
    assert_eq!(prog.functions[0].name, "<lambda>");
}

#[test]
fn module_def_still_hoisted() {
    // A top-level `def` emits no module bytecode even in the M3 pipeline.
    let prog = compile_src("def f():\n    return 1");
    assert_eq!(prog.module.instructions.len(), 0);
    assert_eq!(prog.functions.len(), 1);
    assert_eq!(prog.functions[0].name, "f");
}

#[test]
fn nested_def_name_is_an_enclosing_local() {
    assert_eq!(
        disassemble_fn(
            "def outer():\n    def inner():\n        return 1\n    return inner",
            "outer"
        ),
        concat!(
            "   0  MAKE_CLOSURE 0 (inner)\n",
            "   1  STORE_FAST 0 (inner)\n",
            "   2  LOAD_FAST 0 (inner)\n",
            "   3  RETURN_VALUE\n",
        )
    );
}

#[test]
fn lambda_body_compiles_to_implicit_return() {
    let prog = compile_src("f = lambda a, b: a + b");
    let lam = prog.functions[0].as_ref();
    assert_eq!(lam.param_count, 2);
    assert_eq!(
        disassemble(lam),
        concat!(
            "   0  LOAD_FAST 0 (a)\n",
            "   1  LOAD_FAST 1 (b)\n",
            "   2  BINARY_ADD\n",
            "   3  RETURN_VALUE\n",
        )
    );
}

// -- M4: nonlocal/global ------------------------------------------------------

#[test]
fn nonlocal_counter_emits_get_and_store_upvalue() {
    let prog = compile_src(
        "def make():\n    n = 0\n    def bump():\n        nonlocal n\n        n = n + 1\n        return n\n    return bump",
    );
    let make = &prog.functions[0];
    let bump = &make.nested[0];
    assert_eq!(bump.name, "bump");
    assert_eq!(bump.upvalues.len(), 1);
    assert_eq!(bump.upvalues[0].name, "n");
    assert_eq!(
        bump.upvalues[0].kind,
        applepie_bytecode::UpvalueKind::Local(0)
    );
    assert_eq!(
        disassemble(bump),
        concat!(
            "   0  GET_UPVALUE 0 (n)\n",
            "   1  LOAD_CONST 0 (1)\n",
            "   2  BINARY_ADD\n",
            "   3  STORE_UPVALUE 0 (n)\n",
            "   4  GET_UPVALUE 0 (n)\n",
            "   5  RETURN_VALUE\n",
        )
    );
}

#[test]
fn nonlocal_through_silent_intermediate_forwards_upvalue() {
    let prog = compile_src(
        "def a():\n    x = 1\n    def b():\n        def c():\n            nonlocal x\n            return x\n        return c\n    return b",
    );
    let b = &prog.functions[0].nested[0];
    let c = &b.nested[0];
    assert_eq!(b.upvalues.len(), 1);
    assert_eq!(b.upvalues[0].kind, applepie_bytecode::UpvalueKind::Local(0));
    // `c`'s cell for `x` forwards `b`'s upvalue 0.
    assert_eq!(
        c.upvalues[0].kind,
        applepie_bytecode::UpvalueKind::Upvalue(0)
    );
}

#[test]
fn global_store_emits_store_global() {
    let prog = compile_src("count = 0\ndef inc():\n    global count\n    count = count + 1");
    let inc = &prog.functions[0];
    assert_eq!(inc.globals, ["count"]);
    assert_eq!(
        disassemble(inc),
        concat!(
            "   0  LOAD_GLOBAL 0 (count)\n",
            "   1  LOAD_CONST 0 (1)\n",
            "   2  BINARY_ADD\n",
            "   3  STORE_GLOBAL 0 (count)\n",
        )
    );
}

#[test]
fn global_read_emits_load_global() {
    let prog = compile_src("x = 5\ndef read():\n    global x\n    return x");
    let read = &prog.functions[0];
    assert_eq!(read.globals, ["x"]);
    assert_eq!(
        disassemble(read),
        concat!("   0  LOAD_GLOBAL 0 (x)\n", "   1  RETURN_VALUE\n",)
    );
}

#[test]
fn global_skips_enclosing_local_in_bytecode() {
    // `global x` in `inner` must emit LOAD_GLOBAL, not GET_UPVALUE, even
    // though `outer` has a local `x`.
    let prog = compile_src(
        "x = 5\ndef outer():\n    x = 1\n    def inner():\n        global x\n        return x\n    return inner",
    );
    let inner = &prog.functions[0].nested[0];
    assert!(inner.upvalues.is_empty());
    assert_eq!(
        disassemble(inner),
        concat!("   0  LOAD_GLOBAL 0 (x)\n", "   1  RETURN_VALUE\n",)
    );
}

// -- M5: lists, dicts, subscripts, for-in -------------------------------------

#[test]
fn list_literal_emits_make_list() {
    assert_eq!(
        disassemble_module("x = [1, 2]"),
        concat!(
            "   0  LOAD_CONST 0 (1)\n",
            "   1  LOAD_CONST 1 (2)\n",
            "   2  MAKE_LIST 2\n",
            "   3  STORE_GLOBAL 0 (x)\n",
        )
    );
    assert_eq!(
        disassemble_module("x = []"),
        concat!("   0  MAKE_LIST 0\n", "   1  STORE_GLOBAL 0 (x)\n",)
    );
}

#[test]
fn dict_literal_emits_make_dict() {
    assert_eq!(
        disassemble_module("d = {\"a\": 1}"),
        concat!(
            "   0  LOAD_CONST 0 (\"a\")\n",
            "   1  LOAD_CONST 1 (1)\n",
            "   2  MAKE_DICT 1\n",
            "   3  STORE_GLOBAL 0 (d)\n",
        )
    );
    assert_eq!(
        disassemble_module("d = {}"),
        concat!("   0  MAKE_DICT 0\n", "   1  STORE_GLOBAL 0 (d)\n",)
    );
}

#[test]
fn subscript_read_emits_load_subscript() {
    assert_eq!(
        disassemble_module("y = x[0]"),
        concat!(
            "   0  LOAD_GLOBAL 1 (x)\n",
            "   1  LOAD_CONST 0 (0)\n",
            "   2  LOAD_SUBSCRIPT\n",
            "   3  STORE_GLOBAL 0 (y)\n",
        )
    );
}

#[test]
fn subscript_store_emits_store_subscript() {
    assert_eq!(
        disassemble_module("x[0] = 5"),
        concat!(
            "   0  LOAD_GLOBAL 0 (x)\n",
            "   1  LOAD_CONST 0 (0)\n",
            "   2  LOAD_CONST 1 (5)\n",
            "   3  STORE_SUBSCRIPT\n",
        )
    );
}

#[test]
fn for_in_emits_keys_len_loop() {
    assert_eq!(
        disassemble_module("for i in xs:\n    print(i)"),
        concat!(
            "   0  LOAD_GLOBAL 1 (keys)\n",
            "   1  LOAD_GLOBAL 2 (xs)\n",
            "   2  CALL_FUNCTION 1\n",
            "   3  STORE_GLOBAL 0 (_t0)\n",
            "   4  LOAD_CONST 0 (0)\n",
            "   5  STORE_GLOBAL 3 (_t1)\n",
            "   6  LOAD_GLOBAL 3 (_t1)\n",
            "   7  LOAD_GLOBAL 4 (len)\n",
            "   8  LOAD_GLOBAL 0 (_t0)\n",
            "   9  CALL_FUNCTION 1\n",
            "  10  COMPARE_OP <\n",
            "  11  JUMP_IF_FALSE 26\n",
            "  12  POP_TOP\n",
            "  13  LOAD_GLOBAL 0 (_t0)\n",
            "  14  LOAD_GLOBAL 3 (_t1)\n",
            "  15  LOAD_SUBSCRIPT\n",
            "  16  STORE_GLOBAL 5 (i)\n",
            "  17  LOAD_GLOBAL 6 (print)\n",
            "  18  LOAD_GLOBAL 5 (i)\n",
            "  19  CALL_FUNCTION 1\n",
            "  20  POP_TOP\n",
            "  21  LOAD_GLOBAL 3 (_t1)\n",
            "  22  LOAD_CONST 1 (1)\n",
            "  23  BINARY_ADD\n",
            "  24  STORE_GLOBAL 3 (_t1)\n",
            "  25  JUMP 6\n",
            "  26  POP_TOP\n",
        )
    );
}

// -- M6: tuples and unpacking -------------------------------------------------

#[test]
fn tuple_literal_emits_make_tuple() {
    assert_eq!(
        disassemble_module("t = (1, 2)"),
        concat!(
            "   0  LOAD_CONST 0 (1)\n",
            "   1  LOAD_CONST 1 (2)\n",
            "   2  MAKE_TUPLE 2\n",
            "   3  STORE_GLOBAL 0 (t)\n",
        )
    );
    assert_eq!(
        disassemble_module("t = ()"),
        concat!("   0  MAKE_TUPLE 0\n", "   1  STORE_GLOBAL 0 (t)\n",)
    );
}

#[test]
fn unpacking_assignment_emits_unpack_sequence() {
    assert_eq!(
        disassemble_module("a, b = 1, 2"),
        concat!(
            "   0  LOAD_CONST 0 (1)\n",
            "   1  LOAD_CONST 1 (2)\n",
            "   2  MAKE_TUPLE 2\n",
            "   3  UNPACK_SEQUENCE 2\n",
            "   4  STORE_GLOBAL 0 (a)\n",
            "   5  STORE_GLOBAL 1 (b)\n",
        )
    );
}

#[test]
fn nested_unpacking_emits_recursive_unpack() {
    assert_eq!(
        disassemble_module("a, (b, c) = 1, (2, 3)"),
        concat!(
            "   0  LOAD_CONST 0 (1)\n",
            "   1  LOAD_CONST 1 (2)\n",
            "   2  LOAD_CONST 2 (3)\n",
            "   3  MAKE_TUPLE 2\n",
            "   4  MAKE_TUPLE 2\n",
            "   5  UNPACK_SEQUENCE 2\n",
            "   6  STORE_GLOBAL 0 (a)\n",
            "   7  UNPACK_SEQUENCE 2\n",
            "   8  STORE_GLOBAL 1 (b)\n",
            "   9  STORE_GLOBAL 2 (c)\n",
        )
    );
}

#[test]
fn multi_value_return_emits_make_tuple() {
    let prog = compile_src("def f():\n    return 1, 2");
    assert_eq!(
        disassemble(&prog.functions[0]),
        concat!(
            "   0  LOAD_CONST 0 (1)\n",
            "   1  LOAD_CONST 1 (2)\n",
            "   2  MAKE_TUPLE 2\n",
            "   3  RETURN_VALUE\n",
        )
    );
}

#[test]
fn for_tuple_target_emits_unpack_in_loop_body() {
    let prog = compile_src("pairs = [(1, 2)]\nfor a, b in pairs:\n    print(a)");
    let dis = disassemble(&prog.module);
    assert!(dis.contains("UNPACK_SEQUENCE 2"), "{dis}");
    assert!(dis.contains("STORE_GLOBAL 5 (a)"), "{dis}");
    assert!(dis.contains("STORE_GLOBAL 6 (b)"), "{dis}");
}
