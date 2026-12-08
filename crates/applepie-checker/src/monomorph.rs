//! A finite, compiler-facing view of checked names after generic substitution.

use std::collections::HashMap;

use crate::identity::DeclId;
use crate::typecheck::{
    BindingType, FunctionSpecialization, MonomorphizationError, MonomorphizedTypes, Type, TypeMap,
};

const MAX_SPECIALIZATIONS: usize = 4096;
const MAX_TYPE_DEPTH: usize = 64;

fn too_deep(ty: &Type) -> bool {
    let mut pending = vec![(ty, 0usize)];
    while let Some((next, depth)) = pending.pop() {
        if depth > MAX_TYPE_DEPTH {
            return true;
        }
        let deeper = depth + 1;
        match next {
            Type::List(item)
            | Type::Set(item)
            | Type::VarTuple(item)
            | Type::ClassObject(item)
            | Type::TypeGuard(item)
            | Type::TypeIs(item)
            | Type::Final(item)
            | Type::ClassVar(item) => pending.push((item, deeper)),
            Type::Dict(key, value) => {
                pending.push((key, deeper));
                pending.push((value, deeper));
            }
            Type::Tuple(items) | Type::Union(items) => {
                pending.extend(items.iter().map(|item| (item, deeper)));
            }
            Type::Callable { params, ret } => {
                pending.push((ret, deeper));
                if let Some(params) = params {
                    pending.extend(params.iter().map(|param| (&param.ty, deeper)));
                }
            }
            Type::Class { args, .. }
            | Type::AliasRef {
                arguments: args, ..
            } => {
                pending.extend(args.iter().map(|item| (item, deeper)));
            }
            _ => {}
        }
    }
    false
}

fn concrete_call(call: &FunctionSpecialization) -> bool {
    call.type_arguments
        .iter()
        .all(|ty| !too_deep(ty) && ty.is_concrete())
        && call
            .parameters
            .iter()
            .all(|param| !too_deep(&param.ty) && param.ty.is_concrete())
        && !too_deep(&call.return_type)
        && call.return_type.is_concrete()
}

fn substitute_type(ty: &Type, params: &[String], args: &[Type]) -> Type {
    let substitutions = params
        .iter()
        .zip(args)
        .map(|(name, ty)| (name.as_str(), ty))
        .collect::<HashMap<_, _>>();
    ty.subst_controlled(&substitutions, None)
}

fn substitute_call(
    call: &FunctionSpecialization,
    params: &[String],
    args: &[Type],
) -> FunctionSpecialization {
    let mut specialized = call.clone();
    specialized.type_arguments = call
        .type_arguments
        .iter()
        .map(|ty| substitute_type(ty, params, args))
        .collect();
    specialized.parameters = call
        .parameters
        .iter()
        .map(|param| {
            let mut param = param.clone();
            param.ty = substitute_type(&param.ty, params, args);
            param
        })
        .collect();
    specialized.return_type = substitute_type(&call.return_type, params, args);
    specialized.caller_type_parameters.clear();
    specialized
}

fn collect_classes(ty: &Type, found: &mut Vec<(String, Vec<Type>)>) {
    match ty {
        Type::Class { name, args } => {
            if args.iter().all(Type::is_concrete) {
                let instance = (name.clone(), args.clone());
                if !found.contains(&instance) {
                    found.push(instance);
                }
            }
            for arg in args {
                collect_classes(arg, found);
            }
        }
        Type::List(item)
        | Type::Set(item)
        | Type::VarTuple(item)
        | Type::ClassObject(item)
        | Type::TypeGuard(item)
        | Type::TypeIs(item)
        | Type::Final(item)
        | Type::ClassVar(item) => collect_classes(item, found),
        Type::Dict(key, value) => {
            collect_classes(key, found);
            collect_classes(value, found);
        }
        Type::Tuple(items) | Type::Union(items) => {
            for item in items {
                collect_classes(item, found);
            }
        }
        Type::Callable { params, ret } => {
            if let Some(params) = params {
                for param in params {
                    collect_classes(&param.ty, found);
                }
            }
            collect_classes(ret, found);
        }
        Type::AliasRef { arguments, .. } => {
            for argument in arguments {
                collect_classes(argument, found);
            }
        }
        _ => {}
    }
}

fn binding_candidates<'a>(
    binding: &BindingType,
    calls: &'a [FunctionSpecialization],
    classes: &'a [(String, Vec<Type>)],
) -> Vec<&'a [Type]> {
    let own_declaration = DeclId::new(binding.module.clone(), binding.name.clone());
    let mut candidates = Vec::new();
    let function = binding.owner.as_ref().unwrap_or(&own_declaration);
    for call in calls {
        if &call.declaration == function
            && call.type_arguments.len() == binding.type_parameters.len()
        {
            candidates.push(call.type_arguments.as_slice());
        }
        if let Some(owner) = &binding.owner {
            let method = DeclId::new(
                owner.module.clone(),
                format!("{}.{}", owner.name, binding.name),
            );
            if call.declaration == method
                && call.type_arguments.len() == binding.type_parameters.len()
            {
                candidates.push(call.type_arguments.as_slice());
            }
        }
    }
    let class_name = binding
        .owner
        .as_ref()
        .map_or(binding.name.as_str(), |owner| owner.name.as_str());
    for (name, args) in classes {
        if name == class_name && args.len() == binding.type_parameters.len() {
            candidates.push(args.as_slice());
        }
    }
    candidates
}

