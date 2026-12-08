//! Definite-assignment flow analysis (M9): a control-flow pass over the
//! type-checked AST. Tracks which locals and `self` fields are *definitely*
//! assigned on the current path and whether a function definitely returns,
//! emitting:
//!
//! - `AP2002` — read of a local that may be unassigned on the current path.
//! - `AP2201` — field not initialized on every path through `__init__`.
//! - `AP2202` — read of a field before it is definitely initialized.
//! - `AP2204` — declared non-`None` return type but the body can fall off.
//!
//! Runs *after* type-checking (only when the earlier passes are clean), so
//! every name it reads has already resolved to a type. Branch merge is a
//! definite-assignment lattice: a name is definite after an `if` only if it
//! was assigned on every branch (a missing `else` leaves the pre-`if` state).
//! A name assigned only inside a loop body is not definite after the loop.

#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};

use applepie_token::Span;

use crate::ast::{Expr, Module, Stmt, TypeExpr};
use crate::control::WorkControl;
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::typecheck::{
    collect_locals, collect_locals_controlled, collect_noreturn_fns,
    collect_noreturn_fns_controlled, collect_type_aliases, collect_type_aliases_controlled,
    declared_return_is_none, declared_return_is_none_controlled, enum_value_of_expr,
    enum_value_of_expr_controlled, EnumValue,
};

type EnumMemberSets = HashMap<String, HashSet<String>>;
type EnumMemberAliases = HashMap<String, HashMap<String, String>>;

