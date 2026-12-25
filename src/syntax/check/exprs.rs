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

//! Checking expressions, other than calls.

use super::*;

/// What `.member` is used on.
pub(super) enum Receiver {
    /// A value of the type, for its fields and methods, along with what it
    /// compiles to.
    Value(Type, ir::Expr),
    /// The type itself, for its static functions.
    Type(Type),
}

/// A field or methods of a type, which are found with `.name` on a value.
/// Whether it's called is decided by the brackets after it, not by which kind
/// it is.
pub(super) enum Member {
    /// The field's index in the order its group or tuple declares them,
    /// whose type is found with `Checker::field_type`.
    Field(usize),
    /// What stands for the integer that a `let` parameter of its generic type
    /// is, which is read like a field, as in `array.count`.
    Value(Type),
    /// One or more methods, which a call chooses between with
    /// `Checker::overload`.
    Method,
}

/// The index that a generic type's `let` parameter has as a field, which no
/// field does, since it's part of the type, so its values don't hold it.
const VALUE_INDEX: usize = usize::MAX;

/// The result of checking an expression.
pub(super) struct Typed {
    /// `None` if the type couldn't be determined because of an error that has
    /// already been reported.
    pub(super) ty: Option<Type>,
    /// What the expression compiles to, which is only compiled if the program
    /// has no errors.
    pub(super) expr: ir::Expr,
}

impl Typed {
    /// An expression whose error has already been reported.
    pub(super) const UNKNOWN: Self = Self {
        ty: None,
        expr: ir::Expr::Error,
    };

    /// An expression of type `ty` with an error, which has been reported.
    pub(super) fn error(ty: Type) -> Self {
        Self {
            ty: Some(ty),
            expr: ir::Expr::Error,
        }
    }
}

/// Calls the function at `function` in `Checker::callees` with `args`, which
/// is an error if the function couldn't be found.
pub(super) fn call(function: Option<usize>, args: Vec<ir::Expr>) -> ir::Expr {
    match function {
        Some(function) => ir::Expr::Call { function, args },
        None => ir::Expr::Error,
    }
}

/// Splits checked expressions into their types and what they compile to.
pub(super) fn split(typed: Vec<Typed>) -> (Vec<Option<Type>>, Vec<ir::Expr>) {
    typed.into_iter().map(|t| (t.ty, t.expr)).unzip()
}

/// Whether `expr` starts with a member written without a type, as in
/// `.none.new(())`, whose type comes from what the whole expression is used as.
pub(super) fn is_implicit(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::ImplicitType => true,
        ExprKind::Field { receiver, .. } | ExprKind::MethodCall { receiver, .. } => {
            is_implicit(receiver)
        }
        ExprKind::Assume(value) => is_implicit(value),
        _ => false,
    }
}

/// Whether `expr` has a type of its own, rather than being made only of
/// integer literals, or starting with a member written without a type, which
/// take their type from where they're used.
pub(super) fn has_own_type(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int(_) => false,
        _ if is_implicit(expr) => false,
        ExprKind::Unary(UnOp::Neg | UnOp::BitNot, operand) | ExprKind::Paren(operand) => {
            has_own_type(operand)
        }
        ExprKind::Binary(
            lhs,
            BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::Div
            | BinOp::Rem
            | BinOp::BitAnd
            | BinOp::BitOr
            | BinOp::BitXor,
            rhs,
        ) => has_own_type(lhs) || has_own_type(rhs),
        // A shift has the type of what's shifted, whatever it's shifted by.
        ExprKind::Binary(lhs, BinOp::ShiftLeft | BinOp::ShiftRight, _) => has_own_type(lhs),
        ExprKind::If { .. } | ExprKind::Match { .. } => {
            !lacks_type(expr, |value| !has_own_type(value))
        }
        _ => true,
    }
}

/// Whether `expr` can't be checked without knowing what it's used as, since it
/// starts with a member written without a type, or is `[]`, or is made of
/// something that can't.
pub(super) fn needs_type(expr: &Expr) -> bool {
    lacks_type(expr, is_implicit)
}

/// Whether `expr` takes some of its type from what it's used as, where
/// `lacks` says whether something that isn't made of other values does. An
/// array only does if all of its elements do, since any other says what type
/// they have, and an `if` or `match` is the same, as `branches_lack` says.
pub(super) fn lacks_type(expr: &Expr, lacks: fn(&Expr) -> bool) -> bool {
    match &expr.kind {
        ExprKind::Paren(value) => lacks_type(value, lacks),
        ExprKind::Tuple(values) => values.iter().any(|value| lacks_type(&value.value, lacks)),
        ExprKind::Array(values) => values.iter().all(|value| lacks_type(value, lacks)),
        ExprKind::If { .. } | ExprKind::Match { .. } => {
            branches_lack(expr, |value| lacks_type(value, lacks)).unwrap_or_default()
        }
        _ => lacks(expr),
    }
}

/// The labels and values of `args`, which build a tuple.
pub(super) fn operands(args: &[Arg]) -> Vec<(Option<&String>, &Expr)> {
    args.iter()
        .map(|arg| (arg.label.as_ref(), &arg.value))
        .collect()
}

