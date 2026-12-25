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

//! Checking control flow and assignments, which are expressions, and the
//! values of the blocks in them.
//!
//! A block that's a single expression gives its value. Any other block only
//! gives `Unit`, so a function with more in its body needs a `return` to return
//! anything else. An `if` or `match` gives the value of whichever of
//! its blocks runs, so they must all have the same type, apart from those that
//! never finish. Something that never finishes is a `Never`, such as a `return`
//! or a `loop` without a `break`, which can be used as any type, since whatever
//! uses it never runs.
//!
//! Where nothing uses an `if` or `match`, its blocks' values aren't used either,
//! and can be of any type. And where it's what a function returns, each of its
//! blocks returns its own value, as if with a `return`. Either way, there's no
//! value to put together once its blocks meet.

use super::*;

/// What the value of a block that's a single expression, or of control flow, is
/// used for.
#[derive(Clone, Copy)]
pub(super) enum Used<'t> {
    /// Nothing.
    Unused,
    /// Whatever it's written in, as this type, if that's known.
    As(Option<&'t Type>),
    /// The function being checked returns it.
    Returned,
}

/// What checking control flow finds.
pub(super) struct Outcome {
    pub(super) stmts: Vec<ir::Stmt>,
    /// Its value, once `stmts` have run. It's `Unit` unless it's used.
    pub(super) value: Typed,
    /// Whether it never finishes on any path.
    pub(super) never: bool,
}

/// One of the blocks that an `if` or `match` runs.
pub(super) struct Branch {
    /// What it compiles to, up to its value.
    pub(super) stmts: Vec<ir::Stmt>,
    /// Its value, if it has one that's used. If it never finishes, that's
    /// never given to anything.
    pub(super) given: Option<Given>,
    /// What drops its locals, once its value has been given away.
    dropped: Vec<ir::Stmt>,
    /// Whether it never finishes.
    pub(super) never: bool,
    /// Which locals are consumed at its end.
    pub(super) flow: Flow,
}

/// The value of a block.
pub(super) struct Given {
    pub(super) ty: Option<Type>,
    pub(super) expr: ir::Expr,
    span: Span,
    /// Whether it's only `Unit` because it isn't the block's only expression,
    /// but the last of several statements.
    is_last: bool,
    /// Where it is, if it's part of something declared outside the block, so
    /// it isn't a value of its own.
    pub(super) lent: Option<Move>,
}

/// The only expression in `block`, which gives its value, if that's all there is
/// in it.
pub(super) fn only_expr(block: &[Stmt]) -> Option<&Expr> {
    match block {
        [stmt] if let StmtKind::Expr(value) = &stmt.kind => Some(value),
        _ => None,
    }
}

/// What a block gives, as far as how it's written says.
enum End<'e> {
    /// The value of its only expression.
    Value(&'e Expr),
    /// Nothing, since it ends with a `return`, `break` or `continue`.
    Jump,
    /// Anything else, so its value is `Unit`.
    Unit,
}

impl<'e> End<'e> {
    fn of(block: &'e Block) -> Self {
        if let Some(StmtKind::Expr(last)) = block.last().map(|stmt| &stmt.kind)
            && let ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_) = last.kind
        {
            return Self::Jump;
        }
        match only_expr(block) {
            Some(value) => Self::Value(value),
            None => Self::Unit,
        }
    }
}

/// The blocks that `expr` gives the value of one of, if it's an `if` or a
/// `match`.
fn branches(expr: &Expr) -> Option<Vec<&Block>> {
    match &expr.kind {
        ExprKind::If {
            then_block,
            else_block,
            ..
        } => Some(iter::once(then_block).chain(else_block).collect()),
        ExprKind::Match { arms, .. } => Some(arms.iter().map(|arm| &arm.body).collect()),
        _ => None,
    }
}

/// Whether `block` takes its value's type from what it's used as, where `lacks`
/// says whether an expression does.
fn block_lacks(block: &Block, lacks: &impl Fn(&Expr) -> bool) -> bool {
    matches!(End::of(block), End::Value(value) if lacks(value))
}

/// Whether `expr`, if it's an `if` or `match`, takes its type from what it's
/// used as, which it does if every block that gives a value does, where
/// `lacks` says whether an expression does. Otherwise, one that doesn't says
/// what type the others have.
pub(super) fn branches_lack(expr: &Expr, lacks: impl Fn(&Expr) -> bool) -> Option<bool> {
    let mut giving = branches(expr)?;
    giving.retain(|block| !matches!(End::of(block), End::Jump));
    Some(!giving.is_empty() && giving.iter().all(|block| block_lacks(block, &lacks)))
}