/// Derive concrete names and function instances from one source result or an
/// entire checked project. Generic definitions remain templates until a use
/// supplies finite type arguments. A growing recursive specialization fails
/// explicitly instead of yielding a partial concrete table.
pub fn monomorphize(maps: &[&TypeMap]) -> Result<MonomorphizedTypes, MonomorphizationError> {
    let raw_calls = maps
        .iter()
        .flat_map(|map| map.calls.iter())
        .collect::<Vec<_>>();
    let mut calls: Vec<FunctionSpecialization> = Vec::new();
    for &call in &raw_calls {
        if call.caller_type_parameters.is_empty() && !concrete_call(call) {
            return Err(MonomorphizationError::Unresolved(format!(
                "{} at call byte {}",
                call.declaration, call.call_site.offset
            )));
        }
        if concrete_call(call) && !calls.contains(call) {
            calls.push(call.clone());
        }
    }
    let mut cursor = 0;
    while cursor < calls.len() {
        if calls.len() > MAX_SPECIALIZATIONS {
            return Err(MonomorphizationError::Limit);
        }
        let outer = calls[cursor].clone();
        cursor += 1;
        for inner in &raw_calls {
            if inner.caller.as_ref() != Some(&outer.declaration)
                || inner.caller_type_parameters.len() != outer.type_arguments.len()
            {
                continue;
            }
            let specialized =
                substitute_call(inner, &inner.caller_type_parameters, &outer.type_arguments);
            if specialized.type_arguments.iter().any(too_deep)
                || specialized
                    .parameters
                    .iter()
                    .any(|param| too_deep(&param.ty))
                || too_deep(&specialized.return_type)
            {
                return Err(MonomorphizationError::Limit);
            }
            if concrete_call(&specialized) && !calls.contains(&specialized) {
                calls.push(specialized);
            }
        }
    }

    let mut classes = Vec::new();
    for map in maps {
        for (_, _, ty) in &map.entries {
            collect_classes(ty, &mut classes);
        }
        for binding in &map.bindings {
            collect_classes(&binding.ty, &mut classes);
        }
    }
    for call in &calls {
        for param in &call.parameters {
            collect_classes(&param.ty, &mut classes);
        }
        collect_classes(&call.return_type, &mut classes);
    }

    let mut bindings = Vec::new();
    for binding in maps.iter().flat_map(|map| map.bindings.iter()) {
        if binding.type_parameters.is_empty() {
            if !binding.ty.is_concrete() {
                return Err(MonomorphizationError::Unresolved(format!(
                    "{}::{} at byte {}",
                    binding.module, binding.name, binding.span.offset
                )));
            }
            if !bindings.contains(binding) {
                bindings.push(binding.clone());
            }
            continue;
        }
        for arguments in binding_candidates(binding, &calls, &classes) {
            let mut concrete = binding.clone();
            concrete.ty = substitute_type(&binding.ty, &binding.type_parameters, arguments);
            concrete.type_parameters.clear();
            if !concrete.ty.is_concrete() {
                return Err(MonomorphizationError::Unresolved(format!(
                    "{}::{} at byte {}: {} from {}",
                    concrete.module,
                    concrete.name,
                    concrete.span.offset,
                    concrete.ty.display(),
                    binding.ty.display()
                )));
            }
            if !bindings.contains(&concrete) {
                bindings.push(concrete);
            }
        }
    }

    // Uncalled ordinary functions still exist in the monomorphized program.
    for binding in &bindings {
        let Type::Callable {
            params: Some(params),
            ret,
        } = &binding.ty
        else {
            continue;
        };
        let declaration = match &binding.owner {
            Some(owner) if classes.iter().any(|(name, _)| name == &owner.name) => DeclId::new(
                owner.module.clone(),
                format!("{}.{}", owner.name, binding.name),
            ),
            Some(owner) => owner.clone(),
            None => DeclId::new(binding.module.clone(), binding.name.clone()),
        };
        let function = FunctionSpecialization {
            declaration,
            call_site: binding.span,
            type_arguments: Vec::new(),
            parameters: params.clone(),
            return_type: (**ret).clone(),
            caller: None,
            caller_type_parameters: Vec::new(),
        };
        if !calls.contains(&function) {
            calls.push(function);
        }
    }
    Ok(MonomorphizedTypes {
        bindings,
        functions: calls,
    })
}