/// Declared class names (so `-> Point` annotations resolve during flow's
/// return-requirement check).
fn class_names(module: &Module, work: Option<&WorkControl>) -> HashSet<String> {
    module
        .stmts
        .iter()
        .take_while(|_| work.is_none_or(|work| work.checkpoint(1).is_ok()))
        .filter_map(|s| match s {
            Stmt::ClassDef { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn collect_enum_members(
    module: &Module,
    type_aliases: &HashMap<String, String>,
    work: Option<&WorkControl>,
) -> (EnumMemberSets, EnumMemberAliases) {
    let mut members = HashMap::new();
    let mut aliases = HashMap::new();
    for statement in &module.stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            break;
        }
        let Stmt::ClassDef {
            name, bases, body, ..
        } = statement
        else {
            continue;
        };
        let is_enum = bases.iter().any(|base| {
            type_aliases
                .get(&base.name)
                .map_or(base.name.as_str(), String::as_str)
                == "Enum"
        });
        if !is_enum {
            continue;
        }
        let mut canonical_by_value: HashMap<EnumValue, String> = HashMap::new();
        let mut spellings = HashMap::new();
        for member in body {
            if work.is_some_and(|work| work.checkpoint(1).is_err()) {
                break;
            }
            let (Stmt::Assign { target, value, .. }
            | Stmt::AnnotatedAssign {
                target,
                value: Some(value),
                ..
            }) = member
            else {
                continue;
            };
            let value = work.map_or_else(
                || enum_value_of_expr(value),
                |work| enum_value_of_expr_controlled(value, work),
            );
            let Some(value) = value else {
                continue;
            };
            let canonical = canonical_by_value
                .entry(value)
                .or_insert_with(|| target.clone())
                .clone();
            spellings.insert(target.clone(), canonical);
        }
        members.insert(name.clone(), canonical_by_value.into_values().collect());
        aliases.insert(name.clone(), spellings);
    }
    (members, aliases)
}

/// Definite-assignment state for one scope (module or function body).
#[derive(Debug, Clone, Default)]
struct FlowState {
    /// Names definitely assigned on the current path (parameters at entry).
    assigned: HashSet<String>,
    /// Names assigned on *some* path in this scope (candidates for `AP2002`).
    all_assigned: HashSet<String>,
    /// Exception targets have an explicit runtime deletion. Reads after the
    /// handler are admitted so Python's NameError/UnboundLocalError is visible.
    runtime_deleted: HashSet<String>,
    /// `self` fields definitely assigned on the current path (`__init__`).
    fields_assigned: HashSet<String>,
}

impl FlowState {
    /// Include every name from `other` in the "assigned somewhere" set.
    fn absorb_all_assigned(&mut self, other: &FlowState) {
        self.all_assigned.extend(other.all_assigned.iter().cloned());
    }
}

/// The flow checker: walks the AST and accumulates diagnostics.
struct Flow {
    diags: Vec<Diagnostic>,
    work: Option<WorkControl>,
    /// Declared class names, for resolving `-> Point` annotations.
    class_names: HashSet<String>,
    /// Typing-import aliases, so `-> Optional[int]` spellings resolve.
    type_aliases: std::collections::HashMap<String, String>,
    /// Module-level functions declared `Never`/`NoReturn`: a bare call to
    /// one never returns, ending the block like a `return`.
    noreturn_fns: HashSet<String>,
    /// Canonical members of each local enum. Duplicate-value aliases map to
    /// one obligation, matching the checker's singleton identity.
    enum_members: HashMap<String, HashSet<String>>,
    enum_aliases: HashMap<String, HashMap<String, String>>,
    /// Function-local bindings whose declared type is a finite enum.
    enum_bindings: Vec<HashMap<String, String>>,
    /// Break exits for the innermost loop, kept separate from returns.
    loop_breaks: Vec<Vec<FlowState>>,
}

impl Flow {
    fn checkpoint(&self) -> bool {
        self.work
            .as_ref()
            .is_none_or(|work| work.checkpoint(1).is_ok())
    }

    fn push(&mut self, code: DiagnosticCode, message: String, span: Span) {
        self.diags.push(Diagnostic::new(code, message, span));
    }
}

/// Run the flow pass over a whole module.
pub fn check_flow(module: &Module) -> Vec<Diagnostic> {
    check_flow_inner(module, None)
}

pub(crate) fn check_flow_controlled(module: &Module, work: &WorkControl) -> Vec<Diagnostic> {
    check_flow_inner(module, Some(work))
}

fn check_flow_inner(module: &Module, work: Option<&WorkControl>) -> Vec<Diagnostic> {
    let type_aliases = work.map_or_else(
        || collect_type_aliases(module),
        |work| collect_type_aliases_controlled(module, work),
    );
    let (enum_members, enum_aliases) = collect_enum_members(module, &type_aliases, work);
    let mut flow = Flow {
        diags: Vec::new(),
        work: work.cloned(),
        class_names: class_names(module, work),
        enum_members,
        enum_aliases,
        enum_bindings: Vec::new(),
        loop_breaks: Vec::new(),
        type_aliases,
        noreturn_fns: work.map_or_else(
            || collect_noreturn_fns(module),
            |work| collect_noreturn_fns_controlled(module, work),
        ),
    };
    // Every module-scope name that is assigned anywhere (including inside
    // branches) is a candidate for AP2002 from the start, so forward reads
    // are caught too.
    let state = FlowState {
        all_assigned: work.map_or_else(
            || collect_locals(&module.stmts),
            |work| collect_locals_controlled(&module.stmts, work),
        ),
        ..FlowState::default()
    };
    let (_, _) = flow.walk_block(&module.stmts, state, &[], false);
    flow.diags
}

impl Flow {
    fn enum_if_is_exhaustive(&self, cond: &Expr, elifs: &[(Expr, Vec<Stmt>)]) -> bool {
        let mut conditions = std::iter::once(cond).chain(elifs.iter().map(|(cond, _)| cond));
        let Some((place, owner, first)) = conditions.next().and_then(|cond| self.enum_case(cond))
        else {
            return false;
        };
        let mut covered = HashSet::from([first]);
        for condition in conditions {
            let Some((next_place, next_owner, member)) = self.enum_case(condition) else {
                return false;
            };
            if next_place != place || next_owner != owner {
                return false;
            }
            covered.insert(member);
        }
        self.enum_members
            .get(&owner)
            .is_some_and(|members| !members.is_empty() && covered == *members)
    }

    fn enum_case(&self, condition: &Expr) -> Option<(String, String, String)> {
        let Expr::Compare {
            op: crate::ast::CmpOp::Eq,
            left,
            right,
            ..
        } = condition
        else {
            return None;
        };
        let split = |place: &Expr, member: &Expr| {
            let Expr::Name { name: place, .. } = place else {
                return None;
            };
            let Expr::Attribute { obj, name, .. } = member else {
                return None;
            };
            let Expr::Name { name: owner, .. } = obj.as_ref() else {
                return None;
            };
            let declared_owner = self.enum_bindings.last()?.get(place)?;
            if declared_owner != owner {
                return None;
            }
            let canonical = self.enum_aliases.get(owner)?.get(name)?.clone();
            Some((place.clone(), owner.clone(), canonical))
        };
        split(left, right).or_else(|| split(right, left))
    }

    /// Walk a statement block from `state`. Returns the end state and whether
    /// every path through the block definitely returns.
    fn walk_block(
        &mut self,
        stmts: &[Stmt],
        state: FlowState,
        fields: &[String],
        in_init: bool,
    ) -> (FlowState, bool) {
        let mut s = state;
        let mut returns = false;
        for stmt in stmts {
            if !self.checkpoint() {
                break;
            }
            if returns {
                break;
            }
            match stmt {
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        self.walk_expr(v, &mut s, fields, in_init);
                    }
                    returns = true;
                }
                Stmt::AnnotatedAssign { target, value, .. } => {
                    if let Some(v) = value {
                        self.walk_expr(v, &mut s, fields, in_init);
                    }
                    s.assigned.insert(target.clone());
                    s.all_assigned.insert(target.clone());
                }
                Stmt::Assign { target, value, .. } => {
                    self.walk_expr(value, &mut s, fields, in_init);
                    s.assigned.insert(target.clone());
                    s.all_assigned.insert(target.clone());
                }
                Stmt::ChainAssign { targets, value, .. } => {
                    self.walk_expr(value, &mut s, fields, in_init);
                    for (target, _) in targets.iter().rev() {
                        s.assigned.insert(target.clone());
                        s.all_assigned.insert(target.clone());
                    }
                }
                Stmt::AugAssign {
                    target,
                    value,
                    span,
                    ..
                } => {
                    self.walk_expr(
                        &Expr::Name {
                            name: target.clone(),
                            span: *span,
                        },
                        &mut s,
                        fields,
                        in_init,
                    );
                    self.walk_expr(value, &mut s, fields, in_init);
                    s.assigned.insert(target.clone());
                    s.all_assigned.insert(target.clone());
                }
                Stmt::AugTargetAssign { target, value, .. } => {
                    self.walk_expr(target, &mut s, fields, in_init);
                    self.walk_expr(value, &mut s, fields, in_init);
                }
                Stmt::UnpackAssign { targets, value, .. } => {
                    self.walk_expr(value, &mut s, fields, in_init);
                    for (target, _) in targets {
                        s.assigned.insert(target.clone());
                        s.all_assigned.insert(target.clone());
                    }
                }
                Stmt::PatternAssign { target, value, .. } => {
                    self.walk_expr(value, &mut s, fields, in_init);
                    for (name, _) in target.names() {
                        s.assigned.insert(name.to_owned());
                        s.all_assigned.insert(name.to_owned());
                    }
                }
                Stmt::Pass { .. } => {}
                Stmt::Assert { cond, message, .. } => {
                    self.walk_expr(cond, &mut s, fields, in_init);
                    if let Some(message) = message {
                        // The message is evaluated only on the failing edge.
                        self.walk_expr(message, &mut s.clone(), fields, in_init);
                    }
                }
                Stmt::Raise { value, cause, .. } => {
                    if let Some(value) = value {
                        self.walk_expr(value, &mut s, fields, in_init);
                    }
                    if let Some(cause) = cause {
                        self.walk_expr(cause, &mut s, fields, in_init);
                    }
                    returns = true;
                }
                Stmt::With { items, body, .. } => {
                    let mut first_entered = None;
                    for (index, item) in items.iter().enumerate() {
                        self.walk_expr(&item.context, &mut s, fields, in_init);
                        if let Some(target) = &item.target {
                            for (name, _) in target.names() {
                                s.assigned.insert(name.to_owned());
                                s.all_assigned.insert(name.to_owned());
                            }
                        }
                        if index == 0 {
                            first_entered = Some(s.clone());
                        }
                    }
                    let (body_state, _) = self.walk_block(body, s.clone(), fields, in_init);
                    s = merge_flow_states(first_entered.as_ref().unwrap_or(&s), &body_state);
                    // An __exit__ returning true may suppress an exception
                    // from the body or from a later manager's __enter__.
                    // Only the first manager's target is then definite.
                }
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                    ..
                } => {
                    let entry = s.clone();
                    let (body_state, body_exits) =
                        self.walk_block(body, s.clone(), fields, in_init);
                    let (normal_state, normal_exits) = if let Some(else_body) = else_body {
                        if body_exits {
                            (body_state, true)
                        } else {
                            self.walk_block(else_body, body_state, fields, in_init)
                        }
                    } else {
                        (body_state, body_exits)
                    };
                    let mut all = normal_state.clone();
                    let mut live = Vec::new();
                    if !normal_exits {
                        live.push(normal_state);
                    }
                    for handler in handlers {
                        let mut handler_entry = entry.clone();
                        if let Some((name, _)) = &handler.target {
                            handler_entry.assigned.insert(name.clone());
                            handler_entry.all_assigned.insert(name.clone());
                        }
                        let (mut handler_state, handler_exits) =
                            self.walk_block(&handler.body, handler_entry, fields, in_init);
                        if let Some((name, _)) = &handler.target {
                            handler_state.assigned.remove(name);
                            handler_state.runtime_deleted.insert(name.clone());
                        }
                        all.absorb_all_assigned(&handler_state);
                        if !handler_exits {
                            live.push(handler_state);
                        }
                    }
                    if let Some(first) = live.first() {
                        s = live
                            .iter()
                            .skip(1)
                            .fold(first.clone(), |acc, next| merge_flow_states(&acc, next));
                        s.absorb_all_assigned(&all);
                        returns = false;
                    } else {
                        s = all;
                        returns = true;
                    }
                    if let Some(finally_body) = finally_body {
                        let (final_state, final_exits) =
                            self.walk_block(finally_body, s, fields, in_init);
                        s = final_state;
                        returns |= final_exits;
                    }
                }
                Stmt::Break { .. } => {
                    if let Some(exits) = self.loop_breaks.last_mut() {
                        exits.push(s.clone());
                    }
                    returns = true;
                }
                Stmt::Continue { .. } => returns = true,
                Stmt::AttrAssign { name, value, .. } => {
                    self.walk_expr(value, &mut s, fields, in_init);
                    if in_init {
                        s.fields_assigned.insert(name.clone());
                    }
                }
                Stmt::SubscriptAssign {
                    obj, index, value, ..
                } => {
                    self.walk_expr(obj, &mut s, fields, in_init);
                    self.walk_expr(index, &mut s, fields, in_init);
                    self.walk_expr(value, &mut s, fields, in_init);
                }
                Stmt::ExprStmt { expr, .. } => {
                    self.walk_expr(expr, &mut s, fields, in_init);
                    // A bare call to a `Never`/`NoReturn` function never
                    // returns: the block ends here (typing spec, "Never").
                    if let Expr::Call { callee, .. } = expr {
                        if let Expr::Name { name, .. } = callee.as_ref() {
                            if self.noreturn_fns.contains(name) {
                                returns = true;
                            }
                        }
                    }
                }
                Stmt::If {
                    cond,
                    then_body,
                    elifs,
                    else_body,
                    ..
                } => {
                    let (next, exits) = self.walk_if(
                        cond,
                        then_body,
                        elifs,
                        else_body.as_deref(),
                        s,
                        (fields, in_init),
                    );
                    s = next;
                    returns = exits;
                }
                Stmt::While {
                    cond,
                    body,
                    else_body,
                    ..
                } => {
                    let (body_entry, false_exit) = self.walk_condition(cond, &s, fields, in_init);
                    // The body may run zero times, so nothing assigned inside
                    // becomes definite afterwards; reads inside are checked.
                    self.loop_breaks.push(Vec::new());
                    let (body_state, _) = self.walk_block(body, body_entry, fields, in_init);
                    let breaks = self.loop_breaks.pop().unwrap_or_default();
                    let (normal_exit, else_exits) = if let Some(else_body) = else_body {
                        self.walk_block(else_body, false_exit, fields, in_init)
                    } else {
                        (false_exit, false)
                    };
                    s = normal_exit.clone();
                    s.absorb_all_assigned(&body_state);
                    for exit in &breaks {
                        s.absorb_all_assigned(exit);
                    }
                    let normal_reachable =
                        !matches!(cond, Expr::Bool { value: true, .. }) && !else_exits;
                    if !breaks.is_empty() && normal_reachable {
                        let mut live = normal_exit.clone();
                        for exit in &breaks {
                            live = merge_flow_states(&live, exit);
                        }
                        s.assigned = live.assigned;
                        s.fields_assigned = live.fields_assigned;
                    } else if let Some(first) = breaks.first() {
                        let live = breaks
                            .iter()
                            .skip(1)
                            .fold(first.clone(), |acc, exit| merge_flow_states(&acc, exit));
                        s.assigned = live.assigned;
                        s.fields_assigned = live.fields_assigned;
                    } else {
                        returns = else_exits;
                    }
                    if matches!(cond, Expr::Bool { value: true, .. }) && breaks.is_empty() {
                        returns = true;
                    }
                }
                Stmt::For {
                    target,
                    iterable,
                    body,
                    else_body,
                    ..
                } => {
                    self.walk_expr(iterable, &mut s, fields, in_init);
                    let mut body_state = s.clone();
                    for (name, _) in target.names() {
                        body_state.assigned.insert(name.to_owned());
                        body_state.all_assigned.insert(name.to_owned());
                    }
                    self.loop_breaks.push(Vec::new());
                    let (bs, _) = self.walk_block(body, body_state, fields, in_init);
                    let breaks = self.loop_breaks.pop().unwrap_or_default();
                    let (normal_exit, else_exits) = if let Some(else_body) = else_body {
                        self.walk_block(else_body, s.clone(), fields, in_init)
                    } else {
                        (s.clone(), false)
                    };
                    s = normal_exit.clone();
                    s.absorb_all_assigned(&bs);
                    for exit in &breaks {
                        s.absorb_all_assigned(exit);
                    }
                    if !breaks.is_empty() && !else_exits {
                        let mut live = normal_exit;
                        for exit in &breaks {
                            live = merge_flow_states(&live, exit);
                        }
                        s.assigned = live.assigned;
                        s.fields_assigned = live.fields_assigned;
                    } else if let Some(first) = breaks.first() {
                        let live = breaks
                            .iter()
                            .skip(1)
                            .fold(first.clone(), |acc, exit| merge_flow_states(&acc, exit));
                        s.assigned = live.assigned;
                        s.fields_assigned = live.fields_assigned;
                    } else {
                        returns = else_exits;
                    }
                }
                Stmt::FunctionDef {
                    name,
                    type_params: _,
                    params,
                    return_type,
                    body,
                    span,
                    ..
                } => {
                    self.check_function(name, params, return_type, body, &[], *span);
                }
                Stmt::ClassDef { body, .. } => {
                    self.check_class(body);
                }
                Stmt::TypeAlias { .. }
                | Stmt::Import { .. }
                | Stmt::FromImport { .. }
                | Stmt::ScopeDecl { .. } => {}
            }
        }
        (s, returns)
    }

    fn walk_if(
        &mut self,
        cond: &Expr,
        then_body: &[Stmt],
        elifs: &[(Expr, Vec<Stmt>)],
        else_body: Option<&[Stmt]>,
        mut state: FlowState,
        context: (&[String], bool),
    ) -> (FlowState, bool) {
        let (fields, in_init) = context;
        let exhaustive = else_body.is_none() && self.enum_if_is_exhaustive(cond, elifs);
        let (true_state, false_state) = self.walk_condition(cond, &state, fields, in_init);
        let (then_state, then_exits) = self.walk_block(then_body, true_state, fields, in_init);
        let mut live = Vec::new();
        if !then_exits {
            live.push(then_state.clone());
        }
        state.absorb_all_assigned(&then_state);
        state.absorb_all_assigned(&false_state);
        let mut pending = false_state;
        for (condition, body) in elifs {
            let (yes, no) = self.walk_condition(condition, &pending, fields, in_init);
            let (branch, exits) = self.walk_block(body, yes, fields, in_init);
            state.absorb_all_assigned(&branch);
            state.absorb_all_assigned(&no);
            if !exits {
                live.push(branch);
            }
            pending = no;
        }
        if let Some(body) = else_body {
            let (branch, exits) = self.walk_block(body, pending, fields, in_init);
            state.absorb_all_assigned(&branch);
            if !exits {
                live.push(branch);
            }
        } else if !exhaustive {
            live.push(pending);
        }
        if let Some(first) = live.first() {
            state.assigned = live
                .iter()
                .skip(1)
                .fold(first.assigned.clone(), |acc, branch| {
                    intersect(&acc, &branch.assigned)
                });
            state.fields_assigned = live
                .iter()
                .skip(1)
                .fold(first.fields_assigned.clone(), |acc, branch| {
                    intersect(&acc, &branch.fields_assigned)
                });
            (state, false)
        } else {
            (state, true)
        }
    }

    fn walk_condition(
        &mut self,
        expr: &Expr,
        state: &FlowState,
        fields: &[String],
        in_init: bool,
    ) -> (FlowState, FlowState) {
        match expr {
            Expr::BoolOp {
                op: crate::ast::BoolOpKind::And,
                left,
                right,
                ..
            } => {
                let (left_true, left_false) = self.walk_condition(left, state, fields, in_init);
                let (right_true, right_false) =
                    self.walk_condition(right, &left_true, fields, in_init);
                (right_true, merge_flow_states(&left_false, &right_false))
            }
            Expr::BoolOp {
                op: crate::ast::BoolOpKind::Or,
                left,
                right,
                ..
            } => {
                let (left_true, left_false) = self.walk_condition(left, state, fields, in_init);
                let (right_true, right_false) =
                    self.walk_condition(right, &left_false, fields, in_init);
                (merge_flow_states(&left_true, &right_true), right_false)
            }
            Expr::Unary {
                op: crate::ast::UnaryOp::Not,
                expr,
                ..
            } => {
                let (yes, no) = self.walk_condition(expr, state, fields, in_init);
                (no, yes)
            }
            _ => {
                let mut next = state.clone();
                self.walk_expr(expr, &mut next, fields, in_init);
                (next.clone(), next)
            }
        }
    }

    /// Flow-check a function or method (fresh scope, params assigned at entry).
    fn check_function(
        &mut self,
        name: &str,
        params: &[crate::ast::Param],
        return_type: &Option<crate::ast::TypeExpr>,
        body: &[Stmt],
        fields: &[String],
        span: Span,
    ) {
        let mut state = FlowState::default();
        for p in params {
            state.assigned.insert(p.name.clone());
            state.all_assigned.insert(p.name.clone());
        }
        // Names assigned anywhere in the body are AP2002 candidates from the
        // start, so reads that precede any assignment are caught.
        state.all_assigned.extend(self.work.as_ref().map_or_else(
            || collect_locals(body),
            |work| collect_locals_controlled(body, work),
        ));
        let enum_bindings = params
            .iter()
            .filter_map(|parameter| {
                let TypeExpr::Name { name: owner, .. } = parameter.annotation.as_ref()? else {
                    return None;
                };
                self.enum_members
                    .contains_key(owner)
                    .then(|| (parameter.name.clone(), owner.clone()))
            })
            .collect();
        self.enum_bindings.push(enum_bindings);
        let in_init = name == "__init__";
        let ret_is_none = self.work.as_ref().map_or_else(
            || declared_return_is_none(return_type, &self.class_names, &self.type_aliases),
            |work| {
                declared_return_is_none_controlled(
                    return_type,
                    &self.class_names,
                    &self.type_aliases,
                    work,
                )
            },
        );
        let ret_required = return_type.is_some() && !ret_is_none;
        let (end, returns) = self.walk_block(body, state, fields, in_init);
        self.enum_bindings.pop();

        if in_init {
            for f in fields {
                if !end.fields_assigned.contains(f) {
                    self.push(
                        DiagnosticCode::Ap2201,
                        format!("field '{f}' is not initialized on every path through __init__"),
                        span,
                    );
                }
            }
        }
        if ret_required && !returns {
            self.push(
                DiagnosticCode::Ap2204,
                format!("'{name}' can reach the end without returning a value"),
                span,
            );
        }
    }

    /// Flow-check every method of a class. Field-initialization coverage is
    /// enforced only when the class defines `__init__`. Fields carrying a
    /// class-body default, and `ClassVar` fields (class-level state by
    /// definition), are initialized by the class itself, not `__init__`.
    fn check_class(&mut self, body: &[Stmt]) {
        let fields: Vec<String> = body
            .iter()
            .filter_map(|s| match s {
                Stmt::AnnotatedAssign {
                    target,
                    annotation,
                    value,
                    ..
                } => {
                    if value.is_some() || is_classvar_annotation(annotation, &self.type_aliases) {
                        None
                    } else {
                        Some(target.clone())
                    }
                }
                _ => None,
            })
            .collect();
        for s in body {
            if let Stmt::FunctionDef {
                name,
                type_params: _,
                params,
                return_type,
                body,
                span,
                ..
            } = s
            {
                self.check_function(name, params, return_type, body, &fields, *span);
            }
        }
    }

    /// Walk an expression, flagging reads of possibly-unassigned locals
    /// (`AP2002`) and of possibly-uninitialized fields in `__init__`
    /// (`AP2202`).
    fn walk_expr(&mut self, expr: &Expr, state: &mut FlowState, fields: &[String], in_init: bool) {
        if !self.checkpoint() {
            return;
        }
        match expr {
            Expr::NamedExpr { target, value, .. } => {
                self.walk_expr(value, state, fields, in_init);
                state.assigned.insert(target.clone());
                state.all_assigned.insert(target.clone());
            }
            Expr::Name { name: n, .. } => {
                if !state.assigned.contains(n)
                    && state.all_assigned.contains(n)
                    && !state.runtime_deleted.contains(n)
                {
                    self.push(
                        DiagnosticCode::Ap2002,
                        format!("'{n}' may be read before it is assigned on this path"),
                        expr_span(expr),
                    );
                }
            }
            Expr::Attribute { obj, name, .. } => {
                if let Expr::Name { name: n, .. } = obj.as_ref() {
                    if n == "self"
                        && in_init
                        && fields.contains(name)
                        && !state.fields_assigned.contains(name)
                    {
                        self.push(
                            DiagnosticCode::Ap2202,
                            format!("field '{name}' may be read before it is initialized"),
                            expr_span(expr),
                        );
                    }
                }
                self.walk_expr(obj, state, fields, in_init);
            }
            Expr::Call { callee, args, .. } => {
                self.walk_expr(callee, state, fields, in_init);
                for a in args {
                    self.walk_expr(a.value(), state, fields, in_init);
                }
            }
            Expr::Subscript { obj, index, .. } => {
                self.walk_expr(obj, state, fields, in_init);
                self.walk_expr(index, state, fields, in_init);
            }
            Expr::Slice {
                start, stop, step, ..
            } => {
                for part in [start, stop, step].into_iter().flatten() {
                    self.walk_expr(part, state, fields, in_init);
                }
            }
            Expr::List { elements, .. }
            | Expr::Set { elements, .. }
            | Expr::Tuple { elements, .. } => {
                for e in elements {
                    self.walk_expr(e, state, fields, in_init);
                }
            }
            Expr::ListComp {
                element, clauses, ..
            }
            | Expr::SetComp {
                element, clauses, ..
            } => {
                let mut inner = state.clone();
                for clause in clauses {
                    self.walk_expr(&clause.iterable, &mut inner, fields, in_init);
                    for (name, _) in clause.target.names() {
                        inner.assigned.insert(name.to_owned());
                        inner.all_assigned.insert(name.to_owned());
                    }
                    for filter in &clause.filters {
                        self.walk_expr(filter, &mut inner, fields, in_init);
                    }
                }
                self.walk_expr(element, &mut inner, fields, in_init);
            }
            Expr::DictComp {
                key,
                value,
                clauses,
                ..
            } => {
                let mut inner = state.clone();
                for clause in clauses {
                    self.walk_expr(&clause.iterable, &mut inner, fields, in_init);
                    for (name, _) in clause.target.names() {
                        inner.assigned.insert(name.to_owned());
                        inner.all_assigned.insert(name.to_owned());
                    }
                    for filter in &clause.filters {
                        self.walk_expr(filter, &mut inner, fields, in_init);
                    }
                }
                self.walk_expr(key, &mut inner, fields, in_init);
                self.walk_expr(value, &mut inner, fields, in_init);
            }
            Expr::Dict { entries, .. } => {
                for (k, v) in entries {
                    self.walk_expr(k, state, fields, in_init);
                    self.walk_expr(v, state, fields, in_init);
                }
            }
            Expr::Unary { expr: inner, .. } => self.walk_expr(inner, state, fields, in_init),
            Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
                self.walk_expr(left, state, fields, in_init);
                self.walk_expr(right, state, fields, in_init);
            }
            Expr::CompareChain { first, rest, .. } => {
                self.walk_expr(first, state, fields, in_init);
                let mut continuing = state.clone();
                for (index, (_, operand)) in rest.iter().enumerate() {
                    self.walk_expr(operand, &mut continuing, fields, in_init);
                    if index == 0 {
                        *state = continuing.clone();
                    } else {
                        state.absorb_all_assigned(&continuing);
                        state.assigned = intersect(&state.assigned, &continuing.assigned);
                    }
                }
            }
            Expr::BoolOp { left, right, .. } => {
                self.walk_expr(left, state, fields, in_init);
                let mut right_state = state.clone();
                self.walk_expr(right, &mut right_state, fields, in_init);
                state.absorb_all_assigned(&right_state);
                state.assigned = intersect(&state.assigned, &right_state.assigned);
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                self.walk_expr(cond, state, fields, in_init);
                let mut true_state = state.clone();
                let mut false_state = state.clone();
                self.walk_expr(then, &mut true_state, fields, in_init);
                self.walk_expr(else_, &mut false_state, fields, in_init);
                state.absorb_all_assigned(&true_state);
                state.absorb_all_assigned(&false_state);
                state.assigned = intersect(&true_state.assigned, &false_state.assigned);
            }
            Expr::Lambda { params, body, .. } => {
                // Lambdas get a fresh scope (params assigned) but inherit the
                // enclosing initialized-fields set so reads stay accurate.
                let mut ls = FlowState {
                    fields_assigned: state.fields_assigned.clone(),
                    ..FlowState::default()
                };
                for p in params {
                    ls.assigned.insert(p.name.clone());
                    ls.all_assigned.insert(p.name.clone());
                }
                self.walk_expr(body, &mut ls, fields, in_init);
            }
            Expr::Int { .. }
            | Expr::Float { .. }
            | Expr::Str { .. }
            | Expr::Bool { .. }
            | Expr::None_ { .. }
            | Expr::Ellipsis { .. } => {}
        }
    }
}

