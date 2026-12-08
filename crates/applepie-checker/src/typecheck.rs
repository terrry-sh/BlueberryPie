//! Core type checker (AP2xxx). A single-pass checker over the validated AST
//! with a module/class/function scope stack mapping names to resolved types
//! (STATIC_ANALYSER.md, "Analysis pipeline" step 5). Anything it cannot fully
//! resolve is an error, never an implicit `Any`.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use applepie_token::Span;

use crate::ast::{
    dataclass_field_options_with_aliases, dataclass_options, BinOp, BoolOpKind, CallArg, CmpOp,
    DataclassOptions, Expr, LitVal, LoopTarget, Module, Param, ParamKind, Stmt, TargetPattern,
    TypeExpr, UnaryOp,
};
use crate::control::WorkControl;
use crate::diagnostics::{Diagnostic, DiagnosticCode, TextRange};
use crate::identity::{DeclId, ModuleId};

/// A resolved static type. M8 covers the primitive types, `None`, generics
/// (`list[T]`, `dict[K, V]`, `Callable[..., R]`), unions, and `Final[T]`.
#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Int,
    Float,
    Bool,
    Str,
    None,
    List(Box<Type>),
    Set(Box<Type>),
    Dict(Box<Type>, Box<Type>),
    /// A fixed-length tuple product (`tuple[int, str]`): exact length,
    /// per-element types, covariant like the spec's `tuple`.
    Tuple(Vec<Type>),
    /// The variadic spelling `tuple[X, ...]`: an immutable sequence of
    /// arbitrary length. Covariant in its element, and compatible with any
    /// fixed tuple whose elements it admits (typing spec, "tuples").
    VarTuple(Box<Type>),
    Callable {
        /// Structured parameters; `None` is reserved for trusted internal
        /// variadics. Source-level `Callable[..., R]` is rejected by AP1009.
        params: Option<Vec<CallableParam>>,
        ret: Box<Type>,
    },
    /// An instance of a declared class (M11); `args` carries the type
    /// arguments for a user-defined generic (`Box[int]`, M13), matching the
    /// declared parameter count exactly. Equal-compatible only.
    Class {
        name: String,
        args: Vec<Type>,
    },
    /// A class object, distinct from an instance. `C` as a value has type
    /// `type[C]`; an annotation `type[P]` can accept a concrete class object
    /// whose instances satisfy `P` through the context-aware relation.
    ClassObject(Box<Type>),
    /// An immutable, statically resolved module object (M28).
    Module(ModuleId),
    /// A finite application of a PEP 695 alias. The body lives in the
    /// analysis alias graph and is unfolded only by guarded relations.
    AliasRef {
        alias: DeclId,
        arguments: Vec<Type>,
    },
    /// User-defined narrowing return forms. They are boolean values at
    /// runtime but retain their target for flow analysis.
    TypeGuard(Box<Type>),
    TypeIs(Box<Type>),
    /// A type-variable reference (`T`) inside the declaring generic body.
    Var(String),
    Union(Vec<Type>),
    /// `Final[T]` — a field/name that cannot be reassigned after init.
    Final(Box<Type>),
    /// `ClassVar[T]` — a class-level variable: readable through instances,
    /// writable only in the declaring class body (typing spec "qualifiers").
    /// Stored on the field so the write path can enforce it; reads strip it.
    ClassVar(Box<Type>),
    /// `Literal[v, ...]` — a specific constant (`1`, `"a"`, `True`). Multiple
    /// parameters collapse into a union of literal types.
    Lit(LitVal),
    /// One singleton member of an `enum.Enum` declaration. `member` is the
    /// canonical (first-declared) name, so duplicate-value aliases preserve
    /// identity through assignments and narrowing.
    EnumMember {
        owner: String,
        member: String,
    },
    /// The bottom type: `typing.Never` / `typing.NoReturn`. Accepts nothing
    /// and is accepted everywhere; unions absorb it.
    Never,
    /// The error type: an already-reported failure marker that is compatible
    /// with anything so we avoid cascading diagnostics.
    Error,
}

impl Type {
    /// Whether this type can name a value or callable in a monomorphized
    /// program. A generic declaration may contain `Var` while it remains a
    /// template, but an instantiated use may not contain `Var` or `Error`.
    pub fn is_concrete(&self) -> bool {
        match self {
            Type::Var(_) | Type::Error => false,
            Type::List(item)
            | Type::Set(item)
            | Type::VarTuple(item)
            | Type::ClassObject(item)
            | Type::TypeGuard(item)
            | Type::TypeIs(item)
            | Type::Final(item)
            | Type::ClassVar(item) => item.is_concrete(),
            Type::Dict(key, value) => key.is_concrete() && value.is_concrete(),
            Type::Tuple(items) | Type::Union(items) => items.iter().all(Type::is_concrete),
            Type::Callable { params, ret } => {
                params
                    .as_ref()
                    .is_some_and(|params| params.iter().all(|param| param.ty.is_concrete()))
                    && ret.is_concrete()
            }
            Type::Class { args, .. } => args.iter().all(Type::is_concrete),
            Type::AliasRef { arguments, .. } => arguments.iter().all(Type::is_concrete),
            Type::Int
            | Type::Float
            | Type::Bool
            | Type::Str
            | Type::None
            | Type::Module(_)
            | Type::Lit(_)
            | Type::EnumMember { .. }
            | Type::Never => true,
        }
    }

    fn collect_type_variables(&self, names: &mut Vec<String>) {
        match self {
            Type::Var(name) => {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            Type::List(item)
            | Type::Set(item)
            | Type::VarTuple(item)
            | Type::ClassObject(item)
            | Type::TypeGuard(item)
            | Type::TypeIs(item)
            | Type::Final(item)
            | Type::ClassVar(item) => item.collect_type_variables(names),
            Type::Dict(key, value) => {
                key.collect_type_variables(names);
                value.collect_type_variables(names);
            }
            Type::Tuple(items) | Type::Union(items) => {
                for item in items {
                    item.collect_type_variables(names);
                }
            }
            Type::Callable { params, ret } => {
                if let Some(params) = params {
                    for param in params {
                        param.ty.collect_type_variables(names);
                    }
                }
                ret.collect_type_variables(names);
            }
            Type::Class { args, .. } => {
                for arg in args {
                    arg.collect_type_variables(names);
                }
            }
            Type::AliasRef { arguments, .. } => {
                for arg in arguments {
                    arg.collect_type_variables(names);
                }
            }
            _ => {}
        }
    }
}

/// A resolved callable parameter. Anonymous parameters originate in
/// `Callable[[...], R]` and are positional-only by specification.
#[derive(Debug, Clone, PartialEq)]
pub struct CallableParam {
    pub name: Option<String>,
    pub kind: ParamKind,
    pub ty: Type,
    pub has_default: bool,
}

/// Public normalized view of one callable parameter. `required` is the
/// inverse of a declaration default after `Unpack[TypedDict]` expansion.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterShape {
    pub name: Option<String>,
    pub kind: ParamKind,
    pub ty: Type,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallableSignature {
    pub parameters: Vec<ParameterShape>,
    pub return_type: Type,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallArgumentShape {
    Positional(Type),
    Keyword { name: String, ty: Type },
    FixedTuple(Vec<Type>),
    TypedKeywords(DeclId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpansionFailure {
    UnknownTupleLength,
    UnknownKeywordSet,
    UnsupportedMapping,
}

/// A statically addressable value whose flow type can be narrowed. Names are
/// scope-local semantic bindings; projections are canonical structural paths
/// rooted at one of those bindings.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Place {
    Local(String),
    Field { base: Box<Place>, field: String },
    TupleIndex { base: Box<Place>, index: usize },
    TypedDictKey { base: Box<Place>, key: String },
}

type FlowFact = (Place, Type);
type FlowFacts = Vec<FlowFact>;
type ConditionalFact = (Place, Option<Type>, Option<Type>);
type ConditionalFacts = Vec<ConditionalFact>;

impl Place {
    fn base(&self) -> Option<&Place> {
        match self {
            Place::Local(_) => None,
            Place::Field { base, .. }
            | Place::TupleIndex { base, .. }
            | Place::TypedDictKey { base, .. } => Some(base),
        }
    }

    fn is_same_or_descendant_of(&self, root: &Place) -> bool {
        self == root
            || self
                .base()
                .is_some_and(|base| base.is_same_or_descendant_of(root))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InvalidationCause {
    Assignment(Place),
    ContainerWrite(Place),
    MutableCallArgument(Place),
    LoopBackEdge,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NarrowingSnapshot {
    pub place: Place,
    pub declared: Type,
    pub narrowed: Type,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AliasApplication {
    pub alias: DeclId,
    pub arguments: Vec<Type>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AliasProductivityError {
    NakedCycle(Vec<DeclId>),
    NonProductiveCycle(Vec<DeclId>),
    ArityChangingCycle(DeclId),
    UnresolvedApplication(DeclId),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AliasGraph {
    pub aliases: std::collections::BTreeMap<DeclId, Type>,
    pub parameters: std::collections::BTreeMap<DeclId, Vec<String>>,
}

pub fn validate_recursive_aliases(graph: &AliasGraph) -> Vec<AliasProductivityError> {
    validate_recursive_aliases_inner(graph, None)
}

fn validate_recursive_aliases_controlled(
    graph: &AliasGraph,
    work: &WorkControl,
) -> Vec<AliasProductivityError> {
    validate_recursive_aliases_inner(graph, Some(work))
}

fn validate_recursive_aliases_inner(
    graph: &AliasGraph,
    work: Option<&WorkControl>,
) -> Vec<AliasProductivityError> {
    let mut errors = Vec::new();
    // Work component-by-component so mutual recursion is resolved against one
    // canonical graph, independent of source order or import spelling.
    for component in alias_components(graph, work) {
        for alias in component {
            if work.is_some_and(|work| work.checkpoint(1).is_err()) {
                return errors;
            }
            let Some(params) = graph.parameters.get(&alias) else {
                continue;
            };
            let application = AliasApplication {
                alias: alias.clone(),
                arguments: params.iter().cloned().map(Type::Var).collect(),
            };
            let Some(body) = graph.aliases.get(&alias) else {
                errors.push(AliasProductivityError::UnresolvedApplication(alias));
                continue;
            };
            validate_alias_type(
                body,
                graph,
                &mut vec![application],
                false,
                matches!(body, Type::AliasRef { .. }),
                &mut errors,
                work,
            );
        }
    }
    errors.dedup();
    errors
}

fn alias_components(graph: &AliasGraph, work: Option<&WorkControl>) -> Vec<Vec<DeclId>> {
    fn dependencies(ty: &Type, into: &mut BTreeSet<DeclId>, work: Option<&WorkControl>) {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return;
        }
        match ty {
            Type::AliasRef { alias, arguments } => {
                into.insert(alias.clone());
                for argument in arguments {
                    dependencies(argument, into, work);
                }
            }
            Type::List(inner)
            | Type::Set(inner)
            | Type::VarTuple(inner)
            | Type::ClassObject(inner)
            | Type::Final(inner)
            | Type::ClassVar(inner)
            | Type::TypeGuard(inner)
            | Type::TypeIs(inner) => dependencies(inner, into, work),
            Type::Dict(key, value) => {
                dependencies(key, into, work);
                dependencies(value, into, work);
            }
            Type::Tuple(items) | Type::Union(items) => {
                for item in items {
                    dependencies(item, into, work);
                }
            }
            Type::Callable { params, ret } => {
                for parameter in params.iter().flatten() {
                    dependencies(&parameter.ty, into, work);
                }
                dependencies(ret, into, work);
            }
            Type::Class { args, .. } => {
                for argument in args {
                    dependencies(argument, into, work);
                }
            }
            _ => {}
        }
    }

    fn finish(
        node: &DeclId,
        graph: &BTreeMap<DeclId, BTreeSet<DeclId>>,
        seen: &mut BTreeSet<DeclId>,
        order: &mut Vec<DeclId>,
        work: Option<&WorkControl>,
    ) {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return;
        }
        if !seen.insert(node.clone()) {
            return;
        }
        if let Some(edges) = graph.get(node) {
            for edge in edges {
                finish(edge, graph, seen, order, work);
            }
        }
        order.push(node.clone());
    }

    fn collect(
        node: &DeclId,
        reverse: &BTreeMap<DeclId, BTreeSet<DeclId>>,
        seen: &mut BTreeSet<DeclId>,
        component: &mut Vec<DeclId>,
        work: Option<&WorkControl>,
    ) {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return;
        }
        if !seen.insert(node.clone()) {
            return;
        }
        component.push(node.clone());
        if let Some(edges) = reverse.get(node) {
            for edge in edges {
                collect(edge, reverse, seen, component, work);
            }
        }
    }

    let mut adjacency = BTreeMap::new();
    for alias in graph.parameters.keys() {
        let mut edges = BTreeSet::new();
        if let Some(body) = graph.aliases.get(alias) {
            dependencies(body, &mut edges, work);
        }
        edges.retain(|edge| graph.parameters.contains_key(edge));
        adjacency.insert(alias.clone(), edges);
    }
    let mut reverse: BTreeMap<DeclId, BTreeSet<DeclId>> = graph
        .parameters
        .keys()
        .cloned()
        .map(|alias| (alias, BTreeSet::new()))
        .collect();
    for (source, targets) in &adjacency {
        for target in targets {
            reverse
                .entry(target.clone())
                .or_default()
                .insert(source.clone());
        }
    }

    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for alias in graph.parameters.keys() {
        finish(alias, &adjacency, &mut seen, &mut order, work);
    }
    seen.clear();
    let mut components = Vec::new();
    while let Some(alias) = order.pop() {
        if seen.contains(&alias) {
            continue;
        }
        let mut component = Vec::new();
        collect(&alias, &reverse, &mut seen, &mut component, work);
        component.sort();
        components.push(component);
    }
    components
}

fn validate_alias_type(
    ty: &Type,
    graph: &AliasGraph,
    stack: &mut Vec<AliasApplication>,
    guarded: bool,
    naked_body: bool,
    errors: &mut Vec<AliasProductivityError>,
    work: Option<&WorkControl>,
) {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return;
    }
    match ty {
        Type::AliasRef { alias, arguments } => {
            let Some(params) = graph.parameters.get(alias) else {
                errors.push(AliasProductivityError::UnresolvedApplication(alias.clone()));
                return;
            };
            if params.len() != arguments.len() {
                errors.push(AliasProductivityError::UnresolvedApplication(alias.clone()));
                return;
            }
            if let Some(position) = stack.iter().position(|frame| frame.alias == *alias) {
                if stack[position].arguments != *arguments {
                    errors.push(AliasProductivityError::ArityChangingCycle(alias.clone()));
                } else if !guarded {
                    let cycle = stack[position..]
                        .iter()
                        .map(|frame| frame.alias.clone())
                        .chain(std::iter::once(alias.clone()))
                        .collect();
                    errors.push(if naked_body && stack[position..].len() == 1 {
                        AliasProductivityError::NakedCycle(cycle)
                    } else {
                        AliasProductivityError::NonProductiveCycle(cycle)
                    });
                }
                return;
            }
            let Some(body) = graph.aliases.get(alias) else {
                errors.push(AliasProductivityError::UnresolvedApplication(alias.clone()));
                return;
            };
            let substitutions = params
                .iter()
                .zip(arguments.iter())
                .map(|(param, argument)| (param.as_str(), argument))
                .collect();
            let body = body.subst_controlled(&substitutions, work);
            stack.push(AliasApplication {
                alias: alias.clone(),
                arguments: arguments.clone(),
            });
            validate_alias_type(&body, graph, stack, guarded, naked_body, errors, work);
            stack.pop();
        }
        Type::Union(members) => {
            let terminal_alternative = members
                .iter()
                .any(|member| !contains_alias_ref(member, work));
            for member in members {
                validate_alias_type(
                    member,
                    graph,
                    stack,
                    guarded || terminal_alternative,
                    false,
                    errors,
                    work,
                );
            }
        }
        Type::List(inner)
        | Type::Set(inner)
        | Type::VarTuple(inner)
        | Type::ClassObject(inner)
        | Type::TypeGuard(inner)
        | Type::TypeIs(inner) => {
            validate_alias_type(inner, graph, stack, true, false, errors, work);
        }
        Type::Final(inner) | Type::ClassVar(inner) => {
            validate_alias_type(inner, graph, stack, guarded, false, errors, work);
        }
        Type::Dict(key, value) => {
            validate_alias_type(key, graph, stack, true, false, errors, work);
            validate_alias_type(value, graph, stack, true, false, errors, work);
        }
        Type::Tuple(items) => {
            for item in items {
                validate_alias_type(item, graph, stack, true, false, errors, work);
            }
        }
        Type::Callable { params, ret } => {
            for parameter in params.iter().flatten() {
                validate_alias_type(&parameter.ty, graph, stack, true, false, errors, work);
            }
            validate_alias_type(ret, graph, stack, true, false, errors, work);
        }
        Type::Class { args, .. } => {
            for argument in args {
                validate_alias_type(argument, graph, stack, true, false, errors, work);
            }
        }
        Type::Error => {
            if let Some(frame) = stack.last() {
                errors.push(AliasProductivityError::UnresolvedApplication(
                    frame.alias.clone(),
                ));
            }
        }
        _ => {}
    }
}

fn contains_alias_ref(ty: &Type, work: Option<&WorkControl>) -> bool {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return true;
    }
    match ty {
        Type::AliasRef { .. } => true,
        Type::List(inner)
        | Type::Set(inner)
        | Type::VarTuple(inner)
        | Type::ClassObject(inner)
        | Type::Final(inner)
        | Type::ClassVar(inner)
        | Type::TypeGuard(inner)
        | Type::TypeIs(inner) => contains_alias_ref(inner, work),
        Type::Dict(key, value) => contains_alias_ref(key, work) || contains_alias_ref(value, work),
        Type::Tuple(items) | Type::Union(items) => {
            items.iter().any(|item| contains_alias_ref(item, work))
        }
        Type::Callable { params, ret } => {
            contains_alias_ref(ret, work)
                || params
                    .iter()
                    .flatten()
                    .any(|parameter| contains_alias_ref(&parameter.ty, work))
        }
        Type::Class { args, .. } => args.iter().any(|arg| contains_alias_ref(arg, work)),
        _ => false,
    }
}

/// Variance inferred for a user-defined generic parameter (M19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variance {
    Invariant,
    Covariant,
    Contravariant,
}

/// Resolved semantic metadata for one PEP 695 parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeParamRule {
    pub name: String,
    pub bound: Option<Type>,
    pub constraints: Vec<Type>,
    pub default: Option<Type>,
    pub variance: Variance,
}

impl CallableParam {
    fn anonymous(ty: Type) -> Self {
        Self {
            name: None,
            kind: ParamKind::PositionalOnly,
            ty,
            has_default: false,
        }
    }

    fn from_decl(param: &Param, ty: Type) -> Self {
        Self {
            name: Some(param.name.clone()),
            kind: param.kind,
            ty,
            has_default: param.default.is_some(),
        }
    }

    fn subst_controlled(&self, map: &HashMap<&str, &Type>, work: Option<&WorkControl>) -> Self {
        Self {
            name: self.name.clone(),
            kind: self.kind,
            ty: self.ty.subst_controlled(map, work),
            has_default: self.has_default,
        }
    }
}

impl Type {
    /// Heap payload owned recursively by this type, excluding the inline root.
    pub(crate) fn retained_heap_bytes(&self) -> usize {
        fn boxed(inner: &Type) -> usize {
            std::mem::size_of::<Type>().saturating_add(inner.retained_heap_bytes())
        }

        fn types(values: &Vec<Type>) -> usize {
            values
                .capacity()
                .saturating_mul(std::mem::size_of::<Type>())
                .saturating_add(values.iter().fold(0usize, |total, value| {
                    total.saturating_add(value.retained_heap_bytes())
                }))
        }

        match self {
            Type::List(inner)
            | Type::Set(inner)
            | Type::VarTuple(inner)
            | Type::ClassObject(inner)
            | Type::TypeGuard(inner)
            | Type::TypeIs(inner)
            | Type::Final(inner)
            | Type::ClassVar(inner) => boxed(inner),
            Type::Dict(key, value) => boxed(key).saturating_add(boxed(value)),
            Type::Tuple(values) | Type::Union(values) => types(values),
            Type::Callable { params, ret } => {
                let parameters = params.as_ref().map_or(0, |parameters| {
                    parameters
                        .capacity()
                        .saturating_mul(std::mem::size_of::<CallableParam>())
                        .saturating_add(parameters.iter().fold(0usize, |total, parameter| {
                            total
                                .saturating_add(parameter.name.as_ref().map_or(0, String::capacity))
                                .saturating_add(parameter.ty.retained_heap_bytes())
                        }))
                });
                parameters.saturating_add(boxed(ret))
            }
            Type::Class { name, args } => name.capacity().saturating_add(types(args)),
            Type::Module(module) => module.as_str().len(),
            Type::AliasRef { alias, arguments } => alias
                .module
                .as_str()
                .len()
                .saturating_add(alias.name.capacity())
                .saturating_add(types(arguments)),
            Type::Var(name) => name.capacity(),
            Type::Lit(LitVal::Str(value)) => value.capacity(),
            Type::EnumMember { owner, member } => {
                owner.capacity().saturating_add(member.capacity())
            }
            _ => 0,
        }
    }

    fn contains_error_controlled(&self, work: Option<&WorkControl>) -> bool {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return true;
        }
        match self {
            Type::Error => true,
            Type::List(element)
            | Type::Set(element)
            | Type::VarTuple(element)
            | Type::ClassObject(element)
            | Type::Final(element)
            | Type::ClassVar(element)
            | Type::TypeGuard(element)
            | Type::TypeIs(element) => element.contains_error_controlled(work),
            Type::Tuple(elements) | Type::Union(elements) => elements
                .iter()
                .any(|element| element.contains_error_controlled(work)),
            Type::AliasRef { arguments, .. }
            | Type::Class {
                args: arguments, ..
            } => arguments
                .iter()
                .any(|argument| argument.contains_error_controlled(work)),
            Type::Dict(key, value) => {
                key.contains_error_controlled(work) || value.contains_error_controlled(work)
            }
            Type::Callable { params, ret } => {
                ret.contains_error_controlled(work)
                    || params.as_ref().is_some_and(|parameters| {
                        parameters
                            .iter()
                            .any(|parameter| parameter.ty.contains_error_controlled(work))
                    })
            }
            _ => false,
        }
    }

    fn qualified_display_controlled(&self, work: Option<&WorkControl>) -> String {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return "<analysis stopped>".to_string();
        }
        match self {
            Type::Class { name, args } => {
                if args.is_empty() {
                    name.clone()
                } else {
                    format!(
                        "{}[{}]",
                        name,
                        args.iter()
                            .map(|argument| argument.qualified_display_controlled(work))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            }
            Type::ClassObject(instance) => {
                format!("type[{}]", instance.qualified_display_controlled(work))
            }
            Type::EnumMember { owner, member } => format!("Literal[{owner}.{member}]"),
            _ => self.display_controlled(work),
        }
    }

    fn collision_identity(&self) -> Option<(&str, &str)> {
        match self {
            Type::Class { name, .. } => Some((
                name.rsplit_once("::")
                    .map_or(name.as_str(), |(_, leaf)| leaf),
                name,
            )),
            Type::ClassObject(instance) => instance.collision_identity(),
            Type::EnumMember { owner, .. } => Some((
                owner
                    .rsplit_once("::")
                    .map_or(owner.as_str(), |(_, leaf)| leaf),
                owner,
            )),
            _ => None,
        }
    }

    fn comparison_displays(&self, other: &Type, work: Option<&WorkControl>) -> (String, String) {
        let collides = matches!(
            (self.collision_identity(), other.collision_identity()),
            (Some((left_leaf, left)), Some((right_leaf, right)))
                if left_leaf == right_leaf && left != right
        );
        if collides {
            (
                self.qualified_display_controlled(work),
                other.qualified_display_controlled(work),
            )
        } else {
            (
                self.display_controlled(work),
                other.display_controlled(work),
            )
        }
    }

    /// Core value-flow relation. Does `self` accept a value of type `other`?
    ///
    /// This is the context-free half of M17's assignability engine. Protocol
    /// structure needs the class table and is layered on by
    /// `Checker::ty_accepts`; every other assignment/call/return relation is
    /// defined here. Mutable containers and user generics are invariant,
    /// tuples are covariant, callable inputs are contravariant, callable
    /// outputs are covariant, and unions use subset semantics.
    fn accepts_controlled(&self, other: &Type, work: Option<&WorkControl>) -> bool {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return false;
        }
        if matches!(self, Type::Error) || matches!(other, Type::Error) {
            return true;
        }
        // The bottom type (`Never`/`NoReturn`) is assignable to everything:
        // an expression typed `Never` never produces a value on any path.
        if matches!(other, Type::Never) {
            return true;
        }
        if matches!(self, Type::Class { name, args } if name == "object" && args.is_empty()) {
            return true;
        }
        if matches!((self, other),
            (Type::Class { name: base, args: base_args }, Type::Class { name: child, args: child_args })
                if base == "Exception" && is_exception_name(child) && base_args.is_empty() && child_args.is_empty())
        {
            return true;
        }
        match self {
            Type::Final(inner) | Type::ClassVar(inner) => inner.accepts_controlled(other, work),
            Type::Never => false,
            Type::Lit(v) => matches!(other, Type::Lit(w) if v == w),
            Type::EnumMember { owner, member } => matches!(
                other,
                Type::EnumMember {
                    owner: other_owner,
                    member: other_member,
                } if owner == other_owner && member == other_member
            ),
            Type::Union(members) => {
                // `self` is a union: it accepts `other` if every member of
                // `other` is accepted by at least one of our members (i.e. the
                // union on the right is a subset of ours). A plain value is
                // accepted if any member accepts it.
                match other {
                    Type::Union(others) => others
                        .iter()
                        .all(|o| members.iter().any(|m| m.accepts_controlled(o, work))),
                    other => members.iter().any(|m| m.accepts_controlled(other, work)),
                }
            }
            Type::List(ta) => match other {
                Type::List(tb) => {
                    ta.accepts_controlled(tb, work) && tb.accepts_controlled(ta, work)
                }
                _ => false,
            },
            Type::Set(ta) => match other {
                Type::Set(tb) => ta.accepts_controlled(tb, work) && tb.accepts_controlled(ta, work),
                _ => false,
            },
            Type::Dict(ka, va) => match other {
                Type::Dict(kb, vb) => {
                    ka.accepts_controlled(kb, work)
                        && kb.accepts_controlled(ka, work)
                        && va.accepts_controlled(vb, work)
                        && vb.accepts_controlled(va, work)
                }
                _ => false,
            },
            // Tuples are covariant in every element (typing spec "tuples"):
            // same length, each element position accepts.
            Type::Tuple(elems) => match other {
                Type::Tuple(other_elems) => {
                    elems.len() == other_elems.len()
                        && elems
                            .iter()
                            .zip(other_elems.iter())
                            .all(|(a, b)| a.accepts_controlled(b, work))
                }
                _ => false,
            },
            // A variadic tuple admits any fixed tuple whose every position
            // it accepts; two variadics compare by element.
            Type::VarTuple(elem) => match other {
                Type::VarTuple(other_elem) => elem.accepts_controlled(other_elem, work),
                Type::Tuple(elems) => elems.iter().all(|e| elem.accepts_controlled(e, work)),
                _ => false,
            },
            Type::Callable {
                params: pa,
                ret: ra,
            } => match other {
                Type::Callable {
                    params: pb,
                    ret: rb,
                } => {
                    // Unspecified params on either side: return-only check.
                    let params_ok = match (pa, pb) {
                        (None, _) | (_, None) => true,
                        (Some(required), Some(actual)) => {
                            signature_accepts_by(required, actual, &mut |want, got| {
                                want.accepts_controlled(got, work)
                            })
                        }
                    };
                    params_ok && ra.accepts_controlled(rb, work)
                }
                _ => false,
            },
            Type::Var(a) => matches!(other, Type::Var(b) if a == b),
            Type::Class { name: a, args: aa } => match other {
                Type::Class { name: b, args: bb } => {
                    // Invariant on type arguments (matching the containers):
                    // same name, same arity, mutually accepting args.
                    a == b
                        && aa.len() == bb.len()
                        && aa.iter().zip(bb.iter()).all(|(x, y)| {
                            x.accepts_controlled(y, work) && y.accepts_controlled(x, work)
                        })
                }
                Type::EnumMember { owner, .. } => a == owner && aa.is_empty(),
                _ => false,
            },
            Type::ClassObject(want) => match other {
                Type::ClassObject(actual) => want.accepts_controlled(actual, work),
                _ => false,
            },
            Type::Module(want) => matches!(other, Type::Module(actual) if want == actual),
            Type::AliasRef { alias, arguments } => matches!(
                other,
                Type::AliasRef { alias: actual, arguments: actual_args }
                    if alias == actual && arguments == actual_args
            ),
            Type::TypeGuard(_) | Type::TypeIs(_) => matches!(other, Type::Bool),
            // Primitives and `None`: exact match; `float` accepts `int`
            // (Python's annotation promotion) but not the reverse. A base type
            // accepts its own literal members (typing spec: a literal is a
            // subtype of its base; `Literal[-1]` widens to `int`).
            _ => matches!(
                (self, other),
                (Type::Int, Type::Int)
                    | (Type::Float, Type::Float)
                    | (Type::Bool, Type::Bool)
                    | (Type::Str, Type::Str)
                    | (Type::None, Type::None)
                    | (Type::Float, Type::Int)
                    | (Type::Bool, Type::TypeGuard(_))
                    | (Type::Bool, Type::TypeIs(_))
                    | (Type::Int, Type::Lit(LitVal::Int(_)))
                    | (Type::Float, Type::Lit(LitVal::Int(_)))
                    | (Type::Bool, Type::Lit(LitVal::Bool(_)))
                    | (Type::Str, Type::Lit(LitVal::Str(_)))
            ),
        }
    }

    /// Render the type the way the diagnostics and hover do (`int`,
    /// `list[int]`, `int | str`, ...).
    pub fn display(&self) -> String {
        self.display_controlled(None)
    }

    fn display_controlled(&self, work: Option<&WorkControl>) -> String {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return "<analysis stopped>".to_string();
        }
        match self {
            Type::Int => "int".into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Str => "str".into(),
            Type::None => "None".into(),
            Type::List(t) => format!("list[{}]", t.display_controlled(work)),
            Type::Set(t) => format!("set[{}]", t.display_controlled(work)),
            Type::Dict(k, v) => format!(
                "dict[{}, {}]",
                k.display_controlled(work),
                v.display_controlled(work)
            ),
            Type::Tuple(elems) if elems.is_empty() => "tuple[()]".into(),
            Type::Tuple(elems) => format!(
                "tuple[{}]",
                elems
                    .iter()
                    .map(|element| element.display_controlled(work))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Type::VarTuple(elem) => {
                format!("tuple[{}, ...]", elem.display_controlled(work))
            }
            Type::Callable { params, ret } => match params {
                None => format!("Callable[..., {}]", ret.display_controlled(work)),
                Some(ps)
                    if ps.iter().all(|p| {
                        p.name.is_none() && p.kind == ParamKind::PositionalOnly && !p.has_default
                    }) =>
                {
                    let ps = ps
                        .iter()
                        .map(|p| p.ty.display_controlled(work))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("Callable[[{ps}], {}]", ret.display_controlled(work))
                }
                Some(ps) => format!(
                    "def ({}) -> {}",
                    display_params(ps, work),
                    ret.display_controlled(work)
                ),
            },
            Type::Class { name, args } => {
                let leaf = name
                    .rsplit_once("::")
                    .map_or(name.as_str(), |(_, leaf)| leaf);
                if args.is_empty() {
                    leaf.to_string()
                } else {
                    let args = args
                        .iter()
                        .map(|argument| argument.display_controlled(work))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{leaf}[{args}]")
                }
            }
            Type::ClassObject(instance) => {
                format!("type[{}]", instance.display_controlled(work))
            }
            Type::Module(module) => format!("module[{module}]"),
            Type::AliasRef { alias, arguments } => {
                if arguments.is_empty() {
                    alias.name.clone()
                } else {
                    format!(
                        "{}[{}]",
                        alias.name,
                        arguments
                            .iter()
                            .map(|argument| argument.display_controlled(work))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            }
            Type::TypeGuard(target) => {
                format!("TypeGuard[{}]", target.display_controlled(work))
            }
            Type::TypeIs(target) => format!("TypeIs[{}]", target.display_controlled(work)),
            Type::Var(name) => name.clone(),
            Type::Union(members) => members
                .iter()
                .map(|member| member.display_controlled(work))
                .collect::<Vec<_>>()
                .join(" | "),
            Type::Final(t) => format!("Final[{}]", t.display_controlled(work)),
            Type::ClassVar(t) => format!("ClassVar[{}]", t.display_controlled(work)),
            Type::Lit(v) => format!("Literal[{v}]"),
            Type::EnumMember { owner, member } => {
                let leaf = owner
                    .rsplit_once("::")
                    .map_or(owner.as_str(), |(_, leaf)| leaf);
                format!("Literal[{leaf}.{member}]")
            }
            Type::Never => "Never".into(),
            Type::Error => "<error>".into(),
        }
    }

    /// Replace type variables by their binding (`T → int`) throughout the
    /// type. Unmapped variables stay as-is: they can only occur inside the
    /// declaring generic body, where they are meaningful on their own.
    pub(crate) fn subst_controlled(
        &self,
        map: &HashMap<&str, &Type>,
        work: Option<&WorkControl>,
    ) -> Type {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return Type::Error;
        }
        match self {
            Type::Var(v) => map
                .get(v.as_str())
                .map(|t| (*t).clone())
                .unwrap_or_else(|| self.clone()),
            Type::List(t) => Type::List(Box::new(t.subst_controlled(map, work))),
            Type::Set(t) => Type::Set(Box::new(t.subst_controlled(map, work))),
            Type::Dict(k, v) => Type::Dict(
                Box::new(k.subst_controlled(map, work)),
                Box::new(v.subst_controlled(map, work)),
            ),
            Type::Tuple(elems) => Type::Tuple(
                elems
                    .iter()
                    .map(|e| e.subst_controlled(map, work))
                    .collect(),
            ),
            Type::VarTuple(elem) => Type::VarTuple(Box::new(elem.subst_controlled(map, work))),
            Type::Callable { params, ret } => Type::Callable {
                params: params
                    .as_ref()
                    .map(|ps| ps.iter().map(|p| p.subst_controlled(map, work)).collect()),
                ret: Box::new(ret.subst_controlled(map, work)),
            },
            Type::Class { name, args } => Type::Class {
                name: name.clone(),
                args: args.iter().map(|a| a.subst_controlled(map, work)).collect(),
            },
            Type::ClassObject(instance) => {
                Type::ClassObject(Box::new(instance.subst_controlled(map, work)))
            }
            Type::AliasRef { alias, arguments } => Type::AliasRef {
                alias: alias.clone(),
                arguments: arguments
                    .iter()
                    .map(|argument| argument.subst_controlled(map, work))
                    .collect(),
            },
            Type::TypeGuard(target) => {
                Type::TypeGuard(Box::new(target.subst_controlled(map, work)))
            }
            Type::TypeIs(target) => Type::TypeIs(Box::new(target.subst_controlled(map, work))),
            Type::Union(members) => Type::Union(
                members
                    .iter()
                    .map(|m| m.subst_controlled(map, work))
                    .collect(),
            ),
            Type::Final(t) => Type::Final(Box::new(t.subst_controlled(map, work))),
            Type::ClassVar(t) => Type::ClassVar(Box::new(t.subst_controlled(map, work))),
            // `Never` and singleton literal types carry no type variables.
            other => other.clone(),
        }
    }
}

/// The inferred type of every expression checked, keyed by the expression's
/// start byte offset. Hover uses this to answer "what is the type under the
/// cursor?" without re-walking the AST.
#[derive(Debug, Clone, Default)]
pub struct TypeMap {
    pub(crate) entries: Vec<(Span, TextRange, Type)>,
    narrowings: Vec<NarrowingSnapshot>,
    pub(crate) bindings: Vec<BindingType>,
    pub(crate) calls: Vec<FunctionSpecialization>,
    implicit_aliases: Vec<Span>,
    collection_methods: HashMap<u32, CollectionReceiver>,
}

/// Receiver kind selected by checked method resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionReceiver {
    Dict,
    List,
    Set,
}

/// One source binding before or after specialization. `type_parameters` are
/// the free variables of its defining generic function or class template.
#[derive(Debug, Clone, PartialEq)]
pub struct BindingType {
    pub module: ModuleId,
    pub name: String,
    pub span: Span,
    pub ty: Type,
    pub owner: Option<DeclId>,
    pub type_parameters: Vec<String>,
}

/// A checked call signature after solving the callee's own type parameters.
/// Calls inside a generic template can still contain the caller's variables;
/// they are specialized when that caller is instantiated.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionSpecialization {
    pub declaration: DeclId,
    pub call_site: Span,
    pub type_arguments: Vec<Type>,
    pub parameters: Vec<CallableParam>,
    pub return_type: Type,
    pub caller: Option<DeclId>,
    pub caller_type_parameters: Vec<String>,
}

/// Concrete bindings and callable instances in the finite program described
/// by an analysis result. Generic declarations with no use remain templates.
#[derive(Debug, Clone, Default)]
pub struct MonomorphizedTypes {
    pub bindings: Vec<BindingType>,
    pub functions: Vec<FunctionSpecialization>,
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum MonomorphizationError {
    Limit,
    Unresolved(String),
}

impl TypeMap {
    pub fn is_implicit_alias(&self, span: Span) -> bool {
        self.implicit_aliases.contains(&span)
    }

    pub fn collection_receiver(&self, span: Span) -> Option<CollectionReceiver> {
        self.collection_methods.get(&span.offset).copied()
    }

    pub fn bindings(&self) -> &[BindingType] {
        &self.bindings
    }

    pub fn function_specializations(&self) -> &[FunctionSpecialization] {
        &self.calls
    }

    /// Heap payload retained by hover/type-flow data, excluding this inline
    /// value. Vector spare capacity is included in the accounting.
    pub(crate) fn retained_heap_bytes(&self) -> usize {
        let entries = self
            .entries
            .capacity()
            .saturating_mul(std::mem::size_of::<(Span, TextRange, Type)>())
            .saturating_add(self.entries.iter().fold(0usize, |total, (_, _, ty)| {
                total.saturating_add(ty.retained_heap_bytes())
            }));
        let narrowings = self
            .narrowings
            .capacity()
            .saturating_mul(std::mem::size_of::<NarrowingSnapshot>())
            .saturating_add(self.narrowings.iter().fold(0usize, |total, snapshot| {
                total
                    .saturating_add(place_retained_heap_bytes(&snapshot.place))
                    .saturating_add(snapshot.declared.retained_heap_bytes())
                    .saturating_add(snapshot.narrowed.retained_heap_bytes())
            }));
        let bindings = self
            .bindings
            .capacity()
            .saturating_mul(std::mem::size_of::<BindingType>())
            .saturating_add(self.bindings.iter().fold(0usize, |total, binding| {
                total
                    .saturating_add(binding.module.0.capacity())
                    .saturating_add(binding.name.capacity())
                    .saturating_add(binding.ty.retained_heap_bytes())
                    .saturating_add(binding.owner.as_ref().map_or(0, |owner| {
                        owner
                            .module
                            .0
                            .capacity()
                            .saturating_add(owner.name.capacity())
                    }))
                    .saturating_add(
                        binding
                            .type_parameters
                            .capacity()
                            .saturating_mul(std::mem::size_of::<String>()),
                    )
                    .saturating_add(
                        binding
                            .type_parameters
                            .iter()
                            .map(String::capacity)
                            .sum::<usize>(),
                    )
            }));
        let calls = self
            .calls
            .capacity()
            .saturating_mul(std::mem::size_of::<FunctionSpecialization>())
            .saturating_add(self.calls.iter().fold(0usize, |total, call| {
                total
                    .saturating_add(call.declaration.module.0.capacity())
                    .saturating_add(call.declaration.name.capacity())
                    .saturating_add(call.caller.as_ref().map_or(0, |caller| {
                        caller
                            .module
                            .0
                            .capacity()
                            .saturating_add(caller.name.capacity())
                    }))
                    .saturating_add(
                        call.type_arguments
                            .capacity()
                            .saturating_mul(std::mem::size_of::<Type>()),
                    )
                    .saturating_add(
                        call.type_arguments
                            .iter()
                            .map(Type::retained_heap_bytes)
                            .sum::<usize>(),
                    )
                    .saturating_add(
                        call.parameters
                            .capacity()
                            .saturating_mul(std::mem::size_of::<CallableParam>()),
                    )
                    .saturating_add(call.parameters.iter().fold(0usize, |subtotal, param| {
                        subtotal
                            .saturating_add(param.name.as_ref().map_or(0, String::capacity))
                            .saturating_add(param.ty.retained_heap_bytes())
                    }))
                    .saturating_add(call.return_type.retained_heap_bytes())
                    .saturating_add(
                        call.caller_type_parameters
                            .capacity()
                            .saturating_mul(std::mem::size_of::<String>()),
                    )
                    .saturating_add(
                        call.caller_type_parameters
                            .iter()
                            .map(String::capacity)
                            .sum::<usize>(),
                    )
            }));
        entries
            .saturating_add(narrowings)
            .saturating_add(bindings)
            .saturating_add(calls)
            .saturating_add(
                self.collection_methods
                    .capacity()
                    .saturating_mul(std::mem::size_of::<(u32, CollectionReceiver)>()),
            )
            .saturating_add(
                self.implicit_aliases
                    .capacity()
                    .saturating_mul(std::mem::size_of::<Span>()),
            )
    }

    fn insert(&mut self, span: Span, ty: Type) {
        self.entries.push((span, TextRange::empty(span.offset), ty));
    }

    pub(crate) fn attach_source_ranges(&mut self, source: &str) {
        let tokens = applepie_lexer::lex(source).unwrap_or_default();
        for (span, range, _) in &mut self.entries {
            let start = span.offset;
            let token_end = tokens
                .iter()
                .enumerate()
                .find(|(_, token)| token.span.offset == start && token.end_offset > start)
                .map(|(index, token)| {
                    if matches!(
                        token.kind,
                        applepie_token::TokenKind::Def
                            | applepie_token::TokenKind::Class
                            | applepie_token::TokenKind::Import
                            | applepie_token::TokenKind::Dot
                    ) {
                        tokens[index + 1..]
                            .iter()
                            .find(|next| matches!(next.kind, applepie_token::TokenKind::Ident(_)))
                            .map_or(token.end_offset, |name| name.end_offset)
                    } else {
                        token.end_offset
                    }
                });
            let fallback_end = usize::try_from(start)
                .ok()
                .filter(|offset| *offset < source.len() && source.is_char_boundary(*offset))
                .and_then(|offset| {
                    source[offset..]
                        .chars()
                        .next()
                        .map(|ch| offset + ch.len_utf8())
                })
                .and_then(|end| u32::try_from(end).ok())
                .unwrap_or(start);
            if let Some(checked) =
                TextRange::checked(source, start, token_end.unwrap_or(fallback_end))
            {
                *range = checked;
            }
        }
    }

    fn insert_narrowing(&mut self, snapshot: NarrowingSnapshot) {
        self.narrowings.push(snapshot);
    }

    /// The innermost expression covering `offset` and its inferred type. A
    /// covering expression is the one with the largest start offset at or
    /// before `offset`; on a tie (e.g. `f(x)` — the callee and the call share
    /// the callee's start) the last recorded (the composite) wins. Picking the
    /// largest start, rather than the last recorded, keeps `def`/`class`
    /// records (inserted at the module statement's start, after their bodies)
    /// from shadowing the locals inside them.
    pub fn type_at(&self, offset: u32) -> Option<(Span, &Type)> {
        self.entry_at(offset).map(|(span, _, ty)| (*span, ty))
    }

    /// The exact source range selected for a hover query and its inferred
    /// type. Unlike the legacy start-span API, whitespace after an expression
    /// is not considered part of that expression.
    pub fn type_range_at(&self, offset: u32) -> Option<(TextRange, &Type)> {
        self.entry_at(offset).map(|(_, range, ty)| (*range, ty))
    }

    fn entry_at(&self, offset: u32) -> Option<&(Span, TextRange, Type)> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, (_, range, _))| range.start <= offset && offset < range.end)
            .max_by_key(|(index, (_, range, _))| {
                (
                    range.start,
                    std::cmp::Reverse(range.end - range.start),
                    *index,
                )
            })
            .map(|(_, entry)| entry)
    }

    pub fn callable_signature_at(&self, offset: u32) -> Option<CallableSignature> {
        let (
            _,
            Type::Callable {
                params: Some(params),
                ret,
            },
        ) = self.type_at(offset)?
        else {
            return None;
        };
        Some(CallableSignature {
            parameters: params
                .iter()
                .map(|param| ParameterShape {
                    name: param.name.clone(),
                    kind: param.kind,
                    ty: param.ty.clone(),
                    required: !param.has_default,
                })
                .collect(),
            return_type: (**ret).clone(),
        })
    }

    pub fn narrowings_at(&self, offset: u32) -> impl Iterator<Item = &NarrowingSnapshot> {
        let latest = self
            .narrowings
            .iter()
            .filter(|snapshot| snapshot.span.offset <= offset)
            .map(|snapshot| snapshot.span.offset)
            .max();
        self.narrowings
            .iter()
            .filter(move |snapshot| Some(snapshot.span.offset) == latest)
    }
}

fn place_retained_heap_bytes(place: &Place) -> usize {
    match place {
        Place::Local(name) => name.capacity(),
        Place::Field { base, field } | Place::TypedDictKey { base, key: field } => {
            std::mem::size_of::<Place>()
                .saturating_add(place_retained_heap_bytes(base))
                .saturating_add(field.capacity())
        }
        Place::TupleIndex { base, .. } => {
            std::mem::size_of::<Place>().saturating_add(place_retained_heap_bytes(base))
        }
    }
}

/// A declared function signature (name → params + return type).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FunctionSig {
    params: Vec<CallableParam>,
    return_type: Type,
    /// Declared type parameters (`[T]`); signatures carry `Type::Var`
    /// placeholders resolved against them.
    type_params: Vec<String>,
    /// `print` accepts any number of arguments (variadic).
    variadic: bool,
}

#[derive(Debug, Clone)]
enum CheckedCallKind {
    Positional,
    VariablePositional,
    Keyword(String),
}

#[derive(Debug, Clone)]
struct CheckedCallArgument {
    kind: CheckedCallKind,
    ty: Type,
    source_index: usize,
    span: Span,
    /// Optional TypedDict keys may be present at runtime, but cannot satisfy
    /// a required parameter on every call path.
    definite: bool,
    expanded: bool,
}

/// A declared class: its fields (name → type, with Final flag), methods,
/// and declared bases (for protocol conformance).
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ClassInfo {
    /// The declared class name; `Self` inside the body resolves to this class
    /// instantiated with the class's own type parameters.
    pub(crate) name: String,
    /// Declared bases in written order: name plus resolved type arguments
    /// (`(Container[int], Protocol)`, M15). Arguments resolve with the
    /// class's own `type_params` in scope; unresolvable ones stay `Error`
    /// and are reported by the conformance pass.
    bases: Vec<(String, Vec<Type>)>,
    /// Declared type-parameter names (`[T]`); field and method types may
    /// reference them as `Type::Var`.
    type_params: Vec<String>,
    param_rules: Vec<TypeParamRule>,
    /// M22 synthesized mapping record. Its `fields` are required string keys,
    /// not instance attributes, and instances remain ordinary dictionaries at
    /// runtime.
    is_typed_dict: bool,
    /// Unqualified fields are required unless `total=False` was written on
    /// this declaration. Required/NotRequired override this per field.
    typed_dict_total: bool,
    typed_dict_inherited_fields: HashSet<String>,
    typed_dict_redeclared_fields: HashSet<String>,
    /// M23 immutable nominal tuple record. Field order defines both the
    /// synthesized constructor and positional tuple view.
    is_named_tuple: bool,
    /// M24 mutable nominal record. Ordered non-ClassVar fields synthesize an
    /// `__init__` signature unless the body declares one explicitly.
    is_dataclass: bool,
    dataclass_init: bool,
    dataclass_repr: bool,
    dataclass_eq: bool,
    dataclass_frozen: bool,
    dataclass_kw_only: bool,
    dataclass_order: bool,
    dataclass_unsafe_hash: bool,
    dataclass_match_args: bool,
    dataclass_slots: bool,
    is_runtime_protocol: bool,
    /// M25 nominal enum declaration. The map stores every public spelling and
    /// its canonical first-declared member name; equal values are aliases.
    is_enum: bool,
    enum_members: HashMap<String, String>,
    /// Keys that must be present in a TypedDict value. Other declared fields
    /// use `NotRequired[T]` and become default-capable under `Unpack`.
    required_fields: HashSet<String>,
    field_order: Vec<String>,
    field_defaults: HashSet<String>,
    dataclass_keyword_only_fields: HashSet<String>,
    dataclass_init_only_fields: HashMap<String, Type>,
    fields: HashMap<String, (Type, bool)>, // (type, is_final)
    methods: HashMap<String, FunctionSig>,
}

/// A scope frame mapping names to types.
#[derive(Debug, Clone, Default)]
struct Scope {
    names: HashMap<String, Type>,
    globals: HashSet<String>,
    nonlocals: HashSet<String>,
    reads: HashSet<String>,
}

/// Declaration-only interface exchanged between modules by M21. Bodies are
/// still checked in their defining module; consumers receive only resolved
/// values, signatures, classes, aliases, and generic rules.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ModuleExports {
    pub(crate) values: HashMap<String, Type>,
    pub(crate) functions: HashMap<String, FunctionSig>,
    pub(crate) verified_predicates: HashSet<String>,
    pub(crate) classes: HashMap<String, ClassInfo>,
    pub(crate) class_names: HashSet<String>,
    /// Local source spelling to canonical `module::declaration` key.
    pub(crate) class_ids: HashMap<String, String>,
    pub(crate) aliases: HashMap<String, Type>,
    pub(crate) alias_params: HashMap<String, Vec<String>>,
    pub(crate) alias_ids: HashMap<String, DeclId>,
    pub(crate) alias_bodies: HashMap<DeclId, Type>,
    pub(crate) alias_parameters: HashMap<DeclId, Vec<String>>,
    pub(crate) generic_rules: HashMap<String, Vec<TypeParamRule>>,
    /// Read-only member tables for module-object values available while this
    /// interface is checked. This analysis context is not itself re-exported.
    pub(crate) module_members: HashMap<ModuleId, HashMap<String, Type>>,
    /// Defining module and declaration identity retained through re-exports.
    pub(crate) origins: HashMap<String, ModuleId>,
    pub(crate) declarations: HashMap<String, DeclId>,
}

impl ModuleExports {
    pub(crate) fn exported_type(&self, name: &str) -> Option<Type> {
        if let Some(ty) = self.values.get(name) {
            return Some(ty.clone());
        }
        if let Some(sig) = self.functions.get(name) {
            return Some(Type::Callable {
                params: Some(sig.params.clone()),
                ret: Box::new(sig.return_type.clone()),
            });
        }
        if let Some(class) = self.classes.get(name) {
            let canonical = self
                .class_ids
                .get(name)
                .cloned()
                .unwrap_or_else(|| class.name.clone());
            return Some(Type::ClassObject(Box::new(Type::Class {
                name: canonical,
                args: Vec::new(),
            })));
        }
        self.aliases.get(name).cloned()
    }

    pub(crate) fn exported_types(&self) -> HashMap<String, Type> {
        let mut names = HashSet::new();
        names.extend(self.values.keys().cloned());
        names.extend(self.functions.keys().cloned());
        names.extend(self.classes.keys().cloned());
        names.extend(self.aliases.keys().cloned());
        names
            .into_iter()
            .filter_map(|name| self.exported_type(&name).map(|ty| (name, ty)))
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn unresolved_export_names(&self) -> Vec<String> {
        self.unresolved_export_names_inner(None)
    }

    pub(crate) fn unresolved_export_names_controlled(&self, work: &WorkControl) -> Vec<String> {
        self.unresolved_export_names_inner(Some(work))
    }

    fn unresolved_export_names_inner(&self, work: Option<&WorkControl>) -> Vec<String> {
        fn signature_contains_error(
            signature: &FunctionSig,
            allow_self_receiver: bool,
            work: Option<&WorkControl>,
        ) -> bool {
            signature.return_type.contains_error_controlled(work)
                || signature
                    .params
                    .iter()
                    .enumerate()
                    .any(|(index, parameter)| {
                        parameter.ty.contains_error_controlled(work)
                            && !(allow_self_receiver
                                && index == 0
                                && parameter.name.as_deref() == Some("self"))
                    })
        }
        fn rule_contains_error(rule: &TypeParamRule, work: Option<&WorkControl>) -> bool {
            rule.bound
                .as_ref()
                .is_some_and(|ty| ty.contains_error_controlled(work))
                || rule
                    .constraints
                    .iter()
                    .any(|ty| ty.contains_error_controlled(work))
                || rule
                    .default
                    .as_ref()
                    .is_some_and(|ty| ty.contains_error_controlled(work))
        }

        let mut unresolved = BTreeSet::new();
        unresolved.extend(
            self.values
                .iter()
                .filter(|(_, ty)| ty.contains_error_controlled(work))
                .map(|(name, _)| name.clone()),
        );
        unresolved.extend(
            self.functions
                .iter()
                .filter(|(_, signature)| signature_contains_error(signature, false, work))
                .map(|(name, _)| name.clone()),
        );
        unresolved.extend(
            self.aliases
                .iter()
                .filter(|(_, ty)| ty.contains_error_controlled(work))
                .map(|(name, _)| name.clone()),
        );
        for (name, class) in &self.classes {
            let unresolved_class = class
                .bases
                .iter()
                .flat_map(|(_, arguments)| arguments)
                .any(|ty| ty.contains_error_controlled(work))
                || class
                    .param_rules
                    .iter()
                    .any(|rule| rule_contains_error(rule, work))
                || class
                    .fields
                    .values()
                    .any(|(ty, _)| ty.contains_error_controlled(work))
                || class
                    .methods
                    .values()
                    .any(|signature| signature_contains_error(signature, true, work));
            if unresolved_class {
                unresolved.insert(name.clone());
            }
        }
        for (name, rules) in &self.generic_rules {
            if rules.iter().any(|rule| rule_contains_error(rule, work)) {
                unresolved.insert(name.clone());
            }
        }
        unresolved.into_iter().collect()
    }
}

pub(crate) struct ContractIssue {
    pub(crate) name: String,
    pub(crate) message: String,
}

pub(crate) fn verify_interface_exports_controlled(
    interface: &ModuleExports,
    implementation: &ModuleExports,
    work: &WorkControl,
) -> Vec<ContractIssue> {
    verify_interface_exports_inner(interface, implementation, Some(work))
}

fn verify_interface_exports_inner(
    interface: &ModuleExports,
    implementation: &ModuleExports,
    work: Option<&WorkControl>,
) -> Vec<ContractIssue> {
    let mut alias_bodies = implementation.alias_bodies.clone();
    alias_bodies.extend(interface.alias_bodies.clone());
    let mut alias_parameters = implementation.alias_parameters.clone();
    alias_parameters.extend(interface.alias_parameters.clone());
    let accepts = |expected: &Type, actual: &Type| {
        alias_aware_accepts(expected, actual, &alias_bodies, &alias_parameters, work)
    };
    let mut names = BTreeSet::new();
    names.extend(interface.values.keys().cloned());
    names.extend(interface.functions.keys().cloned());
    names.extend(interface.classes.keys().cloned());
    names.extend(interface.aliases.keys().cloned());
    let mut issues = Vec::new();
    for name in names {
        let Some(expected) = interface.exported_type(&name) else {
            continue;
        };
        let Some(actual) = implementation.exported_type(&name) else {
            issues.push(ContractIssue {
                name: name.clone(),
                message: format!("implementation is missing interface export '{name}'"),
            });
            continue;
        };
        if qualifier_kind(&expected) != qualifier_kind(&actual) || !accepts(&expected, &actual) {
            issues.push(ContractIssue {
                name: name.clone(),
                message: format!(
                    "implementation export '{name}' has type {}, interface requires {}",
                    actual.display_controlled(work),
                    expected.display_controlled(work)
                ),
            });
            continue;
        }
        if let (Some(required), Some(provided)) = (
            interface.classes.get(&name),
            implementation.classes.get(&name),
        ) {
            if required.type_params.len() != provided.type_params.len()
                || required.param_rules != provided.param_rules
            {
                issues.push(ContractIssue {
                    name: name.clone(),
                    message: format!(
                        "implementation class '{name}' has incompatible generic parameters"
                    ),
                });
                continue;
            }
            let mut field_names: Vec<_> = required.fields.keys().cloned().collect();
            field_names.sort();
            for field in field_names {
                let (required_ty, required_final) = &required.fields[&field];
                match provided.fields.get(&field) {
                    Some((provided_ty, provided_final))
                        if required_final == provided_final
                            && qualifier_kind(required_ty) == qualifier_kind(provided_ty)
                            && accepts(required_ty, provided_ty) => {}
                    Some((provided_ty, _)) => issues.push(ContractIssue {
                        name: name.clone(),
                        message: format!(
                            "implementation field '{name}.{field}' has type {}, interface requires {}",
                            provided_ty.display_controlled(work),
                            required_ty.display_controlled(work)
                        ),
                    }),
                    None => issues.push(ContractIssue {
                        name: name.clone(),
                        message: format!("implementation is missing interface field '{name}.{field}'"),
                    }),
                }
            }
            let mut method_names: Vec<_> = required.methods.keys().cloned().collect();
            method_names.sort();
            for method in method_names {
                let required_sig = &required.methods[&method];
                let Some(provided_sig) = provided.methods.get(&method) else {
                    issues.push(ContractIssue {
                        name: name.clone(),
                        message: format!(
                            "implementation is missing interface method '{name}.{method}'"
                        ),
                    });
                    continue;
                };
                let required_ty = Type::Callable {
                    params: Some(required_sig.params.clone()),
                    ret: Box::new(required_sig.return_type.clone()),
                };
                let provided_ty = Type::Callable {
                    params: Some(provided_sig.params.clone()),
                    ret: Box::new(provided_sig.return_type.clone()),
                };
                if !accepts(&required_ty, &provided_ty) {
                    issues.push(ContractIssue {
                        name: name.clone(),
                        message: format!(
                            "implementation method '{name}.{method}' is incompatible with its interface"
                        ),
                    });
                }
            }
        }
    }
    issues
}

fn alias_aware_accepts(
    declared: &Type,
    actual: &Type,
    alias_bodies: &HashMap<DeclId, Type>,
    alias_parameters: &HashMap<DeclId, Vec<String>>,
    work: Option<&WorkControl>,
) -> bool {
    fn unfold(
        ty: &Type,
        alias_bodies: &HashMap<DeclId, Type>,
        alias_parameters: &HashMap<DeclId, Vec<String>>,
        work: Option<&WorkControl>,
    ) -> Option<Type> {
        let Type::AliasRef { alias, arguments } = ty else {
            return None;
        };
        let body = alias_bodies.get(alias)?;
        let params = alias_parameters.get(alias)?;
        if params.len() != arguments.len() {
            return None;
        }
        let substitutions = params
            .iter()
            .zip(arguments)
            .map(|(param, argument)| (param.as_str(), argument))
            .collect();
        Some(body.subst_controlled(&substitutions, work))
    }

    fn guarded(
        declared: &Type,
        actual: &Type,
        alias_bodies: &HashMap<DeclId, Type>,
        alias_parameters: &HashMap<DeclId, Vec<String>>,
        active: &mut HashSet<(String, String)>,
        work: Option<&WorkControl>,
    ) -> bool {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return false;
        }
        let key = (format!("{declared:?}"), format!("{actual:?}"));
        if !active.insert(key.clone()) {
            return true;
        }
        if declared.accepts_controlled(actual, work) {
            active.remove(&key);
            return true;
        }
        let relation = |left: &Type, right: &Type, active: &mut HashSet<(String, String)>| {
            guarded(left, right, alias_bodies, alias_parameters, active, work)
        };
        let accepted = match (declared, actual) {
            (Type::AliasRef { .. }, _) => unfold(declared, alias_bodies, alias_parameters, work)
                .is_some_and(|body| relation(&body, actual, active)),
            (_, Type::AliasRef { .. }) => unfold(actual, alias_bodies, alias_parameters, work)
                .is_some_and(|body| relation(declared, &body, active)),
            (Type::Final(left) | Type::ClassVar(left), _) => relation(left, actual, active),
            (_, Type::Final(right) | Type::ClassVar(right)) => relation(declared, right, active),
            (Type::List(left), Type::List(right)) => {
                relation(left, right, active) && relation(right, left, active)
            }
            (Type::Set(left), Type::Set(right)) => {
                relation(left, right, active) && relation(right, left, active)
            }
            (Type::Dict(lk, lv), Type::Dict(rk, rv)) => {
                relation(lk, rk, active)
                    && relation(rk, lk, active)
                    && relation(lv, rv, active)
                    && relation(rv, lv, active)
            }
            (Type::Tuple(left), Type::Tuple(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right)
                        .all(|(left, right)| relation(left, right, active))
            }
            (Type::VarTuple(left), Type::VarTuple(right)) => relation(left, right, active),
            (Type::VarTuple(left), Type::Tuple(right)) => {
                right.iter().all(|right| relation(left, right, active))
            }
            (
                Type::Callable {
                    params: Some(required),
                    ret: required_ret,
                },
                Type::Callable {
                    params: Some(provided),
                    ret: provided_ret,
                },
            ) => {
                signature_accepts_by(required, provided, &mut |want, got| {
                    relation(want, got, active)
                }) && relation(required_ret, provided_ret, active)
            }
            (Type::ClassObject(left), Type::ClassObject(right)) => relation(left, right, active),
            (
                Type::Class {
                    name: left_name,
                    args: left_args,
                },
                Type::Class {
                    name: right_name,
                    args: right_args,
                },
            ) => {
                left_name == right_name
                    && left_args.len() == right_args.len()
                    && left_args.iter().zip(right_args).all(|(left, right)| {
                        relation(left, right, active) && relation(right, left, active)
                    })
            }
            (Type::Union(members), _) => members
                .iter()
                .any(|member| relation(member, actual, active)),
            (_, Type::Union(members)) => members
                .iter()
                .all(|member| relation(declared, member, active)),
            _ => false,
        };
        active.remove(&key);
        accepted
    }

    guarded(
        declared,
        actual,
        alias_bodies,
        alias_parameters,
        &mut HashSet::new(),
        work,
    )
}

fn qualifier_kind(ty: &Type) -> u8 {
    match ty {
        Type::Final(_) => 1,
        Type::ClassVar(_) => 2,
        _ => 0,
    }
}

/// One class's resolved bases: base name plus its type arguments.
type ResolvedBases = Vec<(String, Vec<Type>)>;

impl Scope {
    fn insert(&mut self, name: String, ty: Type) {
        self.names.insert(name, ty);
    }
    fn get(&self, name: &str) -> Option<&Type> {
        self.names.get(name)
    }
}

/// The checker state: module bindings, the class being checked, and the scope
/// stack (function-local frames over the module frame).
struct Checker {
    module: Scope,
    /// Module-level function signatures, so calls check argument types.
    module_fns: HashMap<String, FunctionSig>,
    function_ids: HashMap<String, DeclId>,
    classes: HashMap<String, ClassInfo>,
    module_members: HashMap<ModuleId, HashMap<String, Type>>,
    /// Declared class names, so annotations resolve to `Type::Class`.
    class_names: HashSet<String>,
    class_ids: HashMap<String, String>,
    module_id: ModuleId,
    class_stack: Vec<ClassInfo>,
    scopes: Vec<Scope>,
    diags: Vec<Diagnostic>,
    work: Option<WorkControl>,
    current_ret: Option<Type>,
    /// Whether the function being checked has no `->` annotation, so its
    /// return type is inferred from the body's returns.
    infer_ret: bool,
    /// Per-function collector of return-value types, one frame per function
    /// being checked (innermost on top). Used only when `infer_ret`.
    infer_returns: Vec<Vec<Type>>,
    /// The method/function name currently being checked (for `__init__`
    /// detection and Final-field rules).
    current_fn: Option<String>,
    /// Names assigned anywhere in the current function or module scope. Used
    /// to suppress `AP2001` for names whose definite assignment is the flow
    /// pass's responsibility (`AP2002`).
    locals_in_scope: HashSet<String>,
    func_depth: usize,
    /// Redeclaration history per scope frame, maintained in check order
    /// independently of the pre-collected module table. Module frame first,
    /// then one entry per pushed local scope.
    decl_history: Vec<HashMap<String, Type>>,
    /// Aliases bound by `from typing import X as Y`, mapping the local
    /// spelling to the canonical typing name for annotation resolution.
    type_aliases: HashMap<String, String>,
    /// User-declared type aliases (`Vector = list[int]`), mapping the name
    /// to its fully resolved type. Populated in source order during
    /// collection; only completely resolvable spellings are inserted.
    user_type_aliases: HashMap<String, Type>,
    /// PEP 695 alias parameter lists. The resolved alias body stores
    /// `Type::Var` placeholders in `user_type_aliases`; application replaces
    /// them positionally.
    user_alias_params: HashMap<String, Vec<String>>,
    user_alias_ids: HashMap<String, DeclId>,
    alias_bodies: HashMap<DeclId, Type>,
    alias_parameters: HashMap<DeclId, Vec<String>>,
    invalid_aliases: HashMap<String, AliasProductivityError>,
    generic_rules: HashMap<String, Vec<TypeParamRule>>,
    /// Type parameters solved by the most recent `solve_and_substitute`
    /// (declaration order); read by instantiation to build the instance's
    /// type arguments.
    last_solved: Vec<Type>,
    /// Type parameters of the generic function being body-checked (`[T]` of
    /// a `def f[T]`); empty outside one. Annotation reads during the body
    /// resolve these names to `Type::Var`.
    active_type_params: Vec<String>,
    /// Active None-narrowing overrides for name reads (branch-local views of
    /// a union-typed name). Assignments update the innermost entry; leaving
    /// the branch pops it, restoring the conservative union.
    narrows: FlowFacts,
    /// Only local narrowing declarations whose runtime implication was
    /// established from their body may refine a caller.
    verified_predicates: HashSet<String>,
    /// `Final` names declared without a value: their single deferred
    /// initialization is still owed (typing spec, "Final" — declare-then-
    /// assign-once is legal; a second assignment stays `AP2041`).
    final_pending: Vec<String>,
    /// Types of every expression checked, keyed by start offset (for hover).
    expr_types: TypeMap,
    module_protocol_conformances: Vec<ModuleProtocolEvidence>,
}

#[derive(Debug, Clone)]
pub(crate) struct ModuleProtocolEvidence {
    pub(crate) module: ModuleId,
    pub(crate) protocol: String,
    pub(crate) members: Vec<String>,
}

/// Run the type checker over a validated, import-resolved module.
pub fn check(module: &Module) -> Vec<Diagnostic> {
    check_with_types(module).0
}

/// Run the type checker over a validated, import-resolved module, also
/// returning the type inferred for every expression (for hover).
pub fn check_with_types(module: &Module) -> (Vec<Diagnostic>, TypeMap) {
    check_with_imports_in(module, &ModuleExports::default(), &ModuleId::new("$source"))
}

pub(crate) fn check_with_types_controlled(
    module: &Module,
    work: &WorkControl,
) -> (Vec<Diagnostic>, TypeMap) {
    let (diagnostics, types, _) = check_with_imports_detailed_inner(
        module,
        &ModuleExports::default(),
        &ModuleId::new("$source"),
        Some(work),
    );
    (diagnostics, types)
}

pub(crate) fn check_with_imports_in(
    module: &Module,
    imports: &ModuleExports,
    module_id: &ModuleId,
) -> (Vec<Diagnostic>, TypeMap) {
    let (diagnostics, types, _) = check_with_imports_detailed(module, imports, module_id);
    (diagnostics, types)
}

pub(crate) fn check_with_imports_detailed(
    module: &Module,
    imports: &ModuleExports,
    module_id: &ModuleId,
) -> (Vec<Diagnostic>, TypeMap, Vec<ModuleProtocolEvidence>) {
    check_with_imports_detailed_inner(module, imports, module_id, None)
}

pub(crate) fn check_with_imports_detailed_controlled(
    module: &Module,
    imports: &ModuleExports,
    module_id: &ModuleId,
    work: &WorkControl,
) -> (Vec<Diagnostic>, TypeMap, Vec<ModuleProtocolEvidence>) {
    check_with_imports_detailed_inner(module, imports, module_id, Some(work))
}

fn check_with_imports_detailed_inner(
    module: &Module,
    imports: &ModuleExports,
    module_id: &ModuleId,
    work: Option<&WorkControl>,
) -> (Vec<Diagnostic>, TypeMap, Vec<ModuleProtocolEvidence>) {
    let mut c = new_checker(imports, module_id, work);
    c.type_aliases = collect_type_aliases_inner(module, work);
    // Seed the runtime builtin surface as module-scope values so builtins
    // resolve as names (`f = len`) and in hover. Calls still route through
    // `check_builtin_call` for argument-aware typing unless user code shadows
    // the name; user declarations always win (see `check_call_name`).
    for (name, ty) in builtin_bindings() {
        c.module.insert(name.to_string(), ty);
    }
    // First pass: collect module-level declarations (annotated assigns, defs,
    // classes) so forward references resolve. Run twice: the first pass
    // populates user type aliases and class names, the second re-resolves
    // annotations (class fields, function signatures) that referenced
    // aliases or classes not yet visible during the first sweep.
    c.collect_module(module);
    c.collect_module(module);
    // A second sweep re-resolves annotations that referenced user aliases
    // declared later in source order (aliases are collected in pass B, but
    // earlier class fields / signatures may name them). Insertion is
    // idempotent, so the repeat only upgrades previously-Error entries.
    c.collect_module(module);
    c.validate_alias_productivity();
    // Flatten protocol inheritance (M15) so statement checking, hover, and
    // the conformance pass all see complete member tables.
    c.flatten_protocols(module);
    // Names assigned anywhere at module scope (incl. inside if/while/for) are
    // candidates for definite-assignment checking, not unresolved names.
    c.locals_in_scope = collect_locals_inner(&module.stmts, work);
    c.verify_predicates(module);
    // Second pass: type-check statements in order.
    for stmt in &module.stmts {
        c.check_stmt(stmt);
    }
    // Conformance: protocol bases, structural member checks, protocol bodies.
    // Runs after checking so method signatures carry their inferred return
    // types; conformance against a pre-inference placeholder would let any
    // inferred return satisfy any required one.
    c.check_conformance(module);
    (c.diags, c.expr_types, c.module_protocol_conformances)
}

fn new_checker(
    imports: &ModuleExports,
    module_id: &ModuleId,
    work: Option<&WorkControl>,
) -> Checker {
    Checker {
        active_type_params: Vec::new(),
        last_solved: Vec::new(),
        module: Scope {
            names: imports.values.clone(),
            ..Scope::default()
        },
        module_fns: imports.functions.clone(),
        function_ids: imports.declarations.clone(),
        classes: imports.classes.clone(),
        module_members: imports.module_members.clone(),
        class_names: imports.class_names.clone(),
        class_ids: imports.class_ids.clone(),
        module_id: module_id.clone(),
        class_stack: Vec::new(),
        scopes: Vec::new(),
        diags: Vec::new(),
        work: work.cloned(),
        current_ret: None,
        infer_ret: false,
        infer_returns: Vec::new(),
        current_fn: None,
        locals_in_scope: HashSet::new(),
        func_depth: 0,
        decl_history: vec![HashMap::new()],
        narrows: Vec::new(),
        verified_predicates: imports.verified_predicates.clone(),
        final_pending: Vec::new(),
        type_aliases: HashMap::new(),
        user_type_aliases: imports.aliases.clone(),
        user_alias_params: imports.alias_params.clone(),
        user_alias_ids: imports.alias_ids.clone(),
        alias_bodies: imports.alias_bodies.clone(),
        alias_parameters: imports.alias_parameters.clone(),
        invalid_aliases: HashMap::new(),
        generic_rules: imports.generic_rules.clone(),
        expr_types: TypeMap::default(),
        module_protocol_conformances: Vec::new(),
    }
}

pub(crate) fn collect_exports_in_controlled(
    module: &Module,
    imports: &ModuleExports,
    module_id: &ModuleId,
    work: &WorkControl,
) -> ModuleExports {
    collect_exports_in_inner(module, imports, module_id, Some(work))
}

fn collect_exports_in_inner(
    module: &Module,
    imports: &ModuleExports,
    module_id: &ModuleId,
    work: Option<&WorkControl>,
) -> ModuleExports {
    let mut checker = new_checker(imports, module_id, work);
    for (name, ty) in builtin_bindings() {
        checker.module.insert(name.to_string(), ty);
    }
    checker.type_aliases = collect_type_aliases_inner(module, work);
    checker.collect_module(module);
    checker.collect_module(module);
    checker.collect_module(module);
    checker.validate_alias_productivity();
    checker.flatten_protocols(module);
    checker.locals_in_scope = collect_locals_inner(&module.stmts, work);
    checker.verify_predicates(module);
    for statement in &module.stmts {
        checker.check_stmt(statement);
    }

    let mut local_names = HashSet::new();
    for statement in &module.stmts {
        match statement {
            Stmt::TypeAlias { name, .. }
            | Stmt::AnnotatedAssign { target: name, .. }
            | Stmt::Assign { target: name, .. }
            | Stmt::FunctionDef { name, .. }
            | Stmt::ClassDef { name, .. }
                if name != "__all__" =>
            {
                local_names.insert(name.clone());
            }
            Stmt::UnpackAssign { targets, .. } => {
                local_names.extend(
                    targets
                        .iter()
                        .filter(|(name, _)| name != "__all__")
                        .map(|(name, _)| name.clone()),
                );
            }
            Stmt::ChainAssign { targets, .. } => {
                local_names.extend(
                    targets
                        .iter()
                        .filter(|(name, _)| name != "__all__")
                        .map(|(name, _)| name.clone()),
                );
            }
            Stmt::PatternAssign { target, .. } => {
                local_names.extend(
                    target
                        .names()
                        .into_iter()
                        .filter(|(name, _)| *name != "__all__")
                        .map(|(name, _)| name.to_owned()),
                );
            }
            _ => {}
        }
        collect_direct_named_expr_locals(statement, &mut local_names);
    }
    let names: HashSet<String> = match static_all_names(module, work) {
        Ok(Some(names)) => names.into_iter().collect(),
        Ok(None) => local_names
            .iter()
            .filter(|name| !name.starts_with('_'))
            .cloned()
            .collect(),
        Err(()) => HashSet::new(),
    };
    let origins = names
        .iter()
        .map(|name| {
            let origin = if local_names.contains(name) {
                module_id.clone()
            } else {
                imports
                    .origins
                    .get(name)
                    .cloned()
                    .unwrap_or_else(|| module_id.clone())
            };
            (name.clone(), origin)
        })
        .collect();
    let declarations = names
        .iter()
        .filter_map(|name| {
            if local_names.contains(name) {
                Some((name.clone(), DeclId::new(module_id.clone(), name.clone())))
            } else {
                imports
                    .declarations
                    .get(name)
                    .cloned()
                    .map(|declaration| (name.clone(), declaration))
            }
        })
        .collect();
    ModuleExports {
        values: checker
            .module
            .names
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        functions: checker
            .module_fns
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        verified_predicates: checker
            .verified_predicates
            .into_iter()
            .filter(|name| names.contains(name))
            .collect(),
        classes: checker
            .classes
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        class_names: checker
            .class_names
            .into_iter()
            .filter(|name| names.contains(name))
            .collect(),
        class_ids: checker
            .class_ids
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        aliases: checker
            .user_type_aliases
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        alias_params: checker
            .user_alias_params
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        alias_ids: checker
            .user_alias_ids
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        alias_bodies: checker.alias_bodies,
        alias_parameters: checker.alias_parameters,
        generic_rules: checker
            .generic_rules
            .into_iter()
            .filter(|(name, _)| names.contains(name))
            .collect(),
        module_members: HashMap::new(),
        origins,
        declarations,
    }
}

pub(crate) fn validate_static_all_controlled(
    module: &Module,
    imports: &ModuleExports,
    work: &WorkControl,
) -> Vec<Diagnostic> {
    validate_static_all_inner(module, imports, Some(work))
}

fn validate_static_all_inner(
    module: &Module,
    imports: &ModuleExports,
    work: Option<&WorkControl>,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    if let Some(span) = all_mutation_span(&module.stmts, work) {
        diagnostics.push(Diagnostic::new(
            DiagnosticCode::Ap1008,
            "__all__ is immutable; mutation and computed updates are prohibited",
            span,
        ));
        return diagnostics;
    }
    let assignments = all_assignments(&module.stmts, true, work);
    if assignments.is_empty() {
        return diagnostics;
    }
    if assignments.len() > 1 {
        for (_, span, _) in assignments.iter().skip(1) {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::Ap1008,
                "__all__ may be assigned exactly once at module top level",
                *span,
            ));
        }
        return diagnostics;
    }
    let (value, span, top_level) = assignments[0];
    if !top_level {
        diagnostics.push(Diagnostic::new(
            DiagnosticCode::Ap1008,
            "__all__ must be a top-level constant string list or tuple",
            span,
        ));
        return diagnostics;
    }
    let elements = match value {
        Expr::List { elements, .. } | Expr::Tuple { elements, .. } => elements,
        _ => {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::Ap1008,
                "__all__ must be a constant string list or tuple",
                span,
            ));
            return diagnostics;
        }
    };
    let mut available = HashSet::new();
    available.extend(imports.values.keys().cloned());
    available.extend(imports.functions.keys().cloned());
    available.extend(imports.classes.keys().cloned());
    available.extend(imports.aliases.keys().cloned());
    for statement in &module.stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return diagnostics;
        }
        match statement {
            Stmt::TypeAlias { name, .. }
            | Stmt::AnnotatedAssign { target: name, .. }
            | Stmt::Assign { target: name, .. }
            | Stmt::FunctionDef { name, .. }
            | Stmt::ClassDef { name, .. }
                if name != "__all__" =>
            {
                available.insert(name.clone());
            }
            Stmt::UnpackAssign { targets, .. } => {
                available.extend(
                    targets
                        .iter()
                        .filter(|(name, _)| name != "__all__")
                        .map(|(name, _)| name.clone()),
                );
            }
            Stmt::ChainAssign { targets, .. } => {
                available.extend(
                    targets
                        .iter()
                        .filter(|(name, _)| name != "__all__")
                        .map(|(name, _)| name.clone()),
                );
            }
            Stmt::PatternAssign { target, .. } => {
                available.extend(
                    target
                        .names()
                        .into_iter()
                        .filter(|(name, _)| *name != "__all__")
                        .map(|(name, _)| name.to_owned()),
                );
            }
            _ => {}
        }
        collect_direct_named_expr_locals(statement, &mut available);
    }
    let mut seen = HashSet::new();
    for element in elements {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return diagnostics;
        }
        let Expr::Str {
            value: name,
            span: element_span,
        } = element
        else {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::Ap1008,
                "every __all__ entry must be a constant string",
                expr_span(element),
            ));
            continue;
        };
        if !seen.insert(name.clone()) {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::Ap1008,
                format!("duplicate __all__ entry '{name}'"),
                *element_span,
            ));
        } else if !available.contains(name) {
            diagnostics.push(Diagnostic::new(
                DiagnosticCode::Ap1008,
                format!("__all__ names unresolved binding '{name}'"),
                *element_span,
            ));
        }
    }
    diagnostics
}

fn static_all_names(
    module: &Module,
    work: Option<&WorkControl>,
) -> Result<Option<Vec<String>>, ()> {
    if all_mutation_span(&module.stmts, work).is_some() {
        return Err(());
    }
    let assignments = all_assignments(&module.stmts, true, work);
    if assignments.is_empty() {
        return Ok(None);
    }
    if assignments.len() != 1 || !assignments[0].2 {
        return Err(());
    }
    let elements = match assignments[0].0 {
        Expr::List { elements, .. } | Expr::Tuple { elements, .. } => elements,
        _ => return Err(()),
    };
    elements
        .iter()
        .map(|element| match element {
            Expr::Str { value, .. } => Ok(value.clone()),
            _ => Err(()),
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn all_mutation_span(stmts: &[Stmt], work: Option<&WorkControl>) -> Option<Span> {
    for statement in stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return None;
        }
        match statement {
            Stmt::SubscriptAssign {
                obj: Expr::Name { name, .. },
                span,
                ..
            } if name == "__all__" => {
                return Some(*span);
            }
            Stmt::AttrAssign { obj, span, .. } if obj == "__all__" => return Some(*span),
            Stmt::ExprStmt {
                expr: Expr::Call { callee, .. },
                span,
            } if matches!(callee.as_ref(), Expr::Attribute { obj, .. }
                if matches!(obj.as_ref(), Expr::Name { name, .. } if name == "__all__")) =>
            {
                return Some(*span);
            }
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                if let Some(span) = all_mutation_span(then_body, work) {
                    return Some(span);
                }
                for (_, body) in elifs {
                    if let Some(span) = all_mutation_span(body, work) {
                        return Some(span);
                    }
                }
                if let Some(span) = else_body
                    .as_deref()
                    .and_then(|body| all_mutation_span(body, work))
                {
                    return Some(span);
                }
            }
            Stmt::While {
                body, else_body, ..
            }
            | Stmt::For {
                body, else_body, ..
            } => {
                if let Some(span) = all_mutation_span(body, work).or_else(|| {
                    else_body
                        .as_deref()
                        .and_then(|b| all_mutation_span(b, work))
                }) {
                    return Some(span);
                }
            }
            Stmt::With { body, .. } => {
                if let Some(span) = all_mutation_span(body, work) {
                    return Some(span);
                }
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                if let Some(span) = all_mutation_span(body, work) {
                    return Some(span);
                }
                for handler in handlers {
                    if let Some(span) = all_mutation_span(&handler.body, work) {
                        return Some(span);
                    }
                }
                for suite in [else_body, finally_body].into_iter().flatten() {
                    if let Some(span) = all_mutation_span(suite, work) {
                        return Some(span);
                    }
                }
            }
            Stmt::FunctionDef { body, .. } | Stmt::ClassDef { body, .. } => {
                if let Some(span) = all_mutation_span(body, work) {
                    return Some(span);
                }
            }
            _ => {}
        }
    }
    None
}

fn all_assignments<'a>(
    stmts: &'a [Stmt],
    top_level: bool,
    work: Option<&WorkControl>,
) -> Vec<(&'a Expr, Span, bool)> {
    let mut out = Vec::new();
    for statement in stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return out;
        }
        match statement {
            Stmt::Assign {
                target,
                value,
                span,
            } if target == "__all__" => out.push((value, *span, top_level)),
            Stmt::AnnotatedAssign {
                target,
                value: Some(value),
                span,
                ..
            } if target == "__all__" => out.push((value, *span, top_level)),
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                out.extend(all_assignments(then_body, false, work));
                for (_, body) in elifs {
                    out.extend(all_assignments(body, false, work));
                }
                if let Some(body) = else_body {
                    out.extend(all_assignments(body, false, work));
                }
            }
            Stmt::While {
                body, else_body, ..
            }
            | Stmt::For {
                body, else_body, ..
            } => {
                out.extend(all_assignments(body, false, work));
                if let Some(else_body) = else_body {
                    out.extend(all_assignments(else_body, false, work));
                }
            }
            Stmt::With { body, .. } => out.extend(all_assignments(body, false, work)),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                out.extend(all_assignments(body, false, work));
                for handler in handlers {
                    out.extend(all_assignments(&handler.body, false, work));
                }
                for suite in [else_body, finally_body].into_iter().flatten() {
                    out.extend(all_assignments(suite, false, work));
                }
            }
            Stmt::FunctionDef { body, .. } | Stmt::ClassDef { body, .. } => {
                out.extend(all_assignments(body, false, work))
            }
            _ => {}
        }
    }
    out
}

impl Checker {
    fn checkpoint(&self) -> bool {
        self.work
            .as_ref()
            .is_none_or(|work| work.checkpoint(1).is_ok())
    }

    fn err(&mut self, code: DiagnosticCode, message: String, span: Span) {
        self.diags.push(Diagnostic::new(code, message, span));
    }

    /// Resolve either an instance name or a class-object name to the class
    /// whose member table it exposes. The returned arguments belong to the
    /// wrapped instance type when the value is `type[...]`.
    fn class_target(&self, name: &str) -> Option<(String, Vec<Type>)> {
        match self.effective_lookup(name) {
            Some(Type::Class { name, args }) => Some((name, args)),
            Some(Type::ClassObject(instance)) => match *instance {
                Type::Class { name, args } => Some((name, args)),
                _ => None,
            },
            _ => None,
        }
    }

    fn resolved_param_rules(
        probe: &TypeProbe<'_>,
        specs: &[crate::ast::TypeParam],
    ) -> Vec<TypeParamRule> {
        specs
            .iter()
            .map(|spec| TypeParamRule {
                name: spec.name.clone(),
                bound: spec.bound.as_ref().map(|t| probe.resolve_type(t)),
                constraints: spec
                    .constraints
                    .iter()
                    .map(|t| probe.resolve_type(t))
                    .collect(),
                default: spec.default.as_ref().map(|t| probe.resolve_type(t)),
                variance: Variance::Invariant,
            })
            .collect()
    }

    fn infer_class_variance(info: &mut ClassInfo, work: Option<&WorkControl>) {
        for rule in &mut info.param_rules {
            let name = rule.name.as_str();
            let field_use = info
                .fields
                .values()
                .any(|(ty, _)| contains_var(ty, name, work));
            let positive = info
                .methods
                .values()
                .any(|sig| contains_var(&sig.return_type, name, work));
            let negative = info.methods.values().any(|sig| {
                sig.params
                    .iter()
                    .skip(1)
                    .any(|param| contains_var(&param.ty, name, work))
            });
            rule.variance = if field_use || (positive && negative) {
                Variance::Invariant
            } else if positive {
                Variance::Covariant
            } else if negative {
                Variance::Contravariant
            } else {
                Variance::Invariant
            };
        }
    }

    fn validate_type_arguments(&mut self, ty: &Type, span: Span) {
        match ty {
            Type::Class { name, args } => {
                if let Some(info) = self.classes.get(name).cloned() {
                    let map: HashMap<&str, &Type> = info
                        .type_params
                        .iter()
                        .zip(args.iter())
                        .map(|(param, arg)| (param.as_str(), arg))
                        .collect();
                    for (rule, actual) in info.param_rules.iter().zip(args.iter()) {
                        let bound_ok = rule.bound.as_ref().is_none_or(|bound| {
                            self.ty_accepts(
                                &bound.subst_controlled(&map, self.work.as_ref()),
                                actual,
                            )
                        });
                        let constraints_ok = rule.constraints.is_empty()
                            || rule
                                .constraints
                                .iter()
                                .map(|constraint| {
                                    constraint.subst_controlled(&map, self.work.as_ref())
                                })
                                .any(|constraint| self.ty_accepts(&constraint, actual));
                        if !bound_ok || !constraints_ok {
                            self.err(
                                DiagnosticCode::Ap2032,
                                format!(
                                    "type argument {} does not satisfy parameter '{}' of '{name}'",
                                    actual.display_controlled(self.work.as_ref()),
                                    rule.name
                                ),
                                span,
                            );
                        }
                    }
                }
                for arg in args {
                    self.validate_type_arguments(arg, span);
                }
            }
            Type::List(inner)
            | Type::VarTuple(inner)
            | Type::Final(inner)
            | Type::ClassVar(inner)
            | Type::ClassObject(inner) => self.validate_type_arguments(inner, span),
            Type::Set(inner) => {
                self.check_set_element_type(inner, span);
                self.validate_type_arguments(inner, span);
            }
            Type::Dict(key, value) => {
                self.validate_type_arguments(key, span);
                self.validate_type_arguments(value, span);
            }
            Type::Tuple(items) | Type::Union(items) => {
                for item in items {
                    self.validate_type_arguments(item, span);
                }
            }
            Type::Callable { params, ret } => {
                for param in params.iter().flatten() {
                    self.validate_type_arguments(&param.ty, span);
                }
                self.validate_type_arguments(ret, span);
            }
            _ => {}
        }
    }

    // -- scope helpers ---------------------------------------------------------

    fn lookup(&self, name: &str) -> Option<Type> {
        for scope in self.scopes.iter().rev() {
            if scope.globals.contains(name) {
                return self.module.get(name).cloned();
            }
            if let Some(t) = scope.get(name) {
                return Some(t.clone());
            }
        }
        self.module.get(name).cloned()
    }

    /// The type a name read currently sees: any active narrowing view wins
    /// over the real binding. Keys are either plain variable names or
    /// `self.<field>` paths for narrowed instance fields. Used by resolution
    /// paths that are not plain `Expr::Name` loads (attribute writes) so they
    /// agree with reads.
    /// Directly inside a class body (not a method): fields are record
    /// members there, never scope bindings.
    fn in_class_body(&self) -> bool {
        !self.class_stack.is_empty() && self.scopes.is_empty()
    }

    fn effective_lookup(&self, name: &str) -> Option<Type> {
        if let Some(field) = name.strip_prefix("self.") {
            return self.flow_type_of_place(&Place::Field {
                base: Box::new(Place::Local("self".into())),
                field: field.into(),
            });
        }
        self.flow_type_of_place(&Place::Local(name.into()))
    }

    fn declared_type_of_place(&self, place: &Place) -> Option<Type> {
        match place {
            Place::Local(name) if name == "self" => {
                self.class_stack.last().map(|class| Type::Class {
                    name: class.name.clone(),
                    args: class.type_params.iter().cloned().map(Type::Var).collect(),
                })
            }
            Place::Local(name) => self.lookup(name),
            Place::Field { base, field } => {
                if matches!(base.as_ref(), Place::Local(name) if name == "self") {
                    return self
                        .class_stack
                        .last()
                        .and_then(|class| class.fields.get(field))
                        .map(|(ty, _)| strip_classvar(ty).clone());
                }
                let base_ty = self.declared_type_of_place(base)?;
                self.field_projection(&base_ty, field)
            }
            Place::TupleIndex { base, index } => {
                let base_ty = self.declared_type_of_place(base)?;
                self.tuple_projection(&base_ty, *index)
            }
            Place::TypedDictKey { base, key } => {
                let base_ty = self.declared_type_of_place(base)?;
                self.typed_dict_projection(&base_ty, key)
            }
        }
    }

    fn flow_type_of_place(&self, place: &Place) -> Option<Type> {
        if let Some((_, ty)) = self
            .narrows
            .iter()
            .rev()
            .find(|(active, _)| active == place)
        {
            return Some(ty.clone());
        }
        match place {
            Place::Local(_) => self.declared_type_of_place(place),
            Place::Field { base, field } => {
                if matches!(base.as_ref(), Place::Local(name) if name == "self") {
                    return self.declared_type_of_place(place);
                }
                self.field_projection(&self.flow_type_of_place(base)?, field)
            }
            Place::TupleIndex { base, index } => {
                self.tuple_projection(&self.flow_type_of_place(base)?, *index)
            }
            Place::TypedDictKey { base, key } => {
                self.typed_dict_projection(&self.flow_type_of_place(base)?, key)
            }
        }
    }

    fn field_projection(&self, base: &Type, field: &str) -> Option<Type> {
        match self.alias_value_view(base) {
            Type::Union(members) => self.collapse_types(
                members
                    .iter()
                    .map(|member| self.field_projection(member, field))
                    .collect::<Option<Vec<_>>>()?,
            ),
            Type::Class { name, args } => {
                let info = self.classes.get(&name)?;
                let (ty, _) = info.fields.get(field)?;
                Some(self.subst_field(strip_classvar(ty), info, &args))
            }
            _ => None,
        }
    }

    fn tuple_projection(&self, base: &Type, index: usize) -> Option<Type> {
        match self.alias_value_view(base) {
            Type::Union(members) => self.collapse_types(
                members
                    .iter()
                    .map(|member| self.tuple_projection(member, index))
                    .collect::<Option<Vec<_>>>()?,
            ),
            Type::Tuple(items) => items.get(index).cloned(),
            Type::Class { name, args } if self.is_named_tuple(&name) => {
                self.named_tuple_elements(&name, &args)?.get(index).cloned()
            }
            _ => None,
        }
    }

    fn typed_dict_projection(&self, base: &Type, key: &str) -> Option<Type> {
        match self.alias_value_view(base) {
            Type::Union(members) => self.collapse_types(
                members
                    .iter()
                    .map(|member| self.typed_dict_projection(member, key))
                    .collect::<Option<Vec<_>>>()?,
            ),
            Type::Class { name, args } if self.is_typed_dict(&name) => {
                let info = self.classes.get(&name)?;
                let (ty, _) = info.fields.get(key)?;
                Some(self.subst_field(ty, info, &args))
            }
            _ => None,
        }
    }

    fn place_from_expr(&self, expr: &Expr) -> Option<Place> {
        match expr {
            Expr::Name { name, .. } => Some(Place::Local(name.clone())),
            Expr::Attribute { obj, name, .. } => Some(Place::Field {
                base: Box::new(self.place_from_expr(obj)?),
                field: name.clone(),
            }),
            Expr::Subscript { obj, index, .. } => {
                let base = self.place_from_expr(obj)?;
                match const_of_expr(index)? {
                    LitVal::Int(value) => {
                        let index = if value >= 0 {
                            usize::try_from(value).ok()?
                        } else {
                            let base_ty = self.flow_type_of_place(&base)?;
                            let length = match self.alias_value_view(&base_ty) {
                                Type::Tuple(items) => items.len(),
                                Type::Class { name, args } if self.is_named_tuple(&name) => {
                                    self.named_tuple_elements(&name, &args)?.len()
                                }
                                _ => return None,
                            };
                            tuple_index(value, length)?
                        };
                        Some(Place::TupleIndex {
                            base: Box::new(base),
                            index,
                        })
                    }
                    LitVal::Str(key) => Some(Place::TypedDictKey {
                        base: Box::new(base),
                        key,
                    }),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn invalidate_place(&mut self, root: &Place) {
        self.narrows
            .retain(|(place, _)| !place.is_same_or_descendant_of(root));
    }

    fn invalidate_dependents(&mut self, root: &Place) {
        self.narrows
            .retain(|(place, _)| place == root || !place.is_same_or_descendant_of(root));
    }

    /// A call or write may reach an object through a different alias. A
    /// narrowing of a local binding remains valid after mutating the object;
    /// the exception is a union of mutable record alternatives selected by
    /// observing a mutable discriminant on that object.
    fn invalidate_heap_observations(&mut self) {
        self.narrows = std::mem::take(&mut self.narrows)
            .into_iter()
            .filter(|(place, _)| self.fact_survives_heap_invalidation(place))
            .collect();
    }

    fn fact_survives_heap_invalidation(&self, place: &Place) -> bool {
        match place {
            Place::Local(_) => self
                .declared_type_of_place(place)
                .is_some_and(|ty| !self.mutable_union_owner(&ty)),
            _ => false,
        }
    }

    fn mutable_union_owner(&self, ty: &Type) -> bool {
        let Type::Union(members) = self.alias_value_view(ty) else {
            return false;
        };
        members
            .iter()
            .filter(|member| self.type_may_be_mutable(member))
            .take(2)
            .count()
            == 2
    }

    fn rebind_place(&mut self, place: Place, ty: Type) {
        self.invalidate_place(&place);
        self.narrows.push((place, ty));
    }

    fn facts_common_to(entry: &[FlowFact], back_edge: &[FlowFact]) -> FlowFacts {
        entry
            .iter()
            .filter(|fact| back_edge.contains(fact))
            .cloned()
            .collect()
    }

    fn discriminant_projection(&self, projection: &Place, owner_ty: &Type) -> Option<Type> {
        match projection {
            Place::Field { field, .. } => self.field_projection(owner_ty, field),
            Place::TypedDictKey { key, .. } => self.typed_dict_projection(owner_ty, key),
            _ => None,
        }
    }

    fn projection_is_discriminant(&self, projection: &Place) -> bool {
        let owner = match projection {
            Place::Field { base, .. } | Place::TypedDictKey { base, .. } => (**base).clone(),
            _ => return false,
        };
        let Some(Type::Union(members)) = self
            .declared_type_of_place(&owner)
            .map(|ty| self.alias_value_view(&ty))
        else {
            return false;
        };
        let mut tags = Vec::new();
        for member in &members {
            let Some(tag) = self.discriminant_projection(projection, member) else {
                return false;
            };
            if !matches!(tag, Type::Lit(_) | Type::EnumMember { .. }) || tags.contains(&tag) {
                return false;
            }
            tags.push(tag);
        }
        !tags.is_empty()
    }

    fn invalidate_projection_write(&mut self, projection: &Place) {
        self.invalidate_heap_observations();
        if self.projection_is_discriminant(projection) {
            if let Some(owner) = projection.base().cloned() {
                self.invalidate_place(&owner);
            }
        } else {
            self.invalidate_place(projection);
        }
    }

    fn bind(&mut self, name: &str, ty: Type) {
        if self
            .scopes
            .last()
            .is_some_and(|scope| scope.globals.contains(name))
        {
            self.module.insert(name.to_owned(), ty);
            return;
        }
        if self
            .scopes
            .last()
            .is_some_and(|scope| scope.nonlocals.contains(name))
        {
            let last = self.scopes.len() - 1;
            for scope in self.scopes[..last].iter_mut().rev() {
                if scope.globals.contains(name) {
                    break;
                }
                if scope.names.contains_key(name) {
                    scope.insert(name.to_owned(), ty);
                    return;
                }
            }
            return;
        }
        if let Some(top) = self.scopes.last_mut() {
            top.insert(name.to_string(), ty);
        } else {
            self.module.insert(name.to_string(), ty);
        }
    }

    fn current_owner(&self) -> Option<DeclId> {
        let class = self.class_stack.last().map(|info| info.name.as_str());
        let name = match (class, self.current_fn.as_deref()) {
            (Some(class), Some(function)) => format!("{class}.{function}"),
            (Some(class), None) => class.to_string(),
            (None, Some(function)) => function.to_string(),
            (None, None) => return None,
        };
        Some(DeclId::new(self.module_id.clone(), name))
    }

    fn record_binding(&mut self, name: &str, span: Span, ty: Type) {
        let mut type_parameters = self.active_type_params.clone();
        ty.collect_type_variables(&mut type_parameters);
        self.expr_types.bindings.push(BindingType {
            module: self.module_id.clone(),
            name: name.to_string(),
            span,
            ty,
            owner: self
                .current_owner()
                .or_else(|| self.function_ids.get(name).cloned()),
            type_parameters,
        });
    }

    // -- declaration collection (pass 1) --------------------------------------

    fn collect_module(&mut self, module: &Module) {
        // Alias names and arities are declared before any body is resolved.
        // This turns self and mutual references into finite AliasRef nodes.
        for statement in &module.stmts {
            if !self.checkpoint() {
                return;
            }
            if let Stmt::TypeAlias {
                name, type_params, ..
            } = statement
            {
                let identity = DeclId::new(self.module_id.clone(), name.clone());
                self.user_alias_params
                    .insert(name.clone(), type_params.clone());
                self.user_alias_ids.insert(name.clone(), identity.clone());
                self.alias_parameters.insert(identity, type_params.clone());
            }
        }
        // Pass A: register every class first, so signatures and annotations
        // collected in pass B resolve class names declared later in the file
        // (forward references).
        for stmt in &module.stmts {
            if !self.checkpoint() {
                return;
            }
            if let Stmt::ClassDef { name, .. } = stmt {
                self.class_names.insert(name.clone());
                self.class_ids.entry(name.clone()).or_insert_with(|| {
                    if self.module_id.as_str().starts_with('$') {
                        name.clone()
                    } else {
                        DeclId::new(self.module_id.clone(), name.clone()).semantic_key()
                    }
                });
            }
        }
        for stmt in &module.stmts {
            if !self.checkpoint() {
                return;
            }
            if let Stmt::ClassDef {
                name,
                decorators,
                type_params,
                type_param_specs,
                bases,
                keywords,
                body,
                ..
            } = stmt
            {
                // Base arguments resolve with the class's own type parameters
                // in scope (`class Pair[U](Container[U])` stores `[Var(U)]`).
                // Unresolvable arguments stay `Error` and are reported by the
                // conformance pass.
                let probe = TypeProbe {
                    class_names: &self.class_names,
                    class_ids: &self.class_ids,
                    classes: Some(&self.classes),
                    type_aliases: &self.type_aliases,
                    user_aliases: &self.user_type_aliases,
                    user_alias_params: &self.user_alias_params,
                    user_alias_ids: &self.user_alias_ids,
                    type_params,
                    class_name: None,
                    work: self.work.as_ref(),
                };
                let resolved_bases = bases
                    .iter()
                    .map(|b| {
                        let source_name = self
                            .type_aliases
                            .get(&b.name)
                            .cloned()
                            .unwrap_or_else(|| b.name.clone());
                        (
                            self.class_ids
                                .get(&source_name)
                                .cloned()
                                .unwrap_or(source_name),
                            b.args.iter().map(|a| probe.resolve_type(a)).collect(),
                        )
                    })
                    .collect::<Vec<_>>();
                let dataclass_config = (decorators.len() == 1
                    && self
                        .type_aliases
                        .get(&decorators[0].name)
                        .map_or(decorators[0].name.as_str(), String::as_str)
                        == "dataclass")
                    .then(|| dataclass_options(&decorators[0]).ok())
                    .flatten();
                let dataclass_config = dataclass_config.unwrap_or(DataclassOptions::default());
                let is_dataclass = decorators.len() == 1
                    && self
                        .type_aliases
                        .get(&decorators[0].name)
                        .map_or(decorators[0].name.as_str(), String::as_str)
                        == "dataclass"
                    && dataclass_options(&decorators[0]).is_ok();
                let is_runtime_protocol = decorators.iter().any(|decorator| {
                    self.type_aliases
                        .get(&decorator.name)
                        .map(String::as_str)
                        .unwrap_or(&decorator.name)
                        == "runtime_checkable"
                });
                let identity = self.class_ids[name].clone();
                let is_typed_dict = resolved_bases.iter().any(|(base, _)| {
                    base == Self::TYPED_DICT_NAME
                        || self
                            .classes
                            .get(base)
                            .is_some_and(|class| class.is_typed_dict)
                });
                let typed_dict_total = keywords
                    .iter()
                    .find_map(|(keyword, value, _)| {
                        (keyword == "total").then_some(match value {
                            Expr::Bool { value, .. } => *value,
                            _ => true,
                        })
                    })
                    .unwrap_or(true);
                let mut info = ClassInfo {
                    name: identity.clone(),
                    is_typed_dict,
                    typed_dict_total,
                    is_named_tuple: resolved_bases
                        .iter()
                        .any(|(base, _)| base == Self::NAMED_TUPLE_NAME),
                    is_dataclass,
                    dataclass_init: dataclass_config.init,
                    dataclass_repr: dataclass_config.repr,
                    dataclass_eq: dataclass_config.eq,
                    dataclass_frozen: dataclass_config.frozen,
                    dataclass_kw_only: dataclass_config.kw_only,
                    dataclass_order: dataclass_config.order,
                    dataclass_unsafe_hash: dataclass_config.unsafe_hash,
                    dataclass_match_args: dataclass_config.match_args,
                    dataclass_slots: dataclass_config.slots,
                    is_runtime_protocol,
                    is_enum: resolved_bases
                        .iter()
                        .any(|(base, _)| base == Self::ENUM_NAME),
                    bases: resolved_bases,
                    type_params: type_params.clone(),
                    param_rules: Self::resolved_param_rules(&probe, type_param_specs),
                    ..ClassInfo::default()
                };
                inherit_typed_dict_members(&mut info, &self.classes, self.work.as_ref());
                inherit_dataclass_members(&mut info, &self.classes, self.work.as_ref());
                collect_class_body(
                    body,
                    &identity,
                    &mut info,
                    &self.class_names,
                    &self.class_ids,
                    &self.classes,
                    &self.type_aliases,
                    &self.user_type_aliases,
                    &self.user_alias_params,
                    &self.user_alias_ids,
                    type_params,
                    self.work.as_ref(),
                );
                synthesize_dataclass_surface(&mut info);
                Self::infer_class_variance(&mut info, self.work.as_ref());
                self.generic_rules
                    .insert(name.clone(), info.param_rules.clone());
                self.classes.insert(identity.clone(), info.clone());
                self.classes.insert(name.clone(), info);
                self.module.insert(
                    name.clone(),
                    Type::ClassObject(Box::new(Type::Class {
                        name: identity,
                        args: Vec::new(),
                    })),
                );
            }
        }
        // Pass B: functions and module variables.
        for stmt in &module.stmts {
            match stmt {
                Stmt::TypeAlias {
                    name,
                    type_params,
                    type_param_specs,
                    value,
                    ..
                } => {
                    let probe = TypeProbe {
                        class_names: &self.class_names,
                        class_ids: &self.class_ids,
                        classes: Some(&self.classes),
                        type_aliases: &self.type_aliases,
                        user_aliases: &self.user_type_aliases,
                        user_alias_params: &self.user_alias_params,
                        user_alias_ids: &self.user_alias_ids,
                        type_params,
                        class_name: None,
                        work: self.work.as_ref(),
                    };
                    let ty = probe.resolve_type(value);
                    if !ty.contains_error_controlled(self.work.as_ref()) {
                        let rules = Self::resolved_param_rules(&probe, type_param_specs);
                        self.user_type_aliases.insert(name.clone(), ty.clone());
                        if let Some(alias) = self.user_alias_ids.get(name) {
                            self.alias_bodies.insert(alias.clone(), ty);
                        }
                        self.user_alias_params
                            .insert(name.clone(), type_params.clone());
                        self.generic_rules.insert(name.clone(), rules);
                    }
                }
                Stmt::Assign { target, value, .. } => {
                    // A right-hand side shaped purely like a type expression
                    // (names and subscripts of names) declares a user-defined
                    // type alias. Only completely resolvable spellings are
                    // inserted; anything else falls through to normal
                    // assignment checking.
                    if let Some(te) = Self::expr_as_type_expr(value) {
                        // A bare enum member is a value binding, not a type
                        // alias. Attribute conversion exists only so forms
                        // such as `Alias = Literal[Color.RED]` can recurse.
                        if matches!(te, TypeExpr::EnumMember { .. }) {
                            continue;
                        }
                        let probe = TypeProbe {
                            class_names: &self.class_names,
                            class_ids: &self.class_ids,
                            classes: Some(&self.classes),
                            type_aliases: &self.type_aliases,
                            user_aliases: &self.user_type_aliases,
                            user_alias_params: &self.user_alias_params,
                            user_alias_ids: &self.user_alias_ids,
                            type_params: &[],
                            class_name: None,
                            work: self.work.as_ref(),
                        };
                        let ty = probe.resolve_type(&te);
                        if !ty.contains_error_controlled(self.work.as_ref()) {
                            self.user_type_aliases.insert(target.clone(), ty);
                        }
                    }
                }
                Stmt::AnnotatedAssign {
                    target, annotation, ..
                } => {
                    let ty = self.resolve_type(annotation);
                    self.module.insert(target.clone(), ty);
                }
                Stmt::FunctionDef {
                    name,
                    type_params,
                    type_param_specs,
                    params,
                    return_type,
                    ..
                } => {
                    let probe = TypeProbe {
                        class_names: &self.class_names,
                        class_ids: &self.class_ids,
                        classes: Some(&self.classes),
                        type_aliases: &self.type_aliases,
                        user_aliases: &self.user_type_aliases,
                        user_alias_params: &self.user_alias_params,
                        user_alias_ids: &self.user_alias_ids,
                        type_params,
                        class_name: None,
                        work: self.work.as_ref(),
                    };
                    let resolve = |te: &Option<crate::ast::TypeExpr>| match te {
                        Some(t) => probe.resolve_type(t),
                        None => Type::Error,
                    };
                    let sig = FunctionSig {
                        params: resolve_callable_params(
                            params,
                            &probe,
                            &self.classes,
                            &self.type_aliases,
                        ),
                        return_type: resolve(return_type),
                        type_params: type_params.clone(),
                        variadic: false,
                    };
                    self.generic_rules.insert(
                        name.clone(),
                        Self::resolved_param_rules(&probe, type_param_specs),
                    );
                    self.module.insert(
                        name.clone(),
                        Type::Callable {
                            params: Some(sig.params.clone()),
                            ret: Box::new(sig.return_type.clone()),
                        },
                    );
                    self.module_fns.insert(name.clone(), sig.clone());
                    self.register_method(name.clone(), sig);
                }
                // Classes were collected in pass A.
                _ => {}
            }
        }
    }

    fn validate_alias_productivity(&mut self) {
        let graph = AliasGraph {
            aliases: self
                .alias_bodies
                .iter()
                .map(|(alias, body)| (alias.clone(), body.clone()))
                .collect(),
            parameters: self
                .alias_parameters
                .iter()
                .map(|(alias, params)| (alias.clone(), params.clone()))
                .collect(),
        };
        let errors = match &self.work {
            Some(work) => validate_recursive_aliases_controlled(&graph, work),
            None => validate_recursive_aliases(&graph),
        };
        for error in errors {
            let identities: Vec<&DeclId> = match &error {
                AliasProductivityError::NakedCycle(cycle)
                | AliasProductivityError::NonProductiveCycle(cycle) => cycle.iter().collect(),
                AliasProductivityError::ArityChangingCycle(alias)
                | AliasProductivityError::UnresolvedApplication(alias) => vec![alias],
            };
            for (name, identity) in &self.user_alias_ids {
                if identity.module == self.module_id && identities.contains(&identity) {
                    self.invalid_aliases.insert(name.clone(), error.clone());
                }
            }
        }
    }

    fn register_method(&mut self, name: String, sig: FunctionSig) {
        if let Some(top) = self.class_stack.last_mut() {
            top.methods.insert(name, sig);
        }
    }

    // -- protocol conformance (AP21xx) -----------------------------------------

    /// The typing marker a protocol class derives from.
    const PROTOCOL_NAME: &'static str = "Protocol";
    const TYPED_DICT_NAME: &'static str = "TypedDict";
    const NAMED_TUPLE_NAME: &'static str = "NamedTuple";
    const ENUM_NAME: &'static str = "Enum";

    /// Conformance pass (M10), run after checking so method signatures carry
    /// their inferred return types: validates the base graph (`AP1001`,
    /// `AP2104`) and checks structural conformance of concrete classes
    /// against every protocol base (`AP2101`/`AP2102`). Protocol member
    /// flattening runs earlier (right after collection), so both use-site
    /// checks and this pass see complete member tables.
    fn check_conformance(&mut self, module: &Module) {
        let mut defs: Vec<(String, ResolvedBases, Span)> = Vec::new();
        for stmt in &module.stmts {
            if let Stmt::ClassDef { name, span, .. } = stmt {
                let bases = self
                    .classes
                    .get(name)
                    .map(|info| info.bases.clone())
                    .unwrap_or_default();
                defs.push((name.clone(), bases, *span));
            }
        }

        // Phase 1: base-graph validation. Every base other than the literal
        // `Protocol` must be a declared protocol class; duplicates, self-
        // references, and cycles are invalid graphs (`AP2104`). An
        // instantiated base argument that did not resolve is an
        // unresolved-name error (`class C[U](P[T])`), never an implicit
        // `Any`.
        for (name, bases, span) in &defs {
            if let Some(info) = self
                .classes
                .get(name)
                .filter(|info| info.is_typed_dict)
                .cloned()
            {
                let mut conflicts = info
                    .typed_dict_redeclared_fields
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>();
                conflicts.sort();
                for field in conflicts {
                    self.err(
                        DiagnosticCode::Ap2205,
                        format!("TypedDict '{name}' cannot redeclare inherited key '{field}'"),
                        *span,
                    );
                }
            }
            if let Some(info) = self
                .classes
                .get(name)
                .filter(|info| info.is_dataclass)
                .cloned()
            {
                let dataclass_bases = bases
                    .iter()
                    .filter(|(base, _)| self.is_dataclass(base))
                    .count();
                if dataclass_bases > 1 {
                    self.err(
                        DiagnosticCode::Ap2104,
                        format!("dataclass '{name}' may inherit from only one dataclass base"),
                        *span,
                    );
                }
                let mut saw_default = false;
                let invalid_field = info.field_order.iter().find(|field| {
                    if info.dataclass_keyword_only_fields.contains(*field) {
                        return false;
                    }
                    if info.field_defaults.contains(*field) {
                        saw_default = true;
                        false
                    } else {
                        saw_default
                    }
                });
                if let Some(field) = invalid_field {
                    self.err(
                        DiagnosticCode::Ap2103,
                        format!(
                            "required dataclass field '{field}' cannot follow an inherited defaulted field"
                        ),
                        *span,
                    );
                }
                if !info.dataclass_init_only_fields.is_empty() {
                    if let Some(post_init) = info.methods.get("__post_init__") {
                        let expected = info
                            .field_order
                            .iter()
                            .filter_map(|field| info.dataclass_init_only_fields.get(field))
                            .collect::<Vec<_>>();
                        let actual = post_init.params.iter().skip(1).collect::<Vec<_>>();
                        let compatible = expected.len() == actual.len()
                            && expected.iter().zip(actual).all(|(expected, actual)| {
                                self.ty_accepts(expected, &actual.ty)
                                    && self.ty_accepts(&actual.ty, expected)
                            });
                        if !compatible {
                            self.err(
                                DiagnosticCode::Ap2102,
                                format!(
                                    "dataclass '{name}' __post_init__ parameters do not match its InitVar fields"
                                ),
                                *span,
                            );
                        }
                    }
                }
            }
            let mut seen: HashSet<&str> = Default::default();
            for (bname, barg) in bases {
                if bname == name {
                    self.err(
                        DiagnosticCode::Ap2104,
                        format!("class '{name}' cannot use itself as a base"),
                        *span,
                    );
                    continue;
                }
                if !seen.insert(bname.as_str()) {
                    self.err(
                        DiagnosticCode::Ap2104,
                        format!("class '{name}' declares base '{bname}' more than once"),
                        *span,
                    );
                    continue;
                }
                if bname == Self::PROTOCOL_NAME
                    || bname == Self::TYPED_DICT_NAME
                    || bname == Self::NAMED_TUPLE_NAME
                    || bname == Self::ENUM_NAME
                {
                    continue;
                }
                if self.is_typed_dict(name) && self.is_typed_dict(bname) {
                    continue;
                }
                if !self.is_protocol(bname) {
                    if self.is_dataclass(name) && self.is_dataclass(bname) {
                        let child = self.classes.get(name).cloned().unwrap_or_default();
                        let base = self.classes.get(bname).cloned().unwrap_or_default();
                        if child.dataclass_frozen != base.dataclass_frozen {
                            self.err(
                                DiagnosticCode::Ap2104,
                                format!(
                                    "dataclass '{name}' and base '{bname}' must use the same frozen setting"
                                ),
                                *span,
                            );
                        }
                        for (field, (base_ty, _)) in &base.fields {
                            if let Some((child_ty, _)) = child.fields.get(field) {
                                if matches!(base_ty, Type::ClassVar(_))
                                    != matches!(child_ty, Type::ClassVar(_))
                                {
                                    self.err(
                                        DiagnosticCode::Ap2102,
                                        format!(
                                            "dataclass field '{field}' cannot change between instance and ClassVar storage"
                                        ),
                                        *span,
                                    );
                                }
                            }
                        }
                        continue;
                    }
                    self.err(
                        DiagnosticCode::Ap1001,
                        format!(
                            "concrete class inheritance is forbidden: '{name}' may inherit only from Protocol-derived bases; '{bname}' is not Protocol"
                        ),
                        *span,
                    );
                    continue;
                }
                for a in barg.iter() {
                    if matches!(a, Type::Error) {
                        self.err(
                            DiagnosticCode::Ap2001,
                            format!("base type argument of '{name}' does not resolve"),
                            *span,
                        );
                    }
                }
            }
        }

        // Phase 2: structural conformance of concrete classes against every
        // protocol base. The conditional-promise bindings are shared across
        // one class's bases, so conflicting requirements on the same
        // parameter surface at the class (`D[T]` promised `int` by one base
        // and `str` by another). A base whose argument count mismatches the
        // protocol's parameters was already rejected by the validator
        // (`AP1009`); checking it here would only cascade.
        for (name, bases, span) in &defs {
            if self.is_protocol(name)
                || self.is_typed_dict(name)
                || self.is_named_tuple(name)
                || self.is_enum(name)
            {
                continue;
            }
            let mut sol: HashMap<String, Type> = HashMap::new();
            let mut bad: HashSet<String> = HashSet::new();
            for (bname, barg) in bases {
                if bname == Self::PROTOCOL_NAME || !self.is_protocol(bname) {
                    continue;
                }
                let param_count = self
                    .classes
                    .get(bname)
                    .map(|i| i.type_params.len())
                    .unwrap_or(0);
                if param_count != barg.len() {
                    continue;
                }
                self.check_protocol_conformance(name, bname, barg, *span, &mut sol, &mut bad);
            }
        }
    }

    /// Is `name` a protocol? Any declared base being the literal `Protocol`
    /// marker makes it one (M15); spelling decides, so a bare subclass of a
    /// protocol stays a concrete implementation (M10).
    fn is_protocol(&self, name: &str) -> bool {
        self.classes
            .get(name)
            .is_some_and(|info| info.bases.iter().any(|(n, _)| n == Self::PROTOCOL_NAME))
    }

    fn is_typed_dict(&self, name: &str) -> bool {
        self.classes
            .get(name)
            .is_some_and(|info| info.is_typed_dict)
    }

    fn is_dataclass(&self, name: &str) -> bool {
        self.classes.get(name).is_some_and(|info| info.is_dataclass)
    }

    fn ordered_ok(&self, left: &Type, right: &Type) -> bool {
        if scalar_ordered_ok(left, right, self.work.as_ref()) {
            return true;
        }
        matches!(
            (left, right),
            (
                Type::Class { name: left_name, .. },
                Type::Class { name: right_name, .. }
            ) if left_name == right_name
                && self.classes.get(left_name).is_some_and(|info| {
                    info.is_dataclass && info.dataclass_order
                })
        )
    }

    fn is_named_tuple(&self, name: &str) -> bool {
        self.classes
            .get(name)
            .is_some_and(|info| info.is_named_tuple)
    }

    fn is_enum(&self, name: &str) -> bool {
        self.classes.get(name).is_some_and(|info| info.is_enum)
    }

    fn enum_member_type(&self, owner: &str, member: &str) -> Option<Type> {
        let info = self.classes.get(owner)?;
        if !info.is_enum {
            return None;
        }
        let canonical = info.enum_members.get(member)?;
        Some(Type::EnumMember {
            owner: owner.to_string(),
            member: canonical.clone(),
        })
    }

    fn enum_member_from_expr(&self, expr: &Expr) -> Option<Type> {
        let Expr::Attribute { obj, name, .. } = expr else {
            return None;
        };
        let Expr::Name { name: owner, .. } = obj.as_ref() else {
            return None;
        };
        let Type::ClassObject(instance) = self.effective_lookup(owner)? else {
            return None;
        };
        let Type::Class {
            name: class_name, ..
        } = *instance
        else {
            return None;
        };
        self.enum_member_type(&class_name, name)
    }

    /// Flatten protocol inheritance (M15), run right after collection so
    /// statement checking sees complete tables. Each protocol's member table
    /// becomes the union of its own members and its protocols' members
    /// substituted through the recorded base arguments; collisions require
    /// equal types (`AP2102`). Cycles report `AP2104` once per participating
    /// class and leave the affected tables partially unmerged.
    fn flatten_protocols(&mut self, module: &Module) {
        let mut done: HashSet<String> = Default::default();
        let mut stack: Vec<String> = Default::default();
        for stmt in &module.stmts {
            if let Stmt::ClassDef { name, span, .. } = stmt {
                if self.is_protocol(name) && !done.contains(name) {
                    self.flatten_protocol(name, *span, &mut stack, &mut done);
                }
            }
        }
    }

    fn flatten_protocol(
        &mut self,
        name: &str,
        span: Span,
        stack: &mut Vec<String>,
        done: &mut HashSet<String>,
    ) {
        if !self.checkpoint() {
            return;
        }
        if done.contains(name) {
            return;
        }
        if stack.iter().any(|s| s == name) {
            self.err(
                DiagnosticCode::Ap2104,
                format!("protocol inheritance cycle involves '{name}'"),
                span,
            );
            done.insert(name.to_string());
            return;
        }
        stack.push(name.to_string());
        let bases = self
            .classes
            .get(name)
            .map(|info| info.bases.clone())
            .unwrap_or_default();
        for (bname, barg) in &bases {
            // Self-bases were already reported by graph validation; only
            // indirect cycles surface here.
            if bname == Self::PROTOCOL_NAME || bname == name || !self.is_protocol(bname) {
                continue;
            }
            self.flatten_protocol(bname, span, stack, done);
            self.merge_base_members(name, bname, barg, span);
        }
        stack.pop();
        done.insert(name.to_string());
    }

    /// Merge the (already flattened) members of protocol `base` into
    /// `derived`, substituting the base's parameters with the arguments the
    /// derived class declared (`class Seq[U](Container[U], Protocol)` stores
    /// `item: U`; `class IntSeq(Container[int], Protocol)` stores
    /// `item: int`). Members already present must be equal after
    /// substitution; divergence is an incompatible override (`AP2102`).
    /// Construction stays outside structural identity everywhere, so
    /// `__init__` never merges.
    fn merge_base_members(&mut self, derived: &str, base: &str, barg: &[Type], span: Span) {
        let Some(binfo) = self.classes.get(base).cloned() else {
            return;
        };
        let alias_bodies = self.alias_bodies.clone();
        let alias_parameters = self.alias_parameters.clone();
        let work = self.work.clone();
        let accepts = |want: &Type, got: &Type| {
            alias_aware_accepts(
                want,
                got,
                &alias_bodies,
                &alias_parameters,
                self.work.as_ref(),
            )
        };
        let mut conflicts: Vec<String> = Vec::new();
        {
            let Some(dinfo) = self.classes.get_mut(derived) else {
                return;
            };
            // Sorted name order keeps conflict diagnostics stable across
            // runs (member tables are hash maps).
            let mut fnames: Vec<&String> = binfo.fields.keys().collect();
            fnames.sort();
            for fname in fnames {
                if work
                    .as_ref()
                    .is_some_and(|work| work.checkpoint(1).is_err())
                {
                    return;
                }
                let (fty, ffinal) = &binfo.fields[fname];
                let want = Self::subst_field_controlled(fty, &binfo, barg, work.as_ref());
                match dinfo.fields.get(fname) {
                    None => {
                        dinfo.fields.insert(fname.clone(), (want, *ffinal));
                    }
                    Some((own, _)) => {
                        let own = own.clone();
                        if !(accepts(&want, &own) && accepts(&own, &want)) {
                            conflicts.push(format!(
                                "field '{fname}' of '{derived}' is not compatible with inherited protocol '{}'",
                                Self::shown_base(base, barg, &binfo)
                            ));
                        }
                    }
                }
            }
            let mut mnames: Vec<&String> = binfo.methods.keys().collect();
            mnames.sort();
            for mname in mnames {
                if work
                    .as_ref()
                    .is_some_and(|work| work.checkpoint(1).is_err())
                {
                    return;
                }
                if mname == "__init__" {
                    continue;
                }
                let msig = &binfo.methods[mname];
                let want = Self::subst_sig_controlled(msig, &binfo, barg, work.as_ref());
                match dinfo.methods.get(mname) {
                    None => {
                        dinfo.methods.insert(mname.clone(), want);
                    }
                    Some(own) => {
                        let own = own.clone();
                        let equal = sig_compatible_by(&want, &own, &accepts)
                            && sig_compatible_by(&own, &want, &accepts);
                        if !equal {
                            conflicts.push(format!(
                                "method '{mname}' of '{derived}' is not compatible with inherited protocol '{}'",
                                Self::shown_base(base, barg, &binfo)
                            ));
                        }
                    }
                }
            }
        }
        for message in conflicts {
            self.err(DiagnosticCode::Ap2102, message, span);
        }
    }

    /// The display form of an instantiated base (`Container[int]`, or the
    /// bare name when the base declares no parameters).
    fn shown_base(base: &str, args: &[Type], info: &ClassInfo) -> String {
        if info.type_params.is_empty() {
            return base.to_string();
        }
        format!(
            "{}[{}]",
            base,
            args.iter()
                .map(Type::display)
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    /// Does the concrete instance `concrete[concrete_args]` structurally
    /// satisfy every member `proto[proto_args]` requires? Each side's members
    /// are substituted with its own parameters bound to its arguments (M14),
    /// so a generic implementor flows into an instantiated protocol slot only
    /// when the arguments line up. The non-generic case is two empty maps —
    /// exactly M10's verbatim comparison. The silent twin of
    /// `check_protocol_conformance`, used where a value flows into a
    /// protocol-typed slot (assignment, argument, return, field write).
    fn conforms_to_protocol(
        &self,
        concrete: &str,
        concrete_args: &[Type],
        proto: &str,
        proto_args: &[Type],
    ) -> bool {
        let (Some(p), Some(c)) = (self.classes.get(proto), self.classes.get(concrete)) else {
            return false;
        };
        let c_sig = |csig: &FunctionSig| -> FunctionSig { self.subst_sig(csig, c, concrete_args) };
        p.fields.iter().all(|(fname, (pty, _))| {
            let want = self.subst_field(strip_classvar(pty), p, proto_args);
            c.fields.get(fname).is_some_and(|(cty, _)| {
                // A `ClassVar` requirement demands class-level state on the
                // implementor too: a plain mutable instance field does not
                // satisfy it (typing spec, "ClassVar"). Types compare after
                // stripping; the qualifier rule above is the gate.
                let wants_classvar = matches!(pty, Type::ClassVar(_));
                let provides_classvar = matches!(cty, Type::ClassVar(_));
                (!wants_classvar || provides_classvar)
                    && self.ty_accepts(
                        &want,
                        &self.subst_field(strip_classvar(cty), c, concrete_args),
                    )
            })
        }) && p.methods.iter().all(|(mname, psig)| {
            if mname == "__init__" {
                return true;
            }
            // The protocol's `Self` is the protocol itself: view it as the
            // concrete class so `-> Self` requirements are satisfiable.
            let p_view = self.subst_sig(psig, p, proto_args);
            let p_view = map_proto_self_in_sig(
                &p_view,
                proto,
                &proto_self_target(concrete, &c.type_params, concrete_args),
                self.work.as_ref(),
            );
            c.methods.get(mname).is_some_and(|csig| {
                self.signature_compatible_guarded(&p_view, &c_sig(csig), &mut HashSet::new())
            })
        })
    }

    /// Value-flow acceptance with structural substitutability: a conforming
    /// instance is accepted wherever a protocol it satisfies is expected, and
    /// unions are checked member-wise on both sides.
    fn ty_accepts(&self, declared: &Type, actual: &Type) -> bool {
        self.ty_accepts_guarded(declared, actual, &mut HashSet::new())
    }

    fn ty_accepts_guarded(
        &self,
        declared: &Type,
        actual: &Type,
        active: &mut HashSet<(String, String)>,
    ) -> bool {
        if self
            .work
            .as_ref()
            .is_some_and(|work| work.checkpoint(1).is_err())
        {
            return false;
        }
        let key = (format!("{declared:?}"), format!("{actual:?}"));
        if !active.insert(key.clone()) {
            return true;
        }
        if declared.accepts_controlled(actual, self.work.as_ref()) {
            active.remove(&key);
            return true;
        }
        let accepted = match (declared, actual) {
            (Type::AliasRef { .. }, _) => self
                .unfold_alias(declared)
                .is_some_and(|body| self.ty_accepts_guarded(&body, actual, active)),
            (_, Type::AliasRef { .. }) => self
                .unfold_alias(actual)
                .is_some_and(|body| self.ty_accepts_guarded(declared, &body, active)),
            (Type::Final(want) | Type::ClassVar(want), _) => {
                self.ty_accepts_guarded(want, actual, active)
            }
            (_, Type::Final(got) | Type::ClassVar(got)) => {
                self.ty_accepts_guarded(declared, got, active)
            }
            (Type::List(want), Type::List(got)) => {
                self.ty_accepts_guarded(want, got, active)
                    && self.ty_accepts_guarded(got, want, active)
            }
            (Type::Set(want), Type::Set(got)) => {
                self.ty_accepts_guarded(want, got, active)
                    && self.ty_accepts_guarded(got, want, active)
            }
            (Type::Dict(want_key, want_value), Type::Dict(got_key, got_value)) => {
                self.ty_accepts_guarded(want_key, got_key, active)
                    && self.ty_accepts_guarded(got_key, want_key, active)
                    && self.ty_accepts_guarded(want_value, got_value, active)
                    && self.ty_accepts_guarded(got_value, want_value, active)
            }
            (Type::Tuple(want), Type::Tuple(got)) => {
                want.len() == got.len()
                    && want
                        .iter()
                        .zip(got)
                        .all(|(want, got)| self.ty_accepts_guarded(want, got, active))
            }
            (Type::VarTuple(want), Type::VarTuple(got)) => {
                self.ty_accepts_guarded(want, got, active)
            }
            (Type::VarTuple(want), Type::Tuple(got)) => got
                .iter()
                .all(|got| self.ty_accepts_guarded(want, got, active)),
            (
                Type::Callable {
                    params: Some(want_params),
                    ret: want_ret,
                },
                Type::Callable {
                    params: Some(got_params),
                    ret: got_ret,
                },
            ) => {
                self.signature_accepts_guarded(want_params, got_params, active)
                    && self.ty_accepts_guarded(want_ret, got_ret, active)
            }
            (Type::ClassObject(want), Type::ClassObject(got)) => {
                self.ty_accepts_guarded(want, got, active)
            }
            (Type::Tuple(want), Type::Class { name, args }) if self.is_named_tuple(name) => {
                self.named_tuple_elements(name, args).is_some_and(|got| {
                    want.len() == got.len()
                        && want.iter().zip(got.iter()).all(|(required, actual)| {
                            self.ty_accepts_guarded(required, actual, active)
                        })
                })
            }
            (Type::VarTuple(want), Type::Class { name, args }) if self.is_named_tuple(name) => {
                self.named_tuple_elements(name, args).is_some_and(|got| {
                    got.iter()
                        .all(|actual| self.ty_accepts_guarded(want, actual, active))
                })
            }
            (
                Type::Class {
                    name: want_name,
                    args: want_args,
                },
                Type::Class {
                    name: got_name,
                    args: got_args,
                },
            ) if want_name == got_name && want_args.len() == got_args.len() => {
                let Some(info) = self.classes.get(want_name) else {
                    return false;
                };
                info.param_rules
                    .iter()
                    .zip(want_args.iter().zip(got_args.iter()))
                    .all(|(rule, (want, got))| match rule.variance {
                        Variance::Invariant => {
                            self.ty_accepts_guarded(want, got, active)
                                && self.ty_accepts_guarded(got, want, active)
                        }
                        Variance::Covariant => self.ty_accepts_guarded(want, got, active),
                        Variance::Contravariant => self.ty_accepts_guarded(got, want, active),
                    })
            }
            (
                Type::Class {
                    name: p,
                    args: p_args,
                },
                Type::Class {
                    name: c,
                    args: c_args,
                },
            ) => {
                if self.is_typed_dict(p) && self.is_typed_dict(c) {
                    self.typed_dict_accepts(p, p_args, c, c_args)
                } else {
                    self.is_protocol(p) && self.conforms_to_protocol(c, c_args, p, p_args)
                }
            }
            (
                Type::Class {
                    name: protocol,
                    args: protocol_args,
                },
                Type::Module(module),
            ) if self.is_protocol(protocol) => self.module_conforms_to_protocol(
                module,
                protocol,
                protocol_args,
                &mut HashSet::new(),
            ),
            (
                Type::Class {
                    name: protocol,
                    args: protocol_args,
                },
                Type::Callable {
                    params: Some(params),
                    ret,
                },
            ) if self.is_protocol(protocol) => {
                let Some(info) = self.classes.get(protocol) else {
                    return false;
                };
                if !info.fields.is_empty()
                    || info
                        .methods
                        .keys()
                        .any(|name| name != "__call__" && name != "__init__")
                {
                    return false;
                }
                let Some(required) = info.methods.get("__call__") else {
                    return false;
                };
                let mut required = self.subst_sig(required, info, protocol_args);
                if !required.params.is_empty() {
                    required.params.remove(0);
                }
                let actual = FunctionSig {
                    params: params.clone(),
                    return_type: (**ret).clone(),
                    type_params: Vec::new(),
                    variadic: false,
                };
                self.signature_compatible_guarded(&required, &actual, active)
            }
            (
                Type::Callable {
                    params: Some(required_params),
                    ret: required_ret,
                },
                Type::Class {
                    name: protocol,
                    args: protocol_args,
                },
            ) if self.is_protocol(protocol) => {
                let Some(info) = self.classes.get(protocol) else {
                    return false;
                };
                let Some(actual) = info.methods.get("__call__") else {
                    return false;
                };
                let mut actual = self.subst_sig(actual, info, protocol_args);
                if !actual.params.is_empty() {
                    actual.params.remove(0);
                }
                let required = FunctionSig {
                    params: required_params.clone(),
                    return_type: (**required_ret).clone(),
                    type_params: Vec::new(),
                    variadic: false,
                };
                self.signature_compatible_guarded(&required, &actual, active)
            }
            (Type::Union(members), _) => members
                .iter()
                .any(|member| self.ty_accepts_guarded(member, actual, active)),
            (_, Type::Union(others)) => others
                .iter()
                .all(|other| self.ty_accepts_guarded(declared, other, active)),
            _ => false,
        };
        active.remove(&key);
        accepted
    }

    fn unfold_alias(&self, ty: &Type) -> Option<Type> {
        let Type::AliasRef { alias, arguments } = ty else {
            return None;
        };
        let body = self.alias_bodies.get(alias)?;
        let params = self.alias_parameters.get(alias)?;
        if params.len() != arguments.len() {
            return None;
        }
        let substitutions = params
            .iter()
            .zip(arguments.iter())
            .map(|(param, argument)| (param.as_str(), argument))
            .collect();
        Some(body.subst_controlled(&substitutions, self.work.as_ref()))
    }

    /// Reveal only enough of an alias application to perform a value
    /// operation. Recursive members inside the revealed constructor stay as
    /// finite `AliasRef` nodes; a malformed head cycle stops at the repeated
    /// identity and is diagnosed by the productivity pass.
    fn alias_value_view(&self, ty: &Type) -> Type {
        let mut current = ty.clone();
        let mut seen = HashSet::new();
        loop {
            let Type::AliasRef { alias, .. } = &current else {
                return current;
            };
            if !seen.insert(alias.clone()) {
                return current;
            }
            let Some(body) = self.unfold_alias(&current) else {
                return current;
            };
            current = body;
        }
    }

    fn signature_accepts_guarded(
        &self,
        required: &[CallableParam],
        actual: &[CallableParam],
        active: &mut HashSet<(String, String)>,
    ) -> bool {
        signature_accepts_by(required, actual, &mut |want, got| {
            self.ty_accepts_guarded(want, got, active)
        })
    }

    fn signature_compatible_guarded(
        &self,
        required: &FunctionSig,
        actual: &FunctionSig,
        active: &mut HashSet<(String, String)>,
    ) -> bool {
        self.signature_accepts_guarded(&required.params, &actual.params, active)
            && self.ty_accepts_guarded(&required.return_type, &actual.return_type, active)
    }

    fn module_conforms_to_protocol(
        &self,
        module: &ModuleId,
        protocol: &str,
        protocol_args: &[Type],
        active: &mut HashSet<(ModuleId, String, Vec<String>)>,
    ) -> bool {
        let key = (
            module.clone(),
            protocol.to_string(),
            protocol_args.iter().map(Type::display).collect(),
        );
        if !active.insert(key.clone()) {
            return true;
        }
        let result = (|| {
            let required = self.classes.get(protocol)?;
            let provided = self.module_members.get(module)?;
            let fields_ok = required.fields.iter().all(|(name, (required_ty, _))| {
                let required_ty =
                    self.subst_field(strip_classvar(required_ty), required, protocol_args);
                provided.get(name).is_some_and(|provided_ty| {
                    self.module_member_accepts(&required_ty, provided_ty, active)
                })
            });
            if !fields_ok {
                return Some(false);
            }
            let methods_ok = required.methods.iter().all(|(name, required_sig)| {
                if name == "__init__" {
                    return true;
                }
                let mut required_sig = self.subst_sig(required_sig, required, protocol_args);
                if !required_sig.params.is_empty() {
                    required_sig.params.remove(0);
                }
                provided.get(name).is_some_and(|provided_ty| {
                    let Type::Callable { params, ret } = provided_ty else {
                        return false;
                    };
                    let provided_sig = FunctionSig {
                        params: params.clone().unwrap_or_default(),
                        return_type: (**ret).clone(),
                        type_params: Vec::new(),
                        variadic: params.is_none(),
                    };
                    self.signature_compatible_guarded(
                        &required_sig,
                        &provided_sig,
                        &mut HashSet::new(),
                    )
                })
            });
            Some(methods_ok)
        })()
        .unwrap_or(false);
        active.remove(&key);
        result
    }

    fn module_member_accepts(
        &self,
        declared: &Type,
        actual: &Type,
        active: &mut HashSet<(ModuleId, String, Vec<String>)>,
    ) -> bool {
        match (declared, actual) {
            (
                Type::Class {
                    name: protocol,
                    args,
                },
                Type::Module(module),
            ) if self.is_protocol(protocol) => {
                self.module_conforms_to_protocol(module, protocol, args, active)
            }
            _ => self.ty_accepts(declared, actual),
        }
    }

    /// Required-key TypedDict structural consistency. Width is allowed (the
    /// source may carry additional keys), while mutable value slots are
    /// invariant so a write valid through the target view cannot corrupt the
    /// source record.
    fn typed_dict_accepts(
        &self,
        declared: &str,
        declared_args: &[Type],
        actual: &str,
        actual_args: &[Type],
    ) -> bool {
        let (Some(want), Some(got)) = (self.classes.get(declared), self.classes.get(actual)) else {
            return false;
        };
        want.fields.iter().all(|(key, (want_ty, _))| {
            if want.required_fields.contains(key) && !got.required_fields.contains(key) {
                return false;
            }
            let want_ty = self.subst_field(want_ty, want, declared_args);
            got.fields.get(key).is_some_and(|(got_ty, _)| {
                let got_ty = self.subst_field(got_ty, got, actual_args);
                self.ty_accepts(&want_ty, &got_ty) && self.ty_accepts(&got_ty, &want_ty)
            })
        })
    }

    /// Ordered immutable tuple view synthesized for a class-based NamedTuple.
    /// Keeping this view behind the class table preserves nominal identity for
    /// attributes while letting the central relation expose tuple covariance.
    fn named_tuple_elements(&self, name: &str, args: &[Type]) -> Option<Vec<Type>> {
        let info = self.classes.get(name)?;
        if !info.is_named_tuple {
            return None;
        }
        info.field_order
            .iter()
            .map(|field| {
                info.fields
                    .get(field)
                    .map(|(ty, _)| self.subst_field(ty, info, args))
            })
            .collect()
    }

    /// A concrete class derived from an instantiated protocol base must
    /// implement every field and method the protocol declares, checked
    /// against the protocol's members substituted with the declared
    /// arguments (`Container[int]` requires `item: int`). A member whose
    /// type contains one of the implementor's own type parameters may
    /// satisfy a requirement *conditionally* (M15): the requirement binds
    /// the parameter, first-binding-wins, and a conflicting second binding
    /// is `AP2102`. Nothing is pinned globally — instances are judged at
    /// their flow sites by `conforms_to_protocol`.
    fn check_protocol_conformance(
        &mut self,
        concrete: &str,
        proto: &str,
        proto_args: &[Type],
        span: Span,
        sol: &mut HashMap<String, Type>,
        bad: &mut HashSet<String>,
    ) {
        let (Some(p), Some(c)) = (
            self.classes.get(proto).cloned(),
            self.classes.get(concrete).cloned(),
        ) else {
            return;
        };
        // The protocol viewed through this instantiation; arity mismatch
        // leaves the declaring body's unsubstituted view intact.
        let shown = Self::shown_base(proto, proto_args, &p);
        // Member tables are hash maps; diagnostics are emitted in sorted
        // name order so output is stable across runs
        // (STATIC_ANALYSER.md: "stable diagnostics").
        let mut fnames: Vec<&String> = p.fields.keys().collect();
        fnames.sort();
        for fname in fnames {
            let (pty, _) = &p.fields[fname];
            // Qualifier conformance: a `ClassVar` requirement is not
            // satisfied by a plain mutable instance field. Types compare
            // stripped; the qualifier rule here is the gate.
            let wants_classvar = matches!(pty, Type::ClassVar(_));
            let want = self.subst_field(strip_classvar(pty), &p, proto_args);
            match c.fields.get(fname) {
                None => {
                    self.err(
                        DiagnosticCode::Ap2101,
                        format!(
                            "'{concrete}' does not implement field '{fname}' required by protocol '{shown}'"
                        ),
                        span,
                    );
                }
                Some((cty, _)) => {
                    let provides_classvar = matches!(cty, Type::ClassVar(_));
                    if wants_classvar && !provides_classvar {
                        self.err(
                            DiagnosticCode::Ap2102,
                            format!(
                                "field '{fname}' of '{concrete}' must be a ClassVar to satisfy protocol '{shown}'"
                            ),
                            span,
                        );
                    }
                    let cty_stripped = strip_classvar(cty);
                    if !self.ty_accepts(&want, cty_stripped) && !Self::unifies(cty, &want, sol, bad)
                    {
                        self.err(
                            DiagnosticCode::Ap2102,
                            format!(
                                "field '{fname}' of '{concrete}' has type {}, protocol '{shown}' requires {}",
                                cty.display_controlled(self.work.as_ref()),
                                want.display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                    }
                }
            }
        }
        let mut mnames: Vec<&String> = p.methods.keys().collect();
        mnames.sort();
        for mname in mnames {
            if mname == "__init__" {
                continue; // construction is not part of structural typing
            }
            let psig = &p.methods[mname];
            // The protocol's `Self` is the protocol itself: view it as the
            // concrete class so `-> Self` requirements are satisfiable.
            let want = self.subst_sig(psig, &p, proto_args);
            let want = map_proto_self_in_sig(
                &want,
                proto,
                &proto_self_target(concrete, &c.type_params, &[]),
                self.work.as_ref(),
            );
            match c.methods.get(mname) {
                None => {
                    self.err(
                        DiagnosticCode::Ap2101,
                        format!(
                            "'{concrete}' does not implement method '{mname}' required by protocol '{shown}'"
                        ),
                        span,
                    );
                }
                Some(csig) => {
                    let receiver = Type::Class {
                        name: self
                            .class_ids
                            .get(concrete)
                            .cloned()
                            .unwrap_or_else(|| concrete.to_string()),
                        args: c.type_params.iter().cloned().map(Type::Var).collect(),
                    };
                    if !self.sig_satisfies(&want, csig, &receiver, sol, bad) {
                        self.err(
                            DiagnosticCode::Ap2102,
                            format!(
                                "method '{mname}' of '{concrete}' is not compatible with protocol '{shown}'"
                            ),
                            span,
                        );
                    }
                }
            }
        }
    }

    /// Method-satisfaction with the conditional-promise rule: parameters
    /// keep today's exact-match rule but may bind implementor variables to
    /// the required types; the return accepts directly or through a
    /// binding.
    fn sig_satisfies(
        &self,
        want: &FunctionSig,
        csig: &FunctionSig,
        receiver: &Type,
        sol: &mut HashMap<String, Type>,
        bad: &mut HashSet<String>,
    ) -> bool {
        // A method's receiver is supplied by attribute binding. Its class
        // name is different in the protocol and the implementor, so it is
        // not part of the callable contract checked here.
        let mut want = want.clone();
        let mut csig = csig.clone();
        if want.params.first().and_then(|param| param.name.as_deref()) == Some("self")
            && csig.params.first().and_then(|param| param.name.as_deref()) == Some("self")
        {
            if !self.ty_accepts(&csig.params[0].ty, receiver) {
                return false;
            }
            want.params.remove(0);
            csig.params.remove(0);
        }
        let mut vars = Vec::new();
        for p in &csig.params {
            collect_vars(&p.ty, &mut vars, self.work.as_ref());
        }
        collect_vars(&csig.return_type, &mut vars, self.work.as_ref());
        if vars.is_empty() {
            return self.signature_compatible_guarded(&want, &csig, &mut HashSet::new());
        }
        if want.params.len() != csig.params.len() {
            return false;
        }
        for (rp, ap) in want.params.iter().zip(csig.params.iter()) {
            if rp == ap {
                continue;
            }
            if rp.name != ap.name || rp.kind != ap.kind || (rp.has_default && !ap.has_default) {
                return false;
            }
            if !Self::unifies(&ap.ty, &rp.ty, sol, bad) {
                return false;
            }
        }
        self.ty_accepts(&want.return_type, &csig.return_type)
            || Self::unifies(&csig.return_type, &want.return_type, sol, bad)
    }

    /// Can `actual` be unified with `want` by binding the `Var`s occurring
    /// in `actual` (first-binding-wins into `sol`, conflicts marked in
    /// `bad`)? Purely structural: every non-variable position must match
    /// exactly or recurse. With no variables present this degrades to
    /// equality, so callers can attempt it unconditionally.
    fn unifies(
        actual: &Type,
        want: &Type,
        sol: &mut HashMap<String, Type>,
        bad: &mut HashSet<String>,
    ) -> bool {
        if matches!(actual, Type::Error) || matches!(want, Type::Error) {
            return true;
        }
        match actual {
            Type::Var(v) => match sol.get(v) {
                None => {
                    sol.insert(v.clone(), want.clone());
                    true
                }
                Some(prev) => {
                    if prev == want {
                        true
                    } else {
                        bad.insert(v.clone());
                        false
                    }
                }
            },
            Type::List(a) => match want {
                Type::List(w) => Self::unifies(a, w, sol, bad),
                _ => false,
            },
            Type::Set(a) => match want {
                Type::Set(w) => Self::unifies(a, w, sol, bad),
                _ => false,
            },
            Type::Dict(ak, av) => match want {
                Type::Dict(wk, wv) => {
                    Self::unifies(ak, wk, sol, bad) && Self::unifies(av, wv, sol, bad)
                }
                _ => false,
            },
            Type::AliasRef { alias, arguments } => match want {
                Type::AliasRef {
                    alias: wanted_alias,
                    arguments: wanted_arguments,
                } => {
                    alias == wanted_alias
                        && arguments.len() == wanted_arguments.len()
                        && arguments
                            .iter()
                            .zip(wanted_arguments)
                            .all(|(actual, wanted)| Self::unifies(actual, wanted, sol, bad))
                }
                _ => false,
            },
            Type::Final(a) => match want {
                Type::Final(w) => Self::unifies(a, w, sol, bad),
                _ => false,
            },
            Type::Union(as_) => match want {
                Type::Union(ws) => {
                    as_.len() == ws.len()
                        && as_
                            .iter()
                            .zip(ws.iter())
                            .all(|(a, w)| Self::unifies(a, w, sol, bad))
                }
                _ => false,
            },
            _ => actual == want,
        }
    }

    // -- statement checking ----------------------------------------------------

    /// The refined view of `name` when the none-test holds (`want_none`)
    /// or fails (`!want_none`): `None`-side or the remaining members of the
    /// current union. Returns nothing when the name is not a None-union.
    fn none_view(&self, place: &Place, want_none: bool) -> Option<Type> {
        let current = self.flow_type_of_place(place)?;
        let Type::Union(members) = current else {
            return None;
        };
        if !members.contains(&Type::None) {
            return None;
        }
        if want_none {
            return Some(Type::None);
        }
        let rest: Vec<Type> = members
            .iter()
            .filter(|m| **m != Type::None)
            .cloned()
            .collect();
        if rest.is_empty() {
            return None;
        }
        Some(if rest.len() == 1 {
            rest.into_iter()
                .next()
                .expect("non-empty rest has one member")
        } else {
            Type::Union(rest)
        })
    }

    /// Convert a value expression into its type-expression shape when it is
    /// purely type-shaped: names, subscripts of convertible shapes
    /// (`list[int]`, `Optional[Point]`), and union pipes of those
    /// (`int | None` — the implicit-alias spelling of a union). Anything
    /// else is not an alias.
    fn expr_as_type_expr(expr: &Expr) -> Option<TypeExpr> {
        match expr {
            Expr::Name { name, span } => Some(TypeExpr::Name {
                name: name.clone(),
                span: *span,
            }),
            Expr::Attribute { obj, name, span } => {
                let Expr::Name { name: owner, .. } = obj.as_ref() else {
                    return None;
                };
                Some(TypeExpr::EnumMember {
                    owner: owner.clone(),
                    member: name.clone(),
                    span: *span,
                })
            }
            Expr::Subscript { obj, index, span } => Some(TypeExpr::Subscript {
                obj: Box::new(Self::expr_as_type_expr(obj)?),
                args: vec![Self::expr_as_type_expr(index)?],
                span: *span,
            }),
            Expr::Binary {
                op: BinOp::BitOr,
                left,
                right,
                span,
            } => {
                // Inside a union chain, a value-grammar `None` spells the
                // type `None` (`Opt = int | None`). A *bare* `x = None`
                // stays ordinary inference — only pipe operands convert.
                let side = |e: &Expr| match e {
                    Expr::None_ { span } => Some(TypeExpr::Name {
                        name: "None".into(),
                        span: *span,
                    }),
                    other => Self::expr_as_type_expr(other),
                };
                Some(TypeExpr::Union {
                    left: Box::new(side(left)?),
                    right: Box::new(side(right)?),
                    span: *span,
                })
            }
            _ => None,
        }
    }

    /// Compute the views that the right side of a short-circuit BoolOp
    /// evaluates under, based on what its left side established. For `and`,
    /// that is left's true-side views; for `or`, left's false-side views.
    /// Returns `(views_to_push, pop_count)`.
    fn boolop_short_circuit_views(&self, op: &BoolOpKind, left: &Expr) -> FlowFacts {
        match op {
            BoolOpKind::And => self.true_side_views(left),
            BoolOpKind::Or => self.false_side_views(left),
        }
    }

    fn runtime_type_from_expr(&self, expr: &Expr) -> Option<Type> {
        match expr {
            Expr::Name { name, .. } => match name.as_str() {
                "int" if self.is_unshadowed_runtime_type_name(name) => Some(Type::Int),
                "float" if self.is_unshadowed_runtime_type_name(name) => Some(Type::Float),
                "bool" if self.is_unshadowed_runtime_type_name(name) => Some(Type::Bool),
                "str" if self.is_unshadowed_runtime_type_name(name) => Some(Type::Str),
                "None" => Some(Type::None),
                class
                    if self.class_names.contains(class)
                        && (!self.is_protocol(class)
                            || self
                                .classes
                                .get(class)
                                .is_some_and(|info| info.is_runtime_protocol))
                        && !self.is_typed_dict(class) =>
                {
                    let info = self.classes.get(class)?;
                    if info.type_params.is_empty() {
                        Some(Type::Class {
                            name: class.to_string(),
                            args: Vec::new(),
                        })
                    } else {
                        None
                    }
                }
                _ => None,
            },
            Expr::Tuple { elements, .. } => {
                let mut target: Option<Type> = None;
                for element in elements {
                    let item = self.runtime_type_from_expr(element)?;
                    target = Some(match target {
                        None => item,
                        Some(previous) => self.union_of(previous, item),
                    });
                }
                target
            }
            _ => None,
        }
    }

    fn narrowed_intersection(&self, current: &Type, target: &Type) -> Option<Type> {
        match current {
            Type::Union(members) => {
                let kept: Vec<Type> = members
                    .iter()
                    .filter(|member| {
                        self.ty_accepts(target, member) || self.ty_accepts(member, target)
                    })
                    .cloned()
                    .collect();
                self.collapse_types(kept)
            }
            _ if self.ty_accepts(target, current) => Some(current.clone()),
            _ if self.ty_accepts(current, target) => Some(target.clone()),
            _ => None,
        }
    }

    fn narrowed_complement(&self, current: &Type, target: &Type) -> Option<Type> {
        let Type::Union(members) = current else {
            return None;
        };
        self.collapse_types(
            members
                .iter()
                .filter(|member| !self.ty_accepts(target, member))
                .cloned()
                .collect(),
        )
    }

    fn unsafe_runtime_protocol_narrowing(&self, current: &Type, target: &Type) -> bool {
        let Type::Class { name: protocol, .. } = target else {
            return false;
        };
        let Some(required) = self.classes.get(protocol) else {
            return false;
        };
        if !self.is_protocol(protocol) || !required.is_runtime_protocol {
            return false;
        }
        let alternatives: &[Type] = match current {
            Type::Union(members) => members,
            other => std::slice::from_ref(other),
        };
        alternatives.iter().any(|alternative| {
            let Type::Class { name, .. } = alternative else {
                return false;
            };
            let Some(actual) = self.classes.get(name) else {
                return true;
            };
            let has_members = required
                .fields
                .keys()
                .chain(required.methods.keys())
                .all(|member| {
                    actual.fields.contains_key(member) || actual.methods.contains_key(member)
                });
            has_members && !self.ty_accepts(target, alternative)
        })
    }

    fn primitive_runtime_views(
        &self,
        current: &Type,
        target: &Type,
    ) -> Option<(Option<Type>, Option<Type>)> {
        if !matches!(target, Type::Int | Type::Float | Type::Bool | Type::Str) {
            return None;
        }
        let alternatives: &[Type] = match current {
            Type::Union(members) => members,
            other => std::slice::from_ref(other),
        };
        let mut positive = Vec::new();
        let mut negative = Vec::new();
        for alternative in alternatives {
            let (can_match, can_miss) = match (target, alternative) {
                (
                    Type::Int,
                    Type::Int | Type::Bool | Type::Lit(LitVal::Int(_) | LitVal::Bool(_)),
                )
                | (Type::Str, Type::Str | Type::Lit(LitVal::Str(_)))
                | (Type::Bool, Type::Bool | Type::Lit(LitVal::Bool(_))) => (true, false),
                (Type::Float, Type::Float)
                | (Type::Int | Type::Bool, Type::Float)
                | (Type::Bool, Type::Int) => (true, true),
                (
                    Type::Float,
                    Type::Int | Type::Bool | Type::Lit(LitVal::Int(_) | LitVal::Bool(_)),
                ) => (false, true),
                (_, Type::Error | Type::Var(_)) => (true, true),
                _ => (false, true),
            };
            if can_match {
                positive.push(alternative.clone());
            }
            if can_miss {
                negative.push(alternative.clone());
            }
        }
        Some((self.collapse_types(positive), self.collapse_types(negative)))
    }

    fn compose_view(&self, views: &mut FlowFacts, place: Place, next: Type) {
        if let Some((_, current)) = views.iter_mut().find(|(active, _)| active == &place) {
            *current = self
                .narrowed_intersection(current, &next)
                .unwrap_or(Type::Never);
        } else {
            views.push((place, next));
        }
    }

    fn compose_views(&self, views: impl IntoIterator<Item = FlowFact>) -> FlowFacts {
        let mut composed = Vec::new();
        for (place, ty) in views {
            self.compose_view(&mut composed, place, ty);
        }
        composed
    }

    /// Remove branch-local views without assuming that they still occupy the
    /// tail of `narrows`: a call evaluated under the view may already have
    /// invalidated a heap fact. Blind `pop()` would then discard an unrelated
    /// outer scalar narrowing.
    fn remove_temporary_views(&mut self, views: &[FlowFact]) {
        for view in views.iter().rev() {
            if let Some(index) = self.narrows.iter().rposition(|fact| fact == view) {
                self.narrows.remove(index);
            }
        }
    }

    fn expr_may_invalidate_heap(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Call { callee, args, .. } => {
                !self.call_is_known_read_only(callee)
                    || self.expr_may_invalidate_heap(callee)
                    || args
                        .iter()
                        .any(|argument| self.expr_may_invalidate_heap(argument.value()))
            }
            Expr::Attribute { obj, .. } => self.expr_may_invalidate_heap(obj),
            Expr::NamedExpr { value, .. } => self.expr_may_invalidate_heap(value),
            Expr::Subscript { obj, index, .. } => {
                self.expr_may_invalidate_heap(obj) || self.expr_may_invalidate_heap(index)
            }
            Expr::Slice {
                start, stop, step, ..
            } => [start, stop, step]
                .into_iter()
                .flatten()
                .any(|part| self.expr_may_invalidate_heap(part)),
            Expr::List { elements, .. }
            | Expr::Set { elements, .. }
            | Expr::Tuple { elements, .. } => elements
                .iter()
                .any(|element| self.expr_may_invalidate_heap(element)),
            Expr::ListComp {
                element, clauses, ..
            }
            | Expr::SetComp {
                element, clauses, ..
            } => {
                self.expr_may_invalidate_heap(element)
                    || clauses.iter().any(|clause| {
                        self.expr_may_invalidate_heap(&clause.iterable)
                            || clause
                                .filters
                                .iter()
                                .any(|filter| self.expr_may_invalidate_heap(filter))
                    })
            }
            Expr::DictComp {
                key,
                value,
                clauses,
                ..
            } => {
                self.expr_may_invalidate_heap(key)
                    || self.expr_may_invalidate_heap(value)
                    || clauses.iter().any(|clause| {
                        self.expr_may_invalidate_heap(&clause.iterable)
                            || clause
                                .filters
                                .iter()
                                .any(|filter| self.expr_may_invalidate_heap(filter))
                    })
            }
            Expr::Dict { entries, .. } => entries.iter().any(|(key, value)| {
                self.expr_may_invalidate_heap(key) || self.expr_may_invalidate_heap(value)
            }),
            Expr::Unary { expr, .. } => self.expr_may_invalidate_heap(expr),
            Expr::Binary { left, right, .. }
            | Expr::BoolOp { left, right, .. }
            | Expr::Compare { left, right, .. } => {
                self.expr_may_invalidate_heap(left) || self.expr_may_invalidate_heap(right)
            }
            Expr::CompareChain { first, rest, .. } => {
                self.expr_may_invalidate_heap(first)
                    || rest
                        .iter()
                        .any(|(_, value)| self.expr_may_invalidate_heap(value))
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                self.expr_may_invalidate_heap(cond)
                    || self.expr_may_invalidate_heap(then)
                    || self.expr_may_invalidate_heap(else_)
            }
            Expr::Lambda { params, .. } => params.iter().any(|parameter| {
                parameter
                    .default
                    .as_ref()
                    .is_some_and(|default| self.expr_may_invalidate_heap(default))
            }),
            Expr::Name { .. }
            | Expr::Int { .. }
            | Expr::Float { .. }
            | Expr::Bool { .. }
            | Expr::Str { .. }
            | Expr::None_ { .. }
            | Expr::Ellipsis { .. } => false,
        }
    }

    fn join_flow_types(&self, left: Type, right: Type) -> Type {
        if self.ty_accepts(&left, &right) {
            left
        } else if self.ty_accepts(&right, &left) {
            right
        } else {
            self.union_of(left, right)
        }
    }

    /// Narrowing carried by `isinstance`, `TypeGuard`, or `TypeIs` calls.
    /// Returns `(place, true view, false view)`; TypeGuard deliberately has no
    /// false-side view.
    fn guard_views(&self, cond: &Expr) -> Option<(Place, Option<Type>, Option<Type>)> {
        let Expr::Call { callee, args, .. } = cond else {
            return None;
        };
        let Expr::Name {
            name: callee_name, ..
        } = callee.as_ref()
        else {
            return None;
        };
        if callee_name == "isinstance" {
            let CallArg::Positional { value, .. } = args.first()? else {
                return None;
            };
            let place = self.place_from_expr(value)?;
            let current = self.flow_type_of_place(&place)?;
            if !self.call_is_known_read_only(callee) {
                return None;
            }
            let target = self.runtime_type_from_expr(args.get(1)?.value())?;
            if self.unsafe_runtime_protocol_narrowing(&current, &target) {
                return None;
            }
            if let Some((positive, negative)) = self.primitive_runtime_views(&current, &target) {
                return Some((place, positive, negative));
            }
            return Some((
                place,
                self.narrowed_intersection(&current, &target),
                self.narrowed_complement(&current, &target),
            ));
        }
        if !self.verified_predicates.contains(callee_name) {
            return None;
        }
        let signature = self.module_fns.get(callee_name)?;
        let place = self.place_for_first_parameter(signature, args)?;
        let current = self.flow_type_of_place(&place)?;
        match &signature.return_type {
            Type::TypeGuard(target) => {
                Some((place, self.narrowed_intersection(&current, target), None))
            }
            Type::TypeIs(target) => Some((
                place,
                self.narrowed_intersection(&current, target),
                self.narrowed_complement(&current, target),
            )),
            _ => None,
        }
    }

    fn place_for_first_parameter(
        &self,
        signature: &FunctionSig,
        args: &[CallArg],
    ) -> Option<Place> {
        let parameter = signature.params.first()?;
        let accepts_positional = matches!(
            parameter.kind,
            ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
        );
        let accepts_keyword = matches!(
            parameter.kind,
            ParamKind::PositionalOrKeyword | ParamKind::KeywordOnly
        );
        let mut positional_slot_open = accepts_positional;
        let mut bound = None;
        for argument in args {
            let candidate = match argument {
                CallArg::Positional { value, .. } if positional_slot_open => {
                    positional_slot_open = false;
                    self.place_from_expr(value)
                }
                CallArg::Starred { value, .. } if positional_slot_open => {
                    let candidate = self.first_place_from_starred(value);
                    if candidate.is_some() {
                        positional_slot_open = false;
                    }
                    candidate
                }
                CallArg::Keyword { name, value, .. }
                    if accepts_keyword && parameter.name.as_ref() == Some(name) =>
                {
                    self.place_from_expr(value)
                }
                CallArg::KwStarred { value, .. } if accepts_keyword => parameter
                    .name
                    .as_deref()
                    .and_then(|name| self.place_from_keyword_expansion(value, name)),
                _ => None,
            };
            if let Some(candidate) = candidate {
                if bound.replace(candidate).is_some() {
                    return None;
                }
            }
        }
        bound
    }

    fn first_place_from_starred(&self, value: &Expr) -> Option<Place> {
        if let Expr::Tuple { elements, .. } = value {
            return elements
                .first()
                .and_then(|element| self.place_from_expr(element));
        }
        let base = self.place_from_expr(value)?;
        let ty = self.alias_value_view(&self.flow_type_of_place(&base)?);
        match ty {
            Type::Tuple(elements) if !elements.is_empty() => Some(Place::TupleIndex {
                base: Box::new(base),
                index: 0,
            }),
            Type::Class { name, args }
                if self
                    .named_tuple_elements(&name, &args)
                    .is_some_and(|elements| !elements.is_empty()) =>
            {
                Some(Place::TupleIndex {
                    base: Box::new(base),
                    index: 0,
                })
            }
            _ => None,
        }
    }

    fn place_from_keyword_expansion(&self, value: &Expr, key: &str) -> Option<Place> {
        let base = self.place_from_expr(value)?;
        let Type::Class { name, .. } = self.alias_value_view(&self.flow_type_of_place(&base)?)
        else {
            return None;
        };
        let info = self.classes.get(&name).filter(|info| info.is_typed_dict)?;
        (info.fields.contains_key(key) && info.required_fields.contains(key)).then(|| {
            Place::TypedDictKey {
                base: Box::new(base),
                key: key.to_string(),
            }
        })
    }

    /// Views established when `cond` holds: an `and` chain holds every
    /// conjunct; an `or` holds at least one disjunct (unknowable which, so
    /// no refinement unless... see `false_side_views` for the dual); `not`
    /// flips to the other side.
    fn true_side_views(&self, cond: &Expr) -> FlowFacts {
        match cond {
            Expr::BoolOp {
                op: BoolOpKind::And,
                left,
                right,
                ..
            } => {
                let mut views = self.true_side_views(left);
                if self.expr_may_invalidate_heap(right) {
                    views.retain(|(place, _)| self.fact_survives_heap_invalidation(place));
                }
                for (place, ty) in self.true_side_views(right) {
                    self.compose_view(&mut views, place, ty);
                }
                views
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => self.false_side_views(inner),
            // An `or` holding tells us only that at least one disjunct held
            // — not which — so no refinement is sound here.
            _ => {
                if let Some((place, t)) = self.direct_none_target(cond) {
                    if let Some(v) = self.none_view(&place, t) {
                        return vec![(place, v)];
                    }
                    return Vec::new();
                }
                match self.literal_equality_views(cond) {
                    Some(views) => views
                        .into_iter()
                        .filter_map(|(place, true_view, _)| true_view.map(|view| (place, view)))
                        .collect(),
                    _ => match self.membership_views(cond) {
                        Some(views) => views
                            .into_iter()
                            .filter_map(|(place, true_view, _)| true_view.map(|view| (place, view)))
                            .collect(),
                        _ => match self.guard_views(cond) {
                            Some((name, Some(tv), _)) => vec![(name, tv)],
                            _ => self.truthiness_views(cond).0,
                        },
                    },
                }
            }
        }
    }

    /// Views established when `cond` does NOT hold: an `or` chain fails in
    /// every disjunct; an `and` chain failing is unknowable; `not` flips.
    fn false_side_views(&self, cond: &Expr) -> FlowFacts {
        match cond {
            Expr::BoolOp {
                op: BoolOpKind::Or,
                left,
                right,
                ..
            } => {
                let mut views = self.false_side_views(left);
                if self.expr_may_invalidate_heap(right) {
                    views.retain(|(place, _)| self.fact_survives_heap_invalidation(place));
                }
                for (place, ty) in self.false_side_views(right) {
                    self.compose_view(&mut views, place, ty);
                }
                views
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => self.true_side_views(inner),
            _ => {
                if let Some((place, t)) = self.direct_none_target(cond) {
                    if let Some(v) = self.none_view(&place, !t) {
                        return vec![(place, v)];
                    }
                    return Vec::new();
                }
                match self.literal_equality_views(cond) {
                    Some(views) => views
                        .into_iter()
                        .filter_map(|(place, _, false_view)| false_view.map(|view| (place, view)))
                        .collect(),
                    _ => match self.membership_views(cond) {
                        Some(views) => views
                            .into_iter()
                            .filter_map(|(place, _, false_view)| {
                                false_view.map(|view| (place, view))
                            })
                            .collect(),
                        _ => match self.guard_views(cond) {
                            Some((name, _, Some(fv))) => vec![(name, fv)],
                            _ => self.truthiness_views(cond).1,
                        },
                    },
                }
            }
        }
    }

    /// Literal-equality refinement (typing spec "narrowing"): for a
    /// comparison between a name / `self.<field>` and a constant (`mode ==
    /// "fast"`, `n != -1`, either operand order), the equality side narrows
    /// to exactly that literal, and the inequality side drops a precisely
    /// matching union member. Returns `(key, true-side view, false-side
    /// view)`; a side is `None` when nothing sound can be said about it.
    fn literal_equality_views(&self, cond: &Expr) -> Option<ConditionalFacts> {
        let Expr::Compare {
            op, left, right, ..
        } = cond
        else {
            return None;
        };
        if !matches!(op, CmpOp::Eq | CmpOp::NotEq | CmpOp::Is | CmpOp::IsNot) {
            return None;
        }
        if matches!(op, CmpOp::Is | CmpOp::IsNot)
            && !matches!(left.as_ref(), Expr::Bool { .. })
            && !matches!(right.as_ref(), Expr::Bool { .. })
        {
            return None;
        }
        let eq_true = matches!(op, CmpOp::Eq | CmpOp::Is);
        let left_singleton = self.singleton_from_expr(left);
        let right_singleton = self.singleton_from_expr(right);
        let (target_expr, singleton) = match (&left_singleton, &right_singleton) {
            (None, Some(value)) => (left.as_ref(), value.clone()),
            (Some(value), None) => (right.as_ref(), value.clone()),
            _ => return None,
        };
        let place = self.place_from_expr(target_expr)?;
        // The declared view must be able to hold the constant at all: the
        // constant's base type directly, or as a member of a union.
        let current = self.flow_type_of_place(&place)?;
        let can_hold = self.singleton_fits(&current, &singleton);
        if !can_hold {
            return None;
        }
        // Equality holds: the value is exactly this constant.
        let true_view = Some(singleton.clone());
        // Inequality: drop the exact member from a union that contained it.
        let false_view = match &current {
            Type::Union(ms) if ms.contains(&singleton) => {
                let rest: Vec<Type> = ms
                    .iter()
                    .filter(|member| **member != singleton)
                    .cloned()
                    .collect();
                match rest.len() {
                    0 => None,
                    1 => Some(rest.into_iter().next().expect("len checked == 1")),
                    _ => Some(Type::Union(rest)),
                }
            }
            Type::Class { name, args }
                if args.is_empty()
                    && matches!(&singleton, Type::EnumMember { owner, .. } if owner == name)
                    && self.is_enum(name) =>
            {
                let Type::EnumMember { member, .. } = &singleton else {
                    unreachable!("guard established enum member")
                };
                let info = self.classes.get(name)?;
                let mut canonical: Vec<String> = info.enum_members.values().cloned().collect();
                canonical.sort();
                canonical.dedup();
                let remaining = canonical
                    .into_iter()
                    .filter(|candidate| candidate != member)
                    .map(|member| Type::EnumMember {
                        owner: name.clone(),
                        member,
                    })
                    .collect::<Vec<_>>();
                Some(self.collapse_types(remaining).unwrap_or(Type::Never))
            }
            _ => None,
        };
        let primary = if eq_true {
            (place.clone(), true_view, false_view)
        } else {
            (place.clone(), false_view, true_view)
        };
        let mut views = vec![primary];
        if let Some((owner, equal_owner, unequal_owner)) =
            self.discriminant_owner_views(&place, std::slice::from_ref(&singleton))
        {
            views.push(if eq_true {
                (owner, equal_owner, unequal_owner)
            } else {
                (owner, unequal_owner, equal_owner)
            });
        }
        Some(views)
    }

    fn truthiness_views(&self, cond: &Expr) -> (FlowFacts, FlowFacts) {
        let Some(place) = self.place_from_expr(cond) else {
            return (Vec::new(), Vec::new());
        };
        let Some(current) = self.flow_type_of_place(&place) else {
            return (Vec::new(), Vec::new());
        };
        let Type::Union(members) = current else {
            return (Vec::new(), Vec::new());
        };
        let explicitly_falsy = |ty: &Type| match ty {
            Type::None | Type::Lit(LitVal::Bool(false)) | Type::Lit(LitVal::Int(0)) => true,
            Type::Lit(LitVal::Str(value)) => value.is_empty(),
            _ => false,
        };
        let truthy = members
            .iter()
            .filter(|member| !explicitly_falsy(member))
            .cloned()
            .collect::<Vec<_>>();
        let true_views = self
            .collapse_types(truthy)
            .filter(|narrowed| narrowed != &Type::Union(members.clone()))
            .map(|narrowed| vec![(place.clone(), narrowed)])
            .unwrap_or_default();
        let false_members = members
            .iter()
            .filter(|member| explicitly_falsy(member))
            .cloned()
            .collect::<Vec<_>>();
        let false_is_complete = members.iter().all(|member| {
            explicitly_falsy(member)
                || matches!(member, Type::Lit(_) | Type::EnumMember { .. } | Type::None)
        });
        let false_views = if false_is_complete {
            self.collapse_types(false_members)
                .map(|narrowed| vec![(place, narrowed)])
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        (true_views, false_views)
    }

    fn discriminant_owner_views(
        &self,
        projection: &Place,
        selected: &[Type],
    ) -> Option<(Place, Option<Type>, Option<Type>)> {
        let owner = match projection {
            Place::Field { base, .. } | Place::TypedDictKey { base, .. } => (**base).clone(),
            _ => return None,
        };
        let current = self.alias_value_view(&self.flow_type_of_place(&owner)?);
        let Type::Union(members) = current else {
            return None;
        };
        let mut tags = Vec::new();
        for member in &members {
            let tag = self.discriminant_projection(projection, member)?;
            if !matches!(tag, Type::Lit(_) | Type::EnumMember { .. }) || tags.contains(&tag) {
                return None;
            }
            tags.push(tag);
        }
        let mut matching = Vec::new();
        let mut remaining = Vec::new();
        for (member, tag) in members.into_iter().zip(tags) {
            if selected.contains(&tag) {
                matching.push(member);
            } else {
                remaining.push(member);
            }
        }
        if matching.is_empty() {
            return None;
        }
        let collapse = |types: Vec<Type>| {
            if types.is_empty() {
                Some(Type::Never)
            } else {
                self.collapse_types(types)
            }
        };
        Some((owner, collapse(matching), collapse(remaining)))
    }

    fn singleton_from_expr(&self, expr: &Expr) -> Option<Type> {
        const_of_expr(expr)
            .map(Type::Lit)
            .or_else(|| self.enum_member_from_expr(expr))
    }

    fn singleton_fits(&self, current: &Type, singleton: &Type) -> bool {
        self.ty_accepts(current, singleton)
            || matches!(current, Type::Union(members) if members.iter().any(|member| self.ty_accepts(member, singleton)))
    }

    /// Membership refinement (typing spec "narrowing"): `mode in ("fast",
    /// "slow")` against a constant tuple/list means the true side holds one
    /// of exactly those literals, and the false side drops each precisely
    /// matching union member. Every listed constant must be holdable by the
    /// declared view, or nothing sound can be said. Returns `(key, true-side
    /// view, false-side view)` as in `literal_equality_views`.
    fn membership_views(&self, cond: &Expr) -> Option<ConditionalFacts> {
        let Expr::Compare {
            op, left, right, ..
        } = cond
        else {
            return None;
        };
        if !matches!(op, CmpOp::In | CmpOp::NotIn) {
            return None;
        }
        let positive = matches!(op, CmpOp::In);
        let place = self.place_from_expr(left)?;
        let values: Vec<Type> = match right.as_ref() {
            Expr::Tuple { elements, .. } | Expr::List { elements, .. } => elements
                .iter()
                .map(|element| self.singleton_from_expr(element))
                .collect::<Option<Vec<_>>>()?,
            _ => return None,
        };
        if values.is_empty() {
            return None;
        }
        let current = self.flow_type_of_place(&place)?;
        // The membership test can only hold values the declared view admits.
        if !values
            .iter()
            .all(|value| self.singleton_fits(&current, value))
        {
            return None;
        }
        // True side: exactly one of the listed constants.
        let mut acc: Option<Type> = None;
        for value in &values {
            acc = Some(match acc {
                None => value.clone(),
                Some(previous) => self.union_of(previous, value.clone()),
            });
        }
        let true_view = acc;
        // False side: drop the exact members from a union that contained
        // them; a non-union view learns nothing from `not in`.
        let false_view = match &current {
            Type::Union(ms) => {
                let dropped: Vec<Type> = ms
                    .iter()
                    .filter(|member| !values.contains(member))
                    .cloned()
                    .collect();
                if dropped.len() == ms.len() {
                    None
                } else {
                    match dropped.len() {
                        0 => Some(Type::Never),
                        1 => Some(dropped.into_iter().next().expect("len checked == 1")),
                        _ => Some(Type::Union(dropped)),
                    }
                }
            }
            _ => None,
        };
        let primary = if positive {
            (place.clone(), true_view, false_view)
        } else {
            (place.clone(), false_view, true_view)
        };
        let mut views = vec![primary];
        if let Some((owner, included_owner, excluded_owner)) =
            self.discriminant_owner_views(&place, &values)
        {
            views.push(if positive {
                (owner, included_owner, excluded_owner)
            } else {
                (owner, excluded_owner, included_owner)
            });
        }
        Some(views)
    }

    /// If `cond` is `x == None` / `None == x` (or the `!=` forms), return
    /// the tested name and whether the *then* branch holds `x is None`.
    /// The none-test of a bare comparison (`x == None`, `self.f != None`,
    /// either operand order): the tested key and whether the comparison's
    /// TRUE side holds the None value.
    fn direct_none_target(&self, cond: &Expr) -> Option<(Place, bool)> {
        if let Expr::Compare {
            op, left, right, ..
        } = cond
        {
            if !matches!(op, CmpOp::Eq | CmpOp::NotEq | CmpOp::Is | CmpOp::IsNot) {
                return None;
            }
            let eq = matches!(op, CmpOp::Eq | CmpOp::Is);
            return match (left.as_ref(), right.as_ref()) {
                (target, Expr::None_ { .. }) => {
                    self.place_from_expr(target).map(|place| (place, eq))
                }
                (Expr::None_ { .. }, target) => {
                    self.place_from_expr(target).map(|place| (place, eq))
                }
                _ => None,
            };
        }
        None
    }

    /// Conservative "this statement list cannot fall off its end" test,
    /// mirroring the flow pass's notion: a trailing `return`, an `if` whose
    /// every branch exits, or a literal-`True` `while` without a reachable
    /// break in its own body.
    fn suite_may_break(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|stmt| match stmt {
            Stmt::Break { .. } => true,
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                Self::suite_may_break(then_body)
                    || elifs.iter().any(|(_, body)| Self::suite_may_break(body))
                    || else_body
                        .as_ref()
                        .is_some_and(|body| Self::suite_may_break(body))
            }
            // A break in a nested loop exits that loop only.
            Stmt::While { else_body, .. } | Stmt::For { else_body, .. } => else_body
                .as_ref()
                .is_some_and(|body| Self::suite_may_break(body)),
            Stmt::With { body, .. } => Self::suite_may_break(body),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                Self::suite_may_break(body)
                    || handlers
                        .iter()
                        .any(|handler| Self::suite_may_break(&handler.body))
                    || else_body
                        .as_ref()
                        .is_some_and(|body| Self::suite_may_break(body))
                    || finally_body
                        .as_ref()
                        .is_some_and(|body| Self::suite_may_break(body))
            }
            _ => false,
        })
    }

    fn suite_always_exits(stmts: &[Stmt]) -> bool {
        match stmts.last() {
            Some(
                Stmt::Return { .. }
                | Stmt::Raise { .. }
                | Stmt::Break { .. }
                | Stmt::Continue { .. },
            ) => true,
            Some(Stmt::While {
                cond,
                body,
                else_body,
                ..
            }) => {
                (matches!(cond, Expr::Bool { value: true, .. })
                    || else_body
                        .as_ref()
                        .is_some_and(|body| Self::suite_always_exits(body)))
                    && !Self::suite_may_break(body)
            }
            Some(Stmt::For {
                body, else_body, ..
            }) => {
                !Self::suite_may_break(body)
                    && else_body
                        .as_ref()
                        .is_some_and(|body| Self::suite_always_exits(body))
            }
            // A context manager can suppress a raise in its body.
            Some(Stmt::With { .. }) => false,
            Some(Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            }) => {
                finally_body
                    .as_ref()
                    .is_some_and(|body| Self::suite_always_exits(body))
                    || ((Self::suite_always_exits(body)
                        || else_body
                            .as_ref()
                            .is_some_and(|body| Self::suite_always_exits(body)))
                        && handlers
                            .iter()
                            .all(|handler| Self::suite_always_exits(&handler.body)))
            }
            Some(Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            }) => {
                Self::suite_always_exits(then_body)
                    && elifs.iter().all(|(_, b)| Self::suite_always_exits(b))
                    && else_body
                        .as_ref()
                        .map(|b| Self::suite_always_exits(b))
                        .unwrap_or(false)
            }
            _ => false,
        }
    }

    fn check_pattern_assign(&mut self, target: &TargetPattern, value: &Expr, span: Span) {
        let actual = self.check_expr(value);
        self.bind_pattern(target, actual, span);
    }

    fn bind_pattern(&mut self, target: &TargetPattern, actual: Type, span: Span) {
        let TargetPattern::Sequence(items, _) = target else {
            match target {
                TargetPattern::Name(name, name_span) => {
                    self.bind_pattern_name(name, *name_span, actual);
                }
                TargetPattern::Starred(name, name_span) => {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!("starred target '{name}' requires a sequence"),
                        *name_span,
                    );
                }
                TargetPattern::Sequence(..) => unreachable!(),
            }
            return;
        };
        let elements = match self.alias_value_view(&actual) {
            Type::List(element) | Type::VarTuple(element) => {
                for item in items {
                    match item {
                        TargetPattern::Starred(name, name_span) => {
                            self.bind_pattern_name(name, *name_span, Type::List(element.clone()))
                        }
                        item => self.bind_pattern(item, (*element).clone(), span),
                    }
                }
                return;
            }
            Type::Tuple(elements) => Some(elements),
            Type::Class { name, args } if self.is_named_tuple(&name) => {
                self.named_tuple_elements(&name, &args)
            }
            Type::Error => None,
            other => {
                self.err(
                    DiagnosticCode::Ap2060,
                    format!(
                        "cannot unpack a value of type {} with a statically known length",
                        other.display_controlled(self.work.as_ref())
                    ),
                    span,
                );
                None
            }
        };
        let Some(elements) = elements else {
            return;
        };
        let star = items
            .iter()
            .position(|item| matches!(item, TargetPattern::Starred(..)));
        let required = items.len() - usize::from(star.is_some());
        // Length is a runtime condition even for a statically sized tuple.
        // Bind reachable element types without suppressing the ValueError or
        // the target updates that precede a nested unpack failure.
        let middle_len = elements.len().saturating_sub(required);
        for (index, item) in items.iter().enumerate() {
            match item {
                TargetPattern::Starred(name, name_span) => {
                    let middle = elements.get(index..index + middle_len).unwrap_or(&[]);
                    let Some(first) = middle.first() else {
                        self.bind_pattern_name(name, *name_span, Type::List(Box::new(Type::Never)));
                        continue;
                    };
                    if middle.iter().any(|ty| ty != first) {
                        self.err(
                            DiagnosticCode::Ap2060,
                            "starred remainder needs one concrete element type".into(),
                            *name_span,
                        );
                        continue;
                    }
                    self.bind_pattern_name(name, *name_span, Type::List(Box::new(first.clone())));
                }
                _ => {
                    let position = if star.is_some_and(|at| index > at) {
                        index + middle_len - 1
                    } else {
                        index
                    };
                    self.bind_pattern(
                        item,
                        elements.get(position).cloned().unwrap_or(Type::Never),
                        span,
                    );
                }
            }
        }
    }

    fn bind_pattern_name(&mut self, target: &str, target_span: Span, actual: Type) {
        self.invalidate_place(&Place::Local(target.to_owned()));
        let bound = match self.lookup(target) {
            Some(declared) => {
                let pending = if let Some(position) =
                    self.final_pending.iter().position(|name| name == target)
                {
                    self.final_pending.remove(position);
                    true
                } else {
                    false
                };
                let expected = if pending {
                    match &declared {
                        Type::Final(inner) => (**inner).clone(),
                        _ => declared.clone(),
                    }
                } else {
                    declared.clone()
                };
                if matches!(declared, Type::Final(_)) && !pending {
                    self.err(
                        DiagnosticCode::Ap2041,
                        format!("cannot assign to '{target}' declared Final"),
                        target_span,
                    );
                } else if !self.ty_accepts(&expected, &actual) {
                    self.err(
                        DiagnosticCode::Ap2011,
                        format!(
                            "cannot assign {} to '{}' of type {}",
                            actual.display_controlled(self.work.as_ref()),
                            target,
                            expected.display_controlled(self.work.as_ref())
                        ),
                        target_span,
                    );
                }
                expected
            }
            None => {
                if self.is_ambiguous(&actual) {
                    self.err(
                        DiagnosticCode::Ap2012,
                        format!(
                            "cannot infer a unique type for '{target}' from {}",
                            actual.display_controlled(self.work.as_ref())
                        ),
                        target_span,
                    );
                }
                actual
            }
        };
        self.rebind_place(Place::Local(target.to_owned()), bound.clone());
        self.bind(target, bound.clone());
        self.record_binding(target, target_span, bound.clone());
        self.expr_types.insert(target_span, bound);
    }

    fn check_unpack_assign(&mut self, targets: &[(String, Span)], value: &Expr, span: Span) {
        let actual = self.check_expr(value);
        let pattern = TargetPattern::Sequence(
            targets
                .iter()
                .map(|(name, span)| TargetPattern::Name(name.clone(), *span))
                .collect(),
            span,
        );
        self.bind_pattern(&pattern, actual, span);
    }

    fn bind_loop_target(&mut self, target: &LoopTarget, item: Type, span: Span) {
        match target {
            LoopTarget::Name(name, name_span) => {
                self.invalidate_place(&Place::Local(name.clone()));
                self.bind(name, item.clone());
                self.record_binding(name, *name_span, item);
            }
            LoopTarget::Unpack(names) => {
                let elements = match self.alias_value_view(&item) {
                    Type::Tuple(elements) => Some(elements),
                    Type::Class { name, args } if self.is_named_tuple(&name) => {
                        self.named_tuple_elements(&name, &args)
                    }
                    Type::Error => None,
                    other => {
                        self.err(
                            DiagnosticCode::Ap2060,
                            format!(
                                "cannot unpack a value of type {} with a statically known length",
                                other.display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                        None
                    }
                };
                let Some(elements) = elements else {
                    return;
                };
                if elements.len() != names.len() {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!(
                            "unpacking requires {} values, found {}",
                            names.len(),
                            elements.len()
                        ),
                        span,
                    );
                    return;
                }
                for ((name, name_span), ty) in names.iter().zip(elements) {
                    self.invalidate_place(&Place::Local(name.clone()));
                    self.bind(name, ty.clone());
                    self.record_binding(name, *name_span, ty);
                }
            }
            LoopTarget::Pattern(pattern) => self.bind_pattern(pattern, item, span),
        }
    }

    fn check_if_stmt(
        &mut self,
        cond: &Expr,
        then_body: &Vec<Stmt>,
        elifs: &Vec<(Expr, Vec<Stmt>)>,
        else_body: &Option<Vec<Stmt>>,
    ) {
        self.check_expr(cond);
        // None-narrowing over the whole if/elif chain: each branch is
        // checked under the view implied by its own condition plus
        // every prior condition evaluating to false (`x == None` in
        // an earlier arm means later arms see the non-None side).
        // Views merge at statement exit; always-exiting branches
        // contribute nothing, and reads after the statement stay
        // conservative when nothing was learned.
        let mut branches: Vec<(&Expr, &[Stmt])> = vec![(cond, then_body.as_slice())];
        for (c, b) in elifs {
            branches.push((c, b.as_slice()));
        }
        let conds: Vec<&Expr> = branches.iter().map(|(c, _)| *c).collect();
        let mut plan: Vec<BranchPlan> = Vec::new();
        for (i, (c, body)) in branches.iter().enumerate() {
            // Reaching this branch proves every earlier condition was
            // false; their false-side views all apply here.
            let mut views = FlowFacts::new();
            for earlier in &conds[..i] {
                views.extend(self.false_side_views(earlier));
            }
            views.extend(self.true_side_views(c));
            let views = self.compose_views(views);
            let exits = Self::suite_always_exits(body);
            plan.push(BranchPlan { views, body, exits });
        }

        let entry_facts = self.narrows.clone();
        let fall_views = self.compose_views(
            conds
                .iter()
                .flat_map(|condition| self.false_side_views(condition))
                .collect::<Vec<_>>(),
        );
        let mut candidates: Vec<Place> =
            entry_facts.iter().map(|(place, _)| place.clone()).collect();
        let mut live_states: Vec<FlowFacts> = Vec::new();

        for (index, plan_item) in plan.iter().enumerate() {
            self.narrows = entry_facts.clone();
            // Check an `elif` condition with only the false-side
            // facts established by preceding conditions. Its own
            // true-side fact belongs to the body, not the condition.
            if index > 0 {
                let prior_views = self.compose_views(
                    conds[..index]
                        .iter()
                        .flat_map(|condition| self.false_side_views(condition))
                        .collect::<Vec<_>>(),
                );
                for (place, ty) in prior_views {
                    self.rebind_place(place, ty);
                }
                self.check_expr(conds[index]);
                self.narrows = entry_facts.clone();
            }
            for (place, ty) in &plan_item.views {
                self.rebind_place(place.clone(), ty.clone());
                if !candidates.contains(place) {
                    candidates.push(place.clone());
                }
            }
            for statement in plan_item.body {
                self.check_stmt(statement);
            }
            for (place, _) in &self.narrows {
                if !candidates.contains(place) {
                    candidates.push(place.clone());
                }
            }
            if !plan_item.exits {
                live_states.push(self.narrows.clone());
            }
        }

        self.narrows = entry_facts.clone();
        for (place, ty) in &fall_views {
            self.rebind_place(place.clone(), ty.clone());
            if !candidates.contains(place) {
                candidates.push(place.clone());
            }
        }
        if let Some(body) = else_body {
            for statement in body {
                self.check_stmt(statement);
            }
            if !Self::suite_always_exits(body) {
                live_states.push(self.narrows.clone());
            }
        } else if !fall_views.iter().any(|(_, ty)| *ty == Type::Never) {
            live_states.push(self.narrows.clone());
        }

        if live_states.is_empty() {
            // Code after an exhaustive, exiting chain is unreachable;
            // retain the entry environment for stable hover data.
            self.narrows = entry_facts;
        } else {
            let mut merged_facts = Vec::new();
            for place in candidates {
                let mut merged: Option<Type> = None;
                for state in &live_states {
                    self.narrows = state.clone();
                    let Some(ty) = self.flow_type_of_place(&place) else {
                        merged = None;
                        break;
                    };
                    merged = Some(match merged {
                        None => ty,
                        Some(previous) => self.join_flow_types(previous, ty),
                    });
                }
                if let (Some(merged), Some(declared)) =
                    (merged, self.declared_type_of_place(&place))
                {
                    if merged != declared {
                        merged_facts.push((place, merged));
                    }
                }
            }
            self.narrows = merged_facts;
        }
    }

    fn check_stmt(&mut self, stmt: &Stmt) {
        if let Stmt::If {
            cond,
            then_body,
            elifs,
            else_body,
            ..
        } = stmt
        {
            if self.checkpoint() {
                self.check_if_stmt(cond, then_body, elifs, else_body);
            }
            return;
        }
        self.check_stmt_non_if(stmt);
    }

    fn check_stmt_non_if(&mut self, stmt: &Stmt) {
        if !self.checkpoint() {
            return;
        }
        match stmt {
            Stmt::ScopeDecl {
                names, nonlocal, ..
            } => {
                for (name, span) in names {
                    let Some(scope) = self.scopes.last() else {
                        continue;
                    };
                    if scope.names.contains_key(name)
                        || scope.reads.contains(name)
                        || if *nonlocal {
                            scope.globals.contains(name)
                        } else {
                            scope.nonlocals.contains(name)
                        }
                    {
                        self.err(
                            DiagnosticCode::Ap0001,
                            format!("conflicting or late scope declaration for '{name}'"),
                            *span,
                        );
                    }
                    if *nonlocal {
                        let last = self.scopes.len() - 1;
                        let found = self.scopes[..last]
                            .iter()
                            .rev()
                            .take_while(|scope| !scope.globals.contains(name))
                            .any(|scope| scope.names.contains_key(name));
                        if !found {
                            self.err(
                                DiagnosticCode::Ap0001,
                                format!("no enclosing binding for nonlocal '{name}'"),
                                *span,
                            );
                        }
                        self.scopes
                            .last_mut()
                            .unwrap()
                            .nonlocals
                            .insert(name.clone());
                    } else {
                        self.scopes.last_mut().unwrap().globals.insert(name.clone());
                    }
                    self.locals_in_scope.remove(name);
                }
            }
            Stmt::TypeAlias { name, span, .. } => {
                if let Some(error) = self.invalid_aliases.get(name) {
                    let message = match error {
                        AliasProductivityError::NakedCycle(cycle) => format!(
                            "type alias '{name}' has a naked recursive cycle: {}",
                            cycle
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(" -> ")
                        ),
                        AliasProductivityError::NonProductiveCycle(cycle) => format!(
                            "type alias '{name}' has a nonproductive recursive cycle: {}",
                            cycle
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(" -> ")
                        ),
                        AliasProductivityError::ArityChangingCycle(alias) => format!(
                            "recursive application of alias '{alias}' changes its type arguments"
                        ),
                        AliasProductivityError::UnresolvedApplication(alias) => {
                            format!("recursive alias application '{alias}' cannot be resolved")
                        }
                    };
                    self.err(DiagnosticCode::Ap2001, message, *span);
                } else if let Some(alias) = self.user_alias_ids.get(name) {
                    let ty = Type::AliasRef {
                        alias: alias.clone(),
                        arguments: self
                            .user_alias_params
                            .get(name)
                            .into_iter()
                            .flatten()
                            .cloned()
                            .map(Type::Var)
                            .collect(),
                    };
                    self.expr_types.insert(*span, ty.clone());
                } else {
                    self.err(
                        DiagnosticCode::Ap2001,
                        format!("type alias '{name}' does not resolve to a finite checked type"),
                        *span,
                    );
                }
            }
            Stmt::AnnotatedAssign {
                target,
                annotation,
                value,
                span,
            } => {
                // A new annotation rebinds the name outright: drop any active
                // narrowing so reads follow the real binding again.
                self.invalidate_place(&Place::Local(target.clone()));
                let declared = self.resolve_type(annotation);
                self.validate_type_arguments(&declared, *span);
                // An annotation that resolves to nothing (unknown name or
                // unknown generic base) would bind an implicit-`Any` value;
                // the subset rejects it outright.
                if declared.contains_error_controlled(self.work.as_ref()) {
                    self.err(
                        DiagnosticCode::Ap2001,
                        "annotation does not resolve to a checked type".to_string(),
                        *span,
                    );
                }
                // Redeclaring a name in the same scope with a different type
                // silently rewrites every later read; require the new
                // declaration to match the existing one. Shadowing a name
                // from an *enclosing* scope stays allowed. Class fields are
                // record members, not scope bindings, and are skipped here.
                if !self.in_class_body() {
                    let conflict = {
                        let frame = self
                            .decl_history
                            .last_mut()
                            .expect("decl_history frame exists for every scope");
                        match frame.get(target) {
                            Some(prev) if prev != &declared && !matches!(prev, Type::Error) => {
                                Some(prev.clone())
                            }
                            _ => {
                                frame.insert(target.clone(), declared.clone());
                                None
                            }
                        }
                    };
                    if let Some(prev) = conflict {
                        self.err(
                            DiagnosticCode::Ap2011,
                            format!(
                                "cannot redeclare '{target}' as {}: already declared as {}",
                                declared.display_controlled(self.work.as_ref()),
                                prev.display_controlled(self.work.as_ref())
                            ),
                            *span,
                        );
                    }
                }
                if let Some(v) = value {
                    let mut actual = self.check_expr_expected(v, &declared);
                    actual = refined_actual(&declared, v, &actual, self.work.as_ref());
                    let accepted = self.ty_accepts(&declared, &actual);
                    if accepted {
                        if let (Type::Class { name: protocol, .. }, Type::Module(module)) =
                            (&declared, &actual)
                        {
                            if self.is_protocol(protocol) {
                                let mut members = self
                                    .classes
                                    .get(protocol)
                                    .map(|info| {
                                        info.fields
                                            .keys()
                                            .chain(
                                                info.methods
                                                    .keys()
                                                    .filter(|name| *name != "__init__"),
                                            )
                                            .cloned()
                                            .collect::<Vec<_>>()
                                    })
                                    .unwrap_or_default();
                                members.sort();
                                members.dedup();
                                self.module_protocol_conformances
                                    .push(ModuleProtocolEvidence {
                                        module: module.clone(),
                                        protocol: protocol.clone(),
                                        members,
                                    });
                            }
                        }
                    } else {
                        let (actual_display, declared_display) =
                            actual.comparison_displays(&declared, self.work.as_ref());
                        self.err(
                            DiagnosticCode::Ap2010,
                            format!(
                                "cannot assign {} to '{}' declared as {}",
                                actual_display, target, declared_display
                            ),
                            *span,
                        );
                    }
                }
                // Class fields are record members, not scope bindings: they
                // must not leak into the enclosing (module) frame, or a bare
                // read of the field name would resolve outside the class.
                // Method bodies still bind normally (a pushed scope frame
                // distinguishes them from the class body itself).
                if !self.in_class_body() {
                    self.bind(target, declared.clone());
                    // A `Final` declaration without a value owes exactly one
                    // deferred initialization (typing spec, "Final").
                    let is_unvalued_final = matches!(declared, Type::Final(_)) && value.is_none();
                    if is_unvalued_final {
                        if !self.final_pending.contains(target) {
                            self.final_pending.push(target.clone());
                        }
                    } else {
                        self.final_pending.retain(|n| n != target);
                    }
                }
                // Record the declared type at the statement start so hover
                // over the declared name resolves (the target is not an Expr).
                self.record_binding(target, *span, declared.clone());
                self.expr_types.insert(*span, declared);
            }
            Stmt::Assign {
                target,
                value,
                span,
            } => {
                // Module-level type-alias declarations carry no runtime
                // meaning: their name is bound in the alias table during
                // collection, so there is nothing to check here. Hover still
                // resolves through the aliased type.
                if self.scopes.is_empty() && self.user_type_aliases.contains_key(target) {
                    if let Some(ty) = self.user_type_aliases.get(target) {
                        self.expr_types.insert(*span, ty.clone());
                        self.expr_types.implicit_aliases.push(*span);
                    }
                    return;
                }
                // A re-assignment to a generic-instance name pins a
                // construction just like an annotated declaration does.
                let actual = match self.lookup(target) {
                    Some(expected) => self.check_expr_expected(value, &expected),
                    None => self.check_expr(value),
                };
                // An assignment inside a narrowed branch rebinds the name:
                // later reads in the branch see the assigned type.
                self.rebind_place(Place::Local(target.clone()), actual.clone());
                let bound = match self.lookup(target) {
                    Some(declared) => {
                        // `Final[T]` variables are single-assignment — except
                        // for the one deferred initialization a valueless
                        // `Final` declaration owes (typing spec, "Final").
                        let pending = match self.final_pending.iter().position(|n| n == target) {
                            Some(pos) => {
                                self.final_pending.remove(pos);
                                true
                            }
                            None => false,
                        };
                        if matches!(&declared, Type::Final(_)) && !pending {
                            self.err(
                                DiagnosticCode::Ap2041,
                                format!("cannot assign to '{target}' declared Final"),
                                *span,
                            );
                        } else if !pending
                            && !self.ty_accepts(
                                &declared,
                                &refined_actual(&declared, value, &actual, self.work.as_ref()),
                            )
                        {
                            self.err(
                                DiagnosticCode::Ap2011,
                                format!(
                                    "cannot assign {} to '{}' of type {}",
                                    actual.display_controlled(self.work.as_ref()),
                                    target,
                                    declared.display_controlled(self.work.as_ref())
                                ),
                                *span,
                            );
                        }
                        // The deferred initialization settles the binding at
                        // its inner type: reads see `int`, not `Final[int]`.
                        if pending {
                            let settled = match &declared {
                                Type::Final(inner) => (**inner).clone(),
                                other => other.clone(),
                            };
                            self.bind(target, settled.clone());
                            settled
                        } else {
                            self.bind(target, declared.clone());
                            declared
                        }
                    }
                    None => {
                        // Fresh local: infer only when unambiguous.
                        if self.is_ambiguous(&actual) {
                            self.err(
                                DiagnosticCode::Ap2012,
                                format!(
                                    "cannot infer a unique type for '{target}' from {}",
                                    actual.display_controlled(self.work.as_ref())
                                ),
                                *span,
                            );
                        }
                        self.bind(target, actual.clone());
                        actual
                    }
                };
                if let Expr::Name { name: source, .. } = value {
                    if let Some(id) = self.function_ids.get(source).cloned() {
                        self.function_ids.insert(target.clone(), id);
                    }
                }
                self.record_binding(target, *span, bound.clone());
                self.expr_types.insert(*span, bound);
            }
            Stmt::ChainAssign {
                targets,
                value,
                span,
            } => {
                let actual = self.check_expr(value);
                for (target, target_span) in targets.iter().rev() {
                    let bound = match self.lookup(target) {
                        Some(declared) => {
                            if matches!(declared, Type::Final(_)) {
                                if let Some(pos) =
                                    self.final_pending.iter().position(|n| n == target)
                                {
                                    self.final_pending.remove(pos);
                                    let settled = match declared {
                                        Type::Final(inner) => *inner,
                                        other => other,
                                    };
                                    if !self.ty_accepts(&settled, &actual) {
                                        self.err(
                                            DiagnosticCode::Ap2011,
                                            format!(
                                                "cannot assign {} to '{}' of type {}",
                                                actual.display(),
                                                target,
                                                settled.display()
                                            ),
                                            *target_span,
                                        );
                                    }
                                    self.bind(target, settled.clone());
                                    settled
                                } else {
                                    self.err(
                                        DiagnosticCode::Ap2041,
                                        format!("cannot assign to '{target}' declared Final"),
                                        *target_span,
                                    );
                                    declared
                                }
                            } else {
                                if !self.ty_accepts(&declared, &actual) {
                                    self.err(
                                        DiagnosticCode::Ap2011,
                                        format!(
                                            "cannot assign {} to '{}' of type {}",
                                            actual.display(),
                                            target,
                                            declared.display()
                                        ),
                                        *target_span,
                                    );
                                }
                                declared
                            }
                        }
                        None => {
                            if self.is_ambiguous(&actual) {
                                self.err(
                                    DiagnosticCode::Ap2012,
                                    format!(
                                        "cannot infer a unique type for '{target}' from {}",
                                        actual.display()
                                    ),
                                    *target_span,
                                );
                            }
                            self.bind(target, actual.clone());
                            actual.clone()
                        }
                    };
                    self.rebind_place(Place::Local(target.clone()), actual.clone());
                    if let Expr::Name { name: source, .. } = value {
                        if let Some(id) = self.function_ids.get(source).cloned() {
                            self.function_ids.insert(target.clone(), id);
                        }
                    }
                    self.record_binding(target, *target_span, bound);
                }
                self.expr_types.insert(*span, actual);
            }
            Stmt::AugAssign {
                target,
                op,
                value,
                span,
            } => {
                let left = self.check_expr(&Expr::Name {
                    name: target.clone(),
                    span: *span,
                });
                let right = self.check_expr(value);
                let left_view = match self.alias_value_view(&left) {
                    Type::Final(inner) => *inner,
                    other => other,
                };
                let result = if *op == BinOp::Add {
                    if let Type::List(item) = &left_view {
                        let element = self.iterable_element_type(right.clone(), *span);
                        if element != Type::Error && !self.ty_accepts(item, &element) {
                            self.err(
                                DiagnosticCode::Ap2011,
                                format!(
                                    "cannot extend list[{}] with {}",
                                    item.display(),
                                    element.display()
                                ),
                                *span,
                            );
                        }
                        self.invalidate_heap_observations();
                        left_view.clone()
                    } else {
                        self.check_binary(*op, left_view.clone(), right, *span)
                    }
                } else {
                    let result = self.check_binary(*op, left_view.clone(), right, *span);
                    if matches!(left_view, Type::Set(_))
                        && matches!(
                            op,
                            BinOp::Sub | BinOp::BitOr | BinOp::BitAnd | BinOp::BitXor
                        )
                    {
                        self.invalidate_heap_observations();
                    }
                    result
                };
                if let Some(declared) = self.lookup(target) {
                    if matches!(declared, Type::Final(_)) {
                        self.err(
                            DiagnosticCode::Ap2041,
                            format!("cannot assign to '{target}' declared Final"),
                            *span,
                        );
                    } else if result != Type::Error && !self.ty_accepts(&declared, &result) {
                        self.err(
                            DiagnosticCode::Ap2011,
                            format!(
                                "cannot assign {} to '{}' of type {}",
                                result.display(),
                                target,
                                declared.display()
                            ),
                            *span,
                        );
                    }
                    self.rebind_place(Place::Local(target.clone()), result.clone());
                    self.record_binding(target, *span, declared);
                }
                self.expr_types.insert(*span, result);
            }
            Stmt::AugTargetAssign {
                target,
                op,
                value,
                span,
            } => {
                let left = self.check_expr(target);
                let right = self.check_expr(value);
                let left_view = match self.alias_value_view(&left) {
                    Type::Final(inner) | Type::ClassVar(inner) => *inner,
                    other => other,
                };
                let result = if *op == BinOp::Add {
                    if let Type::List(item) = &left_view {
                        let element = self.iterable_element_type(right.clone(), *span);
                        if element != Type::Error && !self.ty_accepts(item, &element) {
                            self.err(
                                DiagnosticCode::Ap2011,
                                format!(
                                    "cannot extend list[{}] with {}",
                                    item.display(),
                                    element.display()
                                ),
                                *span,
                            );
                        }
                        left_view.clone()
                    } else {
                        self.check_binary(*op, left_view.clone(), right, *span)
                    }
                } else {
                    self.check_binary(*op, left_view.clone(), right, *span)
                };
                match target {
                    Expr::Attribute { obj, name, .. } => {
                        let Expr::Name { name: owner, .. } = obj.as_ref() else {
                            unreachable!("parser bounds augmented field targets")
                        };
                        let field = if owner == "self" {
                            self.class_stack
                                .last()
                                .and_then(|info| info.fields.get(name).cloned())
                        } else if let Some((class, args)) = self.class_target(owner) {
                            self.classes.get(&class).and_then(|info| {
                                info.fields.get(name).map(|(ty, final_)| {
                                    (self.subst_field(ty, info, &args), *final_)
                                })
                            })
                        } else {
                            None
                        };
                        if let Some((field_ty, final_)) = field {
                            let immutable = if owner == "self" {
                                self.class_stack.last().is_some_and(|info| {
                                    info.is_named_tuple
                                        || (info.is_dataclass && info.dataclass_frozen)
                                })
                            } else {
                                self.class_target(owner).is_some_and(|(class, _)| {
                                    self.classes.get(&class).is_some_and(|info| {
                                        info.is_named_tuple
                                            || (info.is_dataclass && info.dataclass_frozen)
                                    })
                                })
                            };
                            if final_
                                || immutable
                                || matches!(field_ty, Type::Final(_) | Type::ClassVar(_))
                                || self.class_names.contains(owner)
                            {
                                self.err(
                                    DiagnosticCode::Ap2041,
                                    format!("cannot update immutable field '{name}'"),
                                    *span,
                                );
                            } else if result != Type::Error && !self.ty_accepts(&field_ty, &result)
                            {
                                self.err(
                                    DiagnosticCode::Ap2203,
                                    format!(
                                        "cannot assign {} to field '{name}' declared as {}",
                                        result.display(),
                                        field_ty.display()
                                    ),
                                    *span,
                                );
                            }
                            if let Some(place) = self.place_from_expr(target) {
                                self.invalidate_projection_write(&place);
                            }
                        } else if left != Type::Error {
                            self.err(
                                DiagnosticCode::Ap2040,
                                format!("unknown writable field '{name}'"),
                                *span,
                            );
                        }
                    }
                    Expr::Subscript { obj, .. } => {
                        let container = self
                            .expr_types
                            .entries
                            .iter()
                            .rev()
                            .find(|(at, _, _)| *at == expr_span(obj))
                            .map(|(_, _, ty)| ty.clone())
                            .unwrap_or(Type::Error);
                        let container = self.alias_value_view(&container);
                        let writable = matches!(container, Type::List(_) | Type::Dict(_, _))
                            || matches!(&container, Type::Class { name, .. } if self.is_typed_dict(name));
                        if left != Type::Error && !writable && container != Type::Error {
                            self.err(DiagnosticCode::Ap2060, "augmented item assignment requires a mutable list, dict, or TypedDict".into(), *span);
                        } else if result != Type::Error
                            && left != Type::Error
                            && !self.ty_accepts(&left_view, &result)
                        {
                            self.err(
                                DiagnosticCode::Ap2060,
                                format!(
                                    "augmented item result has type {}, expected {}",
                                    result.display(),
                                    left_view.display()
                                ),
                                *span,
                            );
                        }
                        if let Some(place) = self.place_from_expr(target) {
                            self.invalidate_projection_write(&place);
                        } else {
                            self.invalidate_heap_observations();
                        }
                    }
                    _ => unreachable!("parser bounds augmented targets"),
                }
                self.expr_types.insert(*span, result);
            }
            Stmt::UnpackAssign {
                targets,
                value,
                span,
            } => self.check_unpack_assign(targets, value, *span),
            Stmt::PatternAssign {
                target,
                value,
                span,
            } => self.check_pattern_assign(target, value, *span),
            Stmt::Pass { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Assert {
                cond,
                message,
                span,
            } => {
                let actual = self.check_expr(cond);
                if actual != Type::Error && !self.ty_accepts(&Type::Bool, &actual) {
                    self.err(
                        DiagnosticCode::Ap2050,
                        format!("assert condition must be bool, got {}", actual.display()),
                        *span,
                    );
                }
                if let Some(message) = message {
                    let actual = self.check_expr(message);
                    if actual != Type::Error && !self.ty_accepts(&Type::Str, &actual) {
                        self.err(
                            DiagnosticCode::Ap2050,
                            format!("assert message must be str, got {}", actual.display()),
                            *span,
                        );
                    }
                }
            }
            Stmt::Raise { value, cause, span } => {
                for (expression, is_cause) in value
                    .iter()
                    .map(|expr| (expr, false))
                    .chain(cause.iter().map(|expr| (expr, true)))
                {
                    let ty = self.check_expr(expression);
                    let valid = (is_cause && ty == Type::None)
                        || match &ty {
                            Type::Class { name, .. } => is_exception_name(name),
                            Type::ClassObject(inner) => {
                                matches!(inner.as_ref(), Type::Class { name, .. } if is_exception_name(name))
                            }
                            _ => false,
                        };
                    if !valid && ty != Type::Error {
                        self.err(
                            DiagnosticCode::Ap2060,
                            "raise requires a checked exception value or class".into(),
                            *span,
                        );
                    }
                }
            }
            Stmt::With { items, body, span } => {
                for item in items {
                    let context = self.check_expr(&item.context);
                    let Type::Class { name, args } = self.alias_value_view(&context) else {
                        if context != Type::Error {
                            self.err(
                                DiagnosticCode::Ap2060,
                                "with requires a checked context-manager instance".into(),
                                *span,
                            );
                        }
                        continue;
                    };
                    let Some(info) = self.classes.get(&name).cloned() else {
                        self.err(
                            DiagnosticCode::Ap2060,
                            "with requires declared __enter__ and __exit__ methods".into(),
                            *span,
                        );
                        continue;
                    };
                    let entered = self.check_method_call(&info, &args, "__enter__", &[], *span);
                    let Some(exit) = info.methods.get("__exit__") else {
                        self.err(
                            DiagnosticCode::Ap2060,
                            "context manager is missing __exit__".into(),
                            *span,
                        );
                        continue;
                    };
                    let exit = self.subst_sig(exit, &info, &args);
                    let params = exit.params.get(1..).unwrap_or(&[]);
                    let accepts_exit = params.len() == 3
                        && params.iter().all(|p| {
                            matches!(
                                p.kind,
                                ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
                            ) && self.ty_accepts(
                                &p.ty,
                                &Type::Class {
                                    name: "object".into(),
                                    args: vec![],
                                },
                            )
                        });
                    if !accepts_exit || !matches!(exit.return_type, Type::Bool | Type::None) {
                        self.err(
                            DiagnosticCode::Ap2060,
                            "__exit__ must accept three object arguments and return bool or None"
                                .into(),
                            *span,
                        );
                    }
                    if let Some(target) = &item.target {
                        self.bind_pattern(target, entered, *span);
                    }
                }
                for s in body {
                    self.check_stmt(s);
                }
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                let entry = self.narrows.clone();
                for s in body {
                    self.check_stmt(s);
                }
                if let Some(else_body) = else_body {
                    for s in else_body {
                        self.check_stmt(s);
                    }
                }
                let normal = self.narrows.clone();
                let mut live = vec![normal];
                for handler in handlers {
                    self.narrows = entry.clone();
                    let mut types = Vec::new();
                    for (name, type_span) in &handler.types {
                        if !is_exception_name(name) || !self.is_exact_builtin_name(name) {
                            self.err(
                                DiagnosticCode::Ap2060,
                                format!("'{name}' is not an admitted exception class"),
                                *type_span,
                            );
                        } else {
                            types.push(Type::Class {
                                name: name.clone(),
                                args: vec![],
                            });
                        }
                    }
                    if let Some((target, target_span)) = &handler.target {
                        let handler_type = types
                            .into_iter()
                            .reduce(|a, b| self.union_of(a, b))
                            .unwrap_or(Type::Class {
                                name: "Exception".into(),
                                args: vec![],
                            });
                        // The handler explicitly declares this finite union;
                        // it is not an ambiguous inferred assignment.
                        self.invalidate_place(&Place::Local(target.clone()));
                        self.bind(target, handler_type.clone());
                        self.record_binding(target, *target_span, handler_type.clone());
                        self.expr_types.insert(*target_span, handler_type);
                    }
                    for s in &handler.body {
                        self.check_stmt(s);
                    }
                    live.push(self.narrows.clone());
                }
                self.narrows = live
                    .into_iter()
                    .reduce(|a, b| Self::facts_common_to(&a, &b))
                    .unwrap_or(entry);
                if let Some(finally_body) = finally_body {
                    for s in finally_body {
                        self.check_stmt(s);
                    }
                }
            }
            Stmt::ExprStmt { expr, .. } => {
                self.check_expr(expr);
            }
            Stmt::Return { value, span } => {
                // With a declared return type, check the value against it.
                // Without one (inference), collect the value types instead;
                // the inferred type is computed after the body is checked.
                match value {
                    Some(v) => {
                        let expected = self.current_ret.clone().unwrap_or(Type::None);
                        let actual = if self.infer_ret {
                            self.check_expr(v)
                        } else {
                            self.check_expr_expected(v, &expected)
                        };
                        if self.infer_ret {
                            if let Some(collected) = self.infer_returns.last_mut() {
                                collected.push(actual.clone());
                            }
                        } else {
                            let ret = expected;
                            let actual = refined_actual(&ret, v, &actual, self.work.as_ref());
                            if !self.ty_accepts(&ret, &actual) {
                                self.err(
                                    DiagnosticCode::Ap2020,
                                    format!(
                                        "return type {} does not match declared {}",
                                        actual.display_controlled(self.work.as_ref()),
                                        ret.display_controlled(self.work.as_ref())
                                    ),
                                    *span,
                                );
                            }
                        }
                    }
                    None => {
                        if self.infer_ret {
                            if let Some(collected) = self.infer_returns.last_mut() {
                                collected.push(Type::None);
                            }
                        } else {
                            let ret = self.current_ret.clone().unwrap_or(Type::None);
                            if !self.ty_accepts(&ret, &Type::None) {
                                self.err(
                                    DiagnosticCode::Ap2021,
                                    format!(
                                        "return with no value requires declared type None, found {}",
                                        ret.display_controlled(self.work.as_ref())
                                    ),
                                    *span,
                                );
                            }
                        }
                    }
                }
            }
            Stmt::If { .. } => unreachable!("if statements are dispatched by check_stmt"),
            Stmt::While {
                cond,
                body,
                else_body,
                ..
            } => {
                let entry_facts = self.narrows.clone();
                self.check_expr(cond);
                // A none-test condition refines the variable inside the
                // loop body (`while v != None:` sees the non-None side).
                // The view is popped afterwards: zero iterations leave the
                // original binding untouched.
                // The loop body runs when the condition holds — the same
                // true sides an `if`'s then-branch would take (an `and`
                // chain refines every conjunct).
                let body_views = self.true_side_views(cond);
                if body_views.is_empty() {
                    for s in body {
                        self.check_stmt(s);
                    }
                } else {
                    for (n, v) in &body_views {
                        self.narrows.push((n.clone(), v.clone()));
                    }
                    for s in body {
                        self.check_stmt(s);
                    }
                }
                self.narrows = Self::facts_common_to(&entry_facts, &self.narrows);
                if let Some(else_body) = else_body {
                    for s in else_body {
                        self.check_stmt(s);
                    }
                }
            }

            Stmt::For {
                target,
                iterable,
                body,
                else_body,
                span,
                ..
            } => {
                let entry_facts = self.narrows.clone();
                let checked_iterable = self.check_expr(iterable);
                let iter_ty = self.alias_value_view(&checked_iterable);
                let item = self.iterable_element_type(iter_ty, *span);
                self.bind_loop_target(target, item, *span);
                for s in body {
                    self.check_stmt(s);
                }
                self.narrows = Self::facts_common_to(&entry_facts, &self.narrows);
                if let Some(else_body) = else_body {
                    for s in else_body {
                        self.check_stmt(s);
                    }
                }
            }
            Stmt::FunctionDef {
                name,
                type_params,
                params,
                return_type,
                body,
                span,
                ..
            } => {
                if self.class_stack.is_empty() && self.func_depth == 0 {
                    self.function_ids.insert(
                        name.clone(),
                        DeclId::new(self.module_id.clone(), name.clone()),
                    );
                }
                self.check_function(name, type_params, params, return_type, body, *span);
                // Record the (post-inference) callable type at the def start so
                // hover over the definition name resolves.
                let ty = self
                    .class_stack
                    .last()
                    .and_then(|top| top.methods.get(name))
                    .map(|sig| Type::Callable {
                        params: Some(method_params(sig)),
                        ret: Box::new(sig.return_type.clone()),
                    })
                    .or_else(|| self.lookup(name));
                if let Some(ty) = ty {
                    let mut type_parameters = self.active_type_params.clone();
                    type_parameters.extend(type_params.iter().cloned());
                    let owner = self.current_owner();
                    self.expr_types.bindings.push(BindingType {
                        module: self.module_id.clone(),
                        name: name.clone(),
                        span: *span,
                        ty: ty.clone(),
                        owner,
                        type_parameters,
                    });
                    self.expr_types.insert(*span, ty);
                }
            }
            Stmt::ClassDef {
                name,
                type_params,
                body,
                span,
                ..
            } => {
                self.check_class(name, body);
                self.expr_types.bindings.push(BindingType {
                    module: self.module_id.clone(),
                    name: name.clone(),
                    span: *span,
                    ty: Type::ClassObject(Box::new(Type::Class {
                        name: name.clone(),
                        args: type_params.iter().cloned().map(Type::Var).collect(),
                    })),
                    owner: None,
                    type_parameters: type_params.clone(),
                });
                self.expr_types.insert(
                    *span,
                    Type::ClassObject(Box::new(Type::Class {
                        name: name.clone(),
                        args: Vec::new(),
                    })),
                );
            }
            Stmt::Import { names, span } => {
                for (module, alias) in names {
                    let local = alias
                        .as_deref()
                        .unwrap_or_else(|| module.split('.').next().unwrap_or(module));
                    if let Some(ty) = self.effective_lookup(local) {
                        self.record_binding(local, *span, ty.clone());
                        self.expr_types.insert(*span, ty);
                    }
                }
            }
            Stmt::FromImport { span, names, .. } => {
                for (name, alias) in names {
                    let local = alias.as_deref().unwrap_or(name);
                    if let Some(ty) = self.effective_lookup(local) {
                        self.record_binding(local, *span, ty.clone());
                        self.expr_types.insert(*span, ty);
                    }
                }
            }
            Stmt::AttrAssign {
                obj,
                name,
                value,
                span,
            } => {
                if let Some(Type::Module(module)) = self.effective_lookup(obj) {
                    self.check_expr(value);
                    self.err(
                        DiagnosticCode::Ap2041,
                        format!("cannot assign to read-only module member '{module}.{name}'"),
                        *span,
                    );
                    return;
                }
                if let Some((owner, _)) = self.class_target(obj) {
                    if self
                        .classes
                        .get(&owner)
                        .is_some_and(|info| info.is_enum && info.enum_members.contains_key(name))
                    {
                        self.check_expr(value);
                        self.err(
                            DiagnosticCode::Ap2041,
                            format!("cannot assign to enum member '{owner}.{name}'"),
                            *span,
                        );
                        return;
                    }
                }
                // Resolve the target's field table first so a generic-instance
                // field can pin the construction being assigned (`h.item =
                // Box(None)` against `item: Box[int]`). `self` → current
                // class, an instance name → its class. Instance names resolve
                // through any active narrowing view first, so writes inside
                // `if b != None:` see the refined class.
                let field: Option<(Type, bool)> = if obj == "self" {
                    self.class_stack
                        .last()
                        .and_then(|top| top.fields.get(name).cloned())
                } else if let Some((cname, type_args)) = self.class_target(obj) {
                    self.classes.get(&cname).and_then(|info| {
                        if info.is_typed_dict {
                            None
                        } else {
                            info.fields
                                .get(name)
                                .map(|(ty, fin)| (self.subst_field(ty, info, &type_args), *fin))
                        }
                    })
                } else {
                    None
                };
                let actual = match &field {
                    Some((field_ty, _)) => self.check_expr_expected(value, field_ty),
                    None => self.check_expr(value),
                };
                let written_place = Place::Field {
                    base: Box::new(Place::Local(obj.clone())),
                    field: name.clone(),
                };
                match field {
                    Some((field_ty, is_final)) => {
                        let immutable_named_tuple = if obj == "self" {
                            self.class_stack
                                .last()
                                .is_some_and(|info| info.is_named_tuple)
                        } else {
                            self.class_target(obj)
                                .is_some_and(|(owner, _)| self.is_named_tuple(&owner))
                        };
                        if immutable_named_tuple {
                            self.err(
                                DiagnosticCode::Ap2041,
                                format!("cannot assign to immutable NamedTuple field '{name}'"),
                                *span,
                            );
                        }
                        let is_class_object = self.class_names.contains(obj);
                        let frozen_dataclass = if obj == "self" {
                            self.class_stack
                                .last()
                                .is_some_and(|info| info.is_dataclass && info.dataclass_frozen)
                        } else {
                            self.class_target(obj).is_some_and(|(owner, _)| {
                                self.classes
                                    .get(&owner)
                                    .is_some_and(|info| info.is_dataclass && info.dataclass_frozen)
                            })
                        };
                        if frozen_dataclass && !is_class_object {
                            self.err(
                                DiagnosticCode::Ap2041,
                                format!("cannot assign to frozen dataclass field '{name}'"),
                                *span,
                            );
                        }
                        let in_init =
                            obj == "self" && self.current_fn.as_deref() == Some("__init__");
                        if is_final && !in_init && !frozen_dataclass {
                            self.err(
                                DiagnosticCode::Ap2041,
                                format!("cannot assign to Final field '{name}' outside __init__"),
                                *span,
                            );
                        }
                        // `ClassVar` fields are class-level state: the typing
                        // spec forbids setting them through an instance (or
                        // `self`) anywhere outside the declaring class body.
                        // `ClassVar` fields are class-level state: the
                        // typing spec forbids setting them through an
                        // instance (or `self`) outside the declaring class
                        // body. Writes through the *class object*
                        // (`Starship.stats = {}`) are the sanctioned form —
                        // and the only writes a class object accepts.
                        let is_classvar_field = matches!(&field_ty, Type::ClassVar(_));
                        let cmp_ty = strip_classvar(&field_ty).clone();
                        if is_classvar_field && !is_class_object {
                            self.err(
                                DiagnosticCode::Ap2042,
                                format!(
                                    "cannot assign to ClassVar field '{name}' through an instance"
                                ),
                                *span,
                            );
                        }
                        if !is_classvar_field && is_class_object && !is_final {
                            // Only class-level state is writable through the
                            // class; instance fields need an instance.
                            self.err(
                                DiagnosticCode::Ap2040,
                                format!(
                                    "cannot assign instance field '{name}' through the class object"
                                ),
                                *span,
                            );
                        }
                        let actual = refined_actual(&cmp_ty, value, &actual, self.work.as_ref());
                        if !self.ty_accepts(&cmp_ty, &actual) {
                            self.err(
                                DiagnosticCode::Ap2203,
                                format!(
                                    "cannot assign {} to field '{name}' declared as {}",
                                    actual.display_controlled(self.work.as_ref()),
                                    cmp_ty.display_controlled(self.work.as_ref())
                                ),
                                *span,
                            );
                        }
                        let discriminant = self.projection_is_discriminant(&written_place);
                        self.invalidate_projection_write(&written_place);
                        if !discriminant {
                            // The old fact is dead, but the assignment itself
                            // establishes a fresh exact flow type.
                            self.rebind_place(written_place, actual);
                        }
                    }
                    None => {
                        let valid_target = obj == "self" || self.class_target(obj).is_some();
                        if valid_target {
                            self.err(
                                DiagnosticCode::Ap2040,
                                format!("unknown field '{name}' on '{obj}'"),
                                *span,
                            );
                        } else {
                            self.err(
                                DiagnosticCode::Ap2001,
                                format!("cannot resolve attribute '{name}' on '{obj}'"),
                                *span,
                            );
                        }
                    }
                }
            }
            Stmt::SubscriptAssign {
                obj,
                index,
                value,
                span,
            } => {
                let checked_obj = self.check_expr(obj);
                let obj_ty = self.alias_value_view(&checked_obj);
                if matches!(index, Expr::Slice { .. }) {
                    self.check_slice_assignment(obj, index, value, obj_ty, *span);
                    return;
                }
                let index_ty = self.check_expr(index);
                let expected = match &obj_ty {
                    Type::List(elem) => {
                        if !matches!(index_ty, Type::Int | Type::Error) {
                            self.err(
                                DiagnosticCode::Ap2060,
                                format!(
                                    "list index has type {}, expected int",
                                    index_ty.display_controlled(self.work.as_ref())
                                ),
                                *span,
                            );
                        }
                        Some((**elem).clone())
                    }
                    Type::Dict(key, value_ty) => {
                        if !self.ty_accepts(key, &index_ty) {
                            self.err(
                                DiagnosticCode::Ap2060,
                                format!(
                                    "dict key has type {}, expected {}",
                                    index_ty.display_controlled(self.work.as_ref()),
                                    key.display_controlled(self.work.as_ref())
                                ),
                                *span,
                            );
                        }
                        Some((**value_ty).clone())
                    }
                    Type::Class { name, args } if self.is_typed_dict(name) => {
                        self.typed_dict_key_type(name, args, index, *span)
                    }
                    Type::Class { name, .. } if self.is_named_tuple(name) => {
                        self.err(
                            DiagnosticCode::Ap2060,
                            format!("cannot assign through immutable NamedTuple '{name}'"),
                            *span,
                        );
                        None
                    }
                    Type::Error => None,
                    other => {
                        self.err(
                            DiagnosticCode::Ap2060,
                            format!(
                                "cannot assign through subscript on {}",
                                other.display_controlled(self.work.as_ref())
                            ),
                            *span,
                        );
                        None
                    }
                };
                let actual = match &expected {
                    Some(expected) => self.check_expr_expected(value, expected),
                    None => self.check_expr(value),
                };
                if let Some(expected) = expected {
                    let actual = refined_actual(&expected, value, &actual, self.work.as_ref());
                    if !self.ty_accepts(&expected, &actual) {
                        self.err(
                            DiagnosticCode::Ap2060,
                            format!(
                                "subscript value has type {}, expected {}",
                                actual.display_controlled(self.work.as_ref()),
                                expected.display_controlled(self.work.as_ref())
                            ),
                            *span,
                        );
                    }
                }
                let written_expr = Expr::Subscript {
                    obj: Box::new(obj.clone()),
                    index: Box::new(index.clone()),
                    span: *span,
                };
                if let Some(place) = self.place_from_expr(&written_expr) {
                    self.invalidate_projection_write(&place);
                } else if let Some(base) = self.place_from_expr(obj) {
                    // A dynamically addressed mutation may hit any tracked
                    // projection beneath this mutable container or through
                    // another alias to the same heap object.
                    self.invalidate_heap_observations();
                    self.invalidate_place(&base);
                }
            }
        }
    }

    fn verify_predicates(&mut self, module: &Module) {
        self.verified_predicates
            .retain(|name| !self.locals_in_scope.contains(name));
        for statement in &module.stmts {
            if let Stmt::ClassDef { name, .. } = statement {
                self.verified_predicates.remove(name);
            }
            let Stmt::FunctionDef {
                name,
                params,
                body,
                span,
                ..
            } = statement
            else {
                continue;
            };
            self.verified_predicates.remove(name);
            let Some(signature) = self.module_fns.get(name).cloned() else {
                continue;
            };
            let target = match &signature.return_type {
                Type::TypeGuard(target) | Type::TypeIs(target) => target.as_ref(),
                _ => continue,
            };
            let input = signature.params.first().map(|parameter| &parameter.ty);
            if self.predicate_body_matches(params, body, input, target) {
                self.verified_predicates.insert(name.clone());
            } else {
                self.verified_predicates.remove(name);
                self.err(
                    DiagnosticCode::Ap1014,
                    format!(
                        "narrowing predicate '{name}' must return a direct isinstance test of its first parameter against the declared builtin target"
                    ),
                    *span,
                );
            }
        }
    }

    fn predicate_body_matches(
        &self,
        params: &[Param],
        body: &[Stmt],
        input: Option<&Type>,
        target: &Type,
    ) -> bool {
        let Some(parameter) = params.first() else {
            return false;
        };
        if matches!(
            parameter.kind,
            ParamKind::VarPositional | ParamKind::VarKeyword
        ) {
            return false;
        }
        let [Stmt::Return {
            value: Some(Expr::Call { callee, args, .. }),
            ..
        }] = body
        else {
            return false;
        };
        if !matches!(callee.as_ref(), Expr::Name { name, .. } if name == "isinstance")
            || !self.unshadowed_predicate_builtin("isinstance", params)
        {
            return false;
        }
        let [CallArg::Positional {
            value: argument, ..
        }, CallArg::Positional {
            value: runtime_type,
            ..
        }] = args.as_slice()
        else {
            return false;
        };
        if !matches!(argument, Expr::Name { name, .. } if name == &parameter.name) {
            return false;
        }
        let Expr::Name { name, .. } = runtime_type else {
            return false;
        };
        let expected = match name.as_str() {
            "int" => Type::Int,
            "str" => Type::Str,
            _ => return false,
        };
        *target == expected
            && !(expected == Type::Int
                && input.is_some_and(|input| self.runtime_int_test_can_match_bool(input)))
            && self.unshadowed_predicate_builtin(name, params)
    }

    fn runtime_int_test_can_match_bool(&self, input: &Type) -> bool {
        match self.alias_value_view(input) {
            Type::Bool | Type::Lit(LitVal::Bool(_)) => true,
            Type::Union(members) => members
                .iter()
                .any(|member| self.runtime_int_test_can_match_bool(member)),
            _ => false,
        }
    }

    fn unshadowed_predicate_builtin(&self, name: &str, params: &[Param]) -> bool {
        !params.iter().any(|parameter| parameter.name == name)
            && if name == "isinstance" {
                self.is_exact_builtin_name(name)
            } else {
                self.is_unshadowed_runtime_type_name(name)
            }
    }

    fn check_function(
        &mut self,
        name: &str,
        type_params: &[String],
        params: &[Param],
        return_type: &Option<TypeExpr>,
        body: &[Stmt],
        span: Span,
    ) {
        let inferring = return_type.is_none();
        // The signature and body resolve with this function's own type
        // parameters in scope (`xs: list[T]`, `-> T`) *plus* any enclosing
        // generic class's parameters (methods see the class's `T`). Nested
        // declarations are forbidden, so a simple ordered concatenation is
        // the whole story.
        let mut scoped = self.active_type_params.clone();
        for tp in type_params {
            if !scoped.contains(tp) {
                scoped.push(tp.clone());
            }
        }
        let saved_params = std::mem::replace(&mut self.active_type_params, scoped);
        // A missing annotation is permissive during the body check (nothing to
        // match); the return type is inferred from the collected returns.
        let ret = match return_type {
            Some(t) => {
                let resolved = self.resolve_type(t);
                if resolved.contains_error_controlled(self.work.as_ref())
                    && !matches!(t, TypeExpr::Params { .. })
                {
                    self.err(
                        DiagnosticCode::Ap2001,
                        "return annotation does not resolve to a checked type".to_string(),
                        span,
                    );
                }
                resolved
            }
            None => Type::Error,
        };
        if return_type.is_some() {
            self.validate_type_arguments(&ret, span);
        }
        for param in params {
            if let Some(annotation) = &param.annotation {
                let declared = self.resolve_type(annotation);
                self.validate_type_arguments(&declared, param.span);
            }
        }
        let sig = FunctionSig {
            params: self.resolve_callable_params(params),
            return_type: ret.clone(),
            type_params: type_params.to_vec(),
            variadic: false,
        };
        if let Type::TypeGuard(target) | Type::TypeIs(target) = &sig.return_type {
            if let Some(first) = sig.params.first() {
                if matches!(sig.return_type, Type::TypeIs(_)) && !self.ty_accepts(&first.ty, target)
                {
                    self.err(
                        DiagnosticCode::Ap2032,
                        format!(
                            "TypeIs target {} is not compatible with first parameter {}",
                            target.display_controlled(self.work.as_ref()),
                            first.ty.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                }
            } else {
                self.err(
                    DiagnosticCode::Ap2032,
                    format!("narrowing function '{name}' requires at least one parameter"),
                    span,
                );
            }
            if matches!(
                target.as_ref(),
                Type::Class { name, .. }
                    if self.is_protocol(name)
                        && !self.classes.get(name).is_some_and(|info| info.is_runtime_protocol)
            ) {
                self.err(
                    DiagnosticCode::Ap2032,
                    "runtime protocol narrowing requires runtime_checkable and is excluded".into(),
                    span,
                );
            }
        }
        // Defaults are evaluated in the defining scope, before parameter
        // bindings exist. Protocol `= ...` markers carry no runtime value.
        for p in params {
            let Some(default) = &p.default else {
                continue;
            };
            if matches!(default, Expr::Ellipsis { .. }) {
                continue;
            }
            let expected = self.resolve_opt_type(&p.annotation);
            let actual = self.check_expr_expected(default, &expected);
            let actual = refined_actual(&expected, default, &actual, self.work.as_ref());
            if !self.ty_accepts(&expected, &actual) {
                self.err(
                    DiagnosticCode::Ap2010,
                    format!(
                        "default for parameter '{}' has type {}, expected {}",
                        p.name,
                        actual.display_controlled(self.work.as_ref()),
                        expected.display_controlled(self.work.as_ref())
                    ),
                    p.span,
                );
            }
        }
        if self.func_depth > 0 {
            self.bind(
                name,
                Type::Callable {
                    params: Some(sig.params.clone()),
                    ret: Box::new(sig.return_type.clone()),
                },
            );
        } else {
            self.register_method(name.to_string(), sig);
        }
        self.func_depth += 1;
        self.push_scope();
        self.infer_returns.push(Vec::new());
        let saved_ret = self.current_ret.replace(ret);
        let saved_infer = std::mem::replace(&mut self.infer_ret, inferring);
        let saved_fn = self.current_fn.replace(name.to_string());
        let mut fn_locals = collect_locals_inner(body, self.work.as_ref());
        for p in params {
            fn_locals.insert(p.name.clone());
        }
        let saved_locals = std::mem::replace(&mut self.locals_in_scope, fn_locals);
        // Narrowing overrides belong to the enclosing statement flow; a
        // nested function body must read its names through the real
        // bindings, not the caller's branch views.
        let saved_narrows = std::mem::take(&mut self.narrows);
        for p in params {
            let declared = if p.name == "self" && p.annotation.is_none() {
                self.class_stack.last().map_or_else(
                    || self.resolve_opt_type(&p.annotation),
                    |class| Type::Class {
                        name: class.name.clone(),
                        args: class.type_params.iter().cloned().map(Type::Var).collect(),
                    },
                )
            } else {
                self.resolve_opt_type(&p.annotation)
            };
            if self.param_uses_typed_dict_unpack(p)
                && !matches!(&declared, Type::Class { name, .. } if self.is_typed_dict(name))
            {
                self.err(
                    DiagnosticCode::Ap2001,
                    format!(
                        "`Unpack` target for parameter '{}' must be a TypedDict",
                        p.name
                    ),
                    p.span,
                );
            }
            let body_type = match p.kind {
                ParamKind::VarPositional => Type::VarTuple(Box::new(declared.clone())),
                ParamKind::VarKeyword if self.param_uses_typed_dict_unpack(p) => declared.clone(),
                ParamKind::VarKeyword => {
                    Type::Dict(Box::new(Type::Str), Box::new(declared.clone()))
                }
                _ => declared,
            };
            self.bind(&p.name, body_type.clone());
            self.record_binding(&p.name, p.span, body_type.clone());
            self.expr_types.insert(p.span, body_type);
            // A present-but-unknown parameter annotation is an implicit Any.
            if let Some(t) = &p.annotation {
                if self
                    .resolve_type(t)
                    .contains_error_controlled(self.work.as_ref())
                {
                    self.err(
                        DiagnosticCode::Ap2001,
                        format!(
                            "annotation of parameter '{}' does not resolve to a checked type",
                            p.name
                        ),
                        p.span,
                    );
                }
            }
        }
        for s in body {
            self.check_stmt(s);
        }
        let collected = self
            .infer_returns
            .pop()
            .expect("infer_returns frame pushed at function entry");
        self.current_ret = saved_ret;
        self.infer_ret = saved_infer;
        self.current_fn = saved_fn;
        self.locals_in_scope = saved_locals;
        self.narrows = saved_narrows;
        self.active_type_params = saved_params;
        self.pop_scope();
        self.func_depth -= 1;

        if inferring {
            match infer_return_type(body, &collected, self.work.as_ref()) {
                // An inferred type that still contains an unresolved part
                // (e.g. a body returning only an empty literal) is not a
                // specific type: require an annotation instead of silently
                // binding an implicit-`Any` container.
                Some(ty) if !self.is_ambiguous(&ty) => self.patch_function_sig(name, ty),
                _ => self.err(
                    DiagnosticCode::Ap2022,
                    format!(
                        "cannot infer a unique return type for '{name}' from the body; \
                         declare it with `-> Type`"
                    ),
                    span,
                ),
            }
        }
    }

    fn check_class(&mut self, name: &str, body: &[Stmt]) {
        let info = self.classes.get(name).cloned().unwrap_or_default();
        // Annotations in the class body (`value: T`) resolve with the
        // class's own parameters in scope.
        let saved_params =
            std::mem::replace(&mut self.active_type_params, info.type_params.clone());
        self.class_stack.push(info);
        if self.class_stack.last().is_some_and(|info| info.is_enum) {
            // Enum assignments declare singleton members, not ordinary class
            // body locals. Check their constant expressions for hover without
            // leaking member names into the enclosing module scope.
            for statement in body {
                if let Stmt::Assign {
                    target,
                    value,
                    span,
                } = statement
                {
                    self.check_expr(value);
                    if let Some(member_ty) = self.enum_member_type(name, target) {
                        self.expr_types.insert(*span, member_ty);
                    }
                }
            }
        } else {
            for s in body {
                if self.check_dataclass_field_declaration(s) {
                    continue;
                }
                self.check_stmt(s);
            }
        }
        // Method bodies may have patched their signatures with inferred
        // return types on the stack frame; write them back so later callers
        // resolve against the real types instead of the permissive Error
        // placeholders collected before any body ran.
        self.active_type_params = saved_params;
        if let Some(checked) = self.class_stack.pop() {
            self.classes.insert(name.to_string(), checked.clone());
            if let Some(identity) = self.class_ids.get(name) {
                self.classes.insert(identity.clone(), checked);
            }
        }
    }

    /// Handle declarations whose runtime value is metadata for dataclass
    /// synthesis rather than the field value itself (`field(...)`, InitVar,
    /// and KW_ONLY). Returns true when ordinary statement checking should be
    /// skipped.
    fn check_dataclass_field_declaration(&mut self, stmt: &Stmt) -> bool {
        if !self
            .class_stack
            .last()
            .is_some_and(|info| info.is_dataclass)
        {
            return false;
        }
        let Stmt::AnnotatedAssign {
            annotation,
            value,
            span,
            ..
        } = stmt
        else {
            return false;
        };
        if matches!(annotation, TypeExpr::Name { name, .. } if name == "KW_ONLY") {
            return true;
        }
        let init_only = typing_wrapper_arg(annotation, "InitVar", &self.type_aliases);
        let field_options = value.as_ref().and_then(|expr| {
            dataclass_field_options_with_aliases(expr, &self.type_aliases)
                .ok()
                .flatten()
        });
        if init_only.is_none() && field_options.is_none() {
            return false;
        }
        let declared = self.resolve_type(init_only.unwrap_or(annotation));
        self.validate_type_arguments(&declared, *span);
        if matches!(declared, Type::Error) {
            self.err(
                DiagnosticCode::Ap2001,
                "dataclass field annotation does not resolve to a checked type".into(),
                *span,
            );
        }
        if let Some(options) = field_options {
            if let Some(default) = options.default.as_ref() {
                let actual = self.check_expr_expected(default, &declared);
                if !self.ty_accepts(&declared, &actual) {
                    self.err(
                        DiagnosticCode::Ap2010,
                        format!(
                            "dataclass default has type {}, expected {}",
                            actual.display_controlled(self.work.as_ref()),
                            declared.display_controlled(self.work.as_ref())
                        ),
                        expr_span(default),
                    );
                }
            }
            if let Some(factory) = options.default_factory.as_ref() {
                let factory_ty = self.check_expr(factory);
                let valid = match factory_ty {
                    Type::Callable {
                        params: Some(params),
                        ret,
                    } => {
                        params.iter().all(|param| param.has_default)
                            && self.ty_accepts(&declared, &ret)
                    }
                    _ => false,
                };
                if !valid {
                    self.err(
                        DiagnosticCode::Ap2010,
                        format!(
                            "dataclass default_factory must be a zero-argument callable returning {}",
                            declared.display_controlled(self.work.as_ref())
                        ),
                        expr_span(factory),
                    );
                }
            }
        } else if let Some(default) = value {
            let actual = self.check_expr_expected(default, &declared);
            if !self.ty_accepts(&declared, &actual) {
                self.err(
                    DiagnosticCode::Ap2010,
                    format!(
                        "dataclass InitVar default has type {}, expected {}",
                        actual.display_controlled(self.work.as_ref()),
                        declared.display_controlled(self.work.as_ref())
                    ),
                    expr_span(default),
                );
            }
        }
        self.record_binding(
            match stmt {
                Stmt::AnnotatedAssign { target, .. } => target,
                _ => unreachable!(),
            },
            *span,
            declared.clone(),
        );
        self.expr_types.insert(*span, declared);
        true
    }

    /// Install an inferred return type on a function's live signatures so
    /// later callers (module calls, bare-name method calls in the same class)
    /// resolve against the inferred type. Methods patch only their own class
    /// entry: a module function sharing the method's name is unrelated and
    /// must keep its own signature.
    fn patch_function_sig(&mut self, name: &str, ret: Type) {
        if self.func_depth > 0 {
            if let Some(Type::Callable { params, .. }) = self.lookup(name) {
                self.bind(
                    name,
                    Type::Callable {
                        params,
                        ret: Box::new(ret),
                    },
                );
            }
            return;
        }
        let qualified = self.class_stack.last().map_or_else(
            || name.to_string(),
            |class| format!("{}.{}", class.name, name),
        );
        let declaration = DeclId::new(self.module_id.clone(), qualified);
        for call in &mut self.expr_types.calls {
            if call.declaration == declaration && matches!(call.return_type, Type::Error) {
                call.return_type = ret.clone();
            }
        }
        if self.class_stack.is_empty() {
            if let Some(sig) = self.module_fns.get_mut(name) {
                sig.return_type = ret.clone();
            }
            if let Some(Type::Callable { params, ret: r }) = self.module.names.get_mut(name) {
                **r = ret;
                if let Some(s) = self.module_fns.get(name) {
                    *params = Some(s.params.clone());
                }
            }
            return;
        }
        if let Some(top) = self.class_stack.last_mut() {
            if let Some(sig) = top.methods.get_mut(name) {
                sig.return_type = ret;
            }
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(Scope::default());
        self.decl_history.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.decl_history.pop();
    }

    // -- expression checking ---------------------------------------------------

    fn check_expr(&mut self, expr: &Expr) -> Type {
        if !self.checkpoint() {
            return Type::Error;
        }
        if let Expr::Name { name, .. } = expr {
            if let Some(scope) = self.scopes.last_mut() {
                scope.reads.insert(name.clone());
            }
        }
        let ty = self.check_expr_inner(expr);
        let span = expr_span(expr);
        self.expr_types.insert(span, ty.clone());
        if let Some(place) = self.place_from_expr(expr) {
            if let Some(declared) = self.declared_type_of_place(&place) {
                self.expr_types.insert_narrowing(NarrowingSnapshot {
                    place,
                    declared,
                    narrowed: ty.clone(),
                    span,
                });
            }
        }
        ty
    }

    /// Check an expression with an expected type available. Most expressions
    /// use ordinary inference; generic constructors and TypedDict literals
    /// need the target context to preserve or validate their precise shape.
    fn check_expr_expected(&mut self, expr: &Expr, expected: &Type) -> Type {
        if let (Expr::Call { callee, args, .. }, Type::Set(_)) = (expr, expected) {
            if matches!(callee.as_ref(), Expr::Name { name, .. } if name == "set")
                && self.is_exact_builtin_name("set")
                && args.is_empty()
            {
                self.check_expr(expr);
                self.expr_types.insert(expr_span(expr), expected.clone());
                return expected.clone();
            }
        }
        if matches!(expr, Expr::Lambda { .. }) {
            if let Type::Union(members) = expected {
                let callable_members = members
                    .iter()
                    .filter(|member| {
                        matches!(member, Type::Callable { .. })
                            || matches!(member, Type::Class { name, .. } if self.is_protocol(name))
                    })
                    .collect::<Vec<_>>();
                if let [callable] = callable_members.as_slice() {
                    return self.check_expr_expected(expr, callable);
                }
            }
            if let Type::Class { name, args } = expected {
                if self.is_protocol(name) {
                    if let Some(class) = self.classes.get(name).cloned() {
                        if let Some(signature) = class.methods.get("__call__") {
                            let signature = self.subst_sig(signature, &class, args);
                            let callable = Type::Callable {
                                params: Some(method_params(&signature)),
                                ret: Box::new(signature.return_type),
                            };
                            return self.check_expr_expected(expr, &callable);
                        }
                    }
                }
            }
        }
        if let (
            Expr::Lambda { params, body, .. },
            Type::Callable {
                params: Some(expected_params),
                ..
            },
        ) = (expr, expected)
        {
            if params.len() == expected_params.len() {
                for parameter in params {
                    if let Some(default) = &parameter.default {
                        self.check_expr(default);
                    }
                }
                self.push_scope();
                let mut callable_params = Vec::with_capacity(params.len());
                for (parameter, expected_param) in params.iter().zip(expected_params) {
                    let declared = parameter.annotation.as_ref().map_or_else(
                        || expected_param.ty.clone(),
                        |annotation| self.resolve_type(annotation),
                    );
                    let body_type = match parameter.kind {
                        ParamKind::VarPositional => Type::VarTuple(Box::new(declared.clone())),
                        ParamKind::VarKeyword => {
                            Type::Dict(Box::new(Type::Str), Box::new(declared.clone()))
                        }
                        _ => declared.clone(),
                    };
                    self.bind(&parameter.name, body_type.clone());
                    self.record_binding(&parameter.name, parameter.span, body_type.clone());
                    self.expr_types.insert(parameter.span, body_type);
                    callable_params.push(CallableParam::from_decl(parameter, declared));
                }
                let result = self.check_expr(body);
                self.pop_scope();
                let callable = Type::Callable {
                    params: Some(callable_params),
                    ret: Box::new(result),
                };
                self.expr_types.insert(expr_span(expr), callable.clone());
                return callable;
            }
        }
        if let Some(compatible) = self.contextual_builtin_callable_compatible(expr, expected) {
            let ty = if compatible {
                expected.clone()
            } else {
                let Expr::Name { name, .. } = expr else {
                    unreachable!("builtin compatibility requires a name expression")
                };
                self.err(
                    DiagnosticCode::Ap2031,
                    format!(
                        "builtin '{name}' cannot satisfy callable type {}",
                        expected.display_controlled(self.work.as_ref())
                    ),
                    expr_span(expr),
                );
                Type::Error
            };
            self.expr_types.insert(expr_span(expr), ty.clone());
            return ty;
        }
        if matches!(expected, Type::AliasRef { .. }) {
            if let Some(body) = self.unfold_alias(expected) {
                let shaped = self
                    .alias_literal_shape(expr, &body)
                    .unwrap_or_else(|| body.clone());
                let actual = self.check_expr_expected(expr, &shaped);
                if self.ty_accepts(expected, &actual) {
                    self.expr_types.insert(expr_span(expr), expected.clone());
                    return expected.clone();
                }
                return actual;
            }
        }
        if let Some(target) = self.typed_dict_literal_target(expr, expected) {
            let ty = self
                .check_typed_dict_literal(expr, &target)
                .expect("selected target is a TypedDict literal target");
            self.expr_types.insert(expr_span(expr), ty.clone());
            return ty;
        }
        if let (Expr::List { elements, .. }, Type::List(element_type)) = (expr, expected) {
            for element in elements {
                let actual = self.check_expr_expected(element, element_type);
                if !self.ty_accepts(element_type, &actual) {
                    self.err(
                        DiagnosticCode::Ap2010,
                        format!(
                            "list element has type {}, expected {}",
                            actual.display_controlled(self.work.as_ref()),
                            element_type.display_controlled(self.work.as_ref())
                        ),
                        expr_span(element),
                    );
                }
            }
            let ty = expected.clone();
            self.expr_types.insert(expr_span(expr), ty.clone());
            return ty;
        }
        if let (Expr::Set { elements, .. }, Type::Set(element_type)) = (expr, expected) {
            for element in elements {
                let actual = self.check_expr_expected(element, element_type);
                self.check_set_element_type(&actual, expr_span(element));
                if !self.ty_accepts(element_type, &actual)
                    || (!matches!(element_type.as_ref(), Type::Union(_))
                        && !self.ty_accepts(&actual, element_type))
                {
                    self.err(
                        DiagnosticCode::Ap2010,
                        format!(
                            "set element has type {}, expected {}",
                            actual.display_controlled(self.work.as_ref()),
                            element_type.display_controlled(self.work.as_ref())
                        ),
                        expr_span(element),
                    );
                }
            }
            let ty = expected.clone();
            self.expr_types.insert(expr_span(expr), ty.clone());
            return ty;
        }
        if let (Expr::Dict { entries, .. }, Type::Dict(key_type, value_type)) = (expr, expected) {
            for (key, value) in entries {
                let actual_key = self.check_expr_expected(key, key_type);
                if !self.ty_accepts(key_type, &actual_key) {
                    self.err(
                        DiagnosticCode::Ap2010,
                        format!(
                            "dict key has type {}, expected {}",
                            actual_key.display_controlled(self.work.as_ref()),
                            key_type.display_controlled(self.work.as_ref())
                        ),
                        expr_span(key),
                    );
                }
                let actual_value = self.check_expr_expected(value, value_type);
                if !self.ty_accepts(value_type, &actual_value) {
                    self.err(
                        DiagnosticCode::Ap2010,
                        format!(
                            "dict value has type {}, expected {}",
                            actual_value.display_controlled(self.work.as_ref()),
                            value_type.display_controlled(self.work.as_ref())
                        ),
                        expr_span(value),
                    );
                }
            }
            let ty = expected.clone();
            self.expr_types.insert(expr_span(expr), ty.clone());
            return ty;
        }
        self.check_construction_pinned(expr, expected)
            .unwrap_or_else(|| self.check_expr(expr))
    }

    fn alias_literal_shape(&self, expr: &Expr, body: &Type) -> Option<Type> {
        let members = match body {
            Type::Union(members) => members.as_slice(),
            other => std::slice::from_ref(other),
        };
        members
            .iter()
            .find(|candidate| {
                matches!(
                    (expr, *candidate),
                    (Expr::List { .. }, Type::List(_))
                        | (Expr::Set { .. }, Type::Set(_))
                        | (Expr::Tuple { .. }, Type::Tuple(_) | Type::VarTuple(_))
                        | (Expr::Dict { .. }, Type::Dict(_, _))
                ) || matches!(
                    (expr, *candidate),
                    (Expr::Dict { .. }, Type::Class { name, .. }) if self.is_typed_dict(name)
                )
            })
            .cloned()
    }

    /// Pick the TypedDict member that should receive a dictionary literal.
    /// A single record member in a union is unambiguous (for example
    /// `None | TD`). With multiple record members, prefer an exact required
    /// key-set match.
    fn typed_dict_literal_target(&self, expr: &Expr, expected: &Type) -> Option<Type> {
        let Expr::Dict { entries, .. } = expr else {
            return None;
        };
        let candidates: Vec<Type> = match expected {
            Type::Class { name, .. } if self.is_typed_dict(name) => vec![expected.clone()],
            Type::Union(members) => members
                .iter()
                .filter(
                    |member| matches!(member, Type::Class { name, .. } if self.is_typed_dict(name)),
                )
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        if candidates.len() <= 1 {
            return candidates.into_iter().next();
        }
        let literal_keys: Option<HashSet<&str>> = entries
            .iter()
            .map(|(key, _)| match key {
                Expr::Str { value, .. } => Some(value.as_str()),
                _ => None,
            })
            .collect();
        let literal_keys = literal_keys?;
        candidates.into_iter().find(|candidate| {
            let Type::Class { name, .. } = candidate else {
                return false;
            };
            self.classes.get(name).is_some_and(|info| {
                info.fields.len() == literal_keys.len()
                    && info
                        .fields
                        .keys()
                        .all(|key| literal_keys.contains(key.as_str()))
            })
        })
    }

    fn check_typed_dict_literal(&mut self, expr: &Expr, expected: &Type) -> Option<Type> {
        let Type::Class { name, args } = expected else {
            return None;
        };
        let info = self.classes.get(name)?.clone();
        if !info.is_typed_dict {
            return None;
        }
        let Expr::Dict { entries, .. } = expr else {
            return None;
        };

        let mut seen = HashSet::new();
        for (key, value) in entries {
            self.check_expr(key);
            let Expr::Str {
                value: key_name, ..
            } = key
            else {
                self.check_expr(value);
                self.err(
                    DiagnosticCode::Ap2010,
                    format!("TypedDict '{name}' keys must be string literals"),
                    expr_span(key),
                );
                continue;
            };
            if !seen.insert(key_name.clone()) {
                self.check_expr(value);
                self.err(
                    DiagnosticCode::Ap2010,
                    format!("TypedDict '{name}' key '{key_name}' is repeated"),
                    expr_span(key),
                );
                continue;
            }
            let Some((field_ty, _)) = info.fields.get(key_name) else {
                self.check_expr(value);
                self.err(
                    DiagnosticCode::Ap2010,
                    format!("TypedDict '{name}' has no key '{key_name}'"),
                    expr_span(key),
                );
                continue;
            };
            let field_ty = self.subst_field(field_ty, &info, args);
            let actual = self.check_expr_expected(value, &field_ty);
            if !self.ty_accepts(&field_ty, &actual) {
                self.err(
                    DiagnosticCode::Ap2010,
                    format!(
                        "TypedDict '{name}' key '{key_name}' has type {}, expected {}",
                        actual.display_controlled(self.work.as_ref()),
                        field_ty.display_controlled(self.work.as_ref())
                    ),
                    expr_span(value),
                );
            }
        }
        let mut missing: Vec<&String> = info
            .required_fields
            .iter()
            .filter(|key| !seen.contains(*key))
            .collect();
        missing.sort();
        for key in missing {
            self.err(
                DiagnosticCode::Ap2010,
                format!("TypedDict '{name}' is missing required key '{key}'"),
                expr_span(expr),
            );
        }
        Some(expected.clone())
    }

    fn typed_dict_key_type(
        &mut self,
        name: &str,
        args: &[Type],
        index: &Expr,
        span: Span,
    ) -> Option<Type> {
        let info = self.classes.get(name)?.clone();
        let Expr::Str { value: key, .. } = index else {
            self.err(
                DiagnosticCode::Ap2060,
                format!("TypedDict '{name}' key must be a string literal"),
                span,
            );
            return None;
        };
        let Some((ty, _)) = info.fields.get(key) else {
            self.err(
                DiagnosticCode::Ap2060,
                format!("TypedDict '{name}' has no key '{key}'"),
                span,
            );
            return None;
        };
        Some(self.subst_field(ty, &info, args))
    }

    fn check_slice_parts(&mut self, index: &Expr) {
        let Expr::Slice {
            start, stop, step, ..
        } = index
        else {
            return;
        };
        for part in [start, stop, step].into_iter().flatten() {
            let checked = self.check_expr(part);
            let ty = self.alias_value_view(&checked);
            if !matches!(ty, Type::Int | Type::Error) {
                self.err(
                    DiagnosticCode::Ap2060,
                    format!(
                        "slice bound has type {}, expected int",
                        ty.display_controlled(self.work.as_ref())
                    ),
                    expr_span(part),
                );
            }
        }
        // A zero step is well typed; the interpreter raises ValueError when
        // the slice is evaluated, preserving earlier effects and handlers.
    }

    fn check_slice_assignment(
        &mut self,
        obj: &Expr,
        index: &Expr,
        value: &Expr,
        obj_ty: Type,
        span: Span,
    ) {
        self.check_slice_parts(index);
        let expected = match obj_ty {
            Type::List(element) => Some(*element),
            Type::Error => None,
            other => {
                self.err(
                    DiagnosticCode::Ap2060,
                    format!(
                        "cannot assign through slice on {}",
                        other.display_controlled(self.work.as_ref())
                    ),
                    span,
                );
                None
            }
        };
        let actual = match &expected {
            Some(element) => {
                self.check_expr_expected(value, &Type::List(Box::new(element.clone())))
            }
            None => self.check_expr(value),
        };
        if let Some(element) = expected {
            let inserted =
                self.iterable_element_type(self.alias_value_view(&actual), expr_span(value));
            if !self.ty_accepts(&element, &inserted) {
                self.err(
                    DiagnosticCode::Ap2060,
                    format!(
                        "slice replacement has element type {}, expected {}",
                        inserted.display_controlled(self.work.as_ref()),
                        element.display_controlled(self.work.as_ref())
                    ),
                    span,
                );
            }
        }
        self.invalidate_heap_observations();
        if let Some(base) = self.place_from_expr(obj) {
            self.invalidate_place(&base);
        }
    }

    fn iterable_element_type(&mut self, ty: Type, span: Span) -> Type {
        match ty {
            Type::List(element) | Type::Set(element) | Type::VarTuple(element) => *element,
            Type::Str => Type::Str,
            Type::Dict(key, _) => *key,
            Type::Tuple(elements) => {
                let mut iter = elements.into_iter();
                let Some(first) = iter.next() else {
                    self.err(
                        DiagnosticCode::Ap2060,
                        "cannot infer an element type from an empty tuple".into(),
                        span,
                    );
                    return Type::Error;
                };
                iter.fold(first, |acc, element| self.union_of(acc, element))
            }
            Type::Class { name, args } if self.is_named_tuple(&name) => self.iterable_element_type(
                Type::Tuple(self.named_tuple_elements(&name, &args).unwrap_or_default()),
                span,
            ),
            Type::Error => Type::Error,
            other => {
                self.err(
                    DiagnosticCode::Ap2060,
                    format!(
                        "cannot iterate a value of type {}",
                        other.display_controlled(self.work.as_ref())
                    ),
                    span,
                );
                Type::Error
            }
        }
    }

    fn check_comprehension(
        &mut self,
        key: Option<&Expr>,
        element: &Expr,
        clauses: &[crate::ast::CompClause],
        is_set: bool,
    ) -> Type {
        let outer_facts = self.narrows.clone();
        let mut may_mutate_heap = false;
        let mut first_iterable = clauses.first().map(|clause| {
            may_mutate_heap |= self.expr_may_invalidate_heap(&clause.iterable);
            let checked = self.check_expr(&clause.iterable);
            self.alias_value_view(&checked)
        });
        self.push_scope();
        for (index, clause) in clauses.iter().enumerate() {
            let iterable = if index == 0 {
                first_iterable.take().unwrap_or(Type::Error)
            } else {
                may_mutate_heap |= self.expr_may_invalidate_heap(&clause.iterable);
                let checked = self.check_expr(&clause.iterable);
                self.alias_value_view(&checked)
            };
            let item = self.iterable_element_type(iterable, clause.span);
            self.bind_loop_target(&clause.target, item, clause.span);
            for filter in &clause.filters {
                may_mutate_heap |= self.expr_may_invalidate_heap(filter);
                self.check_expr(filter);
                for (place, ty) in self.true_side_views(filter) {
                    self.rebind_place(place, ty);
                }
            }
        }
        let key_type = key.map(|key| {
            may_mutate_heap |= self.expr_may_invalidate_heap(key);
            let ty = self.check_expr(key);
            if !matches!(
                self.alias_value_view(&ty),
                Type::Int | Type::Float | Type::Bool | Type::Str | Type::Error
            ) {
                self.err(
                    DiagnosticCode::Ap2060,
                    "dictionary comprehension key must have a statically hashable scalar type"
                        .into(),
                    expr_span(key),
                );
            }
            ty
        });
        may_mutate_heap |= self.expr_may_invalidate_heap(element);
        let result = self.check_expr(element);
        if is_set {
            self.check_set_element_type(&result, expr_span(element));
        }
        self.pop_scope();
        self.narrows = outer_facts;
        if may_mutate_heap {
            self.invalidate_heap_observations();
        }
        match key_type {
            Some(key) => Type::Dict(Box::new(key), Box::new(result)),
            None if is_set => Type::Set(Box::new(result)),
            None => Type::List(Box::new(result)),
        }
    }

    fn check_sliced_subscript(&mut self, index: &Expr, obj_ty: Type, span: Span) -> Type {
        self.check_slice_parts(index);
        match obj_ty {
            Type::List(element) => Type::List(element),
            Type::Str => Type::Str,
            Type::Tuple(elements) => match tuple_slice_indices(index, elements.len()) {
                Some(indices) => {
                    Type::Tuple(indices.into_iter().map(|i| elements[i].clone()).collect())
                }
                None => {
                    self.err(DiagnosticCode::Ap2060, "tuple slice bounds and step must be integer constants, with a nonzero step".into(), expr_span(index));
                    Type::Error
                }
            },
            Type::VarTuple(element) => Type::VarTuple(element),
            Type::Class { name, args } if self.is_named_tuple(&name) => {
                let elements = self.named_tuple_elements(&name, &args).unwrap_or_default();
                self.check_sliced_subscript(index, Type::Tuple(elements), span)
            }
            Type::Error => Type::Error,
            other => {
                self.err(
                    DiagnosticCode::Ap2060,
                    format!(
                        "cannot slice a value of type {}",
                        other.display_controlled(self.work.as_ref())
                    ),
                    span,
                );
                Type::Error
            }
        }
    }

    fn check_named_expr(&mut self, target: &str, target_span: Span, value: &Expr) -> Type {
        let actual = match self.lookup(target) {
            Some(expected) => self.check_expr_expected(value, &expected),
            None => self.check_expr(value),
        };
        self.bind_pattern_name(target, target_span, actual.clone());
        actual
    }

    fn check_expr_inner(&mut self, expr: &Expr) -> Type {
        match expr {
            Expr::Name { name: n, .. } => {
                // An active narrowing override (inside `if x == None` ...)
                // takes precedence for reads; the real binding is unchanged.
                if let Some((_, ty)) = self
                    .narrows
                    .iter()
                    .rev()
                    .find(|(place, _)| place == &Place::Local(n.clone()))
                {
                    return ty.clone();
                }
                match self.lookup(n) {
                    Some(t) => t,
                    None if self.locals_in_scope.contains(n) => {
                        // Assigned somewhere in this scope but not on this point's
                        // path; the flow pass reports the definite-assignment
                        // violation (AP2002) instead of an unresolved name.
                        Type::Error
                    }
                    None => {
                        self.err(
                            DiagnosticCode::Ap2001,
                            format!("unresolved name '{n}'"),
                            expr_span(expr),
                        );
                        Type::Error
                    }
                }
            }
            Expr::NamedExpr {
                target,
                target_span,
                value,
                ..
            } => self.check_named_expr(target, *target_span, value),
            Expr::Int { .. } => Type::Int,
            Expr::Float { .. } => Type::Float,
            Expr::Bool { .. } => Type::Bool,
            Expr::Str { .. } => Type::Str,
            Expr::None_ { .. } => Type::None,
            Expr::Attribute { obj, name, .. } => self.check_attribute(obj, name, expr_span(expr)),
            Expr::Call { callee, args, span } => self.check_call_expr(callee, args, *span),
            Expr::Subscript { obj, index, .. } => {
                let checked_obj = self.check_expr(obj);
                let obj_ty = self.alias_value_view(&checked_obj);
                if matches!(index.as_ref(), Expr::Slice { .. }) {
                    return self.check_sliced_subscript(index, obj_ty, expr_span(expr));
                }
                let index_ty = self.check_expr(index);
                if let Some(place) = self.place_from_expr(expr) {
                    if let Some(narrowed) = self.flow_type_of_place(&place) {
                        return narrowed;
                    }
                }
                match obj_ty {
                    Type::Str => {
                        if !matches!(index_ty, Type::Int | Type::Error) {
                            self.err(DiagnosticCode::Ap2060, "string index must be int".into(), expr_span(index));
                        }
                        Type::Str
                    }
                    Type::List(elem) | Type::VarTuple(elem) => {
                        // Sequence indices must be integral; a `str` or
                        // `bool` index has no statically valid position.
                        if !matches!(index_ty, Type::Int | Type::Error) {
                            self.err(
                                DiagnosticCode::Ap2060,
                                format!("list index has type {}, expected int", index_ty.display_controlled(self.work.as_ref())),
                                expr_span(expr),
                            );
                        }
                        *elem
                    }
                    Type::Tuple(elems) => {
                        // A tuple index must be a constant within range: the
                        // product's length is part of its type.
                        match const_of_expr(index) {
                            Some(LitVal::Int(i)) if tuple_index(i, elems.len()).is_some() => {
                                elems[tuple_index(i, elems.len()).expect("guarded index")].clone()
                            }
                            _ => {
                                self.err(
                                    DiagnosticCode::Ap2060,
                                    format!(
                                        "tuple index must be an integer constant in -{}..{}",
                                        elems.len(),
                                        elems.len()
                                    ),
                                    expr_span(expr),
                                );
                                Type::Error
                            }
                        }
                    }
                    Type::Dict(k, v) => {
                        if !self.ty_accepts(&k, &index_ty) {
                            self.err(
                                DiagnosticCode::Ap2060,
                                format!(
                                    "dict key has type {}, expected {}",
                                    index_ty.display_controlled(self.work.as_ref()),
                                    k.display_controlled(self.work.as_ref())
                                ),
                                expr_span(expr),
                            );
                        }
                        *v
                    }
                    Type::Class { name, args } if self.is_named_tuple(&name) => {
                        let elems = self.named_tuple_elements(&name, &args).unwrap_or_default();
                        match const_of_expr(index) {
                            Some(LitVal::Int(i)) if tuple_index(i, elems.len()).is_some() => {
                                elems[tuple_index(i, elems.len()).expect("guarded index")].clone()
                            }
                            _ => {
                                self.err(
                                    DiagnosticCode::Ap2060,
                                    format!(
                                        "NamedTuple index must be an integer constant in -{}..{}",
                                        elems.len(),
                                        elems.len()
                                    ),
                                    expr_span(expr),
                                );
                                Type::Error
                            }
                        }
                    }
                    Type::Class { name, args } if self.is_typed_dict(&name) => self
                        .typed_dict_key_type(&name, &args, index, expr_span(expr))
                        .unwrap_or(Type::Error),
                    Type::Union(members)
                        if members.iter().all(|member| {
                            matches!(member, Type::Class { name, .. } if self.is_typed_dict(name))
                        }) =>
                    {
                        let values = members
                            .iter()
                            .map(|member| {
                                let Type::Class { name, args } = member else {
                                    unreachable!("guarded TypedDict union")
                                };
                                self.typed_dict_key_type(name, args, index, expr_span(expr))
                                    .unwrap_or(Type::Error)
                            })
                            .collect::<Vec<_>>();
                        self.collapse_types(values).unwrap_or(Type::Error)
                    }
                    Type::Error => Type::Error,
                    other => {
                        self.err(
                            DiagnosticCode::Ap2060,
                            format!("cannot subscript a value of type {}", other.display_controlled(self.work.as_ref())),
                            expr_span(expr),
                        );
                        Type::Error
                    }
                }
            }
            Expr::List { elements, .. } => {
                let elem_ty = self.check_common_type(elements);
                Type::List(Box::new(elem_ty))
            }
            Expr::Set { elements, .. } => {
                let mut first = None;
                for element in elements {
                    let actual = self.check_expr(element);
                    self.check_set_element_type(&actual, expr_span(element));
                    if let Some(expected) = &first {
                        if !self.ty_accepts(expected, &actual)
                            || !self.ty_accepts(&actual, expected)
                        {
                            self.err(
                                DiagnosticCode::Ap2010,
                                format!(
                                    "set element has type {}, expected {}",
                                    actual.display(),
                                    expected.display()
                                ),
                                expr_span(element),
                            );
                        }
                    } else {
                        first = Some(actual);
                    }
                }
                Type::Set(Box::new(first.unwrap_or(Type::Error)))
            }
            Expr::ListComp {
                element, clauses, ..
            } => self.check_comprehension(None, element, clauses, false),
            Expr::SetComp {
                element, clauses, ..
            } => self.check_comprehension(None, element, clauses, true),
            Expr::DictComp {
                key,
                value,
                clauses,
                ..
            } => self.check_comprehension(Some(key), value, clauses, false),
            Expr::Slice { .. } => Type::Error,
            Expr::Tuple { elements, .. } => {
                // A tuple literal is a product: one type per position.
                let elems = elements.iter().map(|e| self.check_expr(e)).collect();
                Type::Tuple(elems)
            }
            Expr::Dict { entries, .. } => {
                let mut kt = None;
                let mut vt = None;
                for (k, v) in entries {
                    let kk = self.check_expr(k);
                    let vv = self.check_expr(v);
                    kt = Some(match kt {
                        None => kk,
                        Some(prev) if prev == kk => prev,
                        Some(prev) => self.union_of(prev, kk),
                    });
                    vt = Some(match vt {
                        None => vv,
                        Some(prev) if prev == vv => prev,
                        Some(prev) => self.union_of(prev, vv),
                    });
                }
                Type::Dict(
                    Box::new(kt.unwrap_or(Type::Error)),
                    Box::new(vt.unwrap_or(Type::Error)),
                )
            }
            Expr::Unary {
                op, expr: inner, ..
            } => {
                let inner_ty = self.check_expr(inner);
                let operation_ty = self.alias_value_view(&inner_ty);
                match op {
                    UnaryOp::Neg => match base_of(&operation_ty, self.work.as_ref()) {
                        Type::Int => Type::Int,
                        Type::Float => Type::Float,
                        Type::Error => Type::Error,
                        _ => {
                            self.err(
                                DiagnosticCode::Ap2050,
                                format!(
                                    "cannot negate a value of type {}",
                                    inner_ty.display_controlled(self.work.as_ref())
                                ),
                                expr_span(expr),
                            );
                            Type::Error
                        }
                    },
                    UnaryOp::Not => Type::Bool,
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let l = self.check_expr(left);
                let r = self.check_expr(right);
                self.check_binary(*op, l, r, expr_span(expr))
            }
            Expr::BoolOp {
                op, left, right, ..
            } => {
                // Short-circuit evaluation: right runs under views implied
                // by left's outcome (`and` → left's true side, `or` → left's
                // false side). Views push before checking right and pop after.
                let l = self.check_expr(left);
                let views = self.boolop_short_circuit_views(op, left);
                for (n, v) in &views {
                    self.narrows.push((n.clone(), v.clone()));
                }
                let r = self.check_expr(right);
                self.remove_temporary_views(&views);
                self.union_of(l, r)
            }
            Expr::Compare {
                op, left, right, ..
            } => {
                let l = self.check_expr(left);
                let r = self.check_expr(right);
                self.check_comparison_types(*op, l, r, expr_span(expr))
            }
            Expr::CompareChain { first, rest, .. } => {
                let mut left = self.check_expr(first);
                for (index, (op, right)) in rest.iter().enumerate() {
                    let before = if index == 0 {
                        None
                    } else {
                        Some(self.narrows.clone())
                    };
                    let r = self.check_expr(right);
                    self.check_comparison_types(*op, left, r.clone(), expr_span(right));
                    if let Some(before) = before {
                        self.narrows.retain(|fact| before.contains(fact));
                    }
                    left = r;
                }
                Type::Bool
            }
            Expr::IfExp {
                cond, then, else_, ..
            } => {
                self.check_expr(cond);
                // The two operands sit under opposite sides of the
                // condition, so a none-test narrows each of them.
                // The chosen operand sits under the condition's true side
                // (an `and` chain refines every conjunct); the fallback
                // operand under the false side of a simple none-test only.
                let then_views = self.true_side_views(cond);
                let t = if then_views.is_empty() {
                    self.check_expr(then)
                } else {
                    for (n, v) in &then_views {
                        self.narrows.push((n.clone(), v.clone()));
                    }
                    let t = self.check_expr(then);
                    self.remove_temporary_views(&then_views);
                    t
                };
                let else_views = self.false_side_views(cond);
                let e = if else_views.is_empty() {
                    self.check_expr(else_)
                } else {
                    for (n, v) in &else_views {
                        self.narrows.push((n.clone(), v.clone()));
                    }
                    let e = self.check_expr(else_);
                    self.remove_temporary_views(&else_views);
                    e
                };
                if t == e {
                    t
                } else {
                    self.union_of(t, e)
                }
            }
            Expr::Lambda { params, body, .. } => {
                for p in params {
                    if let Some(default) = &p.default {
                        self.check_expr(default);
                    }
                }
                self.push_scope();
                let param_types = params
                    .iter()
                    .map(|p| self.resolve_opt_type(&p.annotation))
                    .collect::<Vec<_>>();
                for (p, t) in params.iter().zip(&param_types) {
                    let body_ty = match p.kind {
                        ParamKind::VarPositional => Type::VarTuple(Box::new(t.clone())),
                        ParamKind::VarKeyword => {
                            Type::Dict(Box::new(Type::Str), Box::new(t.clone()))
                        }
                        _ => t.clone(),
                    };
                    self.bind(&p.name, body_ty.clone());
                    self.record_binding(&p.name, p.span, body_ty.clone());
                    self.expr_types.insert(p.span, body_ty);
                }
                let ret = self.check_expr(body);
                self.pop_scope();
                Type::Callable {
                    params: Some(
                        params
                            .iter()
                            .zip(param_types)
                            .map(|(p, ty)| CallableParam::from_decl(p, ty))
                            .collect(),
                    ),
                    ret: Box::new(ret),
                }
            }
            Expr::Ellipsis { .. } => Type::Error,
        }
    }

    /// A method signature viewed through an instantiated receiver
    /// (`Box[int].get`): declared type parameters are replaced by the
    /// receiver's arguments. Arity mismatch — only possible inside the
    /// declaring body, where members are read unsubstituted — leaves the
    /// signature untouched.
    fn subst_sig(&self, sig: &FunctionSig, info: &ClassInfo, type_args: &[Type]) -> FunctionSig {
        Self::subst_sig_controlled(sig, info, type_args, self.work.as_ref())
    }

    fn subst_sig_controlled(
        sig: &FunctionSig,
        info: &ClassInfo,
        type_args: &[Type],
        work: Option<&WorkControl>,
    ) -> FunctionSig {
        if info.type_params.is_empty() || info.type_params.len() != type_args.len() {
            return sig.clone();
        }
        let map: HashMap<&str, &Type> = info
            .type_params
            .iter()
            .zip(type_args.iter())
            .map(|(p, t)| (p.as_str(), t))
            .collect();
        FunctionSig {
            params: sig
                .params
                .iter()
                .map(|t| t.subst_controlled(&map, work))
                .collect(),
            return_type: sig.return_type.subst_controlled(&map, work),
            // The parameters are bound in this view; no Vars remain to unify.
            type_params: Vec::new(),
            variadic: sig.variadic,
        }
    }

    /// A field type viewed through an instantiated receiver (same rules as
    /// `subst_sig`).
    fn subst_field(&self, ty: &Type, info: &ClassInfo, type_args: &[Type]) -> Type {
        Self::subst_field_controlled(ty, info, type_args, self.work.as_ref())
    }

    fn subst_field_controlled(
        ty: &Type,
        info: &ClassInfo,
        type_args: &[Type],
        work: Option<&WorkControl>,
    ) -> Type {
        if info.type_params.is_empty() || info.type_params.len() != type_args.len() {
            return ty.clone();
        }
        let map: HashMap<&str, &Type> = info
            .type_params
            .iter()
            .zip(type_args.iter())
            .map(|(p, t)| (p.as_str(), t))
            .collect();
        ty.subst_controlled(&map, work)
    }

    fn check_attribute(&mut self, obj: &Expr, name: &str, span: Span) -> Type {
        // `self.value`: resolve against the current class's members.
        if let Expr::Name { name: n, .. } = obj {
            if n == "self" {
                // An active narrowing view of the field wins over its
                // declared type (inside `if self.value != None:` ...).
                let place = Place::Field {
                    base: Box::new(Place::Local("self".into())),
                    field: name.into(),
                };
                if let Some((_, ty)) = self
                    .narrows
                    .iter()
                    .rev()
                    .find(|(active, _)| active == &place)
                {
                    return ty.clone();
                }
                if let Some(top) = self.class_stack.last() {
                    if let Some((ty, _)) = top.fields.get(name) {
                        return strip_classvar(ty).clone();
                    }
                    if let Some(sig) = top.methods.get(name) {
                        return Type::Callable {
                            params: Some(method_params(sig)),
                            ret: Box::new(sig.return_type.clone()),
                        };
                    }
                    self.err(
                        DiagnosticCode::Ap2040,
                        format!("unknown field '{name}' on self"),
                        span,
                    );
                    return Type::Error;
                }
                self.err(
                    DiagnosticCode::Ap2001,
                    format!("cannot resolve attribute '{name}' on 'self' outside a class"),
                    span,
                );
                return Type::Error;
            }
        }
        // Instance members: `p.field`, `p.method`.
        let checked_obj = self.check_expr(obj);
        let obj_ty = self.alias_value_view(&checked_obj);
        let attribute_expr = Expr::Attribute {
            obj: Box::new(obj.clone()),
            name: name.into(),
            span,
        };
        if let Some(place) = self.place_from_expr(&attribute_expr) {
            if let Some(narrowed) = self.flow_type_of_place(&place) {
                return narrowed;
            }
        }
        match obj_ty {
            Type::Module(module) => {
                let ty = self
                    .module_members
                    .get(&module)
                    .and_then(|members| members.get(name))
                    .cloned();
                match ty {
                    Some(ty) => ty,
                    None => {
                        self.err(
                            DiagnosticCode::Ap2040,
                            format!("module '{module}' does not export '{name}'"),
                            span,
                        );
                        Type::Error
                    }
                }
            }
            Type::ClassObject(instance) => match *instance {
                Type::Class {
                    name: cname,
                    args: type_args,
                } => match self.classes.get(&cname) {
                    Some(info) if info.is_enum => match info.enum_members.get(name) {
                        Some(canonical) => Type::EnumMember {
                            owner: cname.clone(),
                            member: canonical.clone(),
                        },
                        None => {
                            self.err(
                                DiagnosticCode::Ap2040,
                                format!("unknown enum member '{name}' on '{cname}'"),
                                span,
                            );
                            Type::Error
                        }
                    },
                    Some(info) => match info.fields.get(name) {
                        Some((ty, _)) if matches!(ty, Type::ClassVar(_)) => {
                            strip_classvar(&self.subst_field(ty, info, &type_args)).clone()
                        }
                        Some(_) => {
                            self.err(
                                DiagnosticCode::Ap2040,
                                format!(
                                    "cannot read instance field '{name}' through class object '{cname}'"
                                ),
                                span,
                            );
                            Type::Error
                        }
                        None if info.methods.contains_key(name) => {
                            let sig = self.subst_sig(&info.methods[name], info, &type_args);
                            Type::Callable {
                                params: Some(sig.params),
                                ret: Box::new(sig.return_type),
                            }
                        }
                        None => {
                            self.err(
                                DiagnosticCode::Ap2040,
                                format!("unknown class member '{name}' on '{cname}'"),
                                span,
                            );
                            Type::Error
                        }
                    },
                    None => Type::Error,
                },
                _ => Type::Error,
            },
            Type::Class {
                name: cname,
                args: type_args,
            } => match self.classes.get(&cname) {
                Some(info) => {
                    if info.is_enum {
                        let detail = if info.enum_members.contains_key(name) {
                            "enum members are accessible only through the enum class"
                        } else {
                            "enum reflection and custom members are outside the M25 profile"
                        };
                        self.err(
                            DiagnosticCode::Ap2040,
                            format!("cannot access '{name}' on enum value '{cname}': {detail}"),
                            span,
                        );
                        return Type::Error;
                    }
                    if info.is_typed_dict {
                        self.err(
                            DiagnosticCode::Ap2040,
                            format!("TypedDict '{cname}' has keys, not attribute member '{name}'"),
                            span,
                        );
                        return Type::Error;
                    }
                    if let Some((ty, _)) = info.fields.get(name) {
                        return strip_classvar(&self.subst_field(ty, info, &type_args)).clone();
                    }
                    if let Some(sig) = info.methods.get(name) {
                        let view = self.subst_sig(sig, info, &type_args);
                        return Type::Callable {
                            params: Some(method_params(&view)),
                            ret: Box::new(view.return_type.clone()),
                        };
                    }
                    self.err(
                        DiagnosticCode::Ap2040,
                        format!("unknown member '{name}' on '{cname}'"),
                        span,
                    );
                    Type::Error
                }
                None => {
                    self.err(
                        DiagnosticCode::Ap2001,
                        format!("cannot resolve attribute '{name}' on unknown class '{cname}'"),
                        span,
                    );
                    Type::Error
                }
            },
            // An already-reported unresolved object: no additional diagnostic.
            Type::Error => Type::Error,
            other => {
                self.err(
                    DiagnosticCode::Ap2001,
                    format!(
                        "cannot resolve attribute '{name}' statically on {}",
                        other.display_controlled(self.work.as_ref())
                    ),
                    span,
                );
                Type::Error
            }
        }
    }

    /// A call: dispatch on the callee shape (name, `self.method`,
    /// `instance.method`) and resolve.
    fn check_call_expr(&mut self, callee: &Expr, args: &[CallArg], span: Span) -> Type {
        let result = self.check_call_expr_dispatch(callee, args, span);
        if matches!(callee, Expr::Name { name, .. } if name == "isinstance")
            && self.is_exact_builtin_name("isinstance")
        {
            if let (
                Some(CallArg::Positional { value, .. }),
                Some(CallArg::Positional {
                    value: target_expr, ..
                }),
            ) = (args.first(), args.get(1))
            {
                if let (Some(place), Some(target)) = (
                    self.place_from_expr(value),
                    self.runtime_type_from_expr(target_expr),
                ) {
                    if self.flow_type_of_place(&place).is_some_and(|current| {
                        self.unsafe_runtime_protocol_narrowing(&current, &target)
                    }) {
                        self.err(
                            DiagnosticCode::Ap2032,
                            "runtime protocol test checks member presence, not member types".into(),
                            span,
                        );
                    }
                }
            }
        }
        if !self.call_is_known_read_only(callee) {
            self.invalidate_heap_observations();
            if let Expr::Attribute { obj, .. } = callee {
                if let Some(place) = self.place_from_expr(obj) {
                    if self
                        .flow_type_of_place(&place)
                        .is_some_and(|ty| self.type_may_be_mutable(&ty))
                    {
                        self.invalidate_dependents(&place);
                    }
                }
            }
            for argument in args {
                if let Some(place) = self.place_from_expr(argument.value()) {
                    if self
                        .flow_type_of_place(&place)
                        .is_some_and(|ty| self.type_may_be_mutable(&ty))
                    {
                        self.invalidate_dependents(&place);
                    }
                }
            }
        }
        result
    }

    fn call_is_known_read_only(&self, callee: &Expr) -> bool {
        let Expr::Name { name, .. } = callee else {
            return false;
        };
        if !matches!(
            name.as_str(),
            "print" | "repr" | "hasattr" | "len" | "get" | "has" | "keys" | "isinstance" | "set"
        ) {
            return false;
        }
        self.is_exact_builtin_name(name)
    }

    fn is_exact_builtin_name(&self, name: &str) -> bool {
        if self.module_fns.contains_key(name)
            || self.class_names.contains(name)
            || self.locals_in_scope.contains(name)
            || self
                .scopes
                .iter()
                .any(|scope| scope.names.contains_key(name))
        {
            return false;
        }
        let seeded = builtin_bindings()
            .into_iter()
            .find(|(builtin, _)| *builtin == name)
            .map(|(_, ty)| ty);
        self.module
            .get(name)
            .is_some_and(|bound| seeded.as_ref().is_some_and(|seed| seed == bound))
    }

    /// Internal builtin bindings use `Error` placeholders because their
    /// result depends on argument types. When such a builtin is used as a
    /// first-class value, validate the contextual Callable instead of
    /// allowing those recovery placeholders to satisfy an arbitrary
    /// signature. `len` is the currently admitted finite first-class case;
    /// other dependent builtins stay direct-call-only until an equally exact
    /// contextual rule is specified for them.
    fn contextual_builtin_callable_compatible(&self, expr: &Expr, expected: &Type) -> Option<bool> {
        let Expr::Name { name, .. } = expr else {
            return None;
        };
        if !self.is_exact_builtin_name(name) {
            return None;
        }
        let seeded = self.module.get(name)?;
        if !seeded.contains_error_controlled(self.work.as_ref()) {
            return None;
        }
        let Type::Callable {
            params: Some(params),
            ret,
        } = expected
        else {
            return Some(false);
        };
        let compatible = match name.as_str() {
            "len" => {
                params.len() == 1
                    && matches!(
                        params[0].kind,
                        ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
                    )
                    && self.type_has_builtin_len(&params[0].ty)
                    && self.ty_accepts(ret, &Type::Int)
            }
            _ => false,
        };
        Some(compatible)
    }

    fn type_has_builtin_len(&self, ty: &Type) -> bool {
        if !self.checkpoint() {
            return false;
        }
        match self.alias_value_view(ty) {
            Type::Str
            | Type::List(_)
            | Type::Set(_)
            | Type::Dict(_, _)
            | Type::Tuple(_)
            | Type::VarTuple(_) => true,
            Type::Class { name, .. } => self.is_named_tuple(&name),
            Type::Union(members) => members
                .iter()
                .all(|member| self.type_has_builtin_len(member)),
            _ => false,
        }
    }

    // Runtime type names are recognized only as special isinstance targets;
    // they are not ordinary values in this subset's builtin binding table.
    fn is_unshadowed_runtime_type_name(&self, name: &str) -> bool {
        !self.module_fns.contains_key(name)
            && !self.class_names.contains(name)
            && !self.locals_in_scope.contains(name)
            && !self
                .scopes
                .iter()
                .any(|scope| scope.names.contains_key(name))
            && !self.module.names.contains_key(name)
    }

    fn type_may_be_mutable(&self, ty: &Type) -> bool {
        if !self.checkpoint() {
            return false;
        }
        match self.alias_value_view(ty) {
            Type::List(_) | Type::Set(_) | Type::Dict(_, _) => true,
            Type::Tuple(items) => items.iter().any(|item| self.type_may_be_mutable(item)),
            Type::Class { name, .. } => self.classes.get(&name).is_none_or(|info| !info.is_enum),
            Type::Union(members) => members
                .iter()
                .any(|member| self.type_may_be_mutable(member)),
            _ => false,
        }
    }

    fn check_call_expr_dispatch(&mut self, callee: &Expr, args: &[CallArg], span: Span) -> Type {
        match callee {
            Expr::Name {
                name,
                span: callee_span,
            } => {
                // Record the callee's own type (a Callable, or a class for
                // instantiation) so hovering over the name resolves.
                let names_a_class = matches!(self.lookup(name), Some(Type::ClassObject(_)));
                if !names_a_class {
                    if let Some(callee_ty) = self.lookup(name) {
                        self.expr_types.insert(*callee_span, callee_ty);
                    }
                }
                let ty = self.check_call_name(name, args, span);
                if names_a_class && matches!(ty, Type::Class { .. }) {
                    // An instantiation's result (`Box[int]`) refines the bare
                    // class record over the callee name itself.
                    self.expr_types.insert(*callee_span, ty.clone());
                }
                ty
            }
            Expr::Attribute {
                obj,
                name,
                span: callee_span,
            } => {
                if let Expr::Name { name: o, .. } = obj.as_ref() {
                    if o == "self" {
                        if let Some(top) = self.class_stack.last().cloned() {
                            return self.check_method_call(&top, &[], name, args, span);
                        }
                    }
                }
                let checked_obj = self.check_expr(obj);
                let obj_ty = self.alias_value_view(&checked_obj);
                if let Type::Set(element) = &obj_ty {
                    self.expr_types
                        .collection_methods
                        .insert(span.offset, CollectionReceiver::Set);
                    return self.check_set_method_call(element, name, args, *callee_span, span);
                }
                if let Type::Dict(key, value) = &obj_ty {
                    if matches!(
                        name.as_str(),
                        "get" | "pop" | "setdefault" | "copy" | "clear"
                    ) {
                        self.expr_types
                            .collection_methods
                            .insert(span.offset, CollectionReceiver::Dict);
                        return self.check_dict_method_call(
                            key,
                            value,
                            name,
                            args,
                            *callee_span,
                            span,
                        );
                    }
                }
                if let Type::List(element) = &obj_ty {
                    if name == "extend" {
                        self.expr_types
                            .collection_methods
                            .insert(span.offset, CollectionReceiver::List);
                        self.expr_types.insert(
                            *callee_span,
                            Type::Callable {
                                params: Some(vec![CallableParam {
                                    name: None,
                                    kind: ParamKind::PositionalOnly,
                                    ty: Type::Union(vec![
                                        Type::List(element.clone()),
                                        Type::VarTuple(element.clone()),
                                    ]),
                                    has_default: false,
                                }]),
                                ret: Box::new(Type::None),
                            },
                        );
                        return self.check_list_extend_call(element, args, span);
                    }
                    if name == "append" {
                        self.expr_types
                            .collection_methods
                            .insert(span.offset, CollectionReceiver::List);
                        let sig = FunctionSig {
                            params: vec![CallableParam {
                                name: None,
                                kind: ParamKind::PositionalOnly,
                                ty: (**element).clone(),
                                has_default: false,
                            }],
                            return_type: Type::None,
                            type_params: Vec::new(),
                            variadic: false,
                        };
                        self.expr_types.insert(
                            *callee_span,
                            Type::Callable {
                                params: Some(sig.params.clone()),
                                ret: Box::new(Type::None),
                            },
                        );
                        return self.check_call_sig(name, &sig, args, span);
                    }
                }
                if let Type::Class {
                    name: cname,
                    args: type_args,
                } = &obj_ty
                {
                    if let Some(info) = self.classes.get(cname).cloned() {
                        if info.is_typed_dict {
                            self.expr_types
                                .collection_methods
                                .insert(span.offset, CollectionReceiver::Dict);
                            return self
                                .check_typed_dict_method_call(&info, type_args, name, args, span);
                        }
                        return self.check_method_call(&info, type_args, name, args, span);
                    }
                }
                if let Type::Module(module) = obj_ty {
                    let member = self
                        .module_members
                        .get(&module)
                        .and_then(|members| members.get(name))
                        .cloned();
                    if let Some(member) = member {
                        self.expr_types.insert(*callee_span, member.clone());
                        match member {
                            Type::Callable { params, ret } => {
                                let sig = FunctionSig {
                                    variadic: params.is_none(),
                                    params: params.unwrap_or_default(),
                                    return_type: *ret,
                                    type_params: Vec::new(),
                                };
                                return self.check_call_sig(name, &sig, args, span);
                            }
                            Type::ClassObject(instance) => {
                                if let Type::Class { name, .. } = *instance {
                                    return self.check_instantiation(&name, args, span);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                self.err(
                    DiagnosticCode::Ap2001,
                    format!("cannot call attribute '{name}' on a non-instance"),
                    span,
                );
                Type::Error
            }
            Expr::Lambda { .. } => {
                // An immediately-invoked lambda is an ordinary callable
                // value. Its argument types supply context for otherwise
                // unannotated parameters before its body is checked.
                let checked_args = args
                    .iter()
                    .map(|argument| self.check_expr(argument.value()))
                    .collect::<Vec<_>>();
                let lam_ty = if let Expr::Lambda { params, .. } = callee {
                    if params.len() == args.len()
                        && params.iter().all(|param| param.default.is_none())
                        && args
                            .iter()
                            .all(|arg| matches!(arg, CallArg::Positional { .. }))
                    {
                        let expected = Type::Callable {
                            params: Some(
                                params
                                    .iter()
                                    .zip(&checked_args)
                                    .map(|(param, ty)| CallableParam::from_decl(param, ty.clone()))
                                    .collect(),
                            ),
                            ret: Box::new(Type::None),
                        };
                        self.check_expr_expected(callee, &expected)
                    } else {
                        self.check_expr(callee)
                    }
                } else {
                    unreachable!()
                };
                if let Type::Callable {
                    params: Some(ps),
                    ret,
                } = &lam_ty
                {
                    let sig = FunctionSig {
                        params: ps.clone(),
                        return_type: (**ret).clone(),
                        type_params: Vec::new(),
                        variadic: false,
                    };
                    return self.check_call_sig_with_types(
                        "<lambda>",
                        &sig,
                        args,
                        span,
                        Some(&checked_args),
                    );
                }
                self.err(
                    DiagnosticCode::Ap2001,
                    "cannot call a non-callable expression".to_string(),
                    span,
                );
                Type::Error
            }
            Expr::IfExp { .. } => {
                let callee_ty = self.check_expr(callee);
                if let Type::Callable {
                    params: Some(params),
                    ret,
                } = callee_ty
                {
                    let sig = FunctionSig {
                        params,
                        return_type: *ret,
                        type_params: Vec::new(),
                        variadic: false,
                    };
                    return self.check_call_sig("<conditional>", &sig, args, span);
                }
                self.err(
                    DiagnosticCode::Ap2001,
                    "conditional callee must have one checked callable signature".into(),
                    span,
                );
                Type::Error
            }
            Expr::Call { .. } | Expr::Subscript { .. } => {
                let callee_ty = self.check_expr(callee);
                if let Type::Callable {
                    params: Some(params),
                    ret,
                } = self.alias_value_view(&callee_ty)
                {
                    let sig = FunctionSig {
                        params,
                        return_type: *ret,
                        type_params: Vec::new(),
                        variadic: false,
                    };
                    return self.check_call_sig("<expression>", &sig, args, span);
                }
                self.err(
                    DiagnosticCode::Ap2001,
                    "cannot call a non-callable expression".into(),
                    span,
                );
                Type::Error
            }
            _ => {
                self.err(
                    DiagnosticCode::Ap2001,
                    "cannot call a non-callable expression".to_string(),
                    span,
                );
                Type::Error
            }
        }
    }

    fn check_dict_method_call(
        &mut self,
        key: &Type,
        value: &Type,
        method: &str,
        args: &[CallArg],
        callee_span: Span,
        span: Span,
    ) -> Type {
        let actual: Vec<_> = args
            .iter()
            .map(|arg| self.check_expr(arg.value()))
            .collect();
        let expected_arity = match method {
            "get" | "pop" | "setdefault" => 1..=2,
            "copy" | "clear" => 0..=0,
            _ => {
                self.err(
                    DiagnosticCode::Ap2030,
                    format!("unsupported dictionary method '{method}'"),
                    span,
                );
                return Type::Error;
            }
        };
        if !expected_arity.contains(&args.len())
            || args
                .iter()
                .any(|arg| !matches!(arg, CallArg::Positional { .. }))
        {
            self.err(
                DiagnosticCode::Ap2030,
                format!("invalid arguments for dictionary {method}"),
                span,
            );
        }
        if let Some(actual_key) = actual.first() {
            if !self.ty_accepts(key, actual_key) {
                self.err(
                    DiagnosticCode::Ap2031,
                    "dictionary method key type mismatch".into(),
                    span,
                );
            }
        }
        if method == "setdefault" {
            let default = actual.get(1).cloned().unwrap_or(Type::None);
            if !self.ty_accepts(value, &default) {
                self.err(
                    DiagnosticCode::Ap2031,
                    "dictionary default value type mismatch".into(),
                    span,
                );
            }
        }
        let result = match method {
            "get" => self.union_of(value.clone(), actual.get(1).cloned().unwrap_or(Type::None)),
            "pop" => actual.get(1).map_or_else(
                || value.clone(),
                |default| self.union_of(value.clone(), default.clone()),
            ),
            "setdefault" => value.clone(),
            "copy" => Type::Dict(Box::new(key.clone()), Box::new(value.clone())),
            "clear" => Type::None,
            _ => unreachable!(),
        };
        self.expr_types.insert(
            callee_span,
            Type::Callable {
                params: Some(
                    actual
                        .iter()
                        .map(|ty| CallableParam {
                            name: None,
                            kind: ParamKind::PositionalOnly,
                            ty: ty.clone(),
                            has_default: false,
                        })
                        .collect(),
                ),
                ret: Box::new(result.clone()),
            },
        );
        result
    }

    fn check_set_method_call(
        &mut self,
        element: &Type,
        method: &str,
        args: &[CallArg],
        callee_span: Span,
        span: Span,
    ) -> Type {
        let (arity, result, iterable_arg) = match method {
            "add" | "discard" | "remove" => (1, Type::None, false),
            "pop" => (0, element.clone(), false),
            "clear" => (0, Type::None, false),
            "copy" => (0, Type::Set(Box::new(element.clone())), false),
            "update"
            | "intersection_update"
            | "difference_update"
            | "symmetric_difference_update" => (1, Type::None, true),
            "union" | "intersection" | "difference" | "symmetric_difference" => {
                (1, Type::Set(Box::new(element.clone())), true)
            }
            "issubset" | "issuperset" | "isdisjoint" => (1, Type::Bool, true),
            _ => {
                for arg in args {
                    self.check_expr(arg.value());
                }
                self.err(
                    DiagnosticCode::Ap2001,
                    format!("unknown set method '{method}'"),
                    span,
                );
                return Type::Error;
            }
        };
        self.expr_types.insert(
            callee_span,
            Type::Callable {
                params: Some(if arity == 0 {
                    vec![]
                } else {
                    vec![CallableParam::anonymous(if iterable_arg {
                        Type::Set(Box::new(element.clone()))
                    } else {
                        element.clone()
                    })]
                }),
                ret: Box::new(result.clone()),
            },
        );
        if args.len() != arity
            || args
                .iter()
                .any(|arg| !matches!(arg, CallArg::Positional { .. }))
        {
            for arg in args {
                self.check_expr(arg.value());
            }
            self.err(
                DiagnosticCode::Ap2030,
                format!("set.{method} expects {arity} positional argument(s)"),
                span,
            );
            return Type::Error;
        }
        if let Some(arg) = args.first() {
            let value = self.check_expr(arg.value());
            let actual = if iterable_arg {
                self.iterable_element_type(self.alias_value_view(&value), arg.span())
            } else {
                value
            };
            if !self.ty_accepts(element, &actual) || !self.ty_accepts(&actual, element) {
                self.err(
                    DiagnosticCode::Ap2010,
                    format!(
                        "set.{method} element has type {}, expected {}",
                        actual.display(),
                        element.display()
                    ),
                    arg.span(),
                );
            }
        }
        result
    }

    /// `list.extend` accepts a finite, statically typed list or tuple. Check
    /// its elements individually so a compatible element type can flow into
    /// the receiver without treating mutable lists as covariant values.
    fn check_list_extend_call(&mut self, element: &Type, args: &[CallArg], span: Span) -> Type {
        let mut positional = Vec::new();
        for argument in args {
            let value = self.check_expr(argument.value());
            match argument {
                CallArg::Positional { span, .. } => positional.push((value, *span)),
                CallArg::Starred { span, .. } => match value {
                    Type::Tuple(items) => {
                        positional.extend(items.into_iter().map(|item| (item, *span)));
                    }
                    Type::Error => {}
                    other => self.err(
                        DiagnosticCode::Ap1013,
                        format!(
                            "positional expansion requires a fixed tuple, found {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        *span,
                    ),
                },
                CallArg::Keyword { name, span, .. } => self.err(
                    DiagnosticCode::Ap2030,
                    format!("unexpected keyword argument '{name}' for 'extend'"),
                    *span,
                ),
                CallArg::KwStarred { span, .. } => self.err(
                    DiagnosticCode::Ap2030,
                    "'extend' accepts one positional argument".to_string(),
                    *span,
                ),
            }
        }
        if positional.is_empty() {
            self.err(
                DiagnosticCode::Ap2030,
                "missing required argument '<positional>' for 'extend'".to_string(),
                span,
            );
            return Type::None;
        }
        if positional.len() > 1 {
            for (_, argument_span) in positional.iter().skip(1) {
                self.err(
                    DiagnosticCode::Ap2030,
                    "too many positional arguments for 'extend'".to_string(),
                    *argument_span,
                );
            }
            return Type::None;
        }
        let (argument, argument_span) = &positional[0];
        let items = match self.alias_value_view(argument) {
            Type::List(item) | Type::VarTuple(item) => vec![*item],
            Type::Tuple(items) => items,
            Type::Error => return Type::None,
            other => {
                self.err(
                    DiagnosticCode::Ap2031,
                    format!(
                        "argument to 'extend' requires a statically typed list or tuple, found {}",
                        other.display_controlled(self.work.as_ref())
                    ),
                    *argument_span,
                );
                return Type::None;
            }
        };
        for item in items {
            if !self.ty_accepts(element, &item) {
                self.err(
                    DiagnosticCode::Ap2031,
                    format!(
                        "'extend' item has type {}, expected {}",
                        item.display_controlled(self.work.as_ref()),
                        element.display_controlled(self.work.as_ref())
                    ),
                    *argument_span,
                );
            }
        }
        Type::None
    }

    fn check_method_call(
        &mut self,
        class: &ClassInfo,
        type_args: &[Type],
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Type {
        match class.methods.get(method) {
            Some(sig) => {
                let view = self.subst_sig(sig, class, type_args);
                let mut sig = view;
                if !sig.params.is_empty() {
                    sig.params.remove(0); // drop `self`
                }
                let result = self.check_call_sig(method, &sig, args, span);
                if let Some(call) = self
                    .expr_types
                    .calls
                    .last_mut()
                    .filter(|call| call.call_site == span)
                {
                    let defining_module = class.name.rsplit_once("::").map_or_else(
                        || self.module_id.clone(),
                        |(module, _)| ModuleId::new(module),
                    );
                    call.declaration =
                        DeclId::new(defining_module, format!("{}.{}", class.name, method));
                    let mut arguments = type_args.to_vec();
                    arguments.extend(call.type_arguments.clone());
                    call.type_arguments = arguments;
                }
                result
            }
            None => {
                self.err(
                    DiagnosticCode::Ap2001,
                    format!("unresolved method '{method}'"),
                    span,
                );
                Type::Error
            }
        }
    }

    /// Finite mapping operations for TypedDict values. Keys remain literal so
    /// every result and mutation can be checked against the declared shape.
    fn check_typed_dict_method_call(
        &mut self,
        class: &ClassInfo,
        type_args: &[Type],
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Type {
        let positional = args
            .iter()
            .all(|argument| matches!(argument, CallArg::Positional { .. }));
        if !positional {
            self.err(
                DiagnosticCode::Ap2030,
                format!("TypedDict method '{method}' accepts positional arguments only"),
                span,
            );
        }
        let key = args.first().and_then(|argument| match argument.value() {
            Expr::Str { value, .. } => Some(value.clone()),
            _ => None,
        });
        let field_type = key.as_ref().and_then(|key| {
            class
                .fields
                .get(key)
                .map(|(ty, _)| self.subst_field(ty, class, type_args))
        });
        match method {
            "get" if matches!(args.len(), 1 | 2) => {
                self.check_expr(args[0].value());
                let default = args
                    .get(1)
                    .map(|argument| self.check_expr(argument.value()));
                let Some(key) = key else {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!("TypedDict '{}' key must be a string literal", class.name),
                        span,
                    );
                    return Type::Error;
                };
                let Some(field) = field_type else {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!("TypedDict '{}' has no key '{key}'", class.name),
                        span,
                    );
                    return Type::Error;
                };
                self.union_of(field, default.unwrap_or(Type::None))
            }
            "keys" if args.is_empty() => Type::List(Box::new(Type::Str)),
            "values" if args.is_empty() => {
                let mut value = Type::Never;
                let mut fields = class.fields.iter().collect::<Vec<_>>();
                fields.sort_by_key(|(name, _)| *name);
                for (_, (ty, _)) in fields {
                    value = self.union_of(value, self.subst_field(ty, class, type_args));
                }
                Type::List(Box::new(value))
            }
            "pop" if args.len() == 1 => {
                self.check_expr(args[0].value());
                let Some(key) = key else {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!("TypedDict '{}' key must be a string literal", class.name),
                        span,
                    );
                    return Type::Error;
                };
                let Some(field) = field_type else {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!("TypedDict '{}' has no key '{key}'", class.name),
                        span,
                    );
                    return Type::Error;
                };
                if class.required_fields.contains(&key) {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!("cannot pop required TypedDict key '{key}'"),
                        span,
                    );
                    Type::Error
                } else {
                    field
                }
            }
            "setdefault" if args.len() == 2 => {
                self.check_expr(args[0].value());
                let default = self.check_expr(args[1].value());
                let Some(key) = key else {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!("TypedDict '{}' key must be a string literal", class.name),
                        span,
                    );
                    return Type::Error;
                };
                let Some(field) = field_type else {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!("TypedDict '{}' has no key '{key}'", class.name),
                        span,
                    );
                    return Type::Error;
                };
                if class.required_fields.contains(&key) || !self.ty_accepts(&field, &default) {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!("invalid default for optional TypedDict key '{key}'"),
                        span,
                    );
                    Type::Error
                } else {
                    field
                }
            }
            "clear" if args.is_empty() => {
                self.err(
                    DiagnosticCode::Ap2031,
                    format!("cannot clear TypedDict '{}'", class.name),
                    span,
                );
                Type::Error
            }
            _ => {
                for argument in args {
                    self.check_expr(argument.value());
                }
                self.err(
                    DiagnosticCode::Ap2030,
                    format!("unsupported TypedDict method call '{method}'"),
                    span,
                );
                Type::Error
            }
        }
    }

    fn check_call_name(&mut self, name: &str, args: &[CallArg], span: Span) -> Type {
        // Bare-name method call within a class: `area()`.
        if let Some(top) = self.class_stack.last() {
            if let Some(sig) = top.methods.get(name).cloned() {
                let mut sig = sig;
                if !sig.params.is_empty() {
                    sig.params.remove(0); // drop `self`
                }
                return self.check_call_sig(name, &sig, args, span);
            }
        }
        // Module-level functions shadow builtins of the same name.
        if let Some(sig) = self.module_fns.get(name).cloned() {
            return self.check_call_sig(name, &sig, args, span);
        }
        // Builtins: the checked runtime surface, typed against the VM's
        // actual behavior (argument-aware: `pop(xs)` yields xs's element
        // type, `get` may miss, ...). Skipped when user code rebinds the
        // name in a local scope or over its module-scope seed.
        let locally_rebound = self.scopes.iter().any(|s| s.names.contains_key(name));
        if !locally_rebound && is_builtin_name(name) {
            let seeded = builtin_bindings()
                .into_iter()
                .find(|(n, _)| *n == name)
                .map(|(_, ty)| ty);
            let still_seed = self
                .module
                .get(name)
                .is_none_or(|bound| seeded.as_ref().is_some_and(|seed| seed == bound));
            if still_seed {
                return self.check_builtin_call(name, args, span);
            }
        }
        if !locally_rebound
            && (is_exception_name(name) || name == "object")
            && self.is_exact_builtin_name(name)
        {
            let valid_arity = if name == "object" {
                args.is_empty()
            } else {
                args.len() <= 1
            };
            if !valid_arity
                || args
                    .iter()
                    .any(|arg| !matches!(arg, CallArg::Positional { .. }))
            {
                self.err(
                    DiagnosticCode::Ap2030,
                    format!(
                        "'{name}' accepts {} positional argument(s)",
                        if name == "object" {
                            "zero"
                        } else {
                            "at most one"
                        }
                    ),
                    span,
                );
            }
            for arg in args {
                let actual = self.check_expr(arg.value());
                if name != "object" && !self.ty_accepts(&Type::Str, &actual) {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!("'{name}' message must be str"),
                        expr_span(arg.value()),
                    );
                }
            }
            return Type::Class {
                name: name.into(),
                args: vec![],
            };
        }
        // Class instantiation: `C(args)`.
        if self.class_names.contains(name) {
            if let Some(Type::ClassObject(instance)) = self.effective_lookup(name) {
                if let Type::Class { name: cname, .. } = *instance {
                    return self.check_instantiation(&cname, args, span);
                }
            }
        }
        // A variable annotated as `type[C]` is callable as the represented
        // class object and constructs `C` through the same binder.
        if let Some(Type::ClassObject(instance)) = self.effective_lookup(name) {
            if let Type::Class { name: cname, .. } = *instance {
                return self.check_instantiation(&cname, args, span);
            }
        }
        // A class-typed value with a `__call__` member is a callable instance,
        // including callback protocols.
        if let Some(Type::Class {
            name: cname,
            args: type_args,
        }) = self.effective_lookup(name)
        {
            if let Some(info) = self.classes.get(&cname).cloned() {
                if info.methods.contains_key("__call__") {
                    return self.check_method_call(&info, &type_args, "__call__", args, span);
                }
            }
        }
        let sig = match self.effective_lookup(name) {
            Some(Type::Callable { params, ret }) => {
                let variadic = params.is_none();
                let unwrapped = params.unwrap_or_default();
                // A generic function reached through a variable binding
                // carries its parameters only as `Var`s inside the types.
                let mut type_params = Vec::new();
                for p in &unwrapped {
                    collect_vars(&p.ty, &mut type_params, self.work.as_ref());
                }
                collect_vars(&ret, &mut type_params, self.work.as_ref());
                // Parameters from the enclosing generic function are already
                // fixed for this body. A Callable[[T], U] parameter is not a
                // fresh generic function whose T and U must be inferred at
                // each invocation.
                if self
                    .scopes
                    .iter()
                    .any(|scope| scope.names.contains_key(name))
                {
                    type_params.retain(|param| !self.active_type_params.contains(param));
                }
                FunctionSig {
                    params: unwrapped,
                    return_type: *ret,
                    type_params,
                    // `Callable[..., R]`: params unspecified — lenient arity.
                    variadic,
                }
            }
            Some(_) | None => {
                self.err(
                    DiagnosticCode::Ap2001,
                    format!("unresolved callable '{name}'"),
                    span,
                );
                return Type::Error;
            }
        };
        self.check_call_sig(name, &sig, args, span)
    }

    /// `C(args)` — construct an instance, checking against `__init__` (with
    /// `self` excluded). A class without `__init__` takes zero arguments.
    /// Check `value` as a construction pinned by an expected instance type
    /// (`b: Box[int] = Box(None)`): the annotation's arguments substitute
    /// into `__init__` first, so constructor arguments are checked against
    /// the *pinned* member types rather than solving the class's parameters
    /// from arguments that may bind nothing (`None`) or bind them wrongly.
    /// Returns `None` when `value` is not such a construction and the caller
    /// falls back to ordinary expression checking.
    fn check_construction_pinned(&mut self, value: &Expr, expected: &Type) -> Option<Type> {
        let (callee, args, span) = match value {
            Expr::Call { callee, args, span } => (callee, args, *span),
            _ => return None,
        };
        let Expr::Name { name, .. } = callee.as_ref() else {
            return None;
        };
        let Type::Class {
            name: expected_name,
            args: expected_args,
        } = expected
        else {
            return None;
        };
        if expected_args.is_empty() || expected_args.iter().any(|t| matches!(t, Type::Error)) {
            return None;
        }
        // The callee must still resolve to that same class here.
        if !matches!(
            self.effective_lookup(name),
            Some(Type::ClassObject(instance))
                if matches!(instance.as_ref(), Type::Class { name: cname, .. } if cname == expected_name)
        ) {
            return None;
        }
        let info = self.classes.get(expected_name).cloned()?;
        if info.type_params.len() != expected_args.len() {
            return None;
        }
        let sig_src = info.methods.get("__init__")?.clone();
        let mut sig = sig_src;
        if !sig.params.is_empty() {
            sig.params.remove(0); // drop `self`
        }
        let map: HashMap<&str, &Type> = info
            .type_params
            .iter()
            .zip(expected_args.iter())
            .map(|(p, t)| (p.as_str(), t))
            .collect();
        sig.params = sig
            .params
            .iter()
            .map(|t| t.subst_controlled(&map, self.work.as_ref()))
            .collect();
        sig.return_type = sig.return_type.subst_controlled(&map, self.work.as_ref());
        sig.type_params = Vec::new(); // fully solved by the context
        self.check_call_sig(name, &sig, args, span);
        self.record_constructor_specialization(expected_name, span, Some(expected_args));
        // check_call_sig cleared `last_solved` (non-generic path); the
        // context's arguments are the constructed instance's arguments.
        let instance = Type::Class {
            name: expected_name.clone(),
            args: expected_args.clone(),
        };
        self.expr_types.insert(span, instance.clone());
        Some(instance)
    }

    fn check_instantiation(&mut self, class_name: &str, args: &[CallArg], span: Span) -> Type {
        if self.is_enum(class_name) {
            for argument in args {
                self.check_expr(argument.value());
            }
            self.err(
                DiagnosticCode::Ap2001,
                format!("enum lookup construction '{class_name}(...)' is outside the M25 profile"),
                span,
            );
            return Type::Error;
        }
        if self.is_typed_dict(class_name) {
            return self.check_typed_dict_construction(class_name, args, span);
        }
        if self.is_named_tuple(class_name) {
            return self.check_named_tuple_construction(class_name, args, span);
        }
        if self.is_protocol(class_name) {
            self.err(
                DiagnosticCode::Ap2001,
                format!("cannot instantiate protocol '{class_name}'"),
                span,
            );
            return Type::Class {
                name: class_name.to_string(),
                args: Vec::new(),
            };
        }
        match self.classes.get(class_name).cloned() {
            Some(info) => match info.methods.get("__init__") {
                Some(sig_src) => {
                    let mut sig = sig_src.clone();
                    if !sig.params.is_empty() {
                        sig.params.remove(0); // drop `self`
                    }
                    // The constructor solves the class's own parameters; the
                    // instance records them as its type arguments.
                    sig.type_params = info.type_params.clone();
                    self.last_solved.clear();
                    self.check_call_sig(class_name, &sig, args, span);
                    self.record_constructor_specialization(class_name, span, None);
                    let instance = Type::Class {
                        name: class_name.to_string(),
                        args: std::mem::take(&mut self.last_solved),
                    };
                    // Hovering the construction shows the instantiated type
                    // (`Box[int]`, not the bare class of the callee record).
                    self.expr_types.insert(span, instance.clone());
                    return instance;
                }
                None => {
                    if !args.is_empty() {
                        self.err(
                            DiagnosticCode::Ap2030,
                            format!(
                                "'{class_name}' has no __init__; expected 0 arguments, got {}",
                                args.len()
                            ),
                            span,
                        );
                        for a in args {
                            self.check_expr(a.value());
                        }
                    }
                }
            },
            None => {
                self.err(
                    DiagnosticCode::Ap2001,
                    format!("cannot instantiate unknown class '{class_name}'"),
                    span,
                );
            }
        }
        Type::Class {
            name: class_name.to_string(),
            args: Vec::new(),
        }
    }

    fn record_constructor_specialization(
        &mut self,
        class_name: &str,
        span: Span,
        pinned_arguments: Option<&[Type]>,
    ) {
        if let Some(call) = self
            .expr_types
            .calls
            .last_mut()
            .filter(|call| call.call_site == span)
        {
            let defining_module = class_name.rsplit_once("::").map_or_else(
                || self.module_id.clone(),
                |(module, _)| ModuleId::new(module),
            );
            call.declaration = DeclId::new(defining_module, format!("{class_name}.__init__"));
            if let Some(arguments) = pinned_arguments {
                call.type_arguments = arguments.to_vec();
            }
        }
    }

    fn check_named_tuple_construction(
        &mut self,
        class_name: &str,
        args: &[CallArg],
        span: Span,
    ) -> Type {
        let Some(info) = self.classes.get(class_name).cloned() else {
            return Type::Error;
        };
        let params = info
            .field_order
            .iter()
            .filter_map(|field| {
                info.fields.get(field).map(|(ty, _)| CallableParam {
                    name: Some(field.clone()),
                    kind: ParamKind::PositionalOrKeyword,
                    ty: ty.clone(),
                    has_default: info.field_defaults.contains(field),
                })
            })
            .collect();
        let instance = Type::Class {
            name: class_name.to_string(),
            args: Vec::new(),
        };
        let sig = FunctionSig {
            params,
            return_type: instance.clone(),
            type_params: Vec::new(),
            variadic: false,
        };
        self.check_call_sig(class_name, &sig, args, span);
        self.expr_types.insert(span, instance.clone());
        instance
    }

    fn check_typed_dict_construction(
        &mut self,
        class_name: &str,
        args: &[CallArg],
        span: Span,
    ) -> Type {
        let Some(info) = self.classes.get(class_name).cloned() else {
            return Type::Error;
        };
        let mut fields = info.fields.iter().collect::<Vec<_>>();
        fields.sort_by_key(|(name, _)| *name);
        let params = fields
            .into_iter()
            .map(|(name, (ty, _))| CallableParam {
                name: Some(name.clone()),
                kind: ParamKind::KeywordOnly,
                ty: ty.clone(),
                has_default: !info.required_fields.contains(name),
            })
            .collect();
        let instance = Type::Class {
            name: class_name.to_string(),
            args: Vec::new(),
        };
        let sig = FunctionSig {
            params,
            return_type: instance.clone(),
            type_params: Vec::new(),
            variadic: false,
        };
        self.check_call_sig(class_name, &sig, args, span);
        instance
    }

    /// Builtin calls, typed to match the VM's runtime behavior:
    /// - `print(...)` variadic, returns `None`.
    /// - `len(c)` accepts str/list/dict, returns `int`.
    /// - `push(lst, v)` appends `v` (element-typed), returns `None`.
    /// - `pop(lst)` removes and yields the list's element type.
    /// - `get(d, k)` yields the value type unioned with `None` (missing key).
    /// - `has(c, x)` membership on list/dict/str, returns `bool`.
    /// - `keys(d)` yields `list[K]` for a `dict[K, V]`.
    fn check_builtin_call(&mut self, name: &str, args: &[CallArg], span: Span) -> Type {
        if name == "set" {
            return match args {
                [] => Type::Set(Box::new(Type::Error)),
                [CallArg::Positional { value, .. }] => {
                    let checked = self.check_expr(value);
                    let element = self.iterable_element_type(self.alias_value_view(&checked), span);
                    self.check_set_element_type(&element, span);
                    Type::Set(Box::new(element))
                }
                _ => {
                    for arg in args {
                        self.check_expr(arg.value());
                    }
                    self.err(
                        DiagnosticCode::Ap2030,
                        "'set' expects zero or one positional iterable".into(),
                        span,
                    );
                    Type::Error
                }
            };
        }
        let arity = match name {
            "print" => usize::MAX,
            "push" | "get" | "has" | "hasattr" | "isinstance" => 2,
            _ => 1,
        };
        if args.len() != arity && arity != usize::MAX {
            self.err(
                DiagnosticCode::Ap2030,
                format!("'{name}' expects {arity} argument(s), got {}", args.len()),
                span,
            );
            for a in args {
                self.check_expr(a.value());
            }
            return Type::Error;
        }
        if args
            .iter()
            .any(|a| !matches!(a, CallArg::Positional { .. }))
        {
            self.err(
                DiagnosticCode::Ap2030,
                format!("'{name}' accepts positional arguments only"),
                span,
            );
        }
        if name == "isinstance" {
            self.check_expr(args[0].value());
            if self.runtime_type_from_expr(args[1].value()).is_none() {
                self.err(
                    DiagnosticCode::Ap2031,
                    "second argument to 'isinstance' must be a concrete checked runtime type or tuple of types"
                        .into(),
                    args[1].span(),
                );
            }
            return Type::Bool;
        }
        let checked: Vec<Type> = args
            .iter()
            .map(|a| {
                let ty = self.check_expr(a.value());
                self.alias_value_view(&ty)
            })
            .collect();
        match name {
            "print" => Type::None,
            "repr" => Type::Str,
            "hasattr" => {
                if !self.ty_accepts(&Type::Str, &checked[1]) {
                    self.err(
                        DiagnosticCode::Ap2031,
                        "attribute name must be str".into(),
                        span,
                    );
                }
                Type::Bool
            }
            "len" => match &checked[0] {
                Type::Str | Type::List(_) | Type::Set(_) | Type::Dict(_, _) | Type::Error => {
                    Type::Int
                }
                Type::Tuple(_) | Type::VarTuple(_) => Type::Int,
                Type::Class { name, .. } if self.is_named_tuple(name) => Type::Int,
                other => {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "'len' has no length for {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            "push" => match &checked[0] {
                Type::List(elem) | Type::Final(elem) if self.ty_accepts(elem, &checked[1]) => {
                    Type::None
                }
                Type::List(elem) | Type::Final(elem) => {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "argument 1 to 'push' has type {}, expected {}",
                            checked[1].display_controlled(self.work.as_ref()),
                            elem.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
                other => {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "'push' requires a list, found {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            "pop" => match &checked[0] {
                Type::List(elem) => (**elem).clone(),
                Type::Final(inner) => (**inner).clone(),
                Type::Error => Type::Error,
                other => {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "'pop' requires a list, found {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            "get" => match (&checked[0], &checked[1]) {
                (Type::Dict(k, v), _) | (Type::Final(k), Type::Dict(_, v)) => {
                    if self.ty_accepts(k, &checked[1]) {
                        self.union_of((**v).clone(), Type::None)
                    } else {
                        self.err(
                            DiagnosticCode::Ap2060,
                            format!(
                                "'get' key has type {}, expected {}",
                                checked[1].display_controlled(self.work.as_ref()),
                                k.display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                        Type::Error
                    }
                }
                (Type::Error, _) | (_, Type::Error) => Type::Error,
                (other, _) => {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "'get' requires a dict, found {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            "has" => match &checked[0] {
                Type::Str => Type::Bool,
                Type::List(elem) | Type::Set(elem) => {
                    if self.ty_accepts(elem, &checked[1]) {
                        Type::Bool
                    } else {
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "argument 1 to 'has' has type {}, expected {}",
                                checked[1].display_controlled(self.work.as_ref()),
                                elem.display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                        Type::Error
                    }
                }
                Type::Dict(k, _) => {
                    if self.ty_accepts(k, &checked[1]) {
                        Type::Bool
                    } else {
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "argument 1 to 'has' has type {}, expected {}",
                                checked[1].display_controlled(self.work.as_ref()),
                                k.display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                        Type::Error
                    }
                }
                Type::Tuple(elems) => {
                    if elems
                        .iter()
                        .any(|element| self.ty_accepts(element, &checked[1]))
                    {
                        Type::Bool
                    } else {
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "argument 1 to 'has' has type {}, incompatible with tuple elements",
                                checked[1].display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                        Type::Error
                    }
                }
                Type::Class { name, args } if self.is_named_tuple(name) => {
                    let accepts = self
                        .named_tuple_elements(name, args)
                        .unwrap_or_default()
                        .iter()
                        .any(|element| self.ty_accepts(element, &checked[1]));
                    if accepts {
                        Type::Bool
                    } else {
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "argument 1 to 'has' has type {}, incompatible with NamedTuple '{}'",
                                checked[1].display_controlled(self.work.as_ref()),
                                name
                            ),
                            span,
                        );
                        Type::Error
                    }
                }
                Type::Error => Type::Error,
                other => {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "'has' requires a list, set, dict, or str, found {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            "keys" => match &checked[0] {
                Type::Dict(k, _) => Type::List(k.clone()),
                Type::List(elem) => Type::List(elem.clone()),
                Type::Error => Type::Error,
                other => {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "'keys' requires a dict or list, found {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            _ => unreachable!("dispatch guarded the builtin name"),
        }
    }

    fn check_call_sig(
        &mut self,
        name: &str,
        sig: &FunctionSig,
        args: &[CallArg],
        span: Span,
    ) -> Type {
        self.check_call_sig_with_types(name, sig, args, span, None)
    }

    fn check_call_sig_with_types(
        &mut self,
        name: &str,
        sig: &FunctionSig,
        args: &[CallArg],
        span: Span,
        checked_types: Option<&[Type]>,
    ) -> Type {
        let mut expanded = Vec::new();
        let mut expansion_failed = false;
        for (source_index, argument) in args.iter().enumerate() {
            let ty = if let Some(types) = checked_types {
                types[source_index].clone()
            } else if matches!(argument.value(), Expr::Lambda { .. }) {
                let expected = match argument {
                    CallArg::Positional { .. } => sig.params.get(source_index).filter(|param| {
                        matches!(
                            param.kind,
                            ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
                        )
                    }),
                    CallArg::Keyword { name, .. } => sig
                        .params
                        .iter()
                        .find(|param| param.name.as_deref() == Some(name.as_str())),
                    _ => None,
                };
                if let Some(expected) = expected.filter(|param| param.ty.is_concrete()) {
                    self.check_expr_expected(argument.value(), &expected.ty)
                } else {
                    self.check_expr(argument.value())
                }
            } else {
                self.check_expr(argument.value())
            };
            match argument {
                CallArg::Positional { span, .. } => expanded.push(CheckedCallArgument {
                    kind: CheckedCallKind::Positional,
                    ty,
                    source_index,
                    span: *span,
                    definite: true,
                    expanded: false,
                }),
                CallArg::Keyword { name, span, .. } => expanded.push(CheckedCallArgument {
                    kind: CheckedCallKind::Keyword(name.clone()),
                    ty,
                    source_index,
                    span: *span,
                    definite: true,
                    expanded: false,
                }),
                CallArg::Starred { span, .. } => match ty {
                    Type::Tuple(items) => {
                        expanded.extend(items.into_iter().map(|ty| CheckedCallArgument {
                            kind: CheckedCallKind::Positional,
                            ty,
                            source_index,
                            span: *span,
                            definite: true,
                            expanded: true,
                        }))
                    }
                    Type::VarTuple(element) | Type::List(element) => {
                        expanded.push(CheckedCallArgument {
                            kind: CheckedCallKind::VariablePositional,
                            ty: *element,
                            source_index,
                            span: *span,
                            definite: false,
                            expanded: true,
                        });
                    }
                    Type::Error => expansion_failed = true,
                    other => {
                        expansion_failed = true;
                        self.err(
                            DiagnosticCode::Ap1013,
                            format!(
                                "positional expansion requires a fixed tuple, found {}",
                                other.display_controlled(self.work.as_ref())
                            ),
                            *span,
                        );
                    }
                },
                CallArg::KwStarred { span, .. } => {
                    let Type::Class {
                        name: class_name,
                        args: type_args,
                    } = ty
                    else {
                        expansion_failed = true;
                        if !matches!(ty, Type::Error) {
                            self.err(
                                DiagnosticCode::Ap1013,
                                format!(
                                    "keyword expansion requires a statically known TypedDict, found {}",
                                    ty.display_controlled(self.work.as_ref())
                                ),
                                *span,
                            );
                        }
                        continue;
                    };
                    let Some(info) = self
                        .classes
                        .get(&class_name)
                        .filter(|info| info.is_typed_dict)
                        .cloned()
                    else {
                        expansion_failed = true;
                        self.err(
                            DiagnosticCode::Ap1013,
                            format!(
                                "keyword expansion requires a statically known TypedDict, found {class_name}"
                            ),
                            *span,
                        );
                        continue;
                    };
                    let mut fields = info.fields.iter().collect::<Vec<_>>();
                    fields.sort_by_key(|(name, _)| *name);
                    expanded.extend(fields.into_iter().map(|(key, (field_ty, _))| {
                        CheckedCallArgument {
                            kind: CheckedCallKind::Keyword(key.clone()),
                            ty: self.subst_field(field_ty, &info, &type_args),
                            source_index,
                            span: *span,
                            definite: info.required_fields.contains(key),
                            expanded: true,
                        }
                    }));
                }
            }
        }
        if sig.variadic {
            self.last_solved.clear();
            return sig.return_type.clone();
        }

        // Bind normalized finite arguments. Expanded tuple items behave like
        // positional arguments; TypedDict keys behave like keyword arguments.
        let mut bindings: Vec<Option<usize>> = vec![None; expanded.len()];
        let mut bound_fixed = HashSet::new();
        let mut definitely_bound = HashSet::new();
        let mut positional_cursor = 0usize;
        let mut variable_positional = false;
        let mut possible_bindings = Vec::new();
        for (arg_index, argument) in expanded.iter().enumerate() {
            match &argument.kind {
                CheckedCallKind::VariablePositional => {
                    variable_positional = true;
                    // The length is checked by the runtime binder. Every
                    // parameter the elements may reach must accept their
                    // checked type, including generic constraints.
                    for (formal, parameter) in sig.params.iter().enumerate().skip(positional_cursor)
                    {
                        if matches!(
                            parameter.kind,
                            ParamKind::PositionalOnly
                                | ParamKind::PositionalOrKeyword
                                | ParamKind::VarPositional
                        ) {
                            possible_bindings.push((argument.clone(), formal));
                        }
                    }
                }
                CheckedCallKind::Positional => {
                    if variable_positional {
                        for (formal, parameter) in
                            sig.params.iter().enumerate().skip(positional_cursor)
                        {
                            if matches!(
                                parameter.kind,
                                ParamKind::PositionalOnly
                                    | ParamKind::PositionalOrKeyword
                                    | ParamKind::VarPositional
                            ) {
                                possible_bindings.push((argument.clone(), formal));
                            }
                        }
                        if sig
                            .params
                            .get(positional_cursor)
                            .is_some_and(|parameter| parameter.kind != ParamKind::VarPositional)
                        {
                            positional_cursor += 1;
                        }
                        continue;
                    }
                    while positional_cursor < sig.params.len()
                        && matches!(
                            sig.params[positional_cursor].kind,
                            ParamKind::KeywordOnly | ParamKind::VarKeyword
                        )
                    {
                        positional_cursor += 1;
                    }
                    let Some(param) = sig.params.get(positional_cursor) else {
                        self.err(
                            DiagnosticCode::Ap2030,
                            format!("too many positional arguments for '{name}'"),
                            argument.span,
                        );
                        continue;
                    };
                    match param.kind {
                        ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword => {
                            bindings[arg_index] = Some(positional_cursor);
                            bound_fixed.insert(positional_cursor);
                            if argument.definite {
                                definitely_bound.insert(positional_cursor);
                            }
                            positional_cursor += 1;
                        }
                        ParamKind::VarPositional => {
                            bindings[arg_index] = Some(positional_cursor);
                        }
                        ParamKind::KeywordOnly | ParamKind::VarKeyword => unreachable!(),
                    }
                }
                CheckedCallKind::Keyword(keyword) => {
                    let direct = sig.params.iter().position(|p| {
                        p.name.as_deref() == Some(keyword.as_str())
                            && matches!(
                                p.kind,
                                ParamKind::PositionalOrKeyword | ParamKind::KeywordOnly
                            )
                    });
                    let target = direct.or_else(|| {
                        sig.params
                            .iter()
                            .position(|p| p.kind == ParamKind::VarKeyword)
                    });
                    let Some(formal) = target else {
                        self.err(
                            DiagnosticCode::Ap2030,
                            format!("unexpected keyword argument '{keyword}' for '{name}'"),
                            argument.span,
                        );
                        continue;
                    };
                    if sig.params[formal].kind != ParamKind::VarKeyword
                        && !bound_fixed.insert(formal)
                    {
                        self.err(
                            DiagnosticCode::Ap2030,
                            format!("argument '{}' is supplied more than once", keyword),
                            argument.span,
                        );
                        continue;
                    }
                    bindings[arg_index] = Some(formal);
                    if argument.definite && sig.params[formal].kind != ParamKind::VarKeyword {
                        definitely_bound.insert(formal);
                    }
                }
            }
        }
        for (argument, formal) in possible_bindings {
            expanded.push(argument);
            bindings.push(Some(formal));
        }
        if !expansion_failed {
            for (index, param) in sig.params.iter().enumerate() {
                if matches!(
                    param.kind,
                    ParamKind::PositionalOnly
                        | ParamKind::PositionalOrKeyword
                        | ParamKind::KeywordOnly
                ) && !param.has_default
                    && !definitely_bound.contains(&index)
                    && !(variable_positional
                        && matches!(
                            param.kind,
                            ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
                        ))
                {
                    self.err(
                        DiagnosticCode::Ap2030,
                        format!(
                            "missing required argument '{}' for '{name}'",
                            param.name.as_deref().unwrap_or("<positional>")
                        ),
                        span,
                    );
                }
            }
        }

        // Solve declared type parameters against the actual argument types
        // and substitute them into the signature (M13). A parameter left
        // unsolved is an inference failure, never an implicit Any.
        let actuals = expanded
            .iter()
            .map(|argument| argument.ty.clone())
            .collect::<Vec<_>>();
        let sig = self.solve_and_substitute(name, sig, &actuals, &bindings, span);
        let declaration = self
            .function_ids
            .get(name)
            .cloned()
            .unwrap_or_else(|| DeclId::new(self.module_id.clone(), name));
        self.expr_types.calls.push(FunctionSpecialization {
            declaration,
            call_site: span,
            type_arguments: self.last_solved.clone(),
            parameters: sig.params.clone(),
            return_type: sig.return_type.clone(),
            caller: self.current_owner(),
            caller_type_parameters: self.active_type_params.clone(),
        });
        for (i, inferred) in actuals.into_iter().enumerate() {
            if let Some(formal) = bindings[i] {
                let pt = &sig.params[formal].ty;
                let source = &expanded[i];
                let source_argument = &args[source.source_index];
                let typed_dict_literal = !source.expanded
                    && self
                        .typed_dict_literal_target(source_argument.value(), pt)
                        .is_some();
                let at = if typed_dict_literal {
                    self.check_expr_expected(source_argument.value(), pt)
                } else {
                    inferred
                };
                let at = if source.expanded {
                    at
                } else if let Some(compatible) =
                    self.contextual_builtin_callable_compatible(source_argument.value(), pt)
                {
                    if compatible {
                        pt.clone()
                    } else {
                        let Expr::Name { name, .. } = source_argument.value() else {
                            unreachable!("builtin compatibility requires a name expression")
                        };
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "builtin '{name}' cannot satisfy callable type {}",
                                pt.display_controlled(self.work.as_ref())
                            ),
                            source.span,
                        );
                        Type::Error
                    }
                } else {
                    refined_actual(pt, source_argument.value(), &at, self.work.as_ref())
                };
                if !self.ty_accepts(pt, &at) {
                    self.err(
                        DiagnosticCode::Ap2031,
                        format!(
                            "argument {} to '{name}' has type {}, expected {}",
                            source.source_index + 1,
                            at.display_controlled(self.work.as_ref()),
                            pt.display_controlled(self.work.as_ref())
                        ),
                        source.span,
                    );
                }
            }
        }
        sig.return_type.clone()
    }

    /// Solve `sig`'s declared type parameters from the call's actual argument
    /// types (`AP2032` when a parameter stays unsolved or gets conflicting
    /// bindings) and return the substituted signature. Non-generic
    /// signatures pass through untouched.
    fn solve_and_substitute(
        &mut self,
        name: &str,
        sig: &FunctionSig,
        actuals: &[Type],
        bindings: &[Option<usize>],
        span: Span,
    ) -> FunctionSig {
        if sig.type_params.is_empty() {
            self.last_solved.clear();
            return sig.clone();
        }
        let mut sol: HashMap<String, Type> = HashMap::new();
        let mut bad: HashSet<String> = HashSet::new();
        for (arg_index, formal) in bindings.iter().enumerate() {
            if let Some(formal) = formal {
                unify_into(
                    &sig.params[*formal].ty,
                    &actuals[arg_index],
                    &mut sol,
                    &mut bad,
                    self.work.as_ref(),
                );
            }
        }
        let rules = self.generic_rules.get(name).cloned().unwrap_or_default();
        let mut solved = Vec::with_capacity(sig.type_params.len());
        for (index, tp) in sig.type_params.iter().enumerate() {
            let inferred = match sol.get(tp) {
                Some(t) if !bad.contains(tp) => t.clone(),
                _ => {
                    let partial: HashMap<&str, &Type> = sig
                        .type_params
                        .iter()
                        .take(solved.len())
                        .zip(solved.iter())
                        .map(|(name, ty)| (name.as_str(), ty))
                        .collect();
                    rules
                        .get(index)
                        .and_then(|rule| rule.default.as_ref())
                        .map(|default| default.subst_controlled(&partial, self.work.as_ref()))
                        .unwrap_or(Type::Error)
                }
            };
            solved.push(inferred);
        }
        if solved.iter().any(|t| matches!(t, Type::Error)) {
            let names = sig.type_params.join(", ");
            self.err(
                DiagnosticCode::Ap2032,
                format!("cannot infer type parameter(s) [{names}] of '{name}' from the arguments"),
                span,
            );
        }
        for (index, actual) in solved.iter().enumerate() {
            let Some(rule) = rules.get(index) else {
                continue;
            };
            if matches!(actual, Type::Error) {
                continue;
            }
            let bound_ok = rule
                .bound
                .as_ref()
                .is_none_or(|bound| self.ty_accepts(bound, actual));
            let constraints_ok = rule.constraints.is_empty()
                || rule
                    .constraints
                    .iter()
                    .any(|constraint| self.ty_accepts(constraint, actual));
            if !bound_ok || !constraints_ok {
                self.err(
                    DiagnosticCode::Ap2032,
                    format!(
                        "inferred type {} does not satisfy parameter '{}' of '{name}'",
                        actual.display_controlled(self.work.as_ref()),
                        rule.name
                    ),
                    span,
                );
            }
        }
        let map: HashMap<&str, &Type> = sig
            .type_params
            .iter()
            .zip(solved.iter())
            .map(|(p, t)| (p.as_str(), t))
            .collect();
        self.last_solved = solved.clone();
        FunctionSig {
            params: sig
                .params
                .iter()
                .map(|t| t.subst_controlled(&map, self.work.as_ref()))
                .collect(),
            return_type: sig.return_type.subst_controlled(&map, self.work.as_ref()),
            type_params: Vec::new(),
            variadic: sig.variadic,
        }
    }

    fn check_comparison_types(&mut self, op: CmpOp, l: Type, r: Type, span: Span) -> Type {
        let right_view = self.alias_value_view(&r);
        let left_view = base_of(&self.alias_value_view(&l), self.work.as_ref());
        let identity_right = base_of(&right_view, self.work.as_ref());
        if matches!(op, CmpOp::Is | CmpOp::IsNot)
            && !matches!(left_view, Type::None | Type::Bool | Type::Error)
            && !matches!(identity_right, Type::None | Type::Bool | Type::Error)
            && !matches!((&left_view, &identity_right),
                (Type::Class { name: left, .. }, Type::Class { name: right, .. })
                    if self.is_enum(left) && self.is_enum(right))
        {
            self.err(
                DiagnosticCode::Ap0001,
                "identity comparison requires None, bool, or Enum members".into(),
                span,
            );
        }
        // Membership mirrors the runtime `contains`: list elements,
        // dict keys, or a substring of a str. Any other container is
        // not membership-testable.
        if matches!(op, CmpOp::In | CmpOp::NotIn) {
            match &right_view {
                Type::List(elem) | Type::Set(elem) | Type::VarTuple(elem) => {
                    if !self.ty_accepts(elem, &l) && !self.ty_accepts(&l, elem) {
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "membership operand has type {}, expected element {}",
                                l.display_controlled(self.work.as_ref()),
                                elem.display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                    }
                }
                Type::Dict(k, _) => {
                    if !self.ty_accepts(k, &l) && !self.ty_accepts(&l, k) {
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "membership operand has type {}, expected key {}",
                                l.display_controlled(self.work.as_ref()),
                                k.display_controlled(self.work.as_ref())
                            ),
                            span,
                        );
                    }
                }
                Type::Str | Type::Error => {}
                Type::Tuple(elems) => {
                    // Membership in a tuple needs *overlap*: the
                    // test can be true when some member position
                    // admits the operand (or one of its union
                    // members) — not when every possibility does.
                    let mut acc: Option<Type> = None;
                    for e in elems {
                        acc = Some(match acc {
                            None => e.clone(),
                            Some(prev) => self.union_of(prev, e.clone()),
                        });
                    }
                    if let Some(elem) = acc {
                        let overlaps = self.ty_accepts(&elem, &l)
                            || self.ty_accepts(&l, &elem)
                            || match &l {
                                Type::Union(ls) => ls.iter().any(|li| self.ty_accepts(&elem, li)),
                                _ => false,
                            };
                        if !overlaps {
                            self.err(
                                DiagnosticCode::Ap2031,
                                format!(
                                    "membership operand has type {}, expected element {}",
                                    l.display_controlled(self.work.as_ref()),
                                    elem.display_controlled(self.work.as_ref())
                                ),
                                span,
                            );
                        }
                    }
                }
                Type::Class { name, args } if self.is_named_tuple(name) => {
                    let elems = self.named_tuple_elements(name, args).unwrap_or_default();
                    let overlaps = elems.iter().any(|element| match &l {
                        Type::Union(members) => members
                            .iter()
                            .any(|member| self.ty_accepts(element, member)),
                        member => self.ty_accepts(element, member),
                    });
                    if !overlaps {
                        self.err(
                            DiagnosticCode::Ap2031,
                            format!(
                                "membership operand has type {}, incompatible with NamedTuple '{}'",
                                l.display_controlled(self.work.as_ref()),
                                name
                            ),
                            span,
                        );
                    }
                }
                other => {
                    self.err(
                        DiagnosticCode::Ap2060,
                        format!(
                            "cannot test membership in {}",
                            other.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                }
            }
        }
        // Ordering is only defined where the runtime defines it; a
        // comparison that always raises TypeError is rejected.
        if matches!(op, CmpOp::Lt | CmpOp::LtEq | CmpOp::Gt | CmpOp::GtEq)
            && !self.ordered_ok(
                &base_of(&self.alias_value_view(&l), self.work.as_ref()),
                &base_of(&self.alias_value_view(&r), self.work.as_ref()),
            )
        {
            self.err(
                DiagnosticCode::Ap2050,
                format!(
                    "unsupported ordering between {} and {}",
                    l.display_controlled(self.work.as_ref()),
                    r.display_controlled(self.work.as_ref())
                ),
                span,
            );
        }
        Type::Bool
    }

    fn check_binary(&mut self, op: BinOp, l: Type, r: Type, span: Span) -> Type {
        // Literal-typed operands behave as their base values in arithmetic.
        let l = self.tuple_operation_view(&base_of(&self.alias_value_view(&l), self.work.as_ref()));
        let r = self.tuple_operation_view(&base_of(&self.alias_value_view(&r), self.work.as_ref()));
        if matches!(l, Type::Error) || matches!(r, Type::Error) {
            return Type::Error;
        }
        match op {
            BinOp::BitOr | BinOp::BitAnd | BinOp::BitXor => match (&l, &r) {
                (Type::Int, Type::Int) => Type::Int,
                (Type::Set(a), Type::Set(b)) if a == b => Type::Set(a.clone()),
                _ => {
                    self.err(
                        DiagnosticCode::Ap2050,
                        format!(
                            "unsupported set or bitwise operation between {} and {}",
                            l.display_controlled(self.work.as_ref()),
                            r.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            BinOp::Add => match (&l, &r) {
                (Type::Int, Type::Int) => Type::Int,
                (Type::Int, Type::Float)
                | (Type::Float, Type::Int)
                | (Type::Float, Type::Float) => Type::Float,
                (Type::Str, Type::Str) => Type::Str,
                (Type::List(a), Type::List(b)) if a == b => Type::List(a.clone()),
                // Concatenating two tuples extends the product; a variadic
                // tuple absorbs any tuple into the sequence.
                (Type::Tuple(a), Type::Tuple(b)) => {
                    let mut elems = a.clone();
                    elems.extend(b.iter().cloned());
                    Type::Tuple(elems)
                }
                (Type::VarTuple(elem), Type::Tuple(b)) | (Type::Tuple(b), Type::VarTuple(elem)) => {
                    let mut acc = elem.as_ref().clone();
                    for e in b {
                        acc = self.union_of(acc, e.clone());
                    }
                    Type::VarTuple(Box::new(acc))
                }
                (Type::VarTuple(a), Type::VarTuple(b)) => {
                    Type::VarTuple(Box::new(self.union_of(*a.clone(), *b.clone())))
                }
                _ => {
                    self.err(
                        DiagnosticCode::Ap2050,
                        format!(
                            "unsupported + between {} and {}",
                            l.display_controlled(self.work.as_ref()),
                            r.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            },
            BinOp::Mod => {
                if matches!((&l, &r), (Type::Int, Type::Int)) {
                    Type::Int
                } else {
                    self.err(
                        DiagnosticCode::Ap2050,
                        format!(
                            "unsupported % between {} and {}",
                            l.display_controlled(self.work.as_ref()),
                            r.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    Type::Error
                }
            }
            BinOp::Sub | BinOp::Mul | BinOp::Div => {
                if op == BinOp::Sub {
                    if let (Type::Set(a), Type::Set(b)) = (&l, &r) {
                        if a == b {
                            return Type::Set(a.clone());
                        }
                    }
                }
                let numeric = matches!(
                    (&l, &r),
                    (Type::Int, Type::Int)
                        | (Type::Int, Type::Float)
                        | (Type::Float, Type::Int)
                        | (Type::Float, Type::Float)
                );
                if !numeric {
                    self.err(
                        DiagnosticCode::Ap2050,
                        format!(
                            "unsupported arithmetic between {} and {}",
                            l.display_controlled(self.work.as_ref()),
                            r.display_controlled(self.work.as_ref())
                        ),
                        span,
                    );
                    return Type::Error;
                }
                match op {
                    BinOp::Div => Type::Float,
                    _ => match (&l, &r) {
                        (Type::Float, _) | (_, Type::Float) => Type::Float,
                        _ => Type::Int,
                    },
                }
            }
        }
    }

    fn tuple_operation_view(&self, ty: &Type) -> Type {
        match ty {
            Type::Class { name, args } if self.is_named_tuple(name) => {
                Type::Tuple(self.named_tuple_elements(name, args).unwrap_or_default())
            }
            other => other.clone(),
        }
    }

    /// The common type of a list/tuple's elements, erroring on a mix.
    fn check_common_type(&mut self, elements: &[Expr]) -> Type {
        let mut common: Option<Type> = None;
        for e in elements {
            let t = self.check_expr(e);
            common = Some(match common {
                None => t,
                Some(prev) if prev == t => prev,
                Some(prev) => self.union_of(prev, t),
            });
        }
        common.unwrap_or(Type::Error)
    }

    fn check_set_element_type(&mut self, ty: &Type, span: Span) {
        fn hashable(ty: &Type) -> bool {
            match ty {
                Type::List(_) | Type::Dict(_, _) | Type::Set(_) => false,
                Type::Union(members) => members.iter().all(hashable),
                Type::Tuple(elements) => elements.iter().all(hashable),
                Type::VarTuple(element) => hashable(element),
                Type::Final(inner) | Type::ClassVar(inner) => hashable(inner),
                _ => true,
            }
        }
        if !hashable(ty) {
            self.err(
                DiagnosticCode::Ap2060,
                format!(
                    "set element type {} is not a single hashable type",
                    ty.display_controlled(self.work.as_ref())
                ),
                span,
            );
        }
    }

    fn union_of(&self, left: Type, right: Type) -> Type {
        union_of_controlled(left, right, self.work.as_ref())
    }

    fn collapse_types(&self, types: Vec<Type>) -> Option<Type> {
        collapse_types_controlled(types, self.work.as_ref())
    }

    /// Ambiguous inference: no single unambiguous, fully resolved type. A
    /// union, a bare Error, a container whose element/key/value type is
    /// unresolved, or a callable with an unresolved parameter all leave part
    /// of the type implicit — which the subset forbids (no implicit `Any`).
    fn is_ambiguous(&self, ty: &Type) -> bool {
        if self
            .work
            .as_ref()
            .is_some_and(|work| work.checkpoint(1).is_err())
        {
            return true;
        }
        match ty {
            Type::Union(_) | Type::Error => true,
            Type::List(elem) | Type::Set(elem) | Type::VarTuple(elem) | Type::ClassObject(elem) => {
                self.is_ambiguous(elem)
            }
            Type::Tuple(elems) => elems.iter().any(|element| self.is_ambiguous(element)),
            Type::AliasRef { arguments, .. } => {
                arguments.iter().any(|argument| self.is_ambiguous(argument))
            }
            Type::Dict(k, v) => self.is_ambiguous(k) || self.is_ambiguous(v),
            Type::Final(inner) | Type::ClassVar(inner) => self.is_ambiguous(inner),
            // Lambda parameters cannot carry annotations in the grammar, so a
            // freshly bound lambda always has unresolved parameters and must
            // be bound through a `Callable[...]` annotation instead.
            Type::Callable { params, ret } => {
                self.is_ambiguous(ret)
                    || params
                        .as_ref()
                        .map(|ps| ps.iter().any(|p| self.is_ambiguous(&p.ty)))
                        .unwrap_or(false)
            }
            _ => false,
        }
    }
}

fn union_of_controlled(a: Type, b: Type, work: Option<&WorkControl>) -> Type {
    // Flatten nested unions, drop duplicates and absorbed bottom members
    // (`Never`), and skip the permissive Error marker, so a union is always a
    // minimal ordered set of specific types.
    fn add(members: &mut Vec<Type>, t: Type, work: Option<&WorkControl>) {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return;
        }
        match t {
            Type::Union(inner) => {
                for m in inner {
                    add(members, m, work);
                }
            }
            Type::Error | Type::Never => {}
            other => {
                if !members.contains(&other) {
                    members.push(other);
                }
            }
        }
    }
    if matches!(a, Type::Never) && matches!(b, Type::Never) {
        if work.is_some_and(|work| work.checkpoint(2).is_err()) {
            return Type::Error;
        }
        return Type::Never;
    }
    let mut members = Vec::new();
    add(&mut members, a, work);
    add(&mut members, b, work);
    if work.is_some_and(|work| work.poll().is_err()) {
        return Type::Error;
    }
    match members.len() {
        0 => Type::Error,
        1 => members.into_iter().next().expect("len checked == 1"),
        _ => Type::Union(members),
    }
}

fn collapse_types_controlled(types: Vec<Type>, work: Option<&WorkControl>) -> Option<Type> {
    let mut iter = types.into_iter();
    let first = iter.next()?;
    Some(iter.fold(first, |left, right| union_of_controlled(left, right, work)))
}

/// The runtime builtin surface as statically bound values. Calls route
/// through `check_builtin_call` for argument-aware typing; these bindings
/// exist so builtins resolve as names/values (`f = len`) and in hover.
fn builtin_bindings() -> Vec<(&'static str, Type)> {
    let anon = |tys: Vec<Type>| tys.into_iter().map(CallableParam::anonymous).collect();
    let mut builtins = vec![
        (
            "print",
            Type::Callable {
                params: None,
                ret: Box::new(Type::None),
            },
        ),
        (
            "repr",
            Type::Callable {
                params: Some(anon(vec![Type::Error])),
                ret: Box::new(Type::Str),
            },
        ),
        (
            "hasattr",
            Type::Callable {
                params: Some(anon(vec![Type::Error, Type::Str])),
                ret: Box::new(Type::Bool),
            },
        ),
        (
            "len",
            Type::Callable {
                params: Some(anon(vec![Type::Error])),
                ret: Box::new(Type::Int),
            },
        ),
        (
            "push",
            Type::Callable {
                params: Some(anon(vec![Type::Error, Type::Error])),
                ret: Box::new(Type::None),
            },
        ),
        (
            "pop",
            Type::Callable {
                params: Some(anon(vec![Type::Error])),
                ret: Box::new(Type::Error),
            },
        ),
        (
            "get",
            Type::Callable {
                params: Some(anon(vec![Type::Error, Type::Error])),
                ret: Box::new(Type::Error),
            },
        ),
        (
            "has",
            Type::Callable {
                params: Some(anon(vec![Type::Error, Type::Error])),
                ret: Box::new(Type::Bool),
            },
        ),
        (
            "keys",
            Type::Callable {
                params: Some(anon(vec![Type::Error])),
                ret: Box::new(Type::Error),
            },
        ),
        (
            "isinstance",
            Type::Callable {
                params: Some(anon(vec![Type::Error, Type::Error])),
                ret: Box::new(Type::Bool),
            },
        ),
        (
            "set",
            Type::Callable {
                params: Some(anon(vec![Type::Error])),
                ret: Box::new(Type::Set(Box::new(Type::Error))),
            },
        ),
    ];
    for name in [
        "object",
        "Exception",
        "ValueError",
        "TypeError",
        "RuntimeError",
        "KeyError",
        "IndexError",
        "AssertionError",
        "ZeroDivisionError",
    ] {
        builtins.push((
            name,
            Type::ClassObject(Box::new(Type::Class {
                name: name.into(),
                args: vec![],
            })),
        ));
    }
    builtins
}

fn is_exception_name(name: &str) -> bool {
    matches!(
        name,
        "Exception"
            | "ValueError"
            | "TypeError"
            | "RuntimeError"
            | "KeyError"
            | "IndexError"
            | "AssertionError"
            | "ZeroDivisionError"
    )
}

fn is_builtin_name(name: &str) -> bool {
    matches!(
        name,
        "print"
            | "repr"
            | "hasattr"
            | "len"
            | "push"
            | "pop"
            | "get"
            | "has"
            | "keys"
            | "isinstance"
            | "set"
    )
}

/// Is an ordering comparison (`<` etc.) between these types defined by the
/// runtime's `ordered`? Numbers compare across the numeric tower, strings
/// lexicographically, and lists element-wise when their element types are
/// compatible and themselves orderable. Equality is total and unchecked.
/// Booleans, dicts, callables, class instances, and unions are rejected:
/// ordering them always raises TypeError at runtime.
fn scalar_ordered_ok(l: &Type, r: &Type, work: Option<&WorkControl>) -> bool {
    fn numeric(t: &Type) -> bool {
        matches!(t, Type::Int | Type::Float | Type::Error)
    }
    if numeric(l) && numeric(r) {
        return true;
    }
    match (l, r) {
        (Type::Str, Type::Str) => true,
        (Type::List(a), Type::List(b)) => {
            orderable_elem(a, work)
                && orderable_elem(b, work)
                && (a.accepts_controlled(b, work) || b.accepts_controlled(a, work))
        }
        _ => false,
    }
}

/// May the elements of a lexicographic list comparison be ordered?
fn orderable_elem(t: &Type, work: Option<&WorkControl>) -> bool {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return false;
    }
    match t {
        Type::Int | Type::Float | Type::Str | Type::Error => true,
        Type::List(inner) => orderable_elem(inner, work),
        _ => false,
    }
}

fn sig_compatible_by(
    required: &FunctionSig,
    actual: &FunctionSig,
    accepts: &impl Fn(&Type, &Type) -> bool,
) -> bool {
    let mut relation = |want: &Type, got: &Type| accepts(want, got);
    signature_accepts_by(&required.params, &actual.params, &mut relation)
        && accepts(&required.return_type, &actual.return_type)
}

fn display_params(params: &[CallableParam], work: Option<&WorkControl>) -> String {
    let mut parts = Vec::new();
    let last_pos_only = params
        .iter()
        .rposition(|p| p.kind == ParamKind::PositionalOnly);
    let has_var_pos = params.iter().any(|p| p.kind == ParamKind::VarPositional);
    let first_kw_only = params.iter().position(|p| p.kind == ParamKind::KeywordOnly);
    for (index, p) in params.iter().enumerate() {
        if first_kw_only == Some(index) && !has_var_pos {
            parts.push("*".to_string());
        }
        let raw_name = p.name.as_deref().unwrap_or("_");
        let name = match p.kind {
            ParamKind::VarPositional => format!("*{raw_name}"),
            ParamKind::VarKeyword => format!("**{raw_name}"),
            _ => raw_name.to_string(),
        };
        let default = if p.has_default { " = ..." } else { "" };
        parts.push(format!(
            "{name}: {}{default}",
            p.ty.display_controlled(work)
        ));
        if last_pos_only == Some(index) {
            parts.push("/".to_string());
        }
    }
    parts.join(", ")
}

fn signature_accepts_by(
    required: &[CallableParam],
    actual: &[CallableParam],
    accepts: &mut impl FnMut(&Type, &Type) -> bool,
) -> bool {
    let req_pos: Vec<&CallableParam> = required
        .iter()
        .filter(|p| {
            matches!(
                p.kind,
                ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
            )
        })
        .collect();
    let act_pos: Vec<&CallableParam> = actual
        .iter()
        .filter(|p| {
            matches!(
                p.kind,
                ParamKind::PositionalOnly | ParamKind::PositionalOrKeyword
            )
        })
        .collect();
    let act_var_pos = actual.iter().find(|p| p.kind == ParamKind::VarPositional);
    let act_var_kw = actual.iter().find(|p| p.kind == ParamKind::VarKeyword);

    // Every positional call accepted by the required signature must bind in
    // the actual signature, contravariantly by type.
    for (index, rp) in req_pos.iter().enumerate() {
        let ap = act_pos.get(index).copied().or(act_var_pos);
        let Some(ap) = ap else {
            return false;
        };
        if !accepts(&ap.ty, &rp.ty) {
            return false;
        }
        if rp.has_default && index < act_pos.len() && !ap.has_default {
            return false;
        }

        // A standard parameter can also be passed by name. The source must
        // accept that spelling, independently of its positional coverage.
        if rp.kind == ParamKind::PositionalOrKeyword {
            let keyword_match = actual.iter().find(|p| {
                p.name == rp.name
                    && matches!(
                        p.kind,
                        ParamKind::PositionalOrKeyword | ParamKind::KeywordOnly
                    )
            });
            let Some(keyword_target) = keyword_match.or(act_var_kw) else {
                return false;
            };
            if !accepts(&keyword_target.ty, &rp.ty)
                || (rp.has_default
                    && keyword_target.kind != ParamKind::VarKeyword
                    && !keyword_target.has_default)
            {
                return false;
            }
        }
    }

    for rp in required.iter().filter(|p| p.kind == ParamKind::KeywordOnly) {
        let ap = actual
            .iter()
            .find(|p| {
                p.name == rp.name
                    && matches!(
                        p.kind,
                        ParamKind::PositionalOrKeyword | ParamKind::KeywordOnly
                    )
            })
            .or(act_var_kw);
        let Some(ap) = ap else {
            return false;
        };
        if !accepts(&ap.ty, &rp.ty)
            || (rp.has_default && ap.kind != ParamKind::VarKeyword && !ap.has_default)
        {
            return false;
        }
    }

    if let Some(rp) = required.iter().find(|p| p.kind == ParamKind::VarPositional) {
        let Some(ap) = act_var_pos else {
            return false;
        };
        if !accepts(&ap.ty, &rp.ty) {
            return false;
        }
    }
    if let Some(rp) = required.iter().find(|p| p.kind == ParamKind::VarKeyword) {
        let Some(ap) = act_var_kw else {
            return false;
        };
        if !accepts(&ap.ty, &rp.ty) {
            return false;
        }
    }

    // The source may not demand an argument that a valid target call can
    // omit. Fixed source parameters beyond the target's guaranteed required
    // inputs therefore need defaults.
    for (index, ap) in act_pos.iter().enumerate() {
        if !ap.has_default && req_pos.get(index).is_none_or(|rp| rp.has_default) {
            return false;
        }
    }
    for ap in actual
        .iter()
        .filter(|p| p.kind == ParamKind::KeywordOnly && !p.has_default)
    {
        let guaranteed = required
            .iter()
            .any(|rp| rp.name == ap.name && rp.kind == ParamKind::KeywordOnly && !rp.has_default);
        if !guaranteed {
            return false;
        }
    }
    true
}

/// Every name assigned anywhere in a statement list (including inside
/// `if`/`while`/`for` bodies, whose bindings are function-scoped), but not
/// inside nested `def`/`class` bodies (separate scopes). Used to route
/// reads of not-yet-definitely-assigned names to the flow pass (`AP2002`)
/// instead of `AP2001`.
pub(crate) fn collect_locals(stmts: &[Stmt]) -> HashSet<String> {
    collect_locals_inner(stmts, None)
}

pub(crate) fn collect_locals_controlled(stmts: &[Stmt], work: &WorkControl) -> HashSet<String> {
    collect_locals_inner(stmts, Some(work))
}

fn collect_locals_inner(stmts: &[Stmt], work: Option<&WorkControl>) -> HashSet<String> {
    let mut out = HashSet::new();
    collect_locals_into(stmts, &mut out, work);
    let mut pending: Vec<&Stmt> = stmts.iter().collect();
    while let Some(stmt) = pending.pop() {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            break;
        }
        match stmt {
            Stmt::ScopeDecl { names, .. } => {
                for (name, _) in names {
                    out.remove(name);
                }
            }
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                pending.extend(then_body);
                for (_, body) in elifs {
                    pending.extend(body);
                }
                pending.extend(else_body.iter().flatten());
            }
            Stmt::While {
                body, else_body, ..
            }
            | Stmt::For {
                body, else_body, ..
            } => {
                pending.extend(body);
                pending.extend(else_body.iter().flatten());
            }
            Stmt::With { body, .. } => pending.extend(body),
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                pending.extend(body);
                for handler in handlers {
                    pending.extend(&handler.body);
                }
                pending.extend(else_body.iter().flatten());
                pending.extend(finally_body.iter().flatten());
            }
            _ => {}
        }
    }
    out
}

fn collect_locals_into(stmts: &[Stmt], out: &mut HashSet<String>, work: Option<&WorkControl>) {
    for s in stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return;
        }
        match s {
            Stmt::AnnotatedAssign {
                value: Some(expr), ..
            }
            | Stmt::Assign { value: expr, .. }
            | Stmt::ChainAssign { value: expr, .. }
            | Stmt::AugAssign { value: expr, .. }
            | Stmt::UnpackAssign { value: expr, .. }
            | Stmt::PatternAssign { value: expr, .. }
            | Stmt::AttrAssign { value: expr, .. }
            | Stmt::ExprStmt { expr, .. }
            | Stmt::Return {
                value: Some(expr), ..
            }
            | Stmt::While { cond: expr, .. }
            | Stmt::For { iterable: expr, .. } => collect_named_expr_locals(expr, out),
            Stmt::If { cond, elifs, .. } => {
                collect_named_expr_locals(cond, out);
                for (condition, _) in elifs {
                    collect_named_expr_locals(condition, out);
                }
            }
            Stmt::SubscriptAssign {
                obj, index, value, ..
            } => {
                for expr in [obj, index, value] {
                    collect_named_expr_locals(expr, out);
                }
            }
            _ => {}
        }
        match s {
            Stmt::AnnotatedAssign { target, .. } | Stmt::Assign { target, .. } => {
                out.insert(target.clone());
            }
            Stmt::UnpackAssign { targets, .. } => {
                out.extend(targets.iter().map(|(name, _)| name.clone()));
            }
            Stmt::ChainAssign { targets, .. } => {
                out.extend(targets.iter().map(|(name, _)| name.clone()));
            }
            Stmt::AugAssign { target, .. } => {
                out.insert(target.clone());
            }
            Stmt::PatternAssign { target, .. } => {
                out.extend(target.names().into_iter().map(|(name, _)| name.to_owned()));
            }
            Stmt::With { items, body, .. } => {
                for item in items {
                    collect_named_expr_locals(&item.context, out);
                    if let Some(target) = &item.target {
                        out.extend(target.names().into_iter().map(|(name, _)| name.to_owned()));
                    }
                }
                collect_locals_into(body, out, work);
            }
            Stmt::Try {
                body,
                handlers,
                else_body,
                finally_body,
                ..
            } => {
                collect_locals_into(body, out, work);
                for handler in handlers {
                    if let Some((name, _)) = &handler.target {
                        out.insert(name.clone());
                    }
                    collect_locals_into(&handler.body, out, work);
                }
                for suite in [else_body, finally_body].into_iter().flatten() {
                    collect_locals_into(suite, out, work);
                }
            }
            Stmt::For {
                target,
                body,
                else_body,
                ..
            } => {
                out.extend(target.names().into_iter().map(|(name, _)| name.to_owned()));
                collect_locals_into(body, out, work);
                if let Some(else_body) = else_body {
                    collect_locals_into(else_body, out, work);
                }
            }
            Stmt::If {
                then_body,
                elifs,
                else_body,
                ..
            } => {
                collect_locals_into(then_body, out, work);
                for (_, b) in elifs {
                    collect_locals_into(b, out, work);
                }
                if let Some(b) = else_body {
                    collect_locals_into(b, out, work);
                }
            }
            Stmt::While {
                body, else_body, ..
            } => {
                collect_locals_into(body, out, work);
                if let Some(else_body) = else_body {
                    collect_locals_into(else_body, out, work);
                }
            }
            Stmt::FunctionDef { .. } | Stmt::ClassDef { .. } => {}
            _ => {}
        }
    }
}

fn collect_named_expr_locals(expr: &Expr, out: &mut HashSet<String>) {
    out.extend(
        expr.named_bindings()
            .into_iter()
            .map(|(name, _)| name.to_owned()),
    );
}

pub(crate) fn collect_direct_named_expr_locals(stmt: &Stmt, out: &mut HashSet<String>) {
    let exprs = match stmt {
        Stmt::If { cond, .. } => vec![cond],
        _ => stmt.direct_exprs(),
    };
    for expr in exprs {
        out.extend(
            expr.guaranteed_named_bindings()
                .into_iter()
                .map(|(name, _)| name.to_owned()),
        );
    }
}

/// Infer a function's return type from its collected `return` value types.
///
/// Rules (conservative — anything not fully resolvable is an error):
/// - No explicit returns, or only bare returns, infer `None`.
/// - A body that does not end in a `return` can fall off the end, so `None`
///   is added to the union (Python returns `None` on the fall-through path).
/// - A single specific type (including `list[T]`, `dict[K, V]`, `Callable`)
///   infers that type.
/// - A top-level union (`int | str`, `int | None`, ...) or an unresolved
///   `Error` cannot be inferred: the caller reports `AP2022`.
fn infer_return_type(
    body: &[Stmt],
    collected: &[Type],
    work: Option<&WorkControl>,
) -> Option<Type> {
    let mut acc: Option<Type> = None;
    for t in collected {
        acc = Some(match acc {
            None => t.clone(),
            Some(prev) => union_of_controlled(prev, t.clone(), work),
        });
    }
    // Conservative fall-through: a body that does not end in a `return` may
    // return `None` on some path.
    let falls_through = collected.is_empty() || !matches!(body.last(), Some(Stmt::Return { .. }));
    if falls_through {
        acc = Some(match acc {
            None => Type::None,
            Some(prev) => union_of_controlled(prev, Type::None, work),
        });
    }
    match acc {
        Some(Type::None) | None => Some(Type::None),
        Some(ty) => match &ty {
            Type::Error | Type::Union(_) => None,
            _ => Some(ty),
        },
    }
}

/// Every `from typing import X as Y` alias in the module, mapping the local
/// spelling to the canonical typing name. Shared by the checker and the flow
/// pass so both resolve annotations identically.
pub(crate) fn collect_type_aliases(module: &Module) -> HashMap<String, String> {
    collect_type_aliases_inner(module, None)
}

pub(crate) fn collect_type_aliases_controlled(
    module: &Module,
    work: &WorkControl,
) -> HashMap<String, String> {
    collect_type_aliases_inner(module, Some(work))
}

fn collect_type_aliases_inner(
    module: &Module,
    work: Option<&WorkControl>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    fn visit(stmts: &[Stmt], out: &mut HashMap<String, String>, work: Option<&WorkControl>) {
        for s in stmts {
            if work.is_some_and(|work| work.checkpoint(1).is_err()) {
                return;
            }
            match s {
                Stmt::Import { names, .. } => {
                    for (module, alias) in names {
                        if module == "typing" {
                            let local = alias.as_deref().unwrap_or("typing");
                            for name in crate::resolve::TYPING_ALLOWLIST
                                .iter()
                                .copied()
                                .chain(["Any"])
                            {
                                out.insert(format!("{local}.{name}"), name.to_string());
                            }
                        }
                    }
                }
                Stmt::FromImport { import, names, .. }
                    if import.level == 0
                        && matches!(
                            import.module.as_deref(),
                            Some("typing" | "dataclasses" | "enum")
                        ) =>
                {
                    for (name, alias) in names {
                        if name == "__star__" {
                            continue;
                        }
                        let local = alias.clone().unwrap_or_else(|| name.clone());
                        out.insert(local, name.clone());
                    }
                }
                Stmt::If {
                    then_body,
                    elifs,
                    else_body,
                    ..
                } => {
                    visit(then_body, out, work);
                    for (_, b) in elifs {
                        visit(b, out, work);
                    }
                    if let Some(b) = else_body {
                        visit(b, out, work);
                    }
                }
                Stmt::While {
                    body, else_body, ..
                }
                | Stmt::For {
                    body, else_body, ..
                } => {
                    visit(body, out, work);
                    if let Some(else_body) = else_body {
                        visit(else_body, out, work);
                    }
                }
                Stmt::With { body, .. } => visit(body, out, work),
                Stmt::Try {
                    body,
                    handlers,
                    else_body,
                    finally_body,
                    ..
                } => {
                    visit(body, out, work);
                    for handler in handlers {
                        visit(&handler.body, out, work);
                    }
                    for suite in [else_body, finally_body].into_iter().flatten() {
                        visit(suite, out, work);
                    }
                }
                Stmt::FunctionDef { body, .. } | Stmt::ClassDef { body, .. } => {
                    visit(body, out, work)
                }
                _ => {}
            }
        }
    }
    visit(&module.stmts, &mut out, work);
    out
}

/// Resolve a `TypeExpr` into a `Type` (M8 + M12 surface). Both the lowercase
/// builtin spellings and the `typing.X` spellings resolve. Unknown type names
/// are an `Error` type — the caller reports the specific diagnostic.
impl<'a> TypeProbe<'a> {
    pub(crate) fn resolve_type(&self, te: &TypeExpr) -> Type {
        let class_names = &self.class_names;
        match te {
            TypeExpr::Name { name: n, .. } => {
                let special = self.type_aliases.get(n).map(String::as_str).unwrap_or(n);
                // Special forms first, ahead of aliases and parameters:
                // `Never`/`NoReturn` are the bottom type (the two spellings
                // share one meaning; display shows the canonical `Never`),
                // and `Self` is the enclosing class instantiated with its own
                // type parameters. Outside any class `Self` stays unresolved.
                if special == "Never" || special == "NoReturn" {
                    return Type::Never;
                }
                if special == "Self" {
                    return match self.class_name {
                        Some(cname) => Type::Class {
                            name: cname.to_string(),
                            args: self
                                .type_params
                                .iter()
                                .map(|p| Type::Var(p.clone()))
                                .collect(),
                        },
                        None => Type::Error,
                    };
                }
                if let Some(alias) = self.user_alias_ids.get(n) {
                    return if self.user_alias_params.get(n).is_none_or(Vec::is_empty) {
                        Type::AliasRef {
                            alias: alias.clone(),
                            arguments: Vec::new(),
                        }
                    } else {
                        Type::Error
                    };
                }
                // An implicit user-declared alias (`Vector = list[int]`)
                // carries its fully resolved type directly.
                if let Some(t) = self.user_aliases.get(n) {
                    return if self.user_alias_params.get(n).is_none_or(Vec::is_empty) {
                        t.clone()
                    } else {
                        Type::Error
                    };
                }
                // An in-scope type parameter (`T` inside `class Box[T]`)
                // resolves to the variable it names.
                if self.type_params.iter().any(|p| p == n) {
                    return Type::Var(n.clone());
                }
                // An aliased typing name (`import List as L`) resolves to its
                // canonical spelling; unknown names stay Error for the
                // caller to diagnose.
                let canonical = self.type_aliases.get(n).cloned();
                let n: &str = canonical.as_deref().unwrap_or(n);
                match n {
                    "int" => Type::Int,
                    "float" => Type::Float,
                    "bool" => Type::Bool,
                    "str" => Type::Str,
                    "None" => Type::None,
                    _ if n == "object" || is_exception_name(n) => Type::Class {
                        name: n.to_string(),
                        args: Vec::new(),
                    },
                    _ if class_names.contains(n) => {
                        if n.contains('.')
                            && self
                                .classes
                                .and_then(|classes| classes.get(n))
                                .is_some_and(|info| {
                                    info.param_rules.iter().any(|rule| rule.default.is_none())
                                })
                        {
                            Type::Error
                        } else {
                            Type::Class {
                                name: self
                                    .class_ids
                                    .get(n)
                                    .cloned()
                                    .unwrap_or_else(|| n.to_string()),
                                args: Vec::new(),
                            }
                        }
                    }
                    _ => Type::Error,
                }
            }
            TypeExpr::Subscript { obj, args, .. } => {
                if let TypeExpr::Name {
                    name: base_name, ..
                } = obj.as_ref()
                {
                    if let Some(alias) = self.user_alias_ids.get(base_name) {
                        let params = self
                            .user_alias_params
                            .get(base_name)
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        if params.len() != args.len() {
                            return Type::Error;
                        }
                        return Type::AliasRef {
                            alias: alias.clone(),
                            arguments: args.iter().map(|arg| self.resolve_type(arg)).collect(),
                        };
                    }
                }
                // A user alias used as a generic base (`Vector[int]`) has no
                // meaning: the alias already carries its parameters.
                if let TypeExpr::Name {
                    name: base_name, ..
                } = obj.as_ref()
                {
                    if let Some(t) = self.user_aliases.get(base_name) {
                        let params = self
                            .user_alias_params
                            .get(base_name)
                            .map(Vec::as_slice)
                            .unwrap_or(&[]);
                        if params.len() != args.len() {
                            return Type::Error;
                        }
                        let resolved: Vec<Type> =
                            args.iter().map(|arg| self.resolve_type(arg)).collect();
                        let map: HashMap<&str, &Type> = params
                            .iter()
                            .zip(resolved.iter())
                            .map(|(param, ty)| (param.as_str(), ty))
                            .collect();
                        return t.subst_controlled(&map, self.work);
                    }
                }
                // A declared class used as a generic base (`Box[int]`)
                // instantiates the user generic; arity is enforced by the
                // subset validator (AP1009).
                if let TypeExpr::Name { name: n, .. } = obj.as_ref() {
                    if self.class_names.contains(n) {
                        if n.contains('.') {
                            if let Some(info) = self.classes.and_then(|classes| classes.get(n)) {
                                let required = info
                                    .param_rules
                                    .iter()
                                    .filter(|rule| rule.default.is_none())
                                    .count();
                                if args.len() < required || args.len() > info.type_params.len() {
                                    return Type::Error;
                                }
                            }
                        }
                        let args = args.iter().map(|a| self.resolve_type(a)).collect();
                        return Type::Class {
                            name: self.class_ids.get(n).cloned().unwrap_or_else(|| n.clone()),
                            args,
                        };
                    }
                }
                let base = match obj.as_ref() {
                    TypeExpr::Name { name: n, .. } => self
                        .type_aliases
                        .get(n)
                        .cloned()
                        .unwrap_or_else(|| n.clone()),
                    _ => String::new(),
                };
                let base = base.as_str();
                match base {
                    "TypeGuard" => Type::TypeGuard(Box::new(
                        args.first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error),
                    )),
                    "TypeIs" => Type::TypeIs(Box::new(
                        args.first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error),
                    )),
                    "type" => Type::ClassObject(Box::new(
                        args.first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error),
                    )),
                    "list" | "List" => Type::List(Box::new(
                        args.first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error),
                    )),
                    "set" | "Set" => Type::Set(Box::new(
                        args.first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error),
                    )),
                    "dict" | "Dict" => {
                        let k = args
                            .first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error);
                        let v = args
                            .get(1)
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error);
                        Type::Dict(Box::new(k), Box::new(v))
                    }
                    // `Tuple[A, B]` is a fixed-length product: one type per
                    // position. The variadic spelling `tuple[X, ...]` is an
                    // immutable sequence of arbitrary length, compatible
                    // with any fixed tuple it admits.
                    "tuple" | "Tuple" => {
                        if args.len() == 2 && matches!(args[1], TypeExpr::Ellipsis { .. }) {
                            Type::VarTuple(Box::new(self.resolve_type(&args[0])))
                        } else {
                            Type::Tuple(args.iter().map(|a| self.resolve_type(a)).collect())
                        }
                    }
                    // `Optional[T]` is `T | None`.
                    "Optional" => {
                        let t = args
                            .first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error);
                        union_of_controlled(t, Type::None, self.work)
                    }
                    // `Union[A, B, C]` is the union of the argument types.
                    "Union" => args.iter().fold(Type::Error, |acc, a| {
                        let t = self.resolve_type(a);
                        if matches!(acc, Type::Error) {
                            t
                        } else {
                            union_of_controlled(acc, t, self.work)
                        }
                    }),
                    "Callable" => {
                        // Params come from the first arg when it is a `[...]`
                        // list; `Callable[..., R]` leaves them unspecified.
                        let params = match args.first() {
                            Some(TypeExpr::Params { params, .. }) => Some(
                                params
                                    .iter()
                                    .map(|p| CallableParam::anonymous(self.resolve_type(p)))
                                    .collect(),
                            ),
                            _ => None,
                        };
                        let ret = args
                            .last()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error);
                        Type::Callable {
                            params,
                            ret: Box::new(ret),
                        }
                    }
                    "Final" => Type::Final(Box::new(
                        args.first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error),
                    )),
                    // `ClassVar[T]` keeps its qualifier wrapper; field reads
                    // strip it, writes through instances reject it.
                    "ClassVar" => Type::ClassVar(Box::new(
                        args.first()
                            .map(|a| self.resolve_type(a))
                            .unwrap_or(Type::Error),
                    )),
                    // These wrappers affect TypedDict declaration/signature
                    // shape. Their value type is the wrapped type.
                    "Required" | "NotRequired" | "Unpack" => args
                        .first()
                        .map(|a| self.resolve_type(a))
                        .unwrap_or(Type::Error),
                    // `Annotated[T, ...]` is T: metadata is runtime-only and
                    // carries no checking meaning (typing spec "qualifiers").
                    "Annotated" => args
                        .first()
                        .map(|a| self.resolve_type(a))
                        .unwrap_or(Type::Error),
                    // `Literal[v1, v2, ...]` is the union of the constant
                    // types; a lone value stays a single literal type.
                    // `Literal[None]` is plain `None` (same membership).
                    "Literal" => {
                        let mut acc: Option<Type> = None;
                        for a in args {
                            let t = match a {
                                TypeExpr::Lit { value, .. } => Type::Lit(value.clone()),
                                TypeExpr::Name { name, .. } if name == "None" => Type::None,
                                TypeExpr::EnumMember { .. } => self.resolve_type(a),
                                _ => Type::Error,
                            };
                            if matches!(t, Type::Error) {
                                return Type::Error;
                            }
                            acc = Some(match acc {
                                None => t,
                                Some(prev) => union_of_controlled(prev, t, self.work),
                            });
                        }
                        acc.unwrap_or(Type::Error)
                    }
                    _ => Type::Error,
                }
            }
            TypeExpr::Union { left, right, .. } => {
                let l = self.resolve_type(left);
                let r = self.resolve_type(right);
                union_of_controlled(l, r, self.work)
            }
            TypeExpr::EnumMember {
                owner,
                member,
                span,
            } => {
                let qualified = format!("{owner}.{member}");
                if self.type_aliases.contains_key(&qualified)
                    || self.class_names.contains(&qualified)
                    || self.user_aliases.contains_key(&qualified)
                    || self.user_alias_ids.contains_key(&qualified)
                {
                    self.resolve_type(&TypeExpr::Name {
                        name: qualified,
                        span: *span,
                    })
                } else {
                    self.classes
                        .and_then(|classes| classes.get(owner))
                        .filter(|info| info.is_enum)
                        .and_then(|info| info.enum_members.get(member))
                        .map(|canonical| Type::EnumMember {
                            owner: self
                                .class_ids
                                .get(owner)
                                .cloned()
                                .unwrap_or_else(|| owner.clone()),
                            member: canonical.clone(),
                        })
                        .unwrap_or(Type::Error)
                }
            }
            // A constant outside `Literal[...]` (`list[1]`) has no type
            // meaning; the validator reports it, this keeps resolution total.
            TypeExpr::Ellipsis { .. } | TypeExpr::Params { .. } | TypeExpr::Lit { .. } => {
                Type::Error
            }
        }
    }
}

/// Bind every `Var` reachable in `formal` from the corresponding position in
/// `actual` (direct positions plus list elements and dict key/value slots).
/// First binding wins; a second, different binding marks the parameter
/// ambiguous. `Error` actuals bind nothing (already-reported failures).
fn unify_into(
    formal: &Type,
    actual: &Type,
    sol: &mut HashMap<String, Type>,
    bad: &mut HashSet<String>,
    work: Option<&WorkControl>,
) {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return;
    }
    if matches!(actual, Type::Error) {
        return;
    }
    match formal {
        Type::Var(v) => match sol.get(v) {
            None => {
                sol.insert(v.clone(), actual.clone());
            }
            Some(prev) => {
                if prev != actual {
                    bad.insert(v.clone());
                }
            }
        },
        Type::List(f) => {
            if let Type::List(a) = actual {
                unify_into(f, a, sol, bad, work);
            }
        }
        Type::Set(f) => {
            if let Type::Set(a) = actual {
                unify_into(f, a, sol, bad, work);
            }
        }
        Type::Dict(fk, fv) => {
            if let Type::Dict(ak, av) = actual {
                unify_into(fk, ak, sol, bad, work);
                unify_into(fv, av, sol, bad, work);
            }
        }
        Type::Tuple(fs) => {
            if let Type::Tuple(as_) = actual {
                if fs.len() == as_.len() {
                    for (f, a) in fs.iter().zip(as_.iter()) {
                        unify_into(f, a, sol, bad, work);
                    }
                }
            }
        }
        Type::VarTuple(f) => {
            if let Type::VarTuple(a) = actual {
                unify_into(f, a, sol, bad, work);
            } else if let Type::Tuple(as_) = actual {
                // A fixed tuple solves a variadic parameter by unioning all
                // its element types into the binding.
                let mut acc: Option<Type> = None;
                for a in as_ {
                    acc = Some(match acc {
                        None => a.clone(),
                        Some(prev) => union_of_controlled(prev, a.clone(), work),
                    });
                }
                if let Some(u) = acc {
                    unify_into(f, &u, sol, bad, work);
                }
            }
        }
        Type::Callable {
            params: Some(formal_params),
            ret: formal_ret,
        } => {
            if let Type::Callable {
                params: Some(actual_params),
                ret: actual_ret,
            } = actual
            {
                if formal_params.len() == actual_params.len() {
                    for (formal_param, actual_param) in
                        formal_params.iter().zip(actual_params.iter())
                    {
                        unify_into(&formal_param.ty, &actual_param.ty, sol, bad, work);
                    }
                }
                unify_into(formal_ret, actual_ret, sol, bad, work);
            }
        }
        Type::Union(fs) => {
            for f in fs {
                unify_into(f, actual, sol, bad, work);
            }
        }
        _ => {}
    }
}

/// Collect the distinct type-variable names appearing anywhere in `t`,
/// declaration order. Used to recover a signature's parameter universe when
/// a generic function flows through a variable binding (`g = first`), where
/// the named parameter list is no longer available.
fn collect_vars(t: &Type, out: &mut Vec<String>, work: Option<&WorkControl>) {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return;
    }
    match t {
        Type::Var(v) => {
            if !out.contains(v) {
                out.push(v.clone());
            }
        }
        Type::List(x)
        | Type::Set(x)
        | Type::Final(x)
        | Type::ClassVar(x)
        | Type::VarTuple(x)
        | Type::ClassObject(x)
        | Type::TypeGuard(x)
        | Type::TypeIs(x) => collect_vars(x, out, work),
        Type::Tuple(elems) => {
            for e in elems {
                collect_vars(e, out, work);
            }
        }
        Type::Dict(k, v) => {
            collect_vars(k, out, work);
            collect_vars(v, out, work);
        }
        Type::Callable { params, ret } => {
            for p in params.iter().flatten() {
                collect_vars(&p.ty, out, work);
            }
            collect_vars(ret, out, work);
        }
        Type::Class { args, .. } => {
            for a in args {
                collect_vars(a, out, work);
            }
        }
        Type::Union(ms) => {
            for m in ms {
                collect_vars(m, out, work);
            }
        }
        _ => {}
    }
}

fn contains_var(ty: &Type, name: &str, work: Option<&WorkControl>) -> bool {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return true;
    }
    match ty {
        Type::Var(v) => v == name,
        Type::List(inner)
        | Type::Set(inner)
        | Type::VarTuple(inner)
        | Type::Final(inner)
        | Type::ClassVar(inner)
        | Type::ClassObject(inner)
        | Type::TypeGuard(inner)
        | Type::TypeIs(inner) => contains_var(inner, name, work),
        Type::Dict(key, value) => contains_var(key, name, work) || contains_var(value, name, work),
        Type::Tuple(items) | Type::Union(items) => {
            items.iter().any(|item| contains_var(item, name, work))
        }
        Type::Callable { params, ret } => {
            contains_var(ret, name, work)
                || params
                    .iter()
                    .flatten()
                    .any(|param| contains_var(&param.ty, name, work))
        }
        Type::Class { args, .. } => args.iter().any(|arg| contains_var(arg, name, work)),
        Type::AliasRef { arguments, .. } => {
            arguments.iter().any(|arg| contains_var(arg, name, work))
        }
        _ => false,
    }
}

/// A method's parameter types with `self` removed (for `p.method` as a value).
fn method_params(sig: &FunctionSig) -> Vec<CallableParam> {
    let mut ps = sig.params.clone();
    if !ps.is_empty() {
        ps.remove(0);
    }
    ps
}

/// The type a field *read* sees: the stored form may carry the `ClassVar`
/// qualifier, which is a write-side restriction, not part of the value type.
fn strip_classvar(ty: &Type) -> &Type {
    match ty {
        Type::ClassVar(inner) => inner,
        other => other,
    }
}

/// The constant a literal expression denotes, when statically knowable
/// (`1`, `"fast"`, `True`, `-1`).
fn const_of_expr(expr: &Expr) -> Option<LitVal> {
    match expr {
        Expr::Int { value, .. } => Some(LitVal::Int(*value)),
        Expr::Str { value, .. } => Some(LitVal::Str(value.clone())),
        Expr::Bool { value, .. } => Some(LitVal::Bool(*value)),
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => match expr.as_ref() {
            Expr::Int { value, .. } => Some(LitVal::Int(-*value)),
            _ => None,
        },
        _ => None,
    }
}

fn tuple_index(index: i64, len: usize) -> Option<usize> {
    let len = i64::try_from(len).ok()?;
    let normalized = if index < 0 {
        len.checked_add(index)?
    } else {
        index
    };
    (0..len)
        .contains(&normalized)
        .then(|| usize::try_from(normalized).expect("nonnegative tuple index fits usize"))
}

fn tuple_slice_indices(index: &Expr, len: usize) -> Option<Vec<usize>> {
    let Expr::Slice {
        start, stop, step, ..
    } = index
    else {
        return None;
    };
    let integer = |part: &Expr| match const_of_expr(part) {
        Some(LitVal::Int(value)) => Some(value as i128),
        _ => None,
    };
    let bound = |part: &Option<Box<Expr>>| -> Option<Option<i128>> {
        match part {
            Some(expr) => integer(expr).map(Some),
            None => Some(None),
        }
    };
    let start = bound(start)?;
    let stop = bound(stop)?;
    let step = bound(step)?.unwrap_or(1);
    if step == 0 {
        return None;
    }
    let len = len as i128;
    let normalize = |value: i128, low: i128, high: i128| {
        let index = if value < 0 { len + value } else { value };
        index.clamp(low, high)
    };
    let (mut current, end) = if step > 0 {
        (
            start.map_or(0, |value| normalize(value, 0, len)),
            stop.map_or(len, |value| normalize(value, 0, len)),
        )
    } else {
        (
            start.map_or(len - 1, |value| normalize(value, -1, len - 1)),
            stop.map_or(-1, |value| normalize(value, -1, len - 1)),
        )
    };
    let mut indices = Vec::new();
    while if step > 0 {
        current < end
    } else {
        current > end
    } {
        indices.push(usize::try_from(current).ok()?);
        current += step;
    }
    Some(indices)
}

/// Does the type mention a `Literal[...]` component anywhere? A cheap gate:
/// constant refinement only matters for targets that expect literals.
fn mentions_literal(ty: &Type, work: Option<&WorkControl>) -> Option<bool> {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return None;
    }
    match ty {
        Type::Lit(_) | Type::EnumMember { .. } => Some(true),
        Type::List(x)
        | Type::Set(x)
        | Type::Final(x)
        | Type::ClassVar(x)
        | Type::VarTuple(x)
        | Type::ClassObject(x)
        | Type::TypeGuard(x)
        | Type::TypeIs(x) => mentions_literal(x, work),
        Type::Dict(k, v) => match mentions_literal(k, work)? {
            true => Some(true),
            false => mentions_literal(v, work),
        },
        Type::Callable { params, ret } => {
            if mentions_literal(ret, work)? {
                return Some(true);
            }
            for param in params.iter().flatten() {
                if mentions_literal(&param.ty, work)? {
                    return Some(true);
                }
            }
            Some(false)
        }
        Type::Class { args, .. } | Type::Tuple(args) | Type::Union(args) => {
            for arg in args {
                if mentions_literal(arg, work)? {
                    return Some(true);
                }
            }
            Some(false)
        }
        _ => Some(false),
    }
}

/// The actual type a constant expression checks as against `expected`: plain
/// inference types `"fast"` as `str`, but against an expected
/// `Literal["fast"]` (directly or inside a union) the expression's constant
/// is pinned so the membership check can succeed (typing spec: literal
/// expressions carry their literal type in context).
fn refined_actual(
    expected: &Type,
    value: &Expr,
    actual: &Type,
    work: Option<&WorkControl>,
) -> Type {
    let Some(has_literal) = mentions_literal(expected, work) else {
        return Type::Error;
    };
    if !has_literal {
        return actual.clone();
    }
    // A tuple declaration expecting literal members refines each position
    // of a tuple literal independently.
    if let (Type::Tuple(exp_elems), Expr::Tuple { elements, .. }) = (expected, value) {
        if let Type::Tuple(act_elems) = actual {
            if exp_elems.len() == act_elems.len() && act_elems.len() == elements.len() {
                return Type::Tuple(
                    exp_elems
                        .iter()
                        .zip(act_elems.iter())
                        .zip(elements.iter())
                        .map(|((e, a), v)| refined_actual(e, v, a, work))
                        .collect(),
                );
            }
        }
    }
    match const_of_expr(value) {
        Some(v) => {
            let hit = match expected {
                Type::Lit(w) => *w == v,
                Type::Union(ms) => ms.iter().any(|m| matches!(m, Type::Lit(w) if *w == v)),
                _ => false,
            };
            if hit {
                Type::Lit(v)
            } else {
                actual.clone()
            }
        }
        None => actual.clone(),
    }
}

impl Checker {
    pub(crate) fn resolve_type(&self, te: &TypeExpr) -> Type {
        let resolved = TypeProbe {
            class_names: &self.class_names,
            class_ids: &self.class_ids,
            classes: Some(&self.classes),
            type_aliases: &self.type_aliases,
            user_aliases: &self.user_type_aliases,
            user_alias_params: &self.user_alias_params,
            user_alias_ids: &self.user_alias_ids,
            type_params: &self.active_type_params,
            class_name: self.class_stack.last().map(|c| c.name.as_str()),
            work: self.work.as_ref(),
        }
        .resolve_type(te);
        self.apply_class_defaults(resolved)
    }

    fn resolve_callable_params(&self, params: &[Param]) -> Vec<CallableParam> {
        let probe = TypeProbe {
            class_names: &self.class_names,
            class_ids: &self.class_ids,
            classes: Some(&self.classes),
            type_aliases: &self.type_aliases,
            user_aliases: &self.user_type_aliases,
            user_alias_params: &self.user_alias_params,
            user_alias_ids: &self.user_alias_ids,
            type_params: &self.active_type_params,
            class_name: self.class_stack.last().map(|class| class.name.as_str()),
            work: self.work.as_ref(),
        };
        let mut resolved =
            resolve_callable_params(params, &probe, &self.classes, &self.type_aliases);
        if let Some(class) = self.class_stack.last() {
            for (source, parameter) in params.iter().zip(&mut resolved) {
                if source.name == "self" && source.annotation.is_none() {
                    parameter.ty = Type::Class {
                        name: class.name.clone(),
                        args: class.type_params.iter().cloned().map(Type::Var).collect(),
                    };
                }
            }
        }
        resolved
    }

    fn param_uses_typed_dict_unpack(&self, param: &Param) -> bool {
        param.annotation.as_ref().is_some_and(|annotation| {
            typing_wrapper_arg(annotation, "Unpack", &self.type_aliases).is_some()
        })
    }

    fn apply_class_defaults(&self, ty: Type) -> Type {
        match ty {
            Type::Class { name, mut args } => {
                if let Some(info) = self.classes.get(&name) {
                    while args.len() < info.type_params.len() {
                        let index = args.len();
                        let Some(default) = info
                            .param_rules
                            .get(index)
                            .and_then(|rule| rule.default.as_ref())
                        else {
                            break;
                        };
                        let map: HashMap<&str, &Type> = info
                            .type_params
                            .iter()
                            .take(args.len())
                            .zip(args.iter())
                            .map(|(param, arg)| (param.as_str(), arg))
                            .collect();
                        args.push(default.subst_controlled(&map, self.work.as_ref()));
                    }
                }
                Type::Class { name, args }
            }
            Type::ClassObject(inner) => {
                Type::ClassObject(Box::new(self.apply_class_defaults(*inner)))
            }
            Type::List(inner) => Type::List(Box::new(self.apply_class_defaults(*inner))),
            Type::Set(inner) => Type::Set(Box::new(self.apply_class_defaults(*inner))),
            Type::Dict(key, value) => Type::Dict(
                Box::new(self.apply_class_defaults(*key)),
                Box::new(self.apply_class_defaults(*value)),
            ),
            Type::Tuple(items) => Type::Tuple(
                items
                    .into_iter()
                    .map(|item| self.apply_class_defaults(item))
                    .collect(),
            ),
            Type::VarTuple(inner) => Type::VarTuple(Box::new(self.apply_class_defaults(*inner))),
            Type::Union(items) => Type::Union(
                items
                    .into_iter()
                    .map(|item| self.apply_class_defaults(item))
                    .collect(),
            ),
            Type::Final(inner) => Type::Final(Box::new(self.apply_class_defaults(*inner))),
            Type::ClassVar(inner) => Type::ClassVar(Box::new(self.apply_class_defaults(*inner))),
            Type::Callable { params, ret } => Type::Callable {
                params: params.map(|items| {
                    items
                        .into_iter()
                        .map(|mut param| {
                            param.ty = self.apply_class_defaults(param.ty);
                            param
                        })
                        .collect()
                }),
                ret: Box::new(self.apply_class_defaults(*ret)),
            },
            other => other,
        }
    }

    /// Resolve an optional annotation; a missing one is `Error` (the
    /// validator already reported the missing-annotation subset violation).
    pub(crate) fn resolve_opt_type(&self, te: &Option<TypeExpr>) -> Type {
        match te {
            Some(t) => self.resolve_type(t),
            None => Type::Error,
        }
    }
}

/// Minimal resolver view for callers outside `Checker` (the flow pass).
struct TypeProbe<'a> {
    class_names: &'a HashSet<String>,
    class_ids: &'a HashMap<String, String>,
    /// Class metadata is available in the semantic checker and omitted by
    /// the flow-only probes. It resolves and canonicalizes enum singleton
    /// spellings used inside `Literal[...]`.
    classes: Option<&'a HashMap<String, ClassInfo>>,
    type_aliases: &'a HashMap<String, String>,
    /// User-declared aliases (`Vector = list[int]`) with fully resolved
    /// types; consulted before the import-spelling map.
    user_aliases: &'a HashMap<String, Type>,
    user_alias_params: &'a HashMap<String, Vec<String>>,
    user_alias_ids: &'a HashMap<String, DeclId>,
    /// In-scope type-parameter names (a generic class's body or a generic
    /// function's signature); a name found here resolves to `Type::Var`.
    type_params: &'a [String],
    /// The enclosing class when resolving inside a class body: `Self`
    /// resolves to this class instantiated with its own parameters.
    /// `None` at module level, where `Self` has no meaning.
    class_name: Option<&'a str>,
    work: Option<&'a WorkControl>,
}

/// Does a declared return annotation resolve to `None`? Used by the flow pass
/// to decide whether a function must return on every path.
pub(crate) fn declared_return_is_none(
    return_type: &Option<TypeExpr>,
    class_names: &HashSet<String>,
    type_aliases: &HashMap<String, String>,
) -> bool {
    declared_return_is_none_inner(return_type, class_names, type_aliases, None)
}

pub(crate) fn declared_return_is_none_controlled(
    return_type: &Option<TypeExpr>,
    class_names: &HashSet<String>,
    type_aliases: &HashMap<String, String>,
    work: &WorkControl,
) -> bool {
    declared_return_is_none_inner(return_type, class_names, type_aliases, Some(work))
}

fn declared_return_is_none_inner(
    return_type: &Option<TypeExpr>,
    class_names: &HashSet<String>,
    type_aliases: &HashMap<String, String>,
    work: Option<&WorkControl>,
) -> bool {
    match return_type {
        Some(t) => {
            let empty_user = HashMap::new();
            let probe = TypeProbe {
                class_names,
                class_ids: &HashMap::new(),
                classes: None,
                type_aliases,
                user_aliases: &empty_user,
                user_alias_params: &HashMap::new(),
                user_alias_ids: &HashMap::new(),
                type_params: &[],
                class_name: None,
                work,
            };
            matches!(probe.resolve_type(t), Type::None)
        }
        None => false,
    }
}

/// Module-level functions whose declared return type is the bottom type
/// (`Never` / `NoReturn`): calling one never returns, so the flow pass may
/// treat the call statement as a terminator. Only module-level names —
/// method calls route through receivers and stay unrefined.
pub(crate) fn collect_noreturn_fns(module: &Module) -> HashSet<String> {
    collect_noreturn_fns_inner(module, None)
}

pub(crate) fn collect_noreturn_fns_controlled(
    module: &Module,
    work: &WorkControl,
) -> HashSet<String> {
    collect_noreturn_fns_inner(module, Some(work))
}

fn collect_noreturn_fns_inner(module: &Module, work: Option<&WorkControl>) -> HashSet<String> {
    let class_names: HashSet<String> = module
        .stmts
        .iter()
        .take_while(|_| work.is_none_or(|work| work.checkpoint(1).is_ok()))
        .filter_map(|s| match s {
            Stmt::ClassDef { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    let type_aliases = collect_type_aliases_inner(module, work);
    let mut out = HashSet::new();
    for stmt in &module.stmts {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            break;
        }
        if let Stmt::FunctionDef {
            name,
            return_type: Some(t),
            ..
        } = stmt
        {
            let user_aliases = HashMap::new();
            let probe = TypeProbe {
                class_names: &class_names,
                class_ids: &HashMap::new(),
                classes: None,
                type_aliases: &type_aliases,
                user_aliases: &user_aliases,
                user_alias_params: &HashMap::new(),
                user_alias_ids: &HashMap::new(),
                type_params: &[],
                class_name: None,
                work,
            };
            if matches!(probe.resolve_type(t), Type::Never) {
                out.insert(name.clone());
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn typing_wrapper_arg<'a>(
    annotation: &'a TypeExpr,
    wrapper: &str,
    type_aliases: &HashMap<String, String>,
) -> Option<&'a TypeExpr> {
    let TypeExpr::Subscript { obj, args, .. } = annotation else {
        return None;
    };
    let TypeExpr::Name { name, .. } = obj.as_ref() else {
        return None;
    };
    let canonical = type_aliases.get(name).map(String::as_str).unwrap_or(name);
    (canonical == wrapper && args.len() == 1).then(|| &args[0])
}

/// Extract a TypedDict requiredness qualifier through transparent Annotated
/// wrappers and return the value type beneath it.
fn typed_dict_field_qualifier<'a>(
    annotation: &'a TypeExpr,
    type_aliases: &HashMap<String, String>,
) -> (Option<bool>, &'a TypeExpr) {
    let TypeExpr::Subscript { obj, args, .. } = annotation else {
        return (None, annotation);
    };
    let TypeExpr::Name { name, .. } = obj.as_ref() else {
        return (None, annotation);
    };
    let canonical = type_aliases.get(name).map(String::as_str).unwrap_or(name);
    if canonical == "Annotated" {
        return args
            .first()
            .map(|inner| typed_dict_field_qualifier(inner, type_aliases))
            .unwrap_or((None, annotation));
    }
    if args.len() != 1 {
        return (None, annotation);
    }
    match canonical {
        "Required" => (Some(true), &args[0]),
        "NotRequired" => (Some(false), &args[0]),
        _ => (None, annotation),
    }
}

fn resolve_callable_params(
    params: &[Param],
    probe: &TypeProbe<'_>,
    classes: &HashMap<String, ClassInfo>,
    type_aliases: &HashMap<String, String>,
) -> Vec<CallableParam> {
    let mut resolved = Vec::new();
    for param in params {
        if param.kind == ParamKind::VarKeyword {
            if let Some(annotation) = param
                .annotation
                .as_ref()
                .and_then(|annotation| typing_wrapper_arg(annotation, "Unpack", type_aliases))
            {
                let unpacked = probe.resolve_type(annotation);
                if let Type::Class { name, args } = &unpacked {
                    if let Some(info) = classes.get(name).filter(|info| info.is_typed_dict) {
                        let substitutions: HashMap<&str, &Type> = info
                            .type_params
                            .iter()
                            .zip(args.iter())
                            .map(|(name, ty)| (name.as_str(), ty))
                            .collect();
                        let mut fields = info.fields.iter().collect::<Vec<_>>();
                        fields.sort_by_key(|(name, _)| *name);
                        resolved.extend(fields.into_iter().map(|(name, (ty, _))| CallableParam {
                            name: Some(name.clone()),
                            kind: ParamKind::KeywordOnly,
                            ty: ty.subst_controlled(&substitutions, probe.work),
                            has_default: !info.required_fields.contains(name),
                        }));
                        continue;
                    }
                }
                resolved.push(CallableParam::from_decl(param, Type::Error));
                continue;
            }
        }
        let ty = param
            .annotation
            .as_ref()
            .map(|annotation| probe.resolve_type(annotation))
            .unwrap_or(Type::Error);
        resolved.push(CallableParam::from_decl(param, ty));
    }
    resolved
}

/// Seed a dataclass declaration with the instance layout supplied by its
/// dataclass bases.  Derived declarations overwrite the stored member type
/// while retaining the base field's constructor position, matching Python's
/// reverse-MRO field accumulation for the single-inheritance subset.
fn inherit_dataclass_members(
    info: &mut ClassInfo,
    classes: &HashMap<String, ClassInfo>,
    work: Option<&WorkControl>,
) {
    if !info.is_dataclass {
        return;
    }
    if work.is_some_and(|work| work.checkpoint(info.bases.len() as u64).is_err()) {
        return;
    }
    for (base_name, _) in info.bases.clone() {
        let Some(base) = classes.get(&base_name).filter(|base| base.is_dataclass) else {
            continue;
        };
        for field in &base.field_order {
            if work.is_some_and(|work| work.checkpoint(1).is_err()) {
                return;
            }
            if !info.field_order.contains(field) {
                info.field_order.push(field.clone());
            }
        }
        let copied_members = base
            .field_defaults
            .len()
            .saturating_add(base.dataclass_keyword_only_fields.len())
            .saturating_add(base.dataclass_init_only_fields.len())
            .saturating_add(base.fields.len())
            .saturating_add(base.methods.len());
        if work.is_some_and(|work| work.checkpoint(copied_members as u64).is_err()) {
            return;
        }
        info.field_defaults
            .extend(base.field_defaults.iter().cloned());
        info.dataclass_keyword_only_fields
            .extend(base.dataclass_keyword_only_fields.iter().cloned());
        info.dataclass_init_only_fields
            .extend(base.dataclass_init_only_fields.clone());
        info.fields.extend(
            base.fields
                .iter()
                .filter(|(name, _)| !matches!(name.as_str(), "__match_args__" | "__slots__"))
                .map(|(name, field)| (name.clone(), field.clone())),
        );
        for (name, method) in &base.methods {
            if name != "__init__" {
                info.methods.insert(name.clone(), method.clone());
            }
        }
    }
}

/// Seed a TypedDict with the finite key set supplied by its TypedDict bases.
/// Multiple inheritance is permitted, but a key may be introduced only once
/// across the complete base set and may not be redeclared by the child.
fn inherit_typed_dict_members(
    info: &mut ClassInfo,
    classes: &HashMap<String, ClassInfo>,
    work: Option<&WorkControl>,
) {
    if !info.is_typed_dict {
        return;
    }
    if work.is_some_and(|work| work.checkpoint(info.bases.len() as u64).is_err()) {
        return;
    }
    for (base_name, _) in info.bases.clone() {
        let Some(base) = classes.get(&base_name).filter(|base| base.is_typed_dict) else {
            continue;
        };
        for field in &base.field_order {
            if work.is_some_and(|work| work.checkpoint(1).is_err()) {
                return;
            }
            if info.fields.contains_key(field) {
                info.typed_dict_redeclared_fields.insert(field.clone());
                continue;
            }
            info.field_order.push(field.clone());
            if let Some(value) = base.fields.get(field) {
                info.fields.insert(field.clone(), value.clone());
            }
            if base.required_fields.contains(field) {
                info.required_fields.insert(field.clone());
            }
            info.typed_dict_inherited_fields.insert(field.clone());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_class_body(
    body: &[Stmt],
    class_name: &str,
    info: &mut ClassInfo,
    class_names: &HashSet<String>,
    class_ids: &HashMap<String, String>,
    classes: &HashMap<String, ClassInfo>,
    type_aliases: &HashMap<String, String>,
    user_aliases: &HashMap<String, Type>,
    user_alias_params: &HashMap<String, Vec<String>>,
    user_alias_ids: &HashMap<String, DeclId>,
    type_params: &[String],
    work: Option<&WorkControl>,
) {
    if info.is_enum {
        let mut canonical_by_value: HashMap<EnumValue, String> = HashMap::new();
        for statement in body {
            if work.is_some_and(|work| work.checkpoint(1).is_err()) {
                return;
            }
            let (Stmt::Assign { target, value, .. }
            | Stmt::AnnotatedAssign {
                target,
                value: Some(value),
                ..
            }) = statement
            else {
                continue;
            };
            let Some(value) = enum_value_of_expr_inner(value, work) else {
                continue;
            };
            let canonical = canonical_by_value
                .entry(value)
                .or_insert_with(|| target.clone())
                .clone();
            info.enum_members.insert(target.clone(), canonical);
        }
        return;
    }
    let mut dataclass_kw_only_boundary = info.dataclass_kw_only;
    for s in body {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return;
        }
        match s {
            Stmt::AnnotatedAssign {
                target,
                annotation,
                value,
                span,
            } => {
                if info.is_dataclass
                    && matches!(annotation, TypeExpr::Name { name, .. } if name == "KW_ONLY")
                {
                    dataclass_kw_only_boundary = true;
                    continue;
                }
                let (typed_dict_requiredness, typed_dict_annotation) = if info.is_typed_dict {
                    typed_dict_field_qualifier(annotation, type_aliases)
                } else {
                    (None, annotation)
                };
                let required_annotation = if info.is_typed_dict {
                    typed_dict_annotation
                } else {
                    typing_wrapper_arg(annotation, "Required", type_aliases)
                        .or_else(|| typing_wrapper_arg(annotation, "NotRequired", type_aliases))
                        .unwrap_or(annotation)
                };
                let init_only_annotation = info
                    .is_dataclass
                    .then(|| typing_wrapper_arg(required_annotation, "InitVar", type_aliases))
                    .flatten();
                let field_annotation = init_only_annotation.unwrap_or(required_annotation);
                let ty = TypeProbe {
                    class_names,
                    class_ids,
                    classes: Some(classes),
                    type_aliases,
                    user_aliases,
                    user_alias_params,
                    user_alias_ids,
                    type_params,
                    class_name: Some(class_name),
                    work,
                }
                .resolve_type(field_annotation);
                let is_final = matches!(&ty, Type::Final(_))
                    || matches!(&ty, Type::ClassVar(inner) if matches!(inner.as_ref(), Type::Final(_)));
                let stored = match ty {
                    Type::Final(inner) => *inner,
                    other => other,
                };
                if info.is_dataclass {
                    let options = value.as_ref().and_then(|default| {
                        dataclass_field_options_with_aliases(default, type_aliases)
                            .ok()
                            .flatten()
                    });
                    let participates_in_init = options.as_ref().is_none_or(|field| field.init);
                    let keyword_only = options
                        .as_ref()
                        .and_then(|field| field.kw_only)
                        .unwrap_or(dataclass_kw_only_boundary);
                    let has_default = options.as_ref().is_some_and(|field| {
                        field.default.is_some() || field.default_factory.is_some()
                    }) || (value.is_some() && options.is_none());
                    let is_instance_or_init_field = !matches!(stored, Type::ClassVar(_));
                    if participates_in_init && is_instance_or_init_field {
                        if !info.field_order.contains(target) {
                            info.field_order.push(target.clone());
                        }
                        if keyword_only {
                            info.dataclass_keyword_only_fields.insert(target.clone());
                        } else {
                            info.dataclass_keyword_only_fields.remove(target);
                        }
                        if has_default {
                            info.field_defaults.insert(target.clone());
                        } else {
                            info.field_defaults.remove(target);
                        }
                    } else {
                        info.field_order.retain(|field| field != target);
                        info.dataclass_keyword_only_fields.remove(target);
                        info.field_defaults.remove(target);
                    }
                    if init_only_annotation.is_some() {
                        info.dataclass_init_only_fields
                            .insert(target.clone(), stored);
                        info.fields.remove(target);
                    } else {
                        info.dataclass_init_only_fields.remove(target);
                        info.fields.insert(target.clone(), (stored, is_final));
                    }
                } else {
                    if info.is_named_tuple {
                        if !info.field_order.contains(target) {
                            info.field_order.push(target.clone());
                        }
                        if value.is_some() {
                            info.field_defaults.insert(target.clone());
                        } else {
                            info.field_defaults.remove(target);
                        }
                    }
                    if info.is_typed_dict && info.typed_dict_inherited_fields.contains(target) {
                        info.typed_dict_redeclared_fields.insert(target.clone());
                    }
                    if info.is_typed_dict && !info.field_order.contains(target) {
                        info.field_order.push(target.clone());
                    }
                    info.fields.insert(target.clone(), (stored, is_final));
                }
                if info.is_typed_dict {
                    if typed_dict_requiredness.unwrap_or(info.typed_dict_total) {
                        info.required_fields.insert(target.clone());
                    } else {
                        info.required_fields.remove(target);
                    }
                }
                let _ = value;
                let _ = span;
            }
            Stmt::FunctionDef {
                name,
                params,
                return_type,
                ..
            } => {
                // Method signatures resolve with the class's type parameters
                // in scope (the probe's `type_params`); methods cannot declare
                // their own (AP1011, validator).
                let probe = TypeProbe {
                    class_names,
                    class_ids,
                    classes: Some(classes),
                    type_aliases,
                    user_aliases,
                    user_alias_params,
                    user_alias_ids,
                    type_params,
                    class_name: Some(class_name),
                    work,
                };
                let sig = FunctionSig {
                    params: resolve_callable_params(params, &probe, classes, type_aliases),
                    return_type: return_type
                        .as_ref()
                        .map(|t| {
                            TypeProbe {
                                class_names,
                                class_ids,
                                classes: Some(classes),
                                type_aliases,
                                user_aliases,
                                user_alias_params,
                                user_alias_ids,
                                type_params,
                                class_name: Some(class_name),
                                work,
                            }
                            .resolve_type(t)
                        })
                        .unwrap_or(Type::Error),
                    type_params: Vec::new(),
                    variadic: false,
                };
                info.methods.insert(name.clone(), sig);
            }
            _ => {}
        }
    }
}

/// Hashable normalized value used only while collecting an enum declaration.
/// `bool` shares the integer representation so `True` aliases `1`, matching
/// Python's ordinary Enum value equality.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum EnumValue {
    Int(i64),
    Str(String),
    Tuple(Vec<EnumValue>),
}

pub(crate) fn enum_value_of_expr(expr: &Expr) -> Option<EnumValue> {
    enum_value_of_expr_inner(expr, None)
}

pub(crate) fn enum_value_of_expr_controlled(expr: &Expr, work: &WorkControl) -> Option<EnumValue> {
    enum_value_of_expr_inner(expr, Some(work))
}

fn enum_value_of_expr_inner(expr: &Expr, work: Option<&WorkControl>) -> Option<EnumValue> {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return None;
    }
    match expr {
        Expr::Int { value, .. } => Some(EnumValue::Int(*value)),
        Expr::Bool { value, .. } => Some(EnumValue::Int(i64::from(*value))),
        Expr::Str { value, .. } => Some(EnumValue::Str(value.clone())),
        Expr::Unary {
            op: UnaryOp::Neg,
            expr,
            ..
        } => match expr.as_ref() {
            Expr::Int { value, .. } => Some(EnumValue::Int(-*value)),
            _ => None,
        },
        Expr::Tuple { elements, .. } => elements
            .iter()
            .map(|element| enum_value_of_expr_inner(element, work))
            .collect::<Option<Vec<_>>>()
            .map(EnumValue::Tuple),
        _ => None,
    }
}

/// Install the finite method and reflection surface synthesized by a checked
/// `@dataclass`.  Generated members use the ordinary class tables so hover,
/// protocols, project exports, calls, and operators all observe one model.
fn synthesize_dataclass_surface(info: &mut ClassInfo) {
    if !info.is_dataclass {
        return;
    }
    let self_param = || CallableParam {
        name: Some("self".into()),
        kind: ParamKind::PositionalOrKeyword,
        ty: Type::Error,
        has_default: false,
    };
    let instance = Type::Class {
        name: info.name.clone(),
        args: info.type_params.iter().cloned().map(Type::Var).collect(),
    };
    let binary_params = || {
        vec![
            self_param(),
            CallableParam {
                name: Some("other".into()),
                kind: ParamKind::PositionalOrKeyword,
                ty: instance.clone(),
                has_default: false,
            },
        ]
    };
    let signature = |params: Vec<CallableParam>, return_type: Type| FunctionSig {
        params,
        return_type,
        type_params: Vec::new(),
        variadic: false,
    };

    if info.dataclass_init && !info.methods.contains_key("__init__") {
        let mut params = vec![self_param()];
        params.extend(info.field_order.iter().filter_map(|field| {
            let ty = info
                .fields
                .get(field)
                .map(|(ty, _)| ty)
                .or_else(|| info.dataclass_init_only_fields.get(field))?;
            Some(CallableParam {
                name: Some(field.clone()),
                kind: if info.dataclass_keyword_only_fields.contains(field) {
                    ParamKind::KeywordOnly
                } else {
                    ParamKind::PositionalOrKeyword
                },
                ty: strip_classvar(ty).clone(),
                has_default: info.field_defaults.contains(field),
            })
        }));
        info.methods
            .insert("__init__".into(), signature(params, Type::None));
    }
    if info.dataclass_frozen {
        info.methods
            .entry("__setattr__".into())
            .or_insert_with(|| FunctionSig {
                params: vec![
                    self_param(),
                    CallableParam::anonymous(Type::Str),
                    CallableParam::anonymous(Type::Var("$value".into())),
                ],
                return_type: Type::None,
                type_params: vec!["$value".into()],
                variadic: false,
            });
    }
    if info.dataclass_repr {
        info.methods
            .entry("__repr__".into())
            .or_insert_with(|| signature(vec![self_param()], Type::Str));
    }
    if info.dataclass_eq {
        for name in ["__eq__", "__ne__"] {
            info.methods
                .entry(name.into())
                .or_insert_with(|| signature(binary_params(), Type::Bool));
        }
    }
    if info.dataclass_order {
        for name in ["__lt__", "__le__", "__gt__", "__ge__"] {
            info.methods
                .entry(name.into())
                .or_insert_with(|| signature(binary_params(), Type::Bool));
        }
    }
    if info.dataclass_unsafe_hash || (info.dataclass_frozen && info.dataclass_eq) {
        info.methods
            .entry("__hash__".into())
            .or_insert_with(|| signature(vec![self_param()], Type::Int));
    }
    if info.dataclass_match_args && !info.fields.contains_key("__match_args__") {
        let members = info
            .field_order
            .iter()
            .filter(|field| !info.dataclass_keyword_only_fields.contains(*field))
            .cloned()
            .map(|field| Type::Lit(LitVal::Str(field)))
            .collect();
        info.fields.insert(
            "__match_args__".into(),
            (Type::ClassVar(Box::new(Type::Tuple(members))), true),
        );
    }
    if info.dataclass_slots && !info.fields.contains_key("__slots__") {
        let members = info
            .field_order
            .iter()
            .cloned()
            .map(|field| Type::Lit(LitVal::Str(field)))
            .collect();
        info.fields.insert(
            "__slots__".into(),
            (Type::ClassVar(Box::new(Type::Tuple(members))), true),
        );
    }
}

/// One if/elif branch prepared for narrowing: the views active in it, its
/// body, and whether the body always exits.
struct BranchPlan<'a> {
    views: FlowFacts,
    body: &'a [Stmt],
    exits: bool,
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

/// The non-literal view of a type for value operations: a literal acts as
/// its base in arithmetic, ordering, and unary ops (typing spec: a literal
/// type is a subtype of its base). A union of literals with a common base
/// (`Literal[3, 4, 5]`) acts as that base union-wise.
fn base_of(ty: &Type, work: Option<&WorkControl>) -> Type {
    if work.is_some_and(|work| work.checkpoint(1).is_err()) {
        return Type::Error;
    }
    match ty {
        Type::Lit(LitVal::Int(_)) => Type::Int,
        Type::Lit(LitVal::Str(_)) => Type::Str,
        Type::Lit(LitVal::Bool(_)) => Type::Bool,
        Type::Lit(LitVal::Float(_)) => Type::Float,
        Type::EnumMember { owner, .. } => Type::Class {
            name: owner.clone(),
            args: Vec::new(),
        },
        Type::Union(ms)
            if ms
                .iter()
                .all(|m| matches!(m, Type::Lit(_) | Type::EnumMember { .. })) =>
        {
            let mut acc: Option<Type> = None;
            for m in ms {
                let b = base_of(m, work);
                acc = Some(match acc {
                    None => b,
                    Some(prev) => union_of_controlled(prev, b, work),
                });
            }
            acc.unwrap_or_else(|| ty.clone())
        }
        other => other.clone(),
    }
}

/// Rewrite references to `from_class` (the protocol itself, i.e. its view of
/// `Self`) into `to`, throughout a method signature. A protocol method
/// declaring `-> Self` must be satisfiable by an implementor returning the
/// concrete type or its own `Self` (typing spec, "Self").
fn map_proto_self_in_sig(
    sig: &FunctionSig,
    from_class: &str,
    to: &Type,
    work: Option<&WorkControl>,
) -> FunctionSig {
    fn map_ty(t: &Type, from: &str, to: &Type, work: Option<&WorkControl>) -> Type {
        if work.is_some_and(|work| work.checkpoint(1).is_err()) {
            return Type::Error;
        }
        match t {
            Type::Class { name, .. } if name == from => to.clone(),
            Type::List(x) => Type::List(Box::new(map_ty(x, from, to, work))),
            Type::Set(x) => Type::Set(Box::new(map_ty(x, from, to, work))),
            Type::VarTuple(x) => Type::VarTuple(Box::new(map_ty(x, from, to, work))),
            Type::Dict(k, v) => Type::Dict(
                Box::new(map_ty(k, from, to, work)),
                Box::new(map_ty(v, from, to, work)),
            ),
            Type::Tuple(elems) => {
                Type::Tuple(elems.iter().map(|e| map_ty(e, from, to, work)).collect())
            }
            Type::Callable { params, ret } => Type::Callable {
                params: params.as_ref().map(|ps| {
                    ps.iter()
                        .map(|p| CallableParam {
                            name: p.name.clone(),
                            kind: p.kind,
                            ty: map_ty(&p.ty, from, to, work),
                            has_default: p.has_default,
                        })
                        .collect()
                }),
                ret: Box::new(map_ty(ret, from, to, work)),
            },
            Type::Union(ms) => Type::Union(ms.iter().map(|m| map_ty(m, from, to, work)).collect()),
            Type::Final(inner) | Type::ClassVar(inner) => {
                Type::Final(Box::new(map_ty(inner, from, to, work)))
            }
            other => other.clone(),
        }
    }
    FunctionSig {
        params: sig
            .params
            .iter()
            .map(|p| CallableParam {
                name: p.name.clone(),
                kind: p.kind,
                ty: map_ty(&p.ty, from_class, to, work),
                has_default: p.has_default,
            })
            .collect(),
        return_type: map_ty(&sig.return_type, from_class, to, work),
        type_params: sig.type_params.clone(),
        variadic: sig.variadic,
    }
}

/// The type that stands in for a protocol's `Self` when its members are
/// viewed against `concrete`: the concrete class instantiated with its own
/// type parameters as variables, or with the given arguments when they
/// match the parameter count.
fn proto_self_target(concrete: &str, params: &[String], args: &[Type]) -> Type {
    let resolved = if params.len() == args.len() {
        args.to_vec()
    } else {
        params.iter().map(|p| Type::Var(p.clone())).collect()
    };
    Type::Class {
        name: concrete.to_string(),
        args: resolved,
    }
}

#[cfg(test)]
mod recovery_type_tests {
    use super::*;
    use crate::control::{AnalysisControl, AnalysisLimits, CancellationToken, ControlError};

    #[test]
    fn public_export_audit_recurses_through_every_surface() {
        let mut exports = ModuleExports::default();
        exports
            .values
            .insert("value".into(), Type::List(Box::new(Type::Error)));
        exports.functions.insert(
            "function".into(),
            FunctionSig {
                params: vec![CallableParam::anonymous(Type::Int)],
                return_type: Type::Dict(Box::new(Type::Str), Box::new(Type::Error)),
                type_params: Vec::new(),
                variadic: false,
            },
        );
        exports.aliases.insert(
            "alias".into(),
            Type::Class {
                name: "Box".into(),
                args: vec![Type::Error],
            },
        );
        exports.classes.insert(
            "Record".into(),
            ClassInfo {
                fields: [("item".into(), (Type::Error, false))]
                    .into_iter()
                    .collect(),
                ..ClassInfo::default()
            },
        );
        exports.generic_rules.insert(
            "generic".into(),
            vec![TypeParamRule {
                name: "T".into(),
                bound: Some(Type::Error),
                constraints: Vec::new(),
                default: None,
                variance: Variance::Invariant,
            }],
        );
        assert_eq!(
            exports.unresolved_export_names(),
            ["Record", "alias", "function", "generic", "value"]
        );
    }

    #[test]
    fn recursive_substitution_charges_each_type_node() {
        let limits = AnalysisLimits {
            max_work_units: 2,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();
        let replacement = Type::Int;
        let substitutions = HashMap::from([("T", &replacement)]);
        let nested = Type::List(Box::new(Type::List(Box::new(Type::Var("T".into())))));

        let result = nested.subst_controlled(&substitutions, Some(&work));
        assert_eq!(
            result,
            Type::List(Box::new(Type::List(Box::new(Type::Error))))
        );
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("recursive substitution bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 2);
        assert_eq!(limit.observed, 3);
    }

    #[test]
    fn recursive_rendering_charges_each_type_node() {
        let limits = AnalysisLimits {
            max_work_units: 2,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();
        let nested = Type::List(Box::new(Type::List(Box::new(Type::Int))));

        assert_eq!(
            nested.display_controlled(Some(&work)),
            "list[list[<analysis stopped>]]"
        );
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("recursive rendering bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 2);
        assert_eq!(limit.observed, 3);
    }

    #[test]
    fn recursive_error_audit_charges_each_type_node() {
        let limits = AnalysisLimits {
            max_work_units: 2,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();
        let nested = Type::List(Box::new(Type::List(Box::new(Type::Int))));

        assert!(nested.contains_error_controlled(Some(&work)));
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("recursive error audit bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 2);
        assert_eq!(limit.observed, 3);
    }

    #[test]
    fn recursive_union_flattening_charges_each_type_node() {
        let limits = AnalysisLimits {
            max_work_units: 2,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();

        assert_eq!(
            union_of_controlled(
                Type::Union(vec![Type::Int, Type::Str]),
                Type::Bool,
                Some(&work),
            ),
            Type::Error
        );
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("recursive union flattening bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 2);
        assert_eq!(limit.observed, 3);
    }

    #[test]
    fn recursive_generic_unification_charges_each_type_node() {
        let limits = AnalysisLimits {
            max_work_units: 2,
            ..AnalysisLimits::default()
        };
        let cancellation = CancellationToken::new();
        let control = AnalysisControl::new(&limits, &cancellation).unwrap();
        let work = control.work_control();
        let formal = Type::List(Box::new(Type::List(Box::new(Type::Var("T".into())))));
        let actual = Type::List(Box::new(Type::List(Box::new(Type::Int))));
        let mut solutions = HashMap::new();
        let mut ambiguous = HashSet::new();

        unify_into(
            &formal,
            &actual,
            &mut solutions,
            &mut ambiguous,
            Some(&work),
        );
        assert!(solutions.is_empty());
        let Some(ControlError::Limited(limit)) = control.terminal() else {
            panic!("recursive generic unification bypassed the shared work budget")
        };
        assert_eq!(limit.kind, crate::LimitKind::WorkUnits);
        assert_eq!(limit.limit, 2);
        assert_eq!(limit.observed, 3);
    }
}
