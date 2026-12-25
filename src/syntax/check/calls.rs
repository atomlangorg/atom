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

//! Checking calls of functions, methods, options and values.

use super::*;

/// The types of a call's arguments, which are `None` if they're unknown, and
/// what they compile to.
pub(super) type CheckedArgs = (Vec<Option<Type>>, Vec<ir::Expr>);

/// Whether any of `args` after the one at `index` can run statements, as
/// `Expr::has_control` says.
pub(super) fn has_later_control(args: &[Arg], index: usize) -> bool {
    args[index + 1..].iter().any(|arg| arg.value.has_control())
}

impl<'a> Checker<'a> {
    /// Checks calling `value`, of type `ty`, called `name`, with `args`, at
    /// `span`, which calls its `call` from the standard library's `Call`
    /// trait, as in `adder(a: 3)` for `adder.call(input: (a: 3))`. The
    /// arguments always build its `Input`, which implements `Tuple`.
    pub(super) fn call_value(
        &mut self,
        ty: Option<Type>,
        value: ir::Expr,
        name: &str,
        args: &'a [Arg],
        span: Span,
    ) -> Typed {
        let call = ty.as_ref().and_then(|ty| {
            let not_callable = CheckError::NotCallable {
                name: name.to_string(),
                ty: ty.clone(),
            };
            self.trait_method("Call", "call", ty, span, not_callable)
        });
        let later = args.iter().any(|arg| arg.value.has_control());
        let value = self.keep_operand((value, ty.as_ref()), false, later, &mut vec![]);
        // The input is the only parameter of `call`.
        let (input, returns) = match &call {
            Some(call) => {
                let signature = self.signature_of(call, span);
                let input = signature.params.first().and_then(|param| param.ty.clone());
                (input, signature.returns)
            }
            None => (None, None),
        };
        match input {
            Some(input) if self.elements(input.id).is_some() => {
                let callee = Callee::Value {
                    value,
                    call,
                    input,
                    returns,
                };
                self.call_callee(callee, name.to_string(), args, span, None)
            }
            // Its input is unknown, which has already been reported, or is
            // only known to implement `Tuple`, as a generic type's parameter
            // can be, so the arguments can't build it.
            input => {
                let found = self.tuple(&operands(args), None, Some(span)).ty;
                if let (Some(expected), Some(found)) = (input, found) {
                    let name = name.to_string();
                    let error = CheckError::WrongCallInput {
                        name,
                        expected,
                        found,
                    };
                    self.error(span, error);
                }
                Typed {
                    ty: returns,
                    expr: ir::Expr::Error,
                }
            }
        }
    }
    /// The signature of `callee`, for the code at `span`. Something whose
    /// arguments build a tuple, such as a value with `Call`, is like a
    /// function whose parameters are the tuple's elements.
    pub(super) fn callee_signature(&mut self, callee: &Callee, span: Span) -> Signature<'a> {
        match callee {
            Callee::Function(function) | Callee::Method { function, .. } => {
                self.signature_of(function, span)
            }
            Callee::Value { input, returns, .. } => Signature {
                name: input.name.clone(),
                params: self.tuple_params(input),
                returns: returns.clone(),
                template: None,
                generics: Generics::default(),
                constraints: None,
                consuming: false,
                borrows: None,
                keeps: None,
            },
        }
    }
    /// The parameters whose arguments build the tuple `ty`, which are read
    /// by its labels. `Call`'s `call` only borrows the tuple, so they only
    /// borrow their arguments.
    pub(super) fn tuple_params(&self, ty: &Type) -> Vec<ParamSignature<'a>> {
        let elements = self.elements(ty.id).unwrap_or_default();
        elements
            .iter()
            .map(|element| ParamSignature {
                label: element.label.clone(),
                name: None,
                span: Span::default(),
                ty: Some(element.ty.clone()),
                consuming: false,
            })
            .collect()
    }
    /// The tuple that the arguments for `params` build, or `None` if any of
    /// their types are unknown.
    pub(super) fn params_tuple(&mut self, params: &[ParamSignature]) -> Option<Type> {
        let elements = params.iter().map(|param| {
            Some(TupleElementType {
                label: param.label.clone(),
                ty: param.ty.clone()?,
            })
        });
        let elements = elements.collect::<Option<_>>()?;
        Some(self.tuple_type(elements, None))
    }
    /// Where `value`, of type `ty`, which has just been checked, is, if it
    /// isn't `Copy` or a new value. A `Copy` value only holds `Copy` values,
    /// so what's from one that isn't is a value of its own.
    fn lent_place(&mut self, value: &Expr, ty: Option<&Type>) -> Option<Place> {
        match ty {
            Some(ty) if !self.is_copy(ty) => self.place(value),
            _ => None,
        }
    }
    /// Checks a call to `callee`, called `name`, with `args`, which are
    /// checked as its parameters. Its own generic parameters, if it has any,
    /// are worked out from them and what the call is used as, `expected`.
    pub(super) fn call_callee(
        &mut self,
        callee: Callee,
        name: String,
        args: &'a [Arg],
        span: Span,
        expected: Option<&Type>,
    ) -> Typed {
        if let Some(function) = callee.function()
            && self.is_generic_fn(function)
        {
            let function = function.clone();
            let (function, checked) = self.generic_args(&function, &name, args, expected, span);
            let Some(function) = function else {
                return Typed::UNKNOWN;
            };
            let callee = callee.with(function);
            let signature = self.callee_signature(&callee, span);
            return self.checked_call(callee, name, signature, args, checked, span);
        }
        let signature = self.callee_signature(&callee, span);
        if signature.builds_choice()
            && let [arg] = args
        {
            let ty = signature.params[0].ty.clone();
            let Typed { ty, expr } = self.expr_as(&arg.value, ty.as_ref());
            let held = self.hold(&arg.value, ty.as_ref(), &format!("`{name}`"));
            let checked = (vec![ty], vec![expr]);
            return self.built_choice(callee, name, signature, (arg, held), checked, span);
        }
        let checked = self.args(args, &signature.params, &name);
        self.checked_call(callee, name, signature, args, checked, span)
    }
    /// Checks a call to `callee`, as `checked_call` does, where it's an
    /// option's `new`, which builds a choice holding `arg`. If that can't be
    /// given away, `held` says where it is, as `Checker::hold` does, and the
    /// choice only borrows it.
    fn built_choice(
        &mut self,
        callee: Callee,
        name: String,
        signature: Signature,
        (arg, held): (&Arg, Option<Place>),
        (found, mut lowered): (Vec<Option<Type>>, Vec<ir::Expr>),
        span: Span,
    ) -> Typed {
        let option = match &callee {
            Callee::Method {
                receiver: ir::Expr::Tag { index, .. },
                ..
            } => Some(Step::Option(*index)),
            _ => None,
        };
        let values = iter::once((option, &arg.value));
        self.view(span, vec![held], values, &found, &mut lowered);
        let args = std::slice::from_ref(arg);
        self.checked_call(callee, name, signature, args, (found, lowered), span)
    }
    /// Checks a call to `callee`, as `call_callee` does, against its
    /// `signature`, where `args` have already been checked, with the types
    /// and what they compile to in `checked`.
    pub(super) fn checked_call(
        &mut self,
        callee: Callee,
        name: String,
        signature: Signature,
        args: &[Arg],
        (found, lowered): (Vec<Option<Type>>, Vec<ir::Expr>),
        span: Span,
    ) -> Typed {
        let arity = signature.params.len();
        // Where what it's given is, starting with its receiver, for what it
        // lends.
        let (lends, receiver) = match &callee {
            Callee::Function(function) => (self.lends_of(function.index), None),
            Callee::Method {
                function, place, ..
            } => (self.lends_of(function.index), Some(place.clone())),
            Callee::Value { .. } => (Lends::nothing(), None),
        };
        let mut given: Vec<_> = receiver.into_iter().collect();
        for ((arg, ty), param) in args.iter().zip(&found).zip(&signature.params) {
            let place = self.lent_place(&arg.value, ty.as_ref());
            given.push(place.filter(|_| !param.consuming));
        }
        let returns = self.check_args(name.clone(), args, found, signature, span);
        // A value's arguments build a tuple.
        let build = |tuple: Option<&Type>, fields: Vec<ir::Expr>| match tuple {
            Some(tuple) if fields.len() == arity => ir::Expr::Construct {
                group: tuple.id,
                fields,
            },
            _ => ir::Expr::Error,
        };
        let expr = match callee {
            Callee::Function(function) => ir::Expr::Call {
                function: self.callee(function, span),
                args: lowered,
            },
            Callee::Method {
                function, receiver, ..
            } => ir::Expr::Call {
                function: self.callee(function, span),
                args: iter::once(receiver).chain(lowered).collect(),
            },
            Callee::Value {
                value,
                call: function,
                input,
                ..
            } => {
                let input = build(Some(&input), lowered);
                let function = function.map(|function| self.callee(function, span));
                call(function, vec![value, input])
            }
        };
        let expr = self.project((expr, returns.as_ref()), lends, &given, &name, span);
        Typed { ty: returns, expr }
    }
    /// The generic type that `receiver` names without its arguments, along with
    /// what's called on it, if `method` is called on it or on one of its static
    /// members. A type that isn't written, as in `.some.new(1)`, is `expected`,
    /// which is only one if it has holes.
    pub(super) fn generic_call<'e>(
        &mut self,
        receiver: &'e Expr,
        method: &'e str,
        expected: Option<&Type>,
    ) -> Option<(GenericOwner, GenericCall<'e>)> {
        let (owner, call) = match &receiver.kind {
            ExprKind::Field {
                receiver: owner,
                field,
            } => (
                &**owner,
                GenericCall::Member {
                    member: field,
                    method,
                },
            ),
            _ => (receiver, GenericCall::Static(method)),
        };
        let owner = match &owner.kind {
            ExprKind::Var(name) => match self.lookup(name) {
                Ok(Binding::Generic(template)) => GenericOwner {
                    name: name.clone(),
                    template,
                    implicit: None,
                },
                _ => return None,
            },
            ExprKind::ImplicitType => {
                let ty = expected.filter(|ty| self.has_hole(ty))?;
                let (template, _) = self.found_args(ty)?;
                GenericOwner {
                    name: Name {
                        span: owner.span,
                        ..Name::new(self.templates[template].name)
                    },
                    template,
                    implicit: Some(ty.clone()),
                }
            }
            _ => return None,
        };
        Some((owner, call))
    }
    /// The signature of what `call` calls on `ty` with `args`, if it has it,
    /// without compiling anything, for the code at `span`. If `ty` has
    /// several functions that share its name, it's the only one with the
    /// labels of `args`, if there is one.
    pub(super) fn generic_signature(
        &mut self,
        ty: &Type,
        call: GenericCall,
        args: &[Arg],
        span: Span,
    ) -> Option<Signature<'a>> {
        let (owner, name, is_static) = match call {
            GenericCall::Static(name) => (ty.clone(), name, true),
            GenericCall::Member { member, method } => {
                let found = self.static_member(ty, member)?;
                let value = self.static_member_type(ty, (member, &found), span)?;
                let Member::Method = self.member(&value, method)? else {
                    return None;
                };
                (value, method, false)
            }
        };
        let mut methods = self.methods(&owner, name, is_static);
        if methods.len() > 1 {
            methods.retain(|function| self.has_labels(function, args));
        }
        let [function] = &methods[..] else {
            return None;
        };
        let function = function.clone();
        Some(self.signature_of(&function, span))
    }
    /// What `call` calls on `ty`, if it has it, along with its name, for
    /// `overloaded`, whose arguments have already been checked. Returns `None`
    /// if it can't be found, which has been reported if `ty` has functions
    /// with its name.
    pub(super) fn generic_callee(
        &mut self,
        ty: &Type,
        call: GenericCall,
        overloaded: OverloadCall<'a, '_>,
    ) -> Option<(Callee, String)> {
        match call {
            GenericCall::Static(name) => {
                if self.declared_methods(ty, name, true).is_empty() {
                    return None;
                }
                let function = self.overload(ty, name, true, overloaded)?;
                Some((Callee::Function(function), format!("{ty}.{name}")))
            }
            GenericCall::Member { member, method } => {
                let found = self.static_member(ty, member)?;
                let span = overloaded.span;
                let Typed { ty: value, expr } =
                    self.static_member_value(ty, (member, found), None, span);
                let value = value?;
                let Some(Member::Method) = self.member(&value, method) else {
                    return None;
                };
                let function = self.overload(&value, method, false, overloaded)?;
                let callee = Callee::Method {
                    function,
                    receiver: expr,
                    place: None,
                };
                Some((callee, format!("{value}.{method}")))
            }
        }
    }
    /// Checks a call to what `call` calls on the generic type `owner`, working
    /// out its arguments from what the call returns being `expected`, and from
    /// the types of `args`. Each of `args` is checked in order, taking its type
    /// from its parameter as far as it's known by then, as `generic_args` does.
    /// What it calls can have generic parameters of its own, which
    /// are worked out along with them. Returns `None` without checking anything
    /// if the generic type has nothing that `call` calls.
    pub(super) fn inferred_call(
        &mut self,
        owner: &GenericOwner,
        call: GenericCall,
        args: &'a [Arg],
        span: Span,
        expected: Option<&Type>,
    ) -> Option<Typed> {
        let GenericOwner {
            name,
            template,
            implicit,
        } = owner;
        let template = *template;
        let generic = self.templates[template].generic.clone()?;
        let declared = self.generic_signature(&generic, call, args, span)?;
        // The type's arguments, then what it calls's own.
        let mut stand_ins = self.templates[template].stand_ins.clone();
        let count = stand_ins.len();
        stand_ins.extend(declared.generics.stand_ins.iter().cloned());
        let mut inferring = Inferring {
            args: vec![None; stand_ins.len()],
            stand_ins,
        };
        let type_args = |inferring: &Inferring| -> Option<Vec<_>> {
            inferring.args[..count].iter().cloned().collect()
        };
        if let Some(ty) = implicit {
            self.infer_from(&generic, ty, &mut inferring);
        }
        if let (Some(returns), Some(expected)) = (&declared.returns, expected) {
            self.infer_from(returns, expected, &mut inferring);
        }
        // The type, once every one of its arguments is known.
        let mut made = None;
        let mut held = None;
        let mut found = vec![];
        let mut lowered = vec![];
        let mut kept = vec![];
        let shown = match call {
            GenericCall::Static(function) => format!("`{name}.{function}`"),
            GenericCall::Member { member, method } => format!("`{name}.{member}.{method}`"),
        };
        for (index, arg) in args.iter().enumerate() {
            self.infer_ahead(args, &declared.params, index, &mut inferring, span);
            if made.is_none()
                && let Some(args) = type_args(&inferring)
            {
                made = Some(self.named_instance(template, args, name));
            }
            let param = declared.params.get(index);
            let param_ty = param.and_then(|param| param.ty.as_ref());
            let expected = match &made {
                Some(Some(ty)) if declared.generics.params.is_empty() => {
                    self.param_type(ty, call, args, index, span)
                }
                // It can't be made, which has been reported.
                Some(None) => None,
                _ => param_ty.and_then(|ty| self.expected_arg(ty, &inferring, span)),
            };
            let Typed { ty, mut expr } = self.expr_as(&arg.value, expected.as_ref());
            if declared.builds_choice() && args.len() == 1 {
                held = self.hold(&arg.value, ty.as_ref(), &shown);
            } else if param.is_some_and(|param| param.consuming) {
                self.consume_expr(&arg.value, ty.as_ref(), &shown);
            } else {
                self.lend(&arg.value, ty.as_ref());
                expr = self.stash(&arg.value, ty.as_ref(), expr);
            }
            let owns = param.is_some_and(|param| param.consuming);
            let later = has_later_control(args, index);
            expr = self.keep_operand((expr, ty.as_ref()), owns, later, &mut kept);
            if let (Some(param), Some(ty)) = (param_ty, &ty) {
                self.infer_from(param, ty, &mut inferring);
            }
            found.push(ty);
            lowered.push(expr);
        }
        self.settle(kept);

        let made = match (made, type_args(&inferring)) {
            (Some(made), _) => made,
            (None, Some(args)) => self.named_instance(template, args, name),
            (None, None) => {
                // An unknown argument has been reported, and may be why.
                if found.iter().all(Option::is_some) {
                    let (GenericCall::Static(member) | GenericCall::Member { member, .. }) = call;
                    let error = match implicit {
                        Some(_) => CheckError::CannotInferImplicitType(member.to_string()),
                        None => CheckError::CannotInferGeneric(name.to_string()),
                    };
                    self.error(name.span, error);
                }
                return Some(Typed::UNKNOWN);
            }
        };
        let overloaded = OverloadCall {
            args,
            found: Some(&found),
            expected,
            span,
        };
        let Some((mut callee, name)) =
            made.and_then(|ty| self.generic_callee(&ty, call, overloaded))
        else {
            return Some(Typed::UNKNOWN);
        };
        if let Some(function) = callee.function() {
            match self.generic_call_args(function, &found, expected) {
                Ok(function) => callee = callee.with(function),
                Err(params) => {
                    // An unknown argument has been reported, and may be why.
                    if found.iter().all(Option::is_some) {
                        let function = name;
                        self.error(span, CheckError::CannotInferGenericFn { function, params });
                    }
                    return Some(Typed::UNKNOWN);
                }
            }
        }
        let signature = self.callee_signature(&callee, span);
        let checked = (found, lowered);
        if signature.builds_choice()
            && let [arg] = args
        {
            return Some(self.built_choice(callee, name, signature, (arg, held), checked, span));
        }
        Some(self.checked_call(callee, name, signature, args, checked, span))
    }
    /// The type of the parameter at `index` of what `call` calls on `ty`
    /// with `args`, for the code at `span`.
    pub(super) fn param_type(
        &mut self,
        ty: &Type,
        call: GenericCall,
        args: &[Arg],
        index: usize,
        span: Span,
    ) -> Option<Type> {
        let signature = self.generic_signature(ty, call, args, span)?;
        signature.params.into_iter().nth(index)?.ty
    }
    /// Checks a call to a method on a value or a static function on a type,
    /// returning its return type, or `None` if it can't be determined, along
    /// with what it compiles to.
    pub(super) fn method_call(
        &mut self,
        receiver: &'a Expr,
        method: &str,
        args: &'a [Arg],
        span: Span,
        expected: Option<&Type>,
    ) -> Typed {
        self.forget_call(span);
        // A generic type's name can leave out its arguments when they can be
        // worked out from the call.
        if let Some((owner, call)) = self.generic_call(receiver, method, expected)
            && let Some(typed) = self.inferred_call(&owner, call, args, span, expected)
        {
            return typed;
        }
        let (callee, name) = match self.receiver(receiver, method, expected) {
            // Every type has `Drop`'s `drop`, which only some implement
            // themselves.
            Some(Receiver::Value(ty, lowered))
                if method == "drop" && args.is_empty() && self.custom_drop(ty.id).is_none() =>
            {
                let moved = self.moved(receiver, Some(&ty));
                if let Some(moved) = moved {
                    self.consume(moved, &format!("`{ty}.drop`"));
                }
                return Typed {
                    ty: Some(self.std_type("Unit")),
                    expr: ir::Expr::Drop {
                        value: Box::new(lowered),
                        ty: ty.id,
                    },
                };
            }
            Some(Receiver::Value(ty, lowered)) => match self.member(&ty, method) {
                // A field followed by arguments is called, like any other
                // value.
                Some(Member::Field(index)) => {
                    let field_ty = self.field_type(&ty, index, span);
                    self.lend(receiver, field_ty.as_ref());
                    let lowered = self.stash(receiver, Some(&ty), lowered);
                    let value = ir::Expr::Field {
                        receiver: Box::new(lowered),
                        group: ty.id,
                        index,
                    };
                    return self.call_value(field_ty, value, method, args, span);
                }
                Some(Member::Value(value)) => {
                    let lowered = self.stash(receiver, Some(&ty), lowered);
                    let Typed { ty, expr } = self.generic_value_of(lowered, &ty, &value);
                    return self.call_value(ty, expr, method, args, span);
                }
                Some(Member::Method) => {
                    let overloaded = OverloadCall {
                        args,
                        found: None,
                        expected,
                        span,
                    };
                    let Some(function) = self.overload(&ty, method, false, overloaded) else {
                        return Typed::UNKNOWN;
                    };
                    let name = format!("{ty}.{method}");
                    let receiver = (receiver, ty, lowered);
                    return self.call_method(receiver, function, name, args, span, expected);
                }
                None => {
                    let error = self.no_member(ty, method);
                    self.error(span, error);
                    // The arguments are still checked, so their errors are
                    // found.
                    self.args(args, &[], "");
                    return Typed::UNKNOWN;
                }
            },
            Some(Receiver::Type(ty)) => match self.static_member(&ty, method) {
                // A static function is called like any other function, and an
                // option is a value, so it's called like any other value.
                Some(StaticMember::Function) => {
                    let overloaded = OverloadCall {
                        args,
                        found: None,
                        expected,
                        span,
                    };
                    let Some(function) = self.overload(&ty, method, true, overloaded) else {
                        return Typed::UNKNOWN;
                    };
                    (Callee::Function(function), format!("{ty}.{method}"))
                }
                Some(member @ StaticMember::Option(_)) => {
                    let name = format!("{ty}.{method}");
                    let Typed { ty, expr } =
                        self.static_member_value(&ty, (method, member), None, span);
                    return self.call_value(ty, expr, &name, args, span);
                }
                None => {
                    let error = self.no_static_function(ty, method);
                    self.error(span, error);
                    self.args(args, &[], "");
                    return Typed::UNKNOWN;
                }
            },
            None => {
                self.args(args, &[], "");
                return Typed::UNKNOWN;
            }
        };
        self.call_callee(callee, name, args, span, expected)
    }
    /// Forgets what the method call at `span` was found to give when it was
    /// last checked. It's only part of what it's given if it's found to call a
    /// function that lends that this time, which `place` reads straight
    /// after, and likewise only keeps what it consumes if it's found to call
    /// one that keeps it, which `kept` reads.
    pub(super) fn forget_call(&mut self, span: Span) {
        self.projections.remove(&(self.cx.file, span));
        self.kept_calls.remove(&(self.cx.file, span));
    }
    /// Checks a call at `span` to `function`, a method called `name`, with
    /// `args`, on `receiver`, which has just been checked, along with its
    /// type and what it compiles to. The call is used as `expected`.
    pub(super) fn call_method(
        &mut self,
        (receiver, ty, lowered): (&Expr, Type, ir::Expr),
        function: FnRef,
        name: String,
        args: &'a [Arg],
        span: Span,
        expected: Option<&Type>,
    ) -> Typed {
        // Choosing it only tries its arguments, which consumes nothing, so
        // this is found as if it were straight after the receiver was
        // evaluated. A `consuming fn` consumes its receiver once its
        // arguments have been evaluated, so they can still use it.
        let index = function.index;
        let Signature {
            consuming, keeps, ..
        } = self.functions[index].clone();
        let mut consumed = None;
        let lowered = if consuming {
            consumed = self.moved(receiver, Some(&ty));
            lowered
        } else {
            self.lend(receiver, Some(&ty));
            self.stash(receiver, Some(&ty), lowered)
        };
        // One that's part of a local still is until its arguments have been
        // evaluated.
        let mut kept = vec![];
        let owns = consuming && consumed.is_none();
        let later = args.iter().any(|arg| arg.value.has_control());
        let lowered = self.keep_operand((lowered, Some(&ty)), owns, later, &mut kept);
        let callee = Callee::Method {
            function,
            receiver: lowered,
            place: self.lent_place(receiver, Some(&ty)),
        };
        let shown = format!("`{name}`");
        let called = self.receiving(consumed.as_ref(), |checker| {
            checker.call_callee(callee, name, args, span, expected)
        });
        self.settle(kept);
        if !consuming {
            self.keep_lent(receiver, index, span);
            return called;
        }
        // Consuming a local ends its parts, unless what it returns keeps
        // them, as does calling it on what keeps them.
        let moved = consumed.map(|moved| Kept::new(self.consume(moved, &shown), shown));
        let kept = self.kept(receiver).or(moved);
        if let Some((keeps, kept)) = keeps.zip(kept) {
            let kept = kept.called(keeps, called.ty.clone());
            self.kept_calls.insert((self.cx.file, span), kept);
        }
        called
    }
    /// Checks a call, returning what's called's return type, or `None` if it
    /// can't be determined, along with what it compiles to. A function is
    /// called directly, and other values through the standard library's
    /// `Call` trait. The call is used as `expected`.
    pub(super) fn call(
        &mut self,
        callee: &Name,
        args: &'a [Arg],
        span: Span,
        expected: Option<&Type>,
    ) -> Typed {
        let name = callee.to_string();
        self.projections.remove(&(self.cx.file, span));
        match self.lookup(callee) {
            Ok(Binding::Function(index)) => {
                let function = Callee::Function(self.own_fn(index));
                self.call_callee(function, name, args, span, expected)
            }
            Ok(Binding::Value { .. } | Binding::Global(_)) => {
                let value = Expr {
                    kind: ExprKind::Var(callee.clone()),
                    span: callee.span,
                };
                let Typed { ty, expr } = self.variable(callee, callee.span, None);
                self.lend(&value, ty.as_ref());
                self.call_value(ty, expr, &name, args, span)
            }
            // The arguments are still checked, so their errors are found.
            Ok(Binding::Type(_) | Binding::Alias(_) | Binding::Trait(_) | Binding::Generic(_)) => {
                self.args(args, &[], "");
                self.error(callee.span, CheckError::NotAFunction(name));
                Typed::UNKNOWN
            }
            Err(error) => {
                self.args(args, &[], "");
                self.lookup_error(callee, error);
                Typed::UNKNOWN
            }
        }
    }
    /// Checks a call's arguments, where each is used as the parameter at the
    /// same position in `params`, returning their types, and what they
    /// compile to if none of them have errors. An argument for a parameter
    /// that consumes it is consumed by what's called, which is shown as
    /// `function`, and the call borrows the others.
    pub(super) fn args(
        &mut self,
        args: &'a [Arg],
        params: &[ParamSignature],
        function: &str,
    ) -> CheckedArgs {
        let mut kept = vec![];
        let typed = args.iter().enumerate().map(|(index, arg)| {
            let param = params.get(index);
            let expected = param.and_then(|param| param.ty.as_ref());
            let later = has_later_control(args, index);
            self.arg(arg, (param, expected), function, (later, &mut kept))
        });
        let checked = split(typed.collect());
        self.settle(kept);
        checked
    }
    /// Checks `arg`, which is used as `param`, if there is one, of `function`,
    /// as `args` does, where it's expected to be `expected`. It's kept as
    /// `keep_operand` says, where `later` says whether any after it can run
    /// statements.
    pub(super) fn arg(
        &mut self,
        arg: &'a Arg,
        (param, expected): (Option<&ParamSignature>, Option<&Type>),
        function: &str,
        (later, kept): (bool, &mut Vec<usize>),
    ) -> Typed {
        let mut typed = self.expr_as(&arg.value, expected);
        if param.is_some_and(|param| param.consuming) {
            self.consume_expr(&arg.value, typed.ty.as_ref(), &format!("`{function}`"));
        } else if param.is_some() {
            self.lend(&arg.value, typed.ty.as_ref());
            let expr = std::mem::replace(&mut typed.expr, ir::Expr::Error);
            typed.expr = self.stash(&arg.value, typed.ty.as_ref(), expr);
        }
        let owns = param.is_some_and(|param| param.consuming);
        typed.expr = self.keep_operand((typed.expr, typed.ty.as_ref()), owns, later, kept);
        typed
    }
    /// Checks a call's arguments, whose types are `found`, against the
    /// signature of `function`, returning its return type.
    pub(super) fn check_args(
        &mut self,
        function: String,
        args: &[Arg],
        found: Vec<Option<Type>>,
        signature: Signature,
        span: Span,
    ) -> Option<Type> {
        if args.len() != signature.params.len() {
            self.error(
                span,
                CheckError::WrongArgumentCount {
                    function,
                    expected: signature.params.len(),
                    found: args.len(),
                },
            );
            return signature.returns;
        }

        let params = signature.params.iter().enumerate();
        for ((arg, found), (index, param)) in args.iter().zip(found).zip(params) {
            if arg.label != param.label {
                self.error(
                    arg.span,
                    CheckError::WrongLabel {
                        function: function.clone(),
                        expected: param.label.clone(),
                        found: arg.label.clone(),
                    },
                );
            } else if let (Some(expected), Some(found)) = (&param.ty, found)
                && *expected != found
            {
                self.error(
                    arg.value.span,
                    CheckError::ArgumentTypeMismatch {
                        function: function.clone(),
                        param: param.label.clone().or(param.name.map(str::to_string)),
                        position: index + 1,
                        expected: expected.clone(),
                        found,
                    },
                );
            }
        }

        signature.returns
    }
}