/// Set intersection: a name survives a branch merge only if both sides have it.
fn intersect(a: &HashSet<String>, b: &HashSet<String>) -> HashSet<String> {
    a.intersection(b).cloned().collect()
}

fn merge_flow_states(left: &FlowState, right: &FlowState) -> FlowState {
    let mut all_assigned = left.all_assigned.clone();
    all_assigned.extend(right.all_assigned.iter().cloned());
    let mut runtime_deleted = left.runtime_deleted.clone();
    runtime_deleted.extend(right.runtime_deleted.iter().cloned());
    FlowState {
        assigned: intersect(&left.assigned, &right.assigned),
        all_assigned,
        runtime_deleted,
        fields_assigned: intersect(&left.fields_assigned, &right.fields_assigned),
    }
}

fn expr_span(expr: &Expr) -> Span {
    match expr {
        Expr::Name { span, .. }
        | Expr::NamedExpr { span, .. }
        | Expr::Int { span, .. }
        | Expr::Float { span, .. }
        | Expr::Str { span, .. }
        | Expr::Bool { span, .. }
        | Expr::None_ { span }
        | Expr::Attribute { span, .. }
        | Expr::Call { span, .. }
        | Expr::Subscript { span, .. }
        | Expr::Slice { span, .. }
        | Expr::List { span, .. }
        | Expr::Set { span, .. }
        | Expr::SetComp { span, .. }
        | Expr::ListComp { span, .. }
        | Expr::DictComp { span, .. }
        | Expr::Tuple { span, .. }
        | Expr::Dict { span, .. }
        | Expr::Unary { span, .. }
        | Expr::Binary { span, .. }
        | Expr::BoolOp { span, .. }
        | Expr::Compare { span, .. }
        | Expr::CompareChain { span, .. }
        | Expr::IfExp { span, .. }
        | Expr::Lambda { span, .. }
        | Expr::Ellipsis { span } => *span,
    }
}