impl<'a> Checker<'a> {
    /// Checks `expr`, where no particular type is expected.
    pub(super) fn expr(&mut self, expr: &'a Expr) -> Typed {
        self.expr_as(expr, None)
    }
    /// Checks `expr`, returning its type, or `None` if it can't be determined
    /// because of an error that has already been reported, along with what it
    /// compiles to. `expected` is the type it's used as, if that's known,
    /// which integer literals take as their type. It doesn't have to match:
    /// whatever uses `expr` checks that. It can have holes for what isn't known
    /// about it yet, as `Checker::hole` says. A `Never` can be used as any type,
    /// since it never gives a value, so it has the type that's expected.
    pub(super) fn expr_as(&mut self, expr: &'a Expr, expected: Option<&Type>) -> Typed {
        // Only a hole says nothing about it.
        let expected = expected.filter(|ty| !self.is_hole(ty));
        let typed = self.expr_kind_as(expr, expected);
        debug_assert!(typed.ty.as_ref().is_none_or(|ty| !self.has_hole(ty)));
        let never = self.std_type("Never");
        if typed.ty.as_ref() != Some(&never) {
            return typed;
        }
        self.evaluated_never = true;
        let Some(expected) = expected.filter(|ty| **ty != never && !self.has_hole(ty)) else {
            return typed;
        };
        let stmts = match typed.expr {
            ir::Expr::Block { stmts, value } if let ir::Expr::Unreachable(_) = *value => stmts,
            never => vec![ir::Stmt::Expr(never)],
        };
        Typed {
            ty: Some(expected.clone()),
            expr: ir::Expr::Block {
                stmts,
                value: Box::new(ir::Expr::Unreachable(expected.id)),
            },
        }
    }
    /// Checks `expr` like `expr_as`, by what kind of expression it is.
    pub(super) fn expr_kind_as(&mut self, expr: &'a Expr, expected: Option<&Type>) -> Typed {
        let span = expr.span;
        match &expr.kind {
            ExprKind::Int(value) => self.int_literal(i128::from(*value), span, expected),
            // A negated literal is checked as one value, so the smallest
            // signed integers can be written.
            ExprKind::Unary(UnOp::Neg, operand) if let ExprKind::Int(value) = &operand.kind => {
                self.int_literal(-i128::from(*value), span, expected)
            }
            ExprKind::Bool(value) => Typed {
                ty: Some(self.std_type("Bool")),
                expr: ir::Expr::Bool(*value),
            },
            ExprKind::Var(name) => self.variable(name, span, expected),
            ExprKind::Unary(op, operand) => self.unary(*op, operand, expected),
            // A call borrows its operands until it's made.
            ExprKind::Binary(lhs, op, rhs) => {
                self.calling(|checker| checker.binary(lhs, *op, rhs, expected))
            }
            ExprKind::Call { callee, args } => {
                self.calling(|checker| checker.call(callee, args, span, expected))
            }
            ExprKind::Construct(fields) => self.construct(span, fields),
            ExprKind::Paren(value) => {
                self.projections.remove(&(self.cx.file, span));
                match expected.and_then(|ty| self.elements(ty.id)) {
                    // A tuple with one unlabelled element is built from a value in
                    // brackets, as in `(1)`.
                    Some([element]) if element.label.is_none() => {
                        self.tuple(&[(None, value)], expected, Some(span))
                    }
                    _ => self.expr_as(value, expected),
                }
            }
            ExprKind::Tuple(values) => {
                // One that's matched isn't built, as `matched` says.
                let built = self
                    .cx
                    .current_fn
                    .as_ref()
                    .is_none_or(|function| function.matching != Some(span));
                self.tuple(&operands(values), expected, built.then_some(span))
            }
            ExprKind::Array(values) => self.array(values, expected, span),
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                self.calling(|checker| checker.method_call(receiver, method, args, span, expected))
            }
            ExprKind::Assume(value) => {
                self.calling(|checker| checker.assume(value, span, expected))
            }
            ExprKind::Field { receiver, field } => self.field(receiver, field, span, expected),
            ExprKind::GenericType { name, .. } => {
                self.error(span, CheckError::TypeAsValue(name.to_string()));
                Typed::UNKNOWN
            }
            ExprKind::ImplicitType => {
                unreachable!("the parser only writes an implicit type before a member")
            }
            ExprKind::SelfValue => {
                let name = Name {
                    span,
                    ..Name::new("self")
                };
                match self.lookup(&name) {
                    Ok(Binding::Value { ty, local, .. }) => {
                        if !self.path_base(span) {
                            self.use_local(local, "self", span);
                        }
                        Typed {
                            ty,
                            expr: ir::Expr::Local(local),
                        }
                    }
                    Ok(_) => unreachable!("only methods declare `self`, as a value"),
                    Err(LookupError::Undeclared) => {
                        let in_static = self.cx.current_fn.as_ref().is_some_and(|f| f.is_static);
                        self.error(
                            span,
                            if in_static {
                                CheckError::SelfInStatic
                            } else {
                                CheckError::SelfOutsideImpl
                            },
                        );
                        Typed::UNKNOWN
                    }
                    Err(error) => {
                        self.lookup_error(&name, error);
                        Typed::UNKNOWN
                    }
                }
            }
            ExprKind::Assign { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Loop { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue(_)
            | ExprKind::Return(_) => self.control_as(expr, expected),
        }
    }
    /// Checks `name`, written at `span`, which is used as `expected`.
    pub(super) fn variable(&mut self, name: &Name, span: Span, expected: Option<&Type>) -> Typed {
        match self.lookup(name) {
            Ok(Binding::Value { ty, local, .. }) => {
                if !self.path_base(span) {
                    self.use_local(local, &name.to_string(), span);
                }
                Typed {
                    ty,
                    expr: ir::Expr::Local(local),
                }
            }
            Ok(Binding::Global(index)) => Typed {
                ty: self.global_type(index),
                expr: ir::Expr::Global(index),
            },
            Ok(Binding::Function(index)) => {
                let function = self.own_fn(index);
                self.function_value(function, &name.to_string(), expected, span)
            }
            // A generic parameter that stands for an integer is read like any
            // other value.
            Ok(Binding::Type(value)) if self.is_value(&value) => {
                self.generic_value_of(self.unit(), &self.std_type("Unit"), &value)
            }
            Ok(Binding::Type(_) | Binding::Alias(_) | Binding::Generic(_)) => {
                self.error(span, CheckError::TypeAsValue(name.to_string()));
                Typed::UNKNOWN
            }
            Ok(Binding::Trait(_)) => {
                self.error(span, CheckError::TraitAsValue(name.to_string()));
                Typed::UNKNOWN
            }
            Err(error) => {
                self.lookup_error(name, error);
                Typed::UNKNOWN
            }
        }
    }
    /// Checks an integer literal of `value`, which may be negated, used as
    /// `expected`. It must fit in its type.
    pub(super) fn int_literal(
        &mut self,
        value: i128,
        span: Span,
        expected: Option<&Type>,
    ) -> Typed {
        let ty = self.int_type_for(expected);
        let (bits, signed) = self.int_type(&ty).expect("literals have integer types");
        let (min, max) = int_range(bits, signed);
        if !(min..=max).contains(&value) {
            self.error(
                span,
                CheckError::IntOutOfRange {
                    value,
                    ty: ty.clone(),
                    min,
                    max,
                },
            );
            return Typed::error(ty);
        }

        // Stored as its bits, so a negative value is in two's complement.
        let bits = (value as u128 & (u128::MAX >> (128 - bits))) as u64;
        Typed {
            expr: ir::Expr::Int {
                value: bits,
                ty: ty.id,
            },
            ty: Some(ty),
        }
    }
    /// Checks `op operand`, which calls a function of a trait from the
    /// standard library, as `UnOp::trait_function` says, such as
    /// `operand.negate()` from `Negate` for `-operand`. The operand's type
    /// must implement the trait, and the result is the function's. The
    /// operand is used as `expected`, which is what the operator is used as.
    pub(super) fn unary(&mut self, op: UnOp, operand: &'a Expr, expected: Option<&Type>) -> Typed {
        let (trait_name, method) = op.trait_function();
        let span = operand.span;
        let Typed { ty, expr } = self.expr_as(operand, expected);
        // Its function borrows it.
        let expr = self.stash(operand, ty.as_ref(), expr);
        let function = ty
            .as_ref()
            .and_then(|ty| self.operator_method(op.symbol(), trait_name, method, ty, span));
        // The result's type comes from the function, so it's unknown without
        // it.
        let returns = function
            .as_ref()
            .and_then(|function| self.signature_of(function, span).returns);
        let function = function.map(|function| self.callee(function, span));
        Typed {
            ty: returns.map(|returns| self.named_like(returns, ty.as_ref())),
            expr: call(function, vec![expr]),
        }
    }
    /// Checks `value!!`, written at `span`, which calls `assumeOk` from the
    /// standard library's `Assume`, like `value.assumeOk()`, so `value` takes
    /// its type from what it's used as, `expected`, in the same cases. The
    /// type of `value` must implement the trait, and the result is the
    /// function's.
    pub(super) fn assume(&mut self, value: &'a Expr, span: Span, expected: Option<&Type>) -> Typed {
        self.forget_call(span);
        let (trait_name, method) = ast::ASSUME_FUNCTION;
        let expected = expected.filter(|_| is_implicit(value));
        let Typed { ty, expr } = self.expr_as(value, expected);
        let Some(ty) = ty else {
            return Typed::UNKNOWN;
        };
        let function =
            self.operator_method(ast::ASSUME_SYMBOL, trait_name, method, &ty, value.span);
        match function {
            Some(function) => {
                let name = format!("{ty}.{method}");
                self.call_method((value, ty, expr), function, name, &[], span, None)
            }
            None => Typed::UNKNOWN,
        }
    }
    /// Finds `method` of `ty`, which the operator `op` calls, as an index
    /// into `functions`, as `trait_method` does, for the code at `span`.
    pub(super) fn operator_method(
        &mut self,
        op: &'static str,
        trait_name: &'static str,
        method: &str,
        ty: &Type,
        span: Span,
    ) -> Option<FnRef> {
        let found = ty.clone();
        let not_implemented = if op == BinOp::Div.symbol() && self.int_type(ty).is_some() {
            CheckError::DividedInteger { found }
        } else {
            CheckError::NotImplemented {
                op,
                trait_name,
                found,
            }
        };
        self.trait_method(trait_name, method, ty, span, not_implemented)
    }
    /// Finds `method` of `ty`, as an index into `functions`, which the
    /// compiler calls for some syntax, such as an operator. `ty` must
    /// implement the standard library's trait called `trait_name`, or
    /// `not_implemented` is reported at `span`.
    pub(super) fn trait_method(
        &mut self,
        trait_name: &str,
        method: &str,
        ty: &Type,
        span: Span,
        not_implemented: CheckError,
    ) -> Option<FnRef> {
        let trait_index = self.std_trait(trait_name);
        match self.trait_fn(ty, trait_index, method) {
            Some(found) if self.implements(ty, trait_index) => Some(found),
            found => {
                // It may be implemented only where its constraints are met.
                let error = found
                    .and_then(|declared| self.unmet(ty, method, &declared))
                    .unwrap_or(not_implemented);
                self.error(span, error);
                None
            }
        }
    }
    /// Checks `lhs op rhs`, which calls a function of a trait from the
    /// standard library, as `BinOp::trait_function` says, such as
    /// `lhs.add(rhs)` from `Add` for `lhs + rhs`. The type of `lhs` must
    /// implement the trait, `rhs` must be its implementation's `Rhs`, and the
    /// result is the function's. Unless it's a comparison, the operands are
    /// used as `expected`, which is what the operator is used as.
    pub(super) fn binary(
        &mut self,
        lhs: &'a Expr,
        op: BinOp,
        rhs: &'a Expr,
        expected: Option<&Type>,
    ) -> Typed {
        let (trait_name, method) = op.trait_function();
        let (lhs_span, rhs_span) = (lhs.span, rhs.span);
        let expected = expected.filter(|_| !op.is_comparison());
        // An operand made only of integer literals has no type of its own, so
        // in `0 == byte`, the `0` takes its type from `byte`. What a shift is
        // shifted by doesn't have the type of what's shifted.
        let is_shift = matches!(op, BinOp::ShiftLeft | BinOp::ShiftRight);
        // The operator's method borrows both operands.
        let (lhs_expr, rhs_expr) = (lhs, rhs);
        let later = rhs.has_control();
        let takes_type = !is_shift && !has_own_type(lhs) && has_own_type(rhs);
        let (mut lhs, rhs_first) = if takes_type && lhs.has_control() {
            // They're checked in the order they're evaluated if that could
            // make a difference, so `rhs` is only tried.
            let (ahead, _) = self.trial(|checker| checker.expr_as(rhs, expected).ty);
            (self.expr_as(lhs, ahead.as_ref().or(expected)), None)
        } else if takes_type {
            let mut rhs = self.expr_as(rhs, expected);
            self.lend(rhs_expr, rhs.ty.as_ref());
            rhs.expr = self.stash(rhs_expr, rhs.ty.as_ref(), rhs.expr);
            (self.expr_as(lhs, rhs.ty.as_ref().or(expected)), Some(rhs))
        } else {
            (self.expr_as(lhs, expected), None)
        };
        self.lend(lhs_expr, lhs.ty.as_ref());
        lhs.expr = self.stash(lhs_expr, lhs.ty.as_ref(), lhs.expr);
        lhs.expr = self.keep_operand((lhs.expr, lhs.ty.as_ref()), false, later, &mut vec![]);
        let op = op.symbol();
        let signature = lhs
            .ty
            .as_ref()
            .and_then(|ty| self.operator_method(op, trait_name, method, ty, lhs_span))
            .map(|function| {
                let signature = self.signature_of(&function, lhs_span);
                (self.callee(function, lhs_span), signature)
            });

        // The right operand is the method's argument, so it's used as its
        // parameter's type, like any other argument.
        let param = signature
            .as_ref()
            .and_then(|(_, signature)| signature.params.first()?.ty.clone());
        let rhs = match rhs_first {
            Some(rhs) => rhs,
            None => {
                let mut rhs = self.expr_as(rhs, param.as_ref().or(expected));
                self.lend(rhs_expr, rhs.ty.as_ref());
                rhs.expr = self.stash(rhs_expr, rhs.ty.as_ref(), rhs.expr);
                rhs
            }
        };
        let mut function = signature.as_ref().map(|&(function, _)| function);
        if let Some((param, found)) = param.zip(rhs.ty)
            && param != found
        {
            let expected = self.named_like(param, lhs.ty.as_ref());
            self.error(
                rhs_span,
                CheckError::InvalidOperand {
                    op,
                    expected,
                    found,
                },
            );
            function = None;
        }

        let returns = signature.and_then(|(_, signature)| signature.returns);
        Typed {
            ty: returns.map(|returns| self.named_like(returns, lhs.ty.as_ref())),
            expr: call(function, vec![lhs.expr, rhs.expr]),
        }
    }
    /// `ty`, named as `operand` is if it's the same type, such as `Int`
    /// rather than the `IntS64` that an operator's `impl` is for.
    pub(super) fn named_like(&self, ty: Type, operand: Option<&Type>) -> Type {
        operand
            .filter(|operand| **operand == ty)
            .cloned()
            .unwrap_or(ty)
    }
    /// Checks a tuple built from `values`, labelled like the elements of its
    /// type. If it has the labels of `expected`, its values take their types
    /// from its elements, and it's that type if they're the same. Otherwise,
    /// its elements are named after their labels, so `(x: 1)` is `(x: Int)`,
    /// and the elements without labels can't be read.
    ///
    /// If it's `built`, at the place given, rather than only matched, as
    /// `matched` says, it consumes its values, or only borrows them, as
    /// `hold` says.
    pub(super) fn tuple(
        &mut self,
        values: &[(Option<&'a String>, &'a Expr)],
        expected: Option<&Type>,
        built: Option<Span>,
    ) -> Typed {
        let expected_elements = expected
            .and_then(|ty| self.elements(ty.id))
            .filter(|elements| {
                elements.len() == values.len()
                    && elements
                        .iter()
                        .zip(values)
                        .all(|(element, (label, _))| element.label.as_ref() == *label)
            })
            .map(<[_]>::to_vec);
        let mut held = vec![];
        let mut kept = vec![];
        let lent = self.lent_count();
        let typed: Vec<_> = values
            .iter()
            .enumerate()
            .map(|(index, &(_, value))| {
                let element = expected_elements
                    .as_ref()
                    .map(|elements| &elements[index].ty);
                let mut typed = self.expr_as(value, element);
                let owns = if built.is_some() {
                    let place = self.hold(value, typed.ty.as_ref(), "building a tuple");
                    let owns = place.is_none();
                    held.push(place);
                    owns
                } else {
                    // What it's matched with borrows it, so the others can't
                    // consume it.
                    self.lend(value, typed.ty.as_ref());
                    self.place(value).is_none()
                };
                let later = values[index + 1..]
                    .iter()
                    .any(|(_, value)| value.has_control());
                let operand = (typed.expr, typed.ty.as_ref());
                typed.expr = self.keep_operand(operand, owns, later, &mut kept);
                typed
            })
            .collect();
        let (found, mut lowered) = split(typed);
        self.settle(kept);
        self.forget_lent(lent);
        if let Some(span) = built {
            let values = values.iter().enumerate();
            let values = values.map(|(index, (_, value))| (Some(Step::Field(index)), *value));
            self.view(span, held, values, &found, &mut lowered);
        }

        // An element whose type is unknown has already been reported.
        let is_known = expected.is_some_and(|ty| !self.has_hole(ty));
        let is_expected = expected_elements.is_some_and(|elements| {
            is_known
                && elements
                    .iter()
                    .zip(&found)
                    .all(|(element, found)| found.as_ref().is_none_or(|found| *found == element.ty))
        });
        let ty = if is_expected {
            expected.cloned()
        } else {
            let elements = values.iter().zip(found).map(|((label, _), ty)| {
                Some(TupleElementType {
                    label: label.cloned(),
                    ty: ty?,
                })
            });
            let elements = elements.collect::<Option<_>>();
            elements.map(|elements| self.tuple_type(elements, None))
        };
        let expr = match &ty {
            Some(ty) => ir::Expr::Construct {
                group: ty.id,
                fields: lowered,
            },
            None => ir::Expr::Error,
        };
        Typed { ty, expr }
    }
    /// The type of the elements of an array of `values`, if the first of them
    /// takes its type from what it's used as, and what's `expected` of them
    /// doesn't say all of it, but one after it does. So in `[1, byte]`, `1` has
    /// the type of `byte`. Those are only tried, since they're evaluated after
    /// it.
    fn element_ahead(&mut self, values: &'a [Expr], expected: Option<&Type>) -> Option<Type> {
        let (first, rest) = values.split_first()?;
        let lacks = |value: &Expr| lacks_type(value, |value| !has_own_type(value));
        if !lacks(first) || expected.is_some_and(|ty| !self.has_hole(ty)) {
            return None;
        }
        // One without a type of its own can still have one with what's
        // expected, but only says more than the first if that can't.
        let (without, with): (Vec<_>, Vec<_>) = rest.iter().partition(|value| lacks(value));
        let without = without.into_iter().filter(|_| needs_type(first));
        with.into_iter()
            .chain(without)
            .find_map(|value| self.trial(|checker| checker.expr_as(value, expected).ty).0)
    }
    /// Checks an array of `values`, written at `span`, which is an `Array` from
    /// the standard library. Its elements take their type from those of
    /// `expected`, if that's an array too, and otherwise from the first of
    /// them that has a type of its own, as `element_ahead` says, and must all
    /// have the same type. Like a tuple, it consumes them,
    /// or only borrows them, as `hold` says.
    fn array(&mut self, values: &'a [Expr], expected: Option<&Type>, span: Span) -> Typed {
        let expected_element = expected.and_then(|ty| self.array_element(ty, span));
        let expected_element = self
            .element_ahead(values, expected_element.as_ref())
            .or(expected_element);
        let mut element: Option<Type> = None;
        let mut has_error = false;
        let mut held = vec![];
        let mut found = vec![];
        let mut lowered = vec![];
        let mut kept = vec![];
        let lent = self.lent_count();
        for (index, value) in values.iter().enumerate() {
            let used_as = element.as_ref().or(expected_element.as_ref());
            let Typed { ty, expr } = self.expr_as(value, used_as);
            let place = self.hold(value, ty.as_ref(), "building an array");
            let later = values[index + 1..].iter().any(Expr::has_control);
            let expr = self.keep_operand((expr, ty.as_ref()), place.is_none(), later, &mut kept);
            held.push(place);
            match (&element, &ty) {
                (Some(expected), Some(found)) if expected != found => {
                    let error = CheckError::ArrayElementMismatch {
                        expected: expected.clone(),
                        found: found.clone(),
                    };
                    self.error(value.span, error);
                    has_error = true;
                }
                (None, Some(found)) => element = Some(found.clone()),
                (_, None) => has_error = true,
                _ => {}
            }
            found.push(ty);
            lowered.push(expr);
        }
        self.settle(kept);
        self.forget_lent(lent);
        let steps = values.iter().enumerate();
        let steps = steps.map(|(index, value)| (Some(Step::Field(index)), value));
        self.view(span, held, steps, &found, &mut lowered);

        if values.is_empty() {
            element = expected_element.filter(|element| !self.has_hole(element));
            if element.is_none() {
                self.error(span, CheckError::CannotInferElement);
            }
        }
        let Some(element) = element else {
            return Typed::UNKNOWN;
        };
        let count = self.value(values.len() as u64);
        let template = self.std_template("Array");
        let Some(ty) = self.instance(template, vec![element, count], span) else {
            return Typed::UNKNOWN;
        };
        let expr = match has_error {
            true => ir::Expr::Error,
            false => ir::Expr::Construct {
                group: ty.id,
                fields: lowered,
            },
        };
        // It's named as it's expected to be, if it's the same type.
        let ty = self.named_like(ty, expected);
        Typed { ty: Some(ty), expr }
    }
    /// Checks the receiver of a field access or method call, which is followed
    /// by `.member`. A type's name is the type itself, for its static
    /// functions. A file's name gets its own error, since `::` was probably
    /// meant.
    ///
    /// A generic type's name can leave out its arguments when the value is
    /// used as `expected`, if that's made from it, as in `Optional.none`. A
    /// member written without a type, as in `.none`, is a member of
    /// `expected` itself, which is what the expression it starts is used as.
    pub(super) fn receiver(
        &mut self,
        receiver: &'a Expr,
        member: &str,
        expected: Option<&Type>,
    ) -> Option<Receiver> {
        if let ExprKind::ImplicitType = receiver.kind {
            // If it has holes, `Checker::inferred_call` has tried to fill them,
            // so the type is only useful for saying what it doesn't have.
            let expected = expected
                .filter(|ty| !self.has_hole(ty) || self.static_member(ty, member).is_none());
            let Some(ty) = expected else {
                let error = CheckError::CannotInferImplicitType(member.to_string());
                self.error(receiver.span, error);
                return None;
            };
            return Some(Receiver::Type(ty.clone()));
        }
        if let ExprKind::GenericType { name, args } = &receiver.kind {
            let ty = self.generic_type(name, args)?;
            return Some(Receiver::Type(ty));
        }
        if let ExprKind::Var(name) = &receiver.kind {
            match self.lookup(name) {
                Ok(Binding::Type(ty)) if !self.is_value(&ty) => return Some(Receiver::Type(ty)),
                Ok(Binding::Generic(_)) => {
                    let type_name = TypeName::Named(name.clone());
                    let ty = self.type_in_context(&type_name, &[expected])?;
                    return Some(Receiver::Type(ty));
                }
                Err(LookupError::Undeclared)
                    if name.file.is_none()
                        && self.files[self.cx.file]
                            .imports
                            .iter()
                            .any(|import| import.name == name.name) =>
                {
                    self.error(
                        receiver.span,
                        CheckError::FileNotValue {
                            file: name.name.clone(),
                            member: member.to_string(),
                        },
                    );
                    return None;
                }
                _ => {}
            }
        }
        // In `.none.new(())`, the type of `.none` is what the whole expression
        // is used as, so that's passed down to it. Any other receiver's type
        // is its own.
        let expected = expected.filter(|_| is_implicit(receiver));
        let Typed { ty, expr } = self.expr_as(receiver, expected);
        Some(Receiver::Value(ty?, expr))
    }
    /// Finds the field or methods of `ty` called `name`. A tuple's elements
    /// are its fields, found by the names `ty` was found with. A method is
    /// only found if `ty` meets its `impl`'s constraints.
    pub(super) fn member(&self, ty: &Type, name: &str) -> Option<Member> {
        if self.elements(ty.id).is_some()
            && let Some(index) = self
                .element_names(ty)
                .iter()
                .position(|element| element.as_deref() == Some(name))
        {
            return Some(Member::Field(index));
        }
        let fields = self.fields(ty.id);
        if let Some(index) = fields.iter().position(|field| field.name == name) {
            return Some(Member::Field(index));
        }
        if let Some(value) = self.generic_value(ty, name) {
            return Some(Member::Value(value));
        }
        (!self.methods(ty, name, false).is_empty()).then_some(Member::Method)
    }
    /// The methods of `ty` called `name`, or its static functions if
    /// `is_static`, which are only found if `ty` meets their `impl`s'
    /// constraints. A parameter that the current `impl` constrains has the
    /// methods of the traits it's constrained to.
    pub(super) fn methods(&self, ty: &Type, name: &str, is_static: bool) -> Vec<FnRef> {
        if !is_static && let Some(function) = self.constrained_method(ty, name) {
            return vec![function];
        }
        let mut declared = self.declared_methods(ty, name, is_static);
        declared.retain(|function| self.meets(function));
        declared
    }
    /// The methods of `ty` called `name`, or its static functions if
    /// `is_static`, whether or not `ty` meets their `impl`s' constraints, in
    /// the order they're declared.
    pub(super) fn declared_methods(&self, ty: &Type, name: &str, is_static: bool) -> Vec<FnRef> {
        let (owner, args) = self.owner(ty);
        let info = &self.types[owner];
        let table = if is_static {
            &info.statics
        } else {
            &info.methods
        };
        let indexes = table.get(name).map(Vec::as_slice).unwrap_or_default();
        indexes
            .iter()
            .map(|&index| self.fn_ref(index, args.clone()))
            .collect()
    }
    /// The error for `ty` not having its method called `name`, or its static
    /// function if `is_static`, because it doesn't meet the constraints of
    /// their `impl`s, if that's why.
    pub(super) fn unmet_methods(
        &self,
        ty: &Type,
        name: &str,
        is_static: bool,
    ) -> Option<CheckError> {
        self.declared_methods(ty, name, is_static)
            .iter()
            .find_map(|declared| self.unmet(ty, name, declared))
    }
    /// The `id` of the type whose `impl`s declare the functions of `ty`,
    /// along with what its generic type's parameters stand for in `ty`. A
    /// type made from a generic type shares the functions of the one made
    /// with its own parameters.
    pub(super) fn owner(&self, ty: &Type) -> (usize, Vec<Type>) {
        if let Some((template, args)) = self.found_args(ty)
            && let Some(generic) = &self.templates[template].generic
        {
            return (generic.id, args);
        }
        (ty.id, vec![])
    }
    /// Whether `ty` implements the trait at `trait_index` in `traits`, which
    /// a type made from a generic type only does if its arguments meet the
    /// constraints of the `impl` that implements it. A parameter that the
    /// current `impl` constrains implements the traits it's constrained to.
    /// A generic type's parameter implements the traits its generic type
    /// constrains it to, and so does a trait's alias, in the trait.
    ///
    /// The standard library's `Tuple` is implemented by every tuple, and
    /// its `Choice` by every choice, and nothing else, without an `impl`.
    /// Its `Copy` is implemented by every type that doesn't opt out, as
    /// `is_copy` says, and its `Drop` by every type.
    pub(super) fn implements(&self, ty: &Type, trait_index: usize) -> bool {
        if trait_index == self.std_trait("Copy") {
            return self.is_copy(ty);
        }
        if trait_index == self.std_trait("Drop") {
            return true;
        }
        if self.constraint_on(ty, trait_index).is_some() {
            return true;
        }
        let constrained_alias = self
            .traits
            .iter()
            .flat_map(|trait_| &trait_.constraints)
            .any(|constraint| constraint.alias == *ty && constraint.trait_index == trait_index);
        if constrained_alias {
            return true;
        }
        if trait_index == self.std_trait("Tuple") {
            return self.elements(ty.id).is_some();
        }
        if trait_index == self.std_trait("Choice") {
            return self.options(ty.id).is_some();
        }
        let (owner, args) = self.owner(ty);
        self.implementations
            .get(&(owner, trait_index))
            .is_some_and(|implementation| {
                self.unmet_constraint(implementation.constraints, &args)
                    .is_none()
            })
    }
    /// Finds the static functions or option of `ty` called `name`. They
    /// never share a name, since declaring one as the other is an error.
    pub(super) fn static_member(&self, ty: &Type, name: &str) -> Option<StaticMember> {
        if !self.methods(ty, name, true).is_empty() {
            return Some(StaticMember::Function);
        }
        let (index, _) = self.option(ty, name)?;
        Some(StaticMember::Option(index))
    }
    /// `member` of `ty`, called `name`, used as a value, which is expected
    /// to be `expected`, for the code at `span`. A static function is an
    /// `Fn`, and an option is its `ChoiceOption`, so naming it doesn't create
    /// the choice.
    pub(super) fn static_member_value(
        &mut self,
        ty: &Type,
        (name, member): (&str, StaticMember),
        expected: Option<&Type>,
        span: Span,
    ) -> Typed {
        match member {
            StaticMember::Function => match self.function_as_value(ty, name, expected, span) {
                Some(function) => {
                    let shown = format!("{ty}.{name}");
                    self.function_value(function, &shown, expected, span)
                }
                None => Typed::UNKNOWN,
            },
            StaticMember::Option(index) => self.option_value(ty.clone(), index, span),
        }
    }
    /// The type of `member` of `ty`, called `name`, used as a value, like
    /// `static_member_value`, without compiling it, or `None` if it's unknown
    /// or it's one of several static functions that aren't generic themselves.
    pub(super) fn static_member_type(
        &mut self,
        ty: &Type,
        (name, member): (&str, &StaticMember),
        span: Span,
    ) -> Option<Type> {
        match member {
            StaticMember::Function => {
                let mut functions = self.methods(ty, name, true);
                functions.retain(|function| !self.is_generic_fn(function));
                match &functions[..] {
                    [function] => self.function_type(function, span),
                    _ => None,
                }
            }
            StaticMember::Option(index) => self.option_value(ty.clone(), *index, span).ty,
        }
    }
    /// Finds the option of `ty` called `name`, if `ty` is a choice, returning
    /// its index in the order they're declared, and the type of the value it
    /// holds, which is `None` if it's unknown.
    pub(super) fn option(&self, ty: &Type, name: &str) -> Option<(usize, Option<Type>)> {
        let options = self.options(ty.id)?;
        let index = options.iter().position(|option| option.decl.name == name)?;
        Some((index, options[index].ty.clone()))
    }
    /// The error for `name` not being a field or method of `ty`, which points
    /// out an option or static function with that name.
    pub(super) fn no_member(&self, ty: Type, name: &str) -> CheckError {
        if let Some(error) = self.unmet_methods(&ty, name, false) {
            return error;
        }
        let member = name.to_string();
        match self.static_member(&ty, name) {
            Some(found) => CheckError::NeedsType {
                ty,
                member,
                kind: found.kind(),
            },
            None => CheckError::NoMember { ty, member },
        }
    }
    /// The error for `name` not being an option or static function of `ty`,
    /// which points out a field or method with that name.
    pub(super) fn no_static_function(&self, ty: Type, name: &str) -> CheckError {
        if let Some(error) = self.unmet_methods(&ty, name, true) {
            return error;
        }
        let kind = match self.member(&ty, name) {
            Some(Member::Field(_) | Member::Value(_)) => MemberKind::Field,
            Some(Member::Method) => MemberKind::Method,
            None if self.options(ty.id).is_some() => {
                return CheckError::NoOption {
                    ty,
                    option: name.to_string(),
                };
            }
            None => {
                return CheckError::NoStaticFunction {
                    ty,
                    function: name.to_string(),
                };
            }
        };
        CheckError::NeedsValue {
            ty,
            member: name.to_string(),
            kind,
        }
    }
    /// Checks a field access, returning the field's type, or `None` if it
    /// can't be determined, along with what it compiles to.
    pub(super) fn field(
        &mut self,
        receiver: &'a Expr,
        field: &str,
        span: Span,
        expected: Option<&Type>,
    ) -> Typed {
        if let Some(inferred) = self.inferred_member(receiver, field, expected, span) {
            return inferred;
        }
        // Reading a field of a local, or of a field of one, only uses that
        // part of the local, which is checked once it's known which part.
        let base = match &self.cx.current_fn {
            Some(function) if function.path_base.is_none() => field_path_base(receiver),
            _ => None,
        };
        let checked = self.reading_field(receiver, field, |checker| {
            if base.is_some() {
                checker.function().path_base = base;
            }
            let checked = checker.receiver(receiver, field, expected);
            if base.is_some() {
                checker.function().path_base = None;
                let index = match &checked {
                    Some(Receiver::Value(ty, _)) => match checker.member(ty, field) {
                        Some(Member::Field(index)) => Some(index),
                        Some(Member::Value(_)) => Some(VALUE_INDEX),
                        _ => None,
                    },
                    _ => None,
                };
                checker.use_path(receiver, field, index, span);
            }
            checked
        });
        let Some(checked) = checked else {
            return Typed::UNKNOWN;
        };
        let error = match checked {
            Receiver::Value(ty, lowered) => match self.member(&ty, field) {
                Some(Member::Field(index)) => {
                    self.fields_read.insert((self.cx.file, span), index);
                    // Reading a field only borrows the rest of a new value.
                    let receiver = self.stash(receiver, Some(&ty), lowered);
                    return Typed {
                        ty: self.field_type(&ty, index, span),
                        expr: ir::Expr::Field {
                            receiver: Box::new(receiver),
                            group: ty.id,
                            index,
                        },
                    };
                }
                Some(Member::Value(value)) => {
                    let receiver = self.stash(receiver, Some(&ty), lowered);
                    return self.generic_value_of(receiver, &ty, &value);
                }
                Some(Member::Method) => CheckError::MemberNotValue {
                    ty,
                    member: field.to_string(),
                    kind: MemberKind::Method,
                },
                None => self.no_member(ty, field),
            },
            Receiver::Type(ty) => match self.static_member(&ty, field) {
                Some(member) => {
                    return self.static_member_value(&ty, (field, member), expected, span);
                }
                None => self.no_static_function(ty, field),
            },
        };
        self.error(span, error);
        Typed::UNKNOWN
    }
    /// The integer that `value` stands for, which `Checker::generic_value`
    /// found for `ty`, the type of `receiver`, which it's read from.
    pub(super) fn generic_value_of(&self, receiver: ir::Expr, ty: &Type, value: &Type) -> Typed {
        Typed {
            ty: Some(self.std_type("IntU")),
            expr: ir::Expr::GenericValue {
                receiver: Box::new(receiver),
                ty: ty.id,
                value: value.id,
            },
        }
    }
    /// `member` of the generic type that `receiver` names without its
    /// arguments, used as a value, if they can be worked out from its type
    /// being `expected`, as in `Optional.none` where a
    /// `ChoiceOption<Optional<Int>, Unit>` is expected. It's for the code at
    /// `span`.
    pub(super) fn inferred_member(
        &mut self,
        receiver: &Expr,
        member: &str,
        expected: Option<&Type>,
        span: Span,
    ) -> Option<Typed> {
        let expected = expected?;
        let ExprKind::Var(name) = &receiver.kind else {
            return None;
        };
        let Ok(Binding::Generic(template)) = self.lookup(name) else {
            return None;
        };
        let generic = self.templates[template].generic.clone()?;
        let declared = self.static_member(&generic, member)?;
        let declared = self.static_member_type(&generic, (member, &declared), span)?;
        let stand_ins = self.templates[template].stand_ins.clone();
        let mut inferred = vec![None; stand_ins.len()];
        self.infer(&declared, expected, &stand_ins, &mut inferred);
        let args = inferred.into_iter().collect::<Option<_>>()?;
        let Some(ty) = self.named_instance(template, args, name) else {
            return Some(Typed::UNKNOWN);
        };
        let found = self.static_member(&ty, member)?;
        Some(self.static_member_value(&ty, (member, found), Some(expected), span))
    }
    /// The option of `ty` at `index` as a value, which is its `ChoiceOption`,
    /// for the code at `span`.
    pub(super) fn option_value(&mut self, ty: Type, index: usize, span: Span) -> Typed {
        let template = self.std_template("ChoiceOption");
        let value_ty = self.option_type(&ty, index, span);
        let ty = value_ty.and_then(|value| self.instance(template, vec![ty, value], span));
        let expr = match &ty {
            Some(option) => ir::Expr::Tag {
                index,
                ty: option.id,
            },
            // Its type is unknown, which has been reported.
            None => ir::Expr::Error,
        };
        Typed { expr, ty }
    }
    /// Checks `Self { ... }`, which constructs the type of the `impl` it's
    /// in, returning that type, or `None` if it can't be determined, along
    /// with what it compiles to.
    pub(super) fn construct(&mut self, span: Span, values: &'a [FieldValue]) -> Typed {
        let ty = match &self.cx.impl_type {
            Some(Some(ty)) => Some(ty.clone()),
            // The `impl`'s type is unknown, which has been reported.
            Some(None) => None,
            None => {
                self.error(span, CheckError::SelfTypeOutsideImpl);
                None
            }
        };
        // The values are still checked if the type is unknown, so their
        // errors are found. Otherwise, they take their types from its fields.
        // It holds them, so it consumes them, or only borrows them, as `hold`
        // says.
        let fields = match &ty {
            Some(ty) => self.fields(ty.id).to_vec(),
            None => vec![],
        };
        let by = match &ty {
            Some(ty) => format!("constructing `{ty}`"),
            None => "constructing a group".to_string(),
        };
        let mut held = vec![];
        let mut kept = vec![];
        let lent = self.lent_count();
        let typed = values.iter().enumerate().map(|(index, value)| {
            let expected = fields
                .get(index)
                .filter(|field| field.name == value.name)
                .and_then(|field| field.ty.as_ref());
            let mut typed = self.expr_as(&value.value, expected);
            let place = self.hold(&value.value, typed.ty.as_ref(), &by);
            let mut rest = values[index + 1..].iter();
            let later = rest.any(|value| value.value.has_control());
            let operand = (typed.expr, typed.ty.as_ref());
            typed.expr = self.keep_operand(operand, place.is_none(), later, &mut kept);
            held.push(place);
            typed
        });
        let (found, mut lowered) = split(typed.collect());
        self.settle(kept);
        self.forget_lent(lent);
        let held_values = values.iter().enumerate();
        let held_values =
            held_values.map(|(index, value)| (Some(Step::Field(index)), &value.value));
        self.view(span, held, held_values, &found, &mut lowered);
        let Some(ty) = ty else {
            return Typed::UNKNOWN;
        };
        if self.options(ty.id).is_some() {
            self.error(span, CheckError::ConstructedChoice(ty.clone()));
            return Typed::error(ty);
        }
        let is_array = matches!(self.types[ty.id].kind, TypeKind::Array { .. });
        if is_array || self.primitive(ty.id).is_some() {
            self.error(span, CheckError::ConstructedPrimitive(ty.clone()));
            return Typed::error(ty);
        }
        // Only the type's own file can construct it. Elsewhere, values come
        // from its functions, such as a static `new`.
        let declared_in = self.types[ty.id].file;
        if declared_in != self.cx.file {
            self.error(
                span,
                CheckError::ConstructedOutsideFile {
                    ty: ty.clone(),
                    file: self.files[declared_in].display.clone(),
                },
            );
            return Typed::error(ty);
        }
        let fields = self.fields(ty.id).to_vec();
        let name = ty.to_string();

        // Every field must be given, in the order the group declares them.
        if values.len() != fields.len() {
            self.error(
                span,
                CheckError::WrongFieldCount {
                    ty: name,
                    expected: fields.len(),
                    found: values.len(),
                },
            );
            return Typed::error(ty);
        }

        for ((value, found), field) in values.iter().zip(found).zip(&fields) {
            if value.name != field.name {
                self.error(
                    value.span,
                    CheckError::WrongField {
                        ty: name.clone(),
                        expected: field.name.to_string(),
                        found: value.name.clone(),
                    },
                );
            } else if let (Some(expected), Some(found)) = (&field.ty, found)
                && *expected != found
            {
                self.error(
                    value.value.span,
                    CheckError::FieldTypeMismatch {
                        ty: name.clone(),
                        field: field.name.to_string(),
                        expected: expected.clone(),
                        found,
                    },
                );
            }
        }

        Typed {
            expr: ir::Expr::Construct {
                group: ty.id,
                fields: lowered,
            },
            ty: Some(ty),
        }
    }
}