/// The `if` or `match` that `expr` is, if it's one, which can be in brackets.
pub(super) fn branching(expr: &Expr) -> Option<&Expr> {
    match &expr.kind {
        ExprKind::Paren(value) => branching(value),
        ExprKind::If { .. } | ExprKind::Match { .. } => Some(expr),
        _ => None,
    }
}

impl<'a> Checker<'a> {
    /// Checks `expr`, which is control flow or an assignment, as
    /// `Expr::is_control` says, whose value is `used`.
    ///
    /// An `if` or `match` never finishes if none of its blocks do, so an `if`
    /// without an `else` always can, or if what it checks doesn't. A `loop`
    /// only finishes if a `break` leaves it, so one without never does.
    pub(super) fn control(&mut self, expr: &'a Expr, used: Used) -> Outcome {
        let (stmts, never) = match &expr.kind {
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => return self.if_(expr, cond, (then_block, else_block.as_ref()), used),
            ExprKind::Match { value, arms } => return self.match_(expr, value, arms, used),
            ExprKind::Assign { name, value } => self.assign(name, value, expr.span),
            ExprKind::Loop { label, body } => self.loop_(label.as_deref(), body, expr.span),
            ExprKind::Break(label) => self.jump("break", label.as_deref(), expr.span),
            ExprKind::Continue(label) => self.jump("continue", label.as_deref(), expr.span),
            ExprKind::Return(value) => self.return_(value.as_deref(), expr.span),
            _ => unreachable!("only control flow and assignments are checked as them"),
        };
        Outcome {
            stmts,
            value: self.unit_value(),
            never,
        }
    }
    /// Checks control flow, like `control`, used as `expected`.
    pub(super) fn control_as(&mut self, expr: &'a Expr, expected: Option<&Type>) -> Typed {
        let Outcome {
            stmts,
            value,
            never,
        } = self.control(expr, Used::As(expected));
        let value = match never {
            true => self.never_value(),
            false => value,
        };
        Typed {
            ty: value.ty,
            expr: ir::Expr::Block {
                stmts,
                value: Box::new(value.expr),
            },
        }
    }
    fn unit_value(&self) -> Typed {
        Typed {
            ty: Some(self.std_type("Unit")),
            expr: self.unit(),
        }
    }
    /// What stands for the value of something that never finishes.
    fn never_value(&self) -> Typed {
        let never = self.std_type("Never");
        Typed {
            expr: ir::Expr::Unreachable(never.id),
            ty: Some(never),
        }
    }
    /// Checks `expr`, whose value isn't used, returning what it compiles to,
    /// and whether it never finishes. A call's value can be left unused, which
    /// drops it if it's a new value that isn't `Copy`, but anything else that
    /// gives one would do nothing.
    pub(super) fn unused(&mut self, expr: &'a Expr) -> (Vec<ir::Stmt>, bool) {
        if expr.is_control() {
            let Outcome { stmts, never, .. } = self.control(expr, Used::Unused);
            return (stmts, never);
        }
        if let ExprKind::Paren(value) = &expr.kind {
            return self.unused(value);
        }
        let (found, never) = self.evaluating(|checker| checker.expr(expr));
        let is_call = matches!(
            expr.kind,
            ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::Assume(_)
        );
        if let Some(ty) = &found.ty
            && !is_call
            && !never
            && *ty != self.std_type("Unit")
        {
            self.error(expr.span, CheckError::UnusedValue);
        }
        let unused = found
            .ty
            .as_ref()
            .filter(|ty| !never && !self.is_copy(ty) && self.place(expr).is_none());
        let lowered = match unused {
            Some(ty) => ir::Expr::Drop {
                value: Box::new(found.expr),
                ty: ty.id,
            },
            None => found.expr,
        };
        (vec![ir::Stmt::Expr(lowered)], never)
    }
    /// Checks `value`, the only expression in the body of the function being
    /// checked, so it's what the function returns, returning what it compiles to and
    /// whether it never finishes, which it doesn't if it returns. If it's a
    /// `Unit`, and the function doesn't return that, it's only run, so the
    /// function can finish without returning anything.
    pub(super) fn tail(&mut self, value: &'a Expr) -> (Vec<ir::Stmt>, bool) {
        if let Some(value) = self.returned_branches(value) {
            let Outcome { stmts, never, .. } = self.control(value, Used::Returned);
            return (stmts, never);
        }
        if value.is_control() {
            let (stmts, never) = self.unused(value);
            if never {
                self.never_tails.insert((self.cx.file, value.span));
            }
            return (stmts, never);
        }
        let returns = self.function().returns.clone();
        let (found, never) = self.evaluating(|checker| checker.expr_as(value, returns.as_ref()));
        let unit = self.std_type("Unit");
        if never {
            self.never_tails.insert((self.cx.file, value.span));
        }
        if never || found.ty.as_ref() == Some(&unit) && returns != Some(unit) {
            return (vec![ir::Stmt::Expr(found.expr)], never);
        }
        (self.return_checked(value, found), true)
    }
    /// The `if` or `match` that `value` is, if it's one, when the function
    /// being checked returns it. One in brackets can be a tuple instead.
    fn returned_branches(&self, value: &'a Expr) -> Option<&'a Expr> {
        let returns = self.cx.current_fn.as_ref()?.returns.as_ref();
        let is_tuple = matches!(value.kind, ExprKind::Paren(_))
            && returns
                .and_then(|returns| self.elements(returns.id))
                .is_some_and(|elements| elements.len() == 1);
        branching(value).filter(|_| !is_tuple)
    }
    /// Checks a `return` of `value`, or of `Unit` if it's `None`, at `span`.
    fn return_(&mut self, value: Option<&'a Expr>, span: Span) -> (Vec<ir::Stmt>, bool) {
        if self.function().is_global {
            self.error(span, CheckError::ReturnOutsideFunction);
            if let Some(value) = value {
                self.expr(value);
            }
            return (vec![], true);
        }
        // Whatever it's part of never runs, so that no longer needs what it
        // borrows.
        let function = self.function();
        let lent = std::mem::take(&mut function.lent);
        let receivers = std::mem::take(&mut function.receivers);
        let mut stmts = vec![];
        let mut finishes = value.is_none();
        if let Some(value) = value {
            match self.returned_branches(value) {
                Some(value) => {
                    let outcome = self.control(value, Used::Returned);
                    stmts = outcome.stmts;
                    finishes = !outcome.never;
                }
                None => {
                    let returns = self.function().returns.clone();
                    let (found, never) =
                        self.evaluating(|checker| checker.expr_as(value, returns.as_ref()));
                    stmts = match never {
                        true => vec![ir::Stmt::Expr(found.expr)],
                        false => self.return_checked(value, found),
                    };
                }
            }
        }
        if finishes {
            // A bare `return` returns `Unit`, and so does an `if` without an
            // `else` that doesn't run its block.
            let returns = self.function().returns.clone();
            if let Some(expected) = returns.filter(|ty| *ty != self.std_type("Unit")) {
                let function = self.function().name.to_string();
                self.error(span, CheckError::MissingReturnValue { function, expected });
            }
            let unit = self.unit();
            stmts.extend(self.return_lowered(unit, None, vec![]));
        }
        let function = self.function();
        function.lent = lent;
        function.receivers = receivers;
        (stmts, true)
    }
    /// What returns `value`, which has just been checked, giving `found`, from
    /// the function being checked.
    fn return_checked(&mut self, value: &Expr, found: Typed) -> Vec<ir::Stmt> {
        let (tagging, tag) = self.return_value(value, found.ty.as_ref());
        let returns = self.function().returns.clone();
        if let (Some(expected), Some(found)) = (returns, found.ty)
            && expected != found
        {
            let function = self.function().name.to_string();
            self.error(
                value.span,
                CheckError::ReturnTypeMismatch {
                    function,
                    expected,
                    found,
                },
            );
        }
        self.return_lowered(found.expr, Some(tag), tagging)
    }
    /// What returns `lowered` from the function being checked, along with
    /// `tag`, which `tagging` works out, if the function returns one.
    fn return_lowered(
        &mut self,
        lowered: ir::Expr,
        tag: Option<ir::Expr>,
        tagging: Vec<ir::Stmt>,
    ) -> Vec<ir::Stmt> {
        // Everything else is dropped once what it returns has been evaluated,
        // which can use it.
        let all = self.in_scope(0);
        let dropped = self.drop_locals(&all, false);
        // Its callers can only tell what it's part of if it says.
        let returns_tagged = self.function().returns_tagged.clone();
        let returned = |value| match (&returns_tagged, tag) {
            (Some(ty), Some(tag)) => ir::Stmt::Return(ir::Expr::Construct {
                group: ty.id,
                fields: vec![value, tag],
            }),
            _ => ir::Stmt::Return(value),
        };
        if dropped.is_empty() && tagging.is_empty() {
            return vec![returned(lowered)];
        }
        let returns = self.function().returns.clone();
        let local = self.push_local(returns);
        let mut stmts = vec![ir::Stmt::Assign {
            local,
            value: lowered,
        }];
        stmts.extend(tagging);
        stmts.extend(dropped);
        stmts.push(returned(ir::Expr::Local(local)));
        stmts
    }
    /// Checks giving the `var` called `name` a new value, `value`, at `span`.
    fn assign(&mut self, name: &'a str, value: &'a Expr, span: Span) -> (Vec<ir::Stmt>, bool) {
        let target = Name {
            span,
            ..Name::new(name)
        };
        let error = match self.lookup(&target) {
            Ok(Binding::Value {
                mutability: Mutability::Var,
                ty: expected,
                local,
            }) => return self.assign_local((local, name), expected, value, span),
            Ok(Binding::Value {
                mutability: Mutability::Let,
                ..
            }) => Some(CheckError::AssignToConstant(name.to_string())),
            Ok(Binding::Function(_)) => Some(CheckError::AssignToFunction(name.to_string())),
            Ok(Binding::Type(_) | Binding::Alias(_) | Binding::Generic(_)) => {
                Some(CheckError::TypeAsValue(name.to_string()))
            }
            Ok(Binding::Trait(_)) => Some(CheckError::TraitAsValue(name.to_string())),
            // Only another top-level value can find one.
            Ok(Binding::Global(_)) => Some(CheckError::AssignToConstant(name.to_string())),
            Err(error) => {
                self.lookup_error(&target, error);
                None
            }
        };
        if let Some(error) = error {
            self.error(span, error);
        }
        // The value is still checked, so its errors are found.
        let (_, never) = self.evaluating(|checker| checker.expr(value));
        (vec![], never)
    }
    /// Checks giving `local`, a `var` called `name` whose type is `expected`,
    /// a new value, `value`, as `assign` does.
    fn assign_local(
        &mut self,
        (local, name): (usize, &str),
        expected: Option<Type>,
        value: &'a Expr,
        span: Span,
    ) -> (Vec<ir::Stmt>, bool) {
        // The value takes its type from the variable, which consumes it, and
        // can be used again even if it was consumed.
        let (found, never) = self.evaluating(|checker| checker.expr_as(value, expected.as_ref()));
        if self.function().borrowed.contains_key(&local) {
            let ty = found.ty.as_ref();
            let value_expr = self.borrow_again(local, value, ty, found.expr);
            self.check_assignable(name, value.span, expected, found.ty);
            let assign = ir::Stmt::Assign {
                local,
                value: value_expr,
            };
            return (vec![assign], never);
        }
        let by = format!("assigning to `{name}`");
        let kept = self.consume_expr(value, found.ty.as_ref(), &by);
        // Whatever it's in the middle of could still use its old value, which
        // is dropped.
        if !never && self.is_pending(local) {
            self.error(span, CheckError::AssignedWhileLent(name.to_string()));
        }
        // Its value is replaced, so it's dropped, unless something has
        // consumed it, once the new value has been evaluated, which can use
        // it.
        let flow = self.flow();
        let dropped = match self.holds_own(local, &flow) {
            true => self.drop_local(local, &taken_paths(&flow, local)),
            false => vec![],
        };
        self.reassign(local);
        if let Some(kept) = kept {
            self.keep_parts(kept, local, name);
        }
        let ty = expected.clone();
        self.check_assignable(name, value.span, expected, found.ty);
        let value = found.expr;
        let Some(ty) = ty.filter(|_| !dropped.is_empty()) else {
            return (vec![ir::Stmt::Assign { local, value }], never);
        };
        let new = self.push_local(Some(ty));
        let mut lowered = vec![ir::Stmt::Assign { local: new, value }];
        lowered.extend(dropped);
        lowered.push(ir::Stmt::Assign {
            local,
            value: ir::Expr::Local(new),
        });
        (lowered, never)
    }
    /// Checks a loop at `span`, whose block's value isn't used.
    fn loop_(
        &mut self,
        label: Option<&'a str>,
        body: &'a Block,
        span: Span,
    ) -> (Vec<ir::Stmt>, bool) {
        if let Some(label) = label
            && self.loops().iter().any(|outer| outer.label == Some(label))
        {
            self.error(span, CheckError::LabelRedeclared(label.to_string()));
        }
        let errors = self.errors.len();
        let mut lowered = vec![];
        // Checked until every run of its block starts the same.
        loop {
            let checkpoint = self.checkpoint();
            let before = self.start_loop();
            let first_local = self.local_count();
            let scope_depth = self.function().drops.len();
            let index = self.loops().len();
            self.loops().push(LoopContext {
                label,
                broken: false,
                first_local,
                exposed: HashMap::new(),
                copied: HashMap::new(),
                used: vec![],
                repeats: vec![],
                breaks: vec![],
                scope_depth,
            });
            // Its block starts again when it finishes.
            let (mut body, never) = self.block(body);
            let loop_ = self.loops().pop().expect("pushed above");
            let broken = loop_.broken;
            match self.end_loop(before, loop_, !never, errors) {
                Looped::Again { flow, drops } => {
                    self.restart(checkpoint, flow);
                    lowered.extend(drops);
                }
                Looped::Done { breaks, repeats } => {
                    let leaves = |stmt: &ir::Stmt| matches!(stmt, ir::Stmt::Break(broken) if *broken == index);
                    drop_before(&mut body, &leaves, &mut breaks.into_iter());
                    let mut repeats = repeats.into_iter();
                    let starts = |stmt: &ir::Stmt| matches!(stmt, ir::Stmt::Continue(started) if *started == index);
                    drop_before(&mut body, &starts, &mut repeats);
                    body.extend(repeats.flatten());
                    lowered.push(ir::Stmt::Loop(body));
                    return (lowered, !broken);
                }
            }
        }
    }
    /// Checks a `break` or `continue`, which `keyword` says, at `span`.
    fn jump(
        &mut self,
        keyword: &'static str,
        label: Option<&str>,
        span: Span,
    ) -> (Vec<ir::Stmt>, bool) {
        let Some(index) = self.loop_index(keyword, label, span) else {
            // It still can't finish, so the code after it isn't reported as
            // reachable.
            return (vec![], true);
        };
        // What's declared inside the loop is dropped as it leaves it, along
        // with anything else the code after it won't drop, which `end_loop`
        // works out.
        let depth = self.loops()[index].scope_depth;
        let inside: Vec<_> = self.function().drops[depth..]
            .iter()
            .flatten()
            .copied()
            .collect();
        // What's consumed here is consumed after the loop, or in its next
        // run. Nothing after this runs, so it's still checked as though
        // nothing was dropped.
        let after = self.flow();
        let mut lowered = self.drop_locals(&inside, true);
        let flow = self.set_flow(after);
        let loop_ = &mut self.loops()[index];
        lowered.push(match keyword {
            "break" => {
                loop_.broken = true;
                loop_.breaks.push(flow);
                ir::Stmt::Break(index)
            }
            _ => {
                loop_.repeats.push(flow);
                ir::Stmt::Continue(index)
            }
        });
        (lowered, true)
    }
    /// The loops that the code being checked is inside, in the function being
    /// checked, from the outermost.
    fn loops(&mut self) -> &mut Vec<LoopContext<'a>> {
        &mut self.function().loops
    }
    /// The index in `loops` of the loop that a `break` or `continue`, which
    /// `keyword` says, refers to, or `None` if there isn't one, which is
    /// reported at `span`. Without a label, that's the loop it's inside, as
    /// long as there's only one.
    fn loop_index(
        &mut self,
        keyword: &'static str,
        label: Option<&str>,
        span: Span,
    ) -> Option<usize> {
        let loops = self.loops();
        let error = match label {
            Some(label) => {
                let found = loops.iter().rposition(|outer| outer.label == Some(label));
                if found.is_some() {
                    return found;
                }
                let label = label.to_string();
                CheckError::LabelNotFound { keyword, label }
            }
            None => match loops.len() {
                0 => CheckError::LoopNotFound(keyword),
                1 => return Some(0),
                _ => CheckError::LabelRequired(keyword),
            },
        };
        self.error(span, error);
        None
    }
    /// Checks `expr`, an `if`, whose value is `used`.
    fn if_(
        &mut self,
        expr: &'a Expr,
        cond: &'a Condition,
        (then_block, else_block): (&'a Block, Option<&'a Block>),
        used: Used,
    ) -> Outcome {
        let by = Giver::new("if", self.function().drops.len());
        // The values the condition binds are only visible in the first block,
        // which is the only one where its pattern matched.
        self.enter_scope();
        let checked = self.condition(cond, "if");
        let candidates = self.in_scope(1);
        let before = self.flow();
        // So it only holds what its value keeps there.
        if let Condition::Match { value, pattern } = cond {
            self.keep_matched(value, pattern);
        }
        let blocks: Vec<_> = iter::once(then_block).chain(else_block).collect();
        let mut hint = self.branch_ahead(&blocks, used, |checker, index| {
            checker.enter_scope();
            checker.branch(blocks[index], used, by, expr.span)
        });
        let mut then = self.branch(then_block, hint.used(used), by, expr.span);
        then.stmts.splice(0..0, checked.dropped);
        self.set_flow(before.clone());
        let (lowered, otherwise) = self.otherwise(checked.lowered, checked.matched);
        self.enter_scope();
        let mut other = match (else_block, used) {
            (Some(else_block), _) => {
                hint.learn(self, used, &then);
                self.branch(else_block, hint.used(used), by, expr.span)
            }
            // It finishes without returning anything.
            (None, Used::Unused | Used::Returned) => {
                self.branch(EMPTY, Used::Unused, by, expr.span)
            }
            // Without an `else`, it only has a value if that's `Unit`.
            (None, Used::As(_)) => {
                let mut other = self.branch(EMPTY, Used::As(None), by, expr.span);
                let given = then.given.as_ref().filter(|_| !then.never);
                let given = given.and_then(|given| given.ty.clone());
                if let Some(found) = given.filter(|ty| *ty != self.std_type("Unit")) {
                    self.error(expr.span, CheckError::IfWithoutElse(found));
                    then.given = Some(Given::unknown(expr.span));
                    other.given = Some(Given::unknown(expr.span));
                }
                other
            }
        };
        other.stmts.splice(0..0, otherwise);
        let (value, mut blocks, never) =
            self.meet(expr, vec![then, other], before, &candidates, used, by);
        let (else_lowered, then_lowered) = (blocks.pop(), blocks.pop());
        let stmts = lowered
            .zip(then_lowered.zip(else_lowered))
            .map(|(cond, (then, otherwise))| cond.branch(then, otherwise));
        Outcome {
            stmts: stmts.into_iter().collect(),
            value,
            never: checked.never || never,
        }
    }
    /// Checks `expr`, a `match` on `value`, whose arms' patterns must together
    /// match every value it could be, with each matching something the ones
    /// before it don't, and whose value is `used`.
    fn match_(
        &mut self,
        expr: &'a Expr,
        value: &'a Expr,
        arms: &'a [MatchArm],
        used: Used,
    ) -> Outcome {
        let by = Giver::new("match", self.function().drops.len());
        let (Typed { ty, expr: matching }, never) =
            self.evaluating(|checker| checker.matching(value));
        let matched = self.matched(value, ty.as_ref());
        let mut patterns = vec![];
        let mut branches = vec![];
        let mut spaces = vec![];
        // Each arm starts with what was consumed before the `match`. Its
        // pattern's `let`s are parts of what the value is part of, and its
        // `var`s take what they bind out of it.
        let candidates = self.in_scope(0);
        let before = self.flow();
        let arm = |checker: &mut Self, index: usize, used: Used| {
            // A pattern's bindings are only visible in its arm's block. Arms
            // are still checked when the type is unknown, so the errors in
            // their blocks are found.
            let arm = &arms[index];
            checker.enter_scope();
            checker.set_flow(before.clone());
            let first = checker.local_count();
            let (mut pattern, space) = checker.pattern(&arm.pattern, ty.as_ref());
            let dropped = checker.bind_matched(
                &matched,
                first,
                (&arm.pattern, pattern.as_mut()),
                ty.as_ref(),
            );
            checker.keep_matched(value, &arm.pattern);
            let mut branch = checker.branch(&arm.body, used, by, expr.span);
            branch.stmts.splice(0..0, dropped);
            (branch, pattern, space)
        };
        let blocks: Vec<_> = arms.iter().map(|arm| &arm.body).collect();
        let mut hint =
            self.branch_ahead(&blocks, used, |checker, index| arm(checker, index, used).0);
        for index in 0..arms.len() {
            let (branch, pattern, space) = arm(self, index, hint.used(used));
            hint.learn(self, used, &branch);
            branches.push(branch);
            patterns.push(pattern);
            spaces.push(space);
        }
        let (value, bodies, returns) =
            self.meet(expr, branches, before.clone(), &candidates, used, by);
        let never = never || returns;
        let mut outcome = Outcome {
            stmts: vec![],
            value,
            never,
        };

        // Patterns with errors have already been reported, and can't be told
        // apart from patterns that match anything.
        let (Some(ty), Some(patterns)) = (ty, patterns.into_iter().collect::<Option<Vec<_>>>())
        else {
            return outcome;
        };
        self.check_exhaustive(&ty, expr.span, arms, spaces);
        let arms = patterns.into_iter().zip(bodies);
        outcome.stmts.push(ir::Stmt::Match {
            value: matching,
            ty: ty.id,
            arms: arms
                .map(|(pattern, body)| ir::MatchArm { pattern, body })
                .collect(),
        });
        outcome
    }
    /// What the values of `blocks`, those of an `if` or `match` whose value is
    /// `used`, are known to be before they're checked, in order: what's
    /// expected, or if that doesn't say, and the first takes its type from what
    /// it's used as, the type of one after it that doesn't, like an array's
    /// elements. That's only tried, with `check`, since it runs instead of
    /// the first.
    fn branch_ahead(
        &mut self,
        blocks: &[&'a Block],
        used: Used,
        check: impl Fn(&mut Self, usize) -> Branch,
    ) -> Hint {
        let Used::As(expected) = used else {
            return Hint(None);
        };
        if expected.is_some_and(|ty| !self.has_hole(ty)) {
            return Hint(None);
        }
        let lacks = |value: &Expr| lacks_type(value, |value| !has_own_type(value));
        let mut giving = (0..blocks.len())
            .filter(|&index| !matches!(End::of(blocks[index]), End::Jump))
            .collect::<Vec<_>>();
        if giving.is_empty() || !block_lacks(blocks[giving[0]], &lacks) {
            return Hint(None);
        }
        let first = giving.remove(0);
        let (without, with): (Vec<_>, Vec<_>) = giving
            .into_iter()
            .partition(|&index| block_lacks(blocks[index], &lacks));
        let without = without
            .into_iter()
            .filter(|_| block_lacks(blocks[first], &|value| needs_type(value)));
        Hint(with.into_iter().chain(without).find_map(|index| {
            let (branch, _) = self.trial(|checker| check(checker, index));
            branch.given.filter(|_| !branch.never)?.ty
        }))
    }
    /// Checks `block`, the body of the function being checked, or a block that
    /// gives the value it returns, in the current scope, returning what it
    /// compiles to and whether it never finishes. Its value is `used`, which
    /// isn't as a value of its own.
    pub(super) fn body(&mut self, block: &'a [Stmt], used: Used) -> (Vec<ir::Stmt>, bool) {
        let Used::Returned = used else {
            return self.stmts(block);
        };
        let Some(value) = only_expr(block) else {
            let returns = self.function().returns.clone();
            let (stmts, never, is_reported) = self.several(block, returns.as_ref(), true);
            // It's been reported that it doesn't return anything.
            return (stmts, never || is_reported);
        };
        let (mut stmts, dropped, never) = self.in_statement(|checker| checker.tail(value));
        stmts.extend(dropped);
        (stmts, never)
    }
    /// Checks `block`, which isn't a single expression, so it doesn't give a
    /// value, where one of type `expected` is needed, which a function returns if
    /// `returned`. Returns what it compiles to, whether it never finishes, and
    /// whether it was reported that its last line looks like it was meant to be
    /// its value, instead of any errors that not using it causes.
    fn several(
        &mut self,
        block: &'a [Stmt],
        expected: Option<&Type>,
        returned: bool,
    ) -> (Vec<ir::Stmt>, bool, bool) {
        let Some((last, first)) = block.split_last() else {
            return (vec![], false, false);
        };
        let (mut stmts, never) = self.stmts(first);
        let before = self.flow();
        let errors = self.errors.len();
        let (lowered, last_never) = self.stmts(std::slice::from_ref(last));
        stmts.extend(lowered);
        let never = never || last_never;
        let unit = self.std_type("Unit");
        let expected = expected.filter(|ty| !self.has_hole(ty));
        let is_wrong = self.errors.len() > errors || expected.is_some_and(|ty| *ty != unit);
        let StmtKind::Expr(value) = &last.kind else {
            return (stmts, never, false);
        };
        if never || !is_wrong {
            return (stmts, never, false);
        }
        // There's a mistake, so it's only checked again to explain it.
        let after = self.set_flow(before);
        let (ty, failed) = self.trial(|checker| checker.expr_as(value, expected).ty);
        self.set_flow(after);
        let is_meant = ty.is_some_and(|ty| match expected {
            Some(expected) => ty == *expected,
            None => ty != unit && ty != self.std_type("Never"),
        });
        if failed || !is_meant {
            return (stmts, never, false);
        }
        self.errors.truncate(errors);
        self.error(value.span, CheckError::LastLineNotValue { returned });
        (stmts, never, true)
    }
    /// Checks `block`, one of those of the `if` or `match` at `span`, that
    /// `by` says is giving its value, whose value is `used`, in the current
    /// scope, which it ends.
    fn branch(&mut self, block: &'a [Stmt], used: Used, by: Giver, span: Span) -> Branch {
        let mut given = None;
        let mut dropped = vec![];
        let (stmts, never) = match (used, only_expr(block)) {
            (Used::Unused | Used::Returned, _) => self.body(block, used),
            (Used::As(expected), None) => {
                let (stmts, never, is_reported) = self.several(block, expected, false);
                let last = block.last();
                let span = last.map_or(span, |stmt| stmt.span);
                let Typed { ty, expr } = self.unit_value();
                given = Some(match is_reported {
                    true => Given::unknown(span),
                    false => Given {
                        ty,
                        expr,
                        span,
                        is_last: last.is_some_and(|stmt| matches!(stmt.kind, StmtKind::Expr(_))),
                        lent: None,
                    },
                });
                (stmts, never)
            }
            (Used::As(expected), Some(value)) => {
                let (found, after, never) = self.in_statement(|checker| {
                    let (Typed { ty, expr }, never) =
                        checker.evaluating(|checker| checker.expr_as(value, expected));
                    let lent = match never {
                        true => None,
                        false => checker.give(value, ty.as_ref(), by),
                    };
                    let span = value.span;
                    (
                        Given {
                            ty,
                            expr,
                            span,
                            is_last: false,
                            lent,
                        },
                        never,
                    )
                });
                given = Some(found);
                dropped = after;
                (vec![], never)
            }
        };
        dropped.extend(self.exit_scope(never));
        Branch {
            stmts,
            given,
            dropped,
            never,
            flow: self.flow(),
        }
    }
    /// Puts together the value of `expr`, an `if` or `match`, which is `used`,
    /// from those of `branches`, its blocks, which are checked against each
    /// other. `by` is what gives them. Returns it along with what each block
    /// compiles to, and whether none of them finish. What's consumed after them
    /// is what's consumed where they meet, as `join_blocks` says for `before`
    /// and `candidates`.
    fn meet(
        &mut self,
        expr: &Expr,
        mut branches: Vec<Branch>,
        before: Flow,
        candidates: &[usize],
        used: Used,
        by: Giver,
    ) -> (Typed, Vec<Vec<ir::Stmt>>, bool) {
        let mut value = self.unit_value();
        if let Used::As(expected) = used {
            value = match self.given_type(&branches, expected, by) {
                Some(ty) => self.meet_values(expr, &mut branches, ty, by),
                None => Typed::UNKNOWN,
            };
        }
        let never = branches.iter().all(|branch| branch.never);
        let mut paths = vec![];
        let mut blocks = vec![];
        for branch in branches {
            paths.push((branch.flow, branch.never));
            let mut stmts = branch.stmts;
            stmts.extend(branch.dropped);
            blocks.push(stmts);
        }
        self.join_blocks(paths, blocks.iter_mut().collect(), before, candidates);
        (value, blocks, never)
    }
    /// The type that `branches`, which `by` gives the values of, give, which is
    /// used as `expected`: that, if any of them do, or what the first of them
    /// gives. The others must all give that too, unless they never finish. It's
    /// `Never` if none of them finish, and `None` if it's unknown.
    fn given_type(
        &mut self,
        branches: &[Branch],
        expected: Option<&Type>,
        by: Giver,
    ) -> Option<Type> {
        let given: Vec<_> = branches
            .iter()
            .filter(|branch| !branch.never)
            .filter_map(|branch| branch.given.as_ref())
            .map(|given| (given.span, given.ty.as_ref(), given.is_last))
            .collect();
        if given.is_empty() {
            return Some(self.std_type("Never"));
        }
        // A block that might have been meant to give something else says the
        // least about it.
        let (last, only): (Vec<_>, Vec<_>) = given.iter().partition(|(.., is_last)| *is_last);
        let mut known = only.into_iter().chain(last).filter_map(|(_, ty, _)| ty);
        let is_expected = |ty: &&Type| known.clone().any(|known| known == *ty);
        let ty = expected.filter(is_expected).or_else(|| known.next())?;
        for (span, found, is_last) in &given {
            if let Some(found) = found
                && *found != ty
            {
                let error = match is_last {
                    true => CheckError::LastLineNotValue { returned: false },
                    false => CheckError::BranchTypeMismatch {
                        keyword: by.keyword,
                        expected: ty.clone(),
                        found: (*found).clone(),
                    },
                };
                self.error(*span, error);
            }
        }
        Some(ty.clone())
    }
}

/// The block that an `if` without an `else` runs instead.
const EMPTY: &[Stmt] = &[];

impl Given {
    /// A value whose error has been reported.
    fn unknown(span: Span) -> Self {
        let Typed { ty, expr } = Typed::UNKNOWN;
        Self {
            ty,
            expr,
            span,
            is_last: false,
            lent: None,
        }
    }
}

/// The `if` or `match` that gives the values of its blocks.
#[derive(Clone, Copy)]
pub(super) struct Giver {
    pub(super) keyword: &'static str,
    /// How many scopes are around it, so the ones from there on are inside
    /// its blocks.
    pub(super) depth: usize,
}

impl Giver {
    fn new(keyword: &'static str, depth: usize) -> Self {
        Self { keyword, depth }
    }
}

/// The type of the value that the next block of an `if` or `match` is expected
/// to give, if anything says more about it than what the whole is used as.
struct Hint(Option<Type>);

impl Hint {
    /// What the next block's value is used as, where the whole is `used`.
    fn used<'t>(&'t self, used: Used<'t>) -> Used<'t> {
        match (used, &self.0) {
            (Used::As(_), Some(ty)) => Used::As(Some(ty)),
            _ => used,
        }
    }
    /// Learns from `branch`, which has just been checked, if what the whole
    /// is `used` as doesn't say everything.
    fn learn(&mut self, checker: &Checker, used: Used, branch: &Branch) {
        if let Used::As(expected) = used
            && self.0.is_none()
            && expected.is_none_or(|ty| checker.has_hole(ty))
            && !branch.never
        {
            self.0 = branch.given.as_ref().and_then(|given| given.ty.clone());
        }
    }
}