/// Is this annotation spelled `ClassVar` / `ClassVar[...]` (through any
/// `typing` import alias)? Such fields are class-level state: the class body
/// (or a default) initializes them, so `__init__` coverage does not apply.
fn is_classvar_annotation(
    ty: &TypeExpr,
    type_aliases: &std::collections::HashMap<String, String>,
) -> bool {
    fn canon<'a>(
        type_aliases: &'a std::collections::HashMap<String, String>,
        n: &'a str,
    ) -> &'a str {
        type_aliases.get(n).map(|s| s.as_str()).unwrap_or(n)
    }
    match ty {
        TypeExpr::Name { name, .. } => canon(type_aliases, name) == "ClassVar",
        TypeExpr::Subscript { obj, .. } => {
            matches!(obj.as_ref(), TypeExpr::Name { name, .. } if canon(type_aliases, name) == "ClassVar")
        }
        _ => false,
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;
    use crate::control::{AnalysisControl, AnalysisLimits, CancellationToken, ControlError};
    use crate::parser::parse_checked;

    #[test]
    fn flow_walk_uses_the_shared_work_control() {
        let module = parse_checked("value: int = 1\nvalue\n").unwrap();
        let limits = AnalysisLimits {
            max_work_units: 0,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();

        assert!(check_flow_controlled(&module, &work).is_empty());
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("flow traversal bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 0);
        assert_eq!(limit.observed, 1);
    }
}
