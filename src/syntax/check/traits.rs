/*
 * Copyright 2026 George Elsham
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Traits, and the `impl`s that implement them.

use super::*;

/// How `function` is written in its trait, such as `fn and(_ rhs: Self) ->
/// Bool`, for messages.
pub(super) fn signature_text(function: &Function) -> String {
    let params: Vec<_> = function.params.iter().map(ToString::to_string).collect();
    let static_ = match (function.is_static, function.is_consuming) {
        (true, _) => "static ",
        (false, true) => "consuming ",
        (false, false) => "",
    };
    let borrowing = match (function.returns_borrowed, function.returns_kept) {
        (true, _) => "borrowing ",
        (false, true) => "keeping ",
        (false, false) => "",
    };
    let returns = if function.ret.is_unit() && borrowing.is_empty() {
        String::new()
    } else {
        format!(" -> {borrowing}{}", function.ret)
    };
    format!(
        "{static_}fn {}{}({}){returns}",
        function.name,
        ast::generics_text(&function.generics),
        params.join(", ")
    )
}

impl<'a> Checker<'a> {
    /// Declares the functions of `impl ty`, whose type is `self_ty`, `with`
    /// a trait if given, and `where` its `constraints` are met, returning
    /// their bodies to check, with the files they're written in.
    pub(super) fn declare_impl(
        &mut self,
        ty: &'a Name,
        self_ty: Option<Type>,
        with: Option<&'a Name>,
        constraints: &'a [ast::Constraint],
        aliases: &'a [ast::Alias],
        functions: &'a [Function],
    ) -> Vec<(usize, Pending<'a>)> {
        // A generic type's functions are named with its parameters, and each
        // type made from it names them with its arguments.
        let type_name = match &self_ty {
            Some(self_ty) if self.types[self_ty.id].instance.is_some() => self_ty.name.clone(),
            _ => ty.name.clone(),
        };
        let mut pending = vec![];
        let trait_index = with.and_then(|with| self.resolve_trait(with));
        // `implements` knows which types implement these without an `impl`.
        for (trait_name, implementors) in [("Tuple", "tuple"), ("Choice", "choice")] {
            if let Some(with) = with
                && trait_index == Some(self.std_trait(trait_name))
            {
                let error = CheckError::ImplementedBuiltIn {
                    trait_name,
                    implementors,
                };
                self.error(with.span, error);
            }
        }
        // Every type implements `Copy` unless it opts out.
        if let Some(with) = with
            && trait_index == Some(self.std_trait("Copy"))
        {
            self.error(with.span, CheckError::ImplementedCopy);
        }
        if with.is_none() {
            for alias in aliases {
                let name = alias.name.clone();
                self.error(alias.span, CheckError::ImplAliasWithoutTrait(name));
            }
        }
        // Signatures can use `Self` and the `impl`'s aliases, just like
        // bodies, and the parameters it constrains implement their traits.
        let constraints = self.in_impl(self_ty.clone(), (None, None), |checker| {
            checker.define_constraints(constraints, None)
        });
        // The functions are the generic type's, but in the `impl`, `Self` is
        // the type its constraints say it is, as in `ChoiceOption<Base, Unit>`
        // for `where Self.Value == Unit`.
        let owner = self_ty;
        let self_ty = owner
            .clone()
            .map(|owner| self.constrained_type(owner, constraints));
        let impl_aliases = self.in_impl(self_ty.clone(), (None, constraints), |checker| {
            checker.define_impl_aliases(aliases, trait_index)
        });
        let mut indexes = vec![];
        let is_drop = trait_index == Some(self.std_trait("Drop"));
        self.in_impl(self_ty.clone(), (impl_aliases, constraints), |checker| {
            for function in functions {
                let name = format!("{type_name}.{}", function.name);
                let full_name = checker.full_name(&name);
                let index = checker.declare_method(owner.as_ref(), function, full_name);
                indexes.push(index);
                // Every type has `Drop`'s `drop`, which only it can declare.
                if function.name == "drop" && is_drop {
                    checker.drop_fns.insert(index);
                } else if function.name == "drop"
                    && !function.is_static
                    && function.params.is_empty()
                {
                    let error = CheckError::DropOutsideImpl(type_name.clone());
                    checker.error(function.span, error);
                }
                let kind = if function.is_static {
                    FnKind::Static(self_ty.clone())
                } else {
                    FnKind::Method(self_ty.clone())
                };
                // Only a `primitive fn` has no body in an `impl`.
                let Some(body) = &function.body else {
                    let owner = Some(ty.name.as_str());
                    checker.define_primitive_fn(index, owner, &function.name, function.span, kind);
                    continue;
                };
                let body = Pending::Fn {
                    index,
                    name: &function.name,
                    span: function.span,
                    body,
                    kind,
                    aliases: impl_aliases,
                    constraints,
                };
                pending.push((checker.cx.file, body));
            }
        });
        if let Some((with, (trait_index, alias_types))) = with.zip(trait_index.zip(impl_aliases)) {
            let implemented: Vec<_> = functions.iter().zip(&indexes).collect();
            self.infer_impl_aliases(ty, with, trait_index, alias_types, &implemented);
        }
        let mut implemented: HashMap<_, _> = functions
            .iter()
            .map(|function| function.name.as_str())
            .zip(indexes.iter().copied())
            .collect();
        if let Some(trait_index) = trait_index {
            let defaults = self.declare_defaults(
                &type_name,
                (owner.as_ref(), self_ty.as_ref()),
                trait_index,
                (functions, &mut implemented),
                (impl_aliases, constraints),
            );
            pending.extend(defaults);
        }
        if let Some((with, (trait_index, (owner, self_ty)))) =
            with.zip(trait_index.zip(owner.zip(self_ty)))
        {
            let implementation = ImplInfo {
                aliases: impl_aliases,
                constraints,
                functions: implemented,
            };
            self.implementations
                .insert((owner.id, trait_index), implementation);
            if !self.traits[trait_index].decls.is_empty()
                && let Some(aliases) = impl_aliases
            {
                self.unchecked_impls.push(UncheckedImpl {
                    file: self.cx.file,
                    trait_name: with.clone(),
                    self_ty: self_ty.clone(),
                    trait_index,
                    aliases,
                    constraints,
                });
            }
            let implemented = functions.iter().zip(indexes).collect();
            self.check_implements(
                Implementation {
                    ty,
                    self_ty: &self_ty,
                    trait_name: with,
                    index: trait_index,
                    aliases,
                    alias_types: impl_aliases,
                },
                implemented,
            );
        }
        pending
    }
    /// Declares the trait called `name` in the current file, with the
    /// constraints `decls`. Its signatures and constraints are worked out by
    /// `define_trait`, once types are defined.
    pub(super) fn declare_trait(
        &mut self,
        name: &'a str,
        span: Span,
        decls: &'a [ast::Constraint],
        (aliases, functions): (&'a [ast::Alias], &'a [Function]),
    ) {
        self.traits.push(TraitInfo {
            name,
            span,
            file: self.cx.file,
            aliases,
            functions,
            stand_ins: vec![],
            signatures: vec![],
            decls,
            constraints: vec![],
        });
        self.declare(name, span, Binding::Trait(self.traits.len() - 1));
    }
    /// Works out the types in the signatures of the trait at `index` in
    /// `traits`, where `Self` stands for whichever type implements it, and
    /// its aliases for whichever types the implementation gives.
    pub(super) fn define_trait(&mut self, index: usize) {
        let TraitInfo {
            name,
            span,
            file,
            aliases,
            functions,
            decls,
            ..
        } = self.traits[index];
        self.cx.file = file;
        // Aliases and functions have separate names, like types and methods.
        let mut alias_names = HashSet::new();
        let mut function_names = HashSet::new();
        let redeclared = aliases
            .iter()
            .filter(|alias| !alias_names.insert(&alias.name))
            .map(|alias| (span, &alias.name))
            .chain(
                functions
                    .iter()
                    .filter(|function| !function_names.insert(&function.name))
                    .map(|function| (function.span, &function.name)),
            );
        let errors: Vec<_> = redeclared
            .map(|(span, member)| {
                let error = CheckError::TraitMemberRedeclared {
                    trait_name: name.to_string(),
                    member: member.clone(),
                };
                (span, error)
            })
            .collect();
        for (span, error) in errors {
            self.error(span, error);
        }

        // The signatures are resolved with `Self` and the aliases standing
        // for their stand-ins.
        let stand_ins: Vec<_> = iter::once("Self")
            .chain(aliases.iter().map(|alias| alias.name.as_str()))
            .map(|name| Type {
                id: self.add_type(name.to_string(), file, TypeKind::Group(vec![])),
                name: name.to_string(),
                parts: None,
            })
            .collect();
        let alias_types = aliases.iter().zip(&stand_ins[1..]);
        let alias_types = alias_types
            .map(|(alias, ty)| (alias.name.as_str(), ImplAliasType::Known(Some(ty.clone()))));
        self.impl_aliases.push(alias_types.collect());
        let alias_types = Some(self.impl_aliases.len() - 1);
        let impl_ = (alias_types, None);
        let (signatures, constraints) =
            self.in_impl(Some(stand_ins[0].clone()), impl_, |checker| {
                let mut signatures = vec![];
                for function in functions {
                    let (generics, (params, returns)) = checker.generic_fn(function, |checker| {
                        let params = function.params.iter();
                        let params = params
                            .map(|param| checker.resolve_type(&param.ty))
                            .collect();
                        (params, checker.resolve_type(&function.ret))
                    });
                    signatures.push(TraitSignature {
                        generics: generics.stand_ins,
                        params,
                        returns,
                    });
                }
                let constraints = checker.trait_constraints(name, decls, &stand_ins[1..]);
                (signatures, constraints)
            });
        self.traits[index].stand_ins = stand_ins;
        self.traits[index].signatures = signatures;
        self.traits[index].constraints = constraints;
    }
    /// Works out `decls`, the constraints of the trait called `trait_name`,
    /// whose aliases are `alias_stand_ins` in the trait. Each must be that
    /// one of them implements a trait.
    fn trait_constraints(
        &mut self,
        trait_name: &str,
        decls: &'a [ast::Constraint],
        alias_stand_ins: &[Type],
    ) -> Vec<TraitConstraint<'a>> {
        let mut constraints = vec![];
        for decl in decls {
            // Everything is resolved, so each part's errors are found.
            let alias = self.resolve_type(&decl.ty);
            let (name, aliases) = match &decl.bound {
                ast::Bound::Trait { name, aliases } => (name, aliases),
                ast::Bound::Type(ty) => {
                    self.resolve_type(ty);
                    let error = CheckError::TypeConstraintNotTrait(decl.to_string());
                    self.error(decl.span, error);
                    continue;
                }
            };
            let trait_index = self.resolve_trait(name);
            let alias = match alias {
                Some(alias) if alias_stand_ins.contains(&alias) => Some(alias),
                Some(ty) => {
                    let error = CheckError::TraitConstrainedNotAlias {
                        trait_name: trait_name.to_string(),
                        ty,
                    };
                    self.error(decl.span, error);
                    None
                }
                None => None,
            };
            let mut given: Vec<(&str, _)> = vec![];
            for alias in aliases {
                let ty = alias.ty.as_ref().and_then(|ty| self.resolve_type(ty));
                if let Some(trait_index) = trait_index
                    && !self.traits[trait_index]
                        .aliases
                        .iter()
                        .any(|declared| declared.name == alias.name)
                {
                    let error = CheckError::NotInTrait {
                        trait_name: name.to_string(),
                        member: alias.name.clone(),
                    };
                    self.error(alias.span, error);
                } else if given.iter().any(|(found, _)| *found == alias.name) {
                    self.error(alias.span, CheckError::Redeclared(alias.name.clone()));
                } else {
                    given.push((&alias.name, ty));
                }
            }
            if let (Some(alias), Some(trait_index)) = (alias, trait_index) {
                constraints.push(TraitConstraint {
                    decl,
                    alias,
                    trait_index,
                    given,
                });
            }
        }
        constraints
    }
    /// Checks that the aliases of `unchecked` meet its trait's constraints,
    /// reporting the first they don't.
    pub(super) fn check_impl_constraints(&mut self, unchecked: UncheckedImpl) {
        let UncheckedImpl {
            file,
            trait_name,
            self_ty,
            trait_index,
            aliases,
            constraints,
        } = unchecked;
        let trait_ = self.traits[trait_index].clone();
        // What the trait's `Self` and aliases stand for in the `impl`. An
        // alias whose type is unknown has already been reported.
        let mut params = HashMap::from([(trait_.stand_ins[0].id, self_ty.clone())]);
        for (alias, stand_in) in trait_.aliases.iter().zip(&trait_.stand_ins[1..]) {
            if let Some(ImplAliasType::Known(Some(ty))) =
                self.impl_aliases[aliases].get(alias.name.as_str())
            {
                params.insert(stand_in.id, ty.clone());
            }
        }
        let outer = std::mem::replace(&mut self.cx.constraints, constraints);
        let unmet = trait_.constraints.iter().find_map(|constraint| {
            let arg = params.get(&constraint.alias.id)?;
            let given_match = constraint.given.iter().all(|(name, given)| {
                let Some(given) = given else {
                    return true;
                };
                // An unknown type has already been reported.
                self.alias_of(arg, constraint.trait_index, name).is_none_or(
                    |(found, found_params)| self.same_type(given, &params, &found, &found_params),
                )
            });
            let met = self.implements(arg, constraint.trait_index) && given_match;
            (!met).then(|| (constraint.decl, &constraint.alias, arg.clone()))
        });
        self.cx.constraints = outer;
        let Some((decl, alias, arg)) = unmet else {
            return;
        };
        let error = CheckError::UnmetTraitConstraint {
            ty: self_ty,
            trait_name: trait_name.to_string(),
            constraint: decl.to_string(),
            alias: alias.name.clone(),
            arg,
        };
        self.error_in(file, trait_name.span, error);
    }
    /// Works out the types of an `impl`'s `aliases`, which can use `Self`
    /// and the aliases before them, returning their index in `impl_aliases`
    /// if there are any, or it has a trait, whose index in `traits` is
    /// `trait_index`. While its functions are declared, they can be used.
    ///
    /// The trait's aliases that aren't given are inferred by
    /// `infer_impl_aliases` once its functions are declared, so until then,
    /// they can't be used.
    pub(super) fn define_impl_aliases(
        &mut self,
        aliases: &'a [ast::Alias],
        trait_index: Option<usize>,
    ) -> Option<usize> {
        if aliases.is_empty() && trait_index.is_none() {
            return None;
        }
        let inferred = trait_index
            .map(|index| self.traits[index].aliases)
            .unwrap_or_default()
            .iter()
            .filter(|declared| !aliases.iter().any(|alias| alias.name == declared.name))
            .map(|declared| (declared.name.as_str(), ImplAliasType::Inferring));
        self.impl_aliases.push(inferred.collect());
        let index = self.impl_aliases.len() - 1;
        self.cx.impl_aliases = Some(index);
        for alias in aliases {
            // Only a `trait`'s aliases have no type.
            let ty = alias.ty.as_ref().and_then(|ty| self.resolve_type(ty));
            let ty = ImplAliasType::Known(ty);
            if self.impl_aliases[index].insert(&alias.name, ty).is_some() {
                self.error(alias.span, CheckError::Redeclared(alias.name.clone()));
            }
        }
        Some(index)
    }
    /// Infers the types of the aliases of `impl ty with trait_name` that it
    /// doesn't give, at `aliases` in `impl_aliases`, from `functions`, each
    /// with its index into `functions`, as a generic type's arguments are
    /// inferred from a call. Each is what the alias is where the trait at
    /// `trait_index` in `traits` uses it, such as `alias Rhs = Bool` from
    /// `fn and(_ rhs: Bool)` for `fn and(_ rhs: Rhs)`. The first use decides
    /// it, and other uses must match it.
    pub(super) fn infer_impl_aliases(
        &mut self,
        ty: &Name,
        trait_name: &Name,
        trait_index: usize,
        aliases: usize,
        functions: &[(&Function, &usize)],
    ) {
        let trait_ = &self.traits[trait_index];
        let alias_stand_ins = &trait_.stand_ins[1..];
        let mut inferred = vec![None; alias_stand_ins.len()];
        // Whether an alias is used where the `impl`'s type is unknown, which
        // has already been reported, and might have shown what it is.
        let mut unknown = vec![false; alias_stand_ins.len()];
        for (declared, expected) in trait_.functions.iter().zip(&trait_.signatures) {
            let Some(&(_, &index)) = functions
                .iter()
                .find(|(function, _)| function.name == declared.name)
            else {
                continue;
            };
            let signature = &self.functions[index];
            let found = signature.params.iter().map(|param| &param.ty);
            let types = expected
                .params
                .iter()
                .zip(found)
                .chain(iter::once((&expected.returns, &signature.returns)));
            // An alias is the same type in every call, so it can't be one that
            // uses the function's own generic parameters.
            let own = &signature.generics.stand_ins;
            for (expected, found) in types {
                match (expected, found) {
                    (Some(expected), Some(found)) => {
                        self.infer(expected, found, alias_stand_ins, &mut inferred);
                        for inferred in &mut inferred {
                            let uses_own = |ty: &Type| own.iter().any(|own| self.mentions(ty, own));
                            if inferred.as_ref().is_some_and(uses_own) {
                                *inferred = None;
                            }
                        }
                    }
                    (Some(expected), None) => {
                        for (unknown, stand_in) in unknown.iter_mut().zip(alias_stand_ins) {
                            *unknown |= self.mentions(expected, stand_in);
                        }
                    }
                    (None, _) => {}
                }
            }
        }

        let mut errors = vec![];
        let mut known = vec![];
        let found = inferred.into_iter().zip(unknown);
        for ((alias, stand_in), (found, unknown)) in
            trait_.aliases.iter().zip(alias_stand_ins).zip(found)
        {
            let name = alias.name.as_str();
            if !matches!(
                self.impl_aliases[aliases].get(name),
                Some(ImplAliasType::Inferring)
            ) {
                continue;
            }
            // A function that's missing is reported by `check_implements`,
            // unless it has a default implementation, which can't show what
            // the alias is.
            let missing_use =
                trait_
                    .functions
                    .iter()
                    .zip(&trait_.signatures)
                    .any(|(declared, signature)| {
                        declared.body.is_none()
                            && iter::once(&signature.returns)
                                .chain(&signature.params)
                                .flatten()
                                .any(|ty| self.mentions(ty, stand_in))
                            && !functions
                                .iter()
                                .any(|(function, _)| function.name == declared.name)
                    });
            if found.is_none() && !unknown && !missing_use {
                errors.push((
                    trait_name.span,
                    CheckError::UninferableAlias {
                        ty: ty.to_string(),
                        trait_name: trait_name.to_string(),
                        alias: name.to_string(),
                    },
                ));
            }
            known.push((name, found));
        }
        for (name, ty) in known {
            self.impl_aliases[aliases].insert(name, ImplAliasType::Known(ty));
        }
        for (span, error) in errors {
            self.error(span, error);
        }
    }
    /// Whether `ty` is `part` or contains it, as an argument of a generic
    /// type or an element of a tuple, however deeply.
    pub(super) fn mentions(&self, ty: &Type, part: &Type) -> bool {
        if ty == part {
            return true;
        }
        let parts = match self.found_args(ty) {
            Some((_, args)) => args,
            None => self.element_types(ty),
        };
        parts.iter().any(|ty| self.mentions(ty, part))
    }
    /// Declares the default implementations that `impl ty with` the trait at
    /// `trait_index` in `traits` uses, since it doesn't implement them in
    /// `functions`, returning their bodies to check, with the trait's file,
    /// and adding their indexes in `functions` to `implemented`, by name,
    /// which has the indexes of `functions`. Names mean what they do
    /// where they're written, so they're checked in that file, but `Self`,
    /// which is `self_ty`, the aliases, at `aliases` in `impl_aliases`, and
    /// the constraints, at `constraints` in `constraints`, are the `impl`'s,
    /// and they can be used like its own functions, which are `owner`'s.
    pub(super) fn declare_defaults(
        &mut self,
        type_name: &str,
        (owner, self_ty): (Option<&Type>, Option<&Type>),
        trait_index: usize,
        (functions, implemented): (&'a [Function], &mut HashMap<&'a str, usize>),
        (aliases, constraints): (Option<usize>, Option<usize>),
    ) -> Vec<(usize, Pending<'a>)> {
        let is_implemented = |declared: &Function| {
            functions
                .iter()
                .any(|implemented| implemented.name == declared.name)
        };
        let declared = self.traits[trait_index].functions;
        // A missing function is reported, so the defaults that might call it
        // aren't checked.
        let complete = declared
            .iter()
            .all(|declared| declared.body.is_some() || is_implemented(declared));

        let trait_file = self.traits[trait_index].file;
        let mut pending = vec![];
        for declared in declared.iter().filter(|declared| !is_implemented(declared)) {
            let Some(body) = &declared.body else {
                continue;
            };
            let name = format!("{type_name}.{}", declared.name);
            // Named after the `impl`, since each one has its own copy.
            let full_name = self.full_name(&name);
            // Declared as written in the trait, in its file, but as part of
            // the `impl`.
            let index = self.at_top_level(trait_file, None, |checker| {
                checker.in_impl(self_ty.cloned(), (aliases, constraints), |checker| {
                    checker.declare_method(owner, declared, full_name)
                })
            });
            implemented.insert(&declared.name, index);
            let kind = if declared.is_static {
                FnKind::Static(self_ty.cloned())
            } else {
                FnKind::Method(self_ty.cloned())
            };
            if complete {
                let body = Pending::Fn {
                    index,
                    name: &declared.name,
                    span: declared.span,
                    body,
                    kind,
                    aliases,
                    constraints,
                };
                pending.push((trait_file, body));
            }
        }
        pending
    }
    /// Opts the type that `ty` names out of `Copy`, for `impl ty with
    /// ~trait_name {}`, which can only opt out of `Copy`. Only the file
    /// declaring the type can, so whether it's `Copy` never depends on which
    /// files are checked, and a generic type opts out every type made from
    /// it.
    pub(super) fn opt_out(&mut self, ty: &Name, trait_name: &Name) {
        let Some(trait_index) = self.resolve_trait(trait_name) else {
            return;
        };
        if trait_index != self.std_trait("Copy") {
            let error = CheckError::OptedOutOfTrait(trait_name.to_string());
            self.error(trait_name.span, error);
            return;
        }
        let (file, template, id) = match self.lookup_binding(ty) {
            Ok(Binding::Generic(template)) => (self.templates[template].file, Some(template), None),
            Ok(Binding::Alias(_)) => {
                self.error(ty.span, CheckError::OptedOutAlias(ty.to_string()));
                return;
            }
            _ => match self.resolve_named_type(ty) {
                Some(found) => (self.types[found.id].file, None, Some(found.id)),
                None => return,
            },
        };
        if file != self.cx.file {
            self.error(ty.span, CheckError::OptedOutElsewhere(ty.to_string()));
            return;
        }
        if let Some(template) = template {
            self.templates[template].not_copy = true;
        }
        if let Some(id) = id {
            self.types[id].not_copy = true;
        }
    }
    /// Makes the type that `impl ty with trait_name` is for not `Copy`, if
    /// the trait is `Drop`, since each copy would drop what they share. Only
    /// the file declaring the type can implement it, so a type's values are
    /// dropped the same way everywhere, and the `impl` can't have
    /// `constraints`, so they're dropped the same way for any arguments.
    pub(super) fn drop_impl(
        &mut self,
        ty: &Name,
        trait_name: &Name,
        constraints: &[ast::Constraint],
    ) {
        let drop = self.std_trait("Drop");
        if !matches!(self.lookup(trait_name), Ok(Binding::Trait(index)) if index == drop) {
            return;
        }
        if !constraints.is_empty() {
            self.error(ty.span, CheckError::ConstrainedDrop(ty.to_string()));
        }
        // Its type's errors are found when its functions are declared.
        let (file, template, id) = match self.lookup_binding(ty) {
            Ok(Binding::Generic(template)) => (self.templates[template].file, Some(template), None),
            Ok(Binding::Alias(_)) => {
                self.error(ty.span, CheckError::DropForAlias(ty.to_string()));
                return;
            }
            _ => match self.trial(|checker| checker.resolve_named_type(ty)).0 {
                Some(found) => (self.types[found.id].file, None, Some(found.id)),
                None => return,
            },
        };
        if file != self.cx.file {
            self.error(ty.span, CheckError::DropElsewhere(ty.to_string()));
            return;
        }
        if let Some(template) = template {
            self.templates[template].not_copy = true;
        }
        if let Some(id) = id {
            self.types[id].not_copy = true;
        }
    }
    /// Finds the trait called `name`, returning its index into `traits`.
    pub(super) fn resolve_trait(&mut self, name: &Name) -> Option<usize> {
        match self.lookup(name) {
            Ok(Binding::Trait(index)) => Some(index),
            Ok(_) | Err(LookupError::Captured) => {
                self.error(name.span, CheckError::NotATrait(name.to_string()));
                None
            }
            Err(LookupError::Undeclared) => {
                self.error(name.span, CheckError::UnknownTrait(name.to_string()));
                None
            }
            Err(error) => {
                self.lookup_error(name, error);
                None
            }
        }
    }
    /// Checks that `functions`, from `impl ty with trait_name`, each with its
    /// index into `functions`, are exactly the functions of the trait at
    /// `index` in `traits`, which `self_ty` implements. Labels and types must
    /// match, but parameter names don't need to, since callers never see
    /// them.
    pub(super) fn check_implements(
        &mut self,
        implementation: Implementation,
        functions: Vec<(&Function, usize)>,
    ) {
        let Implementation {
            ty,
            self_ty,
            trait_name,
            index,
            aliases,
            alias_types,
        } = implementation;
        let trait_ = self.traits[index].clone();
        // What `Self` and each alias stand for in this `impl`. An alias that
        // couldn't be worked out has already been reported, so the types
        // that use it aren't compared.
        let alias_type = |alias: &str| match self.impl_aliases[alias_types?].get(alias)? {
            ImplAliasType::Known(ty) => ty.clone(),
            ImplAliasType::Inferring => None,
        };
        let stands_for: Vec<_> = iter::once(Some(self_ty.clone()))
            .chain(trait_.aliases.iter().map(|alias| alias_type(&alias.name)))
            .collect();
        let params: HashMap<_, _> = trait_
            .stand_ins
            .iter()
            .zip(&stands_for)
            .filter_map(|(stand_in, ty)| Some((stand_in.id, ty.clone()?)))
            .collect();
        let unknown: Vec<_> = trait_
            .stand_ins
            .iter()
            .zip(&stands_for)
            .filter(|(_, ty)| ty.is_none())
            .map(|(stand_in, _)| stand_in.clone())
            .collect();
        // `params` also has what a function's own generic parameters stand for.
        let matches = |checker: &mut Self,
                       params: &HashMap<usize, Type>,
                       found: &Option<Type>,
                       expected: &Option<Type>| {
            match (found, expected) {
                (Some(found), Some(expected))
                    if !unknown
                        .iter()
                        .any(|alias| checker.mentions(expected, alias)) =>
                {
                    let expected = checker.substitute(expected, params, trait_name.span);
                    expected.is_none_or(|expected| *found == expected)
                }
                // An unknown type has already been reported.
                _ => true,
            }
        };

        let mut errors = vec![];
        for alias in aliases {
            if !trait_
                .aliases
                .iter()
                .any(|declared| declared.name == alias.name)
            {
                errors.push((
                    alias.span,
                    CheckError::NotInTrait {
                        trait_name: trait_name.to_string(),
                        member: alias.name.clone(),
                    },
                ));
            }
        }
        for &(function, implemented) in &functions {
            let Some(position) = trait_
                .functions
                .iter()
                .position(|declared| declared.name == function.name)
            else {
                errors.push((
                    function.span,
                    CheckError::NotInTrait {
                        trait_name: trait_name.to_string(),
                        member: function.name.clone(),
                    },
                ));
                continue;
            };
            let declared = &trait_.functions[position];
            let expected = &trait_.signatures[position];
            let signature = self.functions[implemented].clone();
            // Its generic parameters can have other names, like its others.
            let is_value = |param: &GenericParam| param.value.is_some();
            let same_generics = function
                .generics
                .iter()
                .map(is_value)
                .eq(declared.generics.iter().map(is_value));
            let mut params = params.clone();
            let own = expected.generics.iter().map(|stand_in| stand_in.id);
            params.extend(own.zip(signature.generics.stand_ins.iter().cloned()));
            // Whether it consumes its receiver and arguments, and borrows
            // what it returns, is part of what callers rely on, like its
            // types.
            let same = function.is_static == declared.is_static
                && function.is_consuming == declared.is_consuming
                && function.borrows() == declared.borrows()
                && function.keeps() == declared.keeps()
                && same_generics
                && signature.params.len() == expected.params.len()
                && signature
                    .params
                    .iter()
                    .zip(&declared.params)
                    .zip(&expected.params)
                    .all(|((found, declared), expected)| {
                        found.label == declared.label
                            && found.consuming == declared.is_consuming
                            && matches(self, &params, &found.ty, expected)
                    })
                && matches(self, &params, &signature.returns, &expected.returns);
            if !same {
                errors.push((
                    function.span,
                    CheckError::TraitFnMismatch {
                        trait_name: trait_name.to_string(),
                        expected: signature_text(declared),
                    },
                ));
            }
        }
        // Functions with a default implementation don't need implementing.
        for declared in trait_
            .functions
            .iter()
            .filter(|declared| declared.body.is_none())
        {
            if !functions
                .iter()
                .any(|(implemented, _)| implemented.name == declared.name)
            {
                errors.push((
                    trait_name.span,
                    CheckError::MissingTraitMember {
                        ty: ty.to_string(),
                        trait_name: trait_name.to_string(),
                        expected: signature_text(declared),
                    },
                ));
            }
        }
        for (span, error) in errors {
            self.error(span, error);
        }
    }
}
