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

//! Checking statements inside functions.

use super::*;

/// What the condition of an `if` or `require` compiles to.
pub(super) enum CheckedCondition {
    /// A `Bool`.
    Bool(ir::Expr),
    /// A value of the type at `ty` in `Program::types`, and the pattern it
    /// must match.
    Match {
        value: ir::Expr,
        ty: usize,
        pattern: ir::Pattern,
        /// What matches it otherwise, which binds what nothing else holds,
        /// to drop it, as `Checker::otherwise_pattern` says.
        otherwise: ir::Pattern,
    },
}

impl CheckedCondition {
    /// What runs `then_block` if the condition holds, or `else_block` if it
    /// doesn't. A pattern compiles to a `match`, whose second arm matches
    /// everything the pattern doesn't.
    fn branch(self, then_block: Vec<ir::Stmt>, else_block: Vec<ir::Stmt>) -> ir::Stmt {
        match self {
            Self::Bool(cond) => ir::Stmt::If {
                cond,
                then_block,
                else_block,
            },
            Self::Match {
                value,
                ty,
                pattern,
                otherwise,
            } => ir::Stmt::Match {
                value,
                ty,
                arms: vec![
                    ir::MatchArm {
                        pattern,
                        body: then_block,
                    },
                    ir::MatchArm {
                        pattern: otherwise,
                        body: else_block,
                    },
                ],
            },
        }
    }
}

/// A condition that's been checked, as `Checker::condition` gives it.
pub(super) struct Checked {
    /// What it compiles to, or `None` if it has an error.
    lowered: Option<CheckedCondition>,
    /// Whether it evaluates a `Never`.
    never: bool,
    /// What its pattern matches and its type, if it has one, for what
    /// matches it otherwise.
    matched: Option<(Matched, Option<Type>)>,
    /// What drops what its pattern matches without binding, from a new
    /// value, when it matches.
    dropped: Vec<ir::Stmt>,
}

/// What a `let` or `var` declaration's value is, besides a value of its own,
/// for its local once it's declared.
pub(super) enum Bound {
    /// Part of a local, which it borrows, as `Checker::bind_part` says.
    Part(Place),
    /// What keeps what it consumed, as `Checker::keep_parts` says.
    Kept(Kept),
}

impl<'a> Checker<'a> {
    /// The type of the top-level value at `index` in `globals`, checking its
    /// declaration if that hasn't been done yet.
    pub(super) fn global_type(&mut self, index: usize) -> Option<Type> {
        let global = &self.globals[index];
        match &global.state {
            LazyType::Checked(ty) => return ty.clone(),
            LazyType::Checking => {
                let error = CheckError::CyclicValue(global.name.to_string());
                self.error_in(global.file, global.span, error);
                return None;
            }
            LazyType::Unchecked => {}
        }

        // Checked at the top level of its own file, even when another file
        // needs it first.
        let (file, name, type_name, value) = (global.file, global.name, global.ty, global.value);
        self.globals[index].state = LazyType::Checking;
        let start = self.errors.len();
        let (Typed { ty, expr }, _) = self.at_top_level(file, None, |checker| {
            checker.decl_type((Mutability::Let, name), type_name, value)
        });
        // It's only checked once, so its errors are kept even if it's
        // checked while trying a call's arguments.
        self.keep_errors(start);

        self.globals[index].state = LazyType::Checked(ty.clone());
        self.globals[index].lowered = Some(expr);
        self.global_order.push(index);
        ty
    }
    /// Checks a `let` or `var` declaration's value, which consumes it,
    /// returning the type it's declared with, along with what the value
    /// compiles to. A `let` in a function only borrows a value that's part
    /// of a local, such as a field, or that's borrowed itself, such as a
    /// parameter, rather than consuming it, so that local is returned too, to
    /// make it part of that once it's declared. So does a `var` whose value
    /// is borrowed, which then borrows whatever it's given. A `let` takes what
    /// keeps what a call consumed out of a new value, as `takes_kept` says,
    /// since nothing else can use the rest of that. What a value that keeps
    /// what it consumed keeps, such as a local it moves, is returned too,
    /// which it holds once it's declared.
    pub(super) fn decl_type(
        &mut self,
        (mutability, name): (Mutability, &str),
        type_name: Option<&TypeName>,
        value: &Expr,
    ) -> (Typed, Option<Bound>) {
        // Checked before it's declared, so that `let x = x` refers to an
        // earlier `x`. The value takes its type from the explicit type, if
        // there is one.
        let expected = type_name.and_then(|type_name| self.resolve_type(type_name));
        let Typed { ty: found, expr } = self.expr_as(value, expected.as_ref());
        let keyword = match mutability {
            Mutability::Let => "let",
            Mutability::Var => "var",
        };
        // A `var` can be changed, so it needs a value of its own, unless it's
        // given one that's borrowed, in which case it only ever borrows.
        let borrows = self.cx.current_fn.is_some()
            && found.as_ref().is_some_and(|ty| !self.is_copy(ty))
            && match mutability {
                Mutability::Let => {
                    self.is_borrowed(value) || !is_whole(value) && !self.takes_kept(value)
                }
                Mutability::Var => self.is_borrowed(value),
            };
        let part_of = match borrows {
            true => self.place(value),
            false => None,
        };
        let bound = match part_of {
            Some(place) => Some(Bound::Part(place)),
            None => {
                let by = format!("`{keyword} {name}`");
                self.consume_expr(value, found.as_ref(), &by)
                    .map(Bound::Kept)
            }
        };

        // An explicit type takes precedence over the value's type, so later
        // uses are checked against what the programmer wrote.
        let ty = match type_name {
            Some(_) => {
                self.check_assignable(name, value.span, expected.clone(), found);
                expected
            }
            None => found,
        };
        (Typed { ty, expr }, bound)
    }
    /// Checks `stmts` in a new scope, so their declarations aren't visible
    /// afterwards, returning what they compile to, and whether they never
    /// finish, as `stmt` says.
    pub(super) fn block(&mut self, stmts: &'a [Stmt]) -> (Vec<ir::Stmt>, bool) {
        self.enter_scope();
        let (mut lowered, never) = self.stmts(stmts);
        lowered.extend(self.exit_scope(never));
        (lowered, never)
    }
    /// Checks `stmts` in the current scope, returning what they compile to,
    /// and whether they never finish, as `stmt` says, which they don't if
    /// any of them doesn't. What each statement stashes is dropped once it's
    /// run, as `Checker::drop_temps` says.
    pub(super) fn stmts(&mut self, stmts: &'a [Stmt]) -> (Vec<ir::Stmt>, bool) {
        let mut lowered = vec![];
        let mut returns = false;
        for stmt in stmts {
            let function = self.function();
            let scope = function.drops.len() - 1;
            let outer = std::mem::replace(&mut function.statement_scope, scope);
            let first = function.temps.len();
            let (checked, never) = self.stmt(stmt);
            lowered.extend(checked);
            let temps = self.function().temps.split_off(first);
            if !never {
                lowered.extend(self.drop_temps(&temps));
            }
            self.function().statement_scope = outer;
            returns |= never;
        }
        (lowered, returns)
    }
    /// Checks a statement inside a function, returning what it compiles to,
    /// or `None` if it declares a function or group, which compile
    /// separately, or if it has an error. Also returns whether it never
    /// finishes on any path, so the code after it can't run, which is the
    /// case for a `return`, `break` or `continue`, and for anything that
    /// evaluates a `Never`. An `if` never finishes if both of its blocks
    /// don't, so one without an `else` always can, and a `match` never
    /// finishes if none of its arms do, which is enough since every value is
    /// matched. A `require` can, since its condition can be true. A `loop`
    /// only finishes if a `break` leaves it, so one without never does.
    ///
    /// At the top of a function's body, nothing can leave a loop around it,
    /// so a body that never finishes always returns, or never ends.
    pub(super) fn stmt(&mut self, stmt: &'a Stmt) -> (Vec<ir::Stmt>, bool) {
        match &stmt.kind {
            StmtKind::Use(_)
            | StmtKind::Impl { .. }
            | StmtKind::Trait { .. }
            | StmtKind::Primitive { .. } => {
                unreachable!(
                    "the parser only allows `use`, `impl`, `trait` and `primitive` at the top level"
                )
            }
            StmtKind::Decl {
                mutability,
                name,
                ty: type_name,
                value,
            } => {
                let ((Typed { ty, expr }, bound), never) = self.evaluating(|checker| {
                    checker.decl_type((*mutability, name), type_name.as_ref(), value)
                });
                let local = self.declare_local(name, stmt.span, *mutability, ty);
                match bound {
                    Some(Bound::Part(place)) => {
                        // It's only part of something if that's borrowed.
                        if *mutability == Mutability::Var {
                            self.only_borrows(local);
                        }
                        self.bind_part(Some(place), local);
                    }
                    Some(Bound::Kept(kept)) => self.keep_parts(kept, local, name),
                    None => {}
                }
                (vec![ir::Stmt::Assign { local, value: expr }], never)
            }
            StmtKind::Assign { name, value } => {
                let target = Name {
                    span: stmt.span,
                    ..Name::new(name)
                };
                let error = match self.lookup(&target) {
                    Ok(Binding::Value {
                        mutability: Mutability::Var,
                        ty: expected,
                        local,
                    }) => {
                        // The value takes its type from the variable, which
                        // consumes it, and can be used again even if it was
                        // consumed.
                        let (found, never) =
                            self.evaluating(|checker| checker.expr_as(value, expected.as_ref()));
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
                        // Its value is replaced, so it's dropped, unless
                        // something has consumed it, once the new value has
                        // been evaluated, which can use it.
                        let flow = self.flow();
                        let replaced = self.holds_own(local, &flow);
                        let dropped = match replaced {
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
                        return (lowered, never);
                    }
                    Ok(Binding::Value {
                        mutability: Mutability::Let,
                        ..
                    }) => Some(CheckError::AssignToConstant(name.clone())),
                    Ok(Binding::Function(_)) => Some(CheckError::AssignToFunction(name.clone())),
                    Ok(Binding::Type(_) | Binding::Alias(_) | Binding::Generic(_)) => {
                        Some(CheckError::TypeAsValue(name.clone()))
                    }
                    Ok(Binding::Trait(_)) => Some(CheckError::TraitAsValue(name.clone())),
                    // `lookup` never finds top-level values from inside a
                    // function, which is the only place assignments can be.
                    Ok(Binding::Global(_)) => {
                        self.lookup_error(&target, LookupError::Captured);
                        None
                    }
                    Err(error) => {
                        self.lookup_error(&target, error);
                        None
                    }
                };
                if let Some(error) = error {
                    self.error(stmt.span, error);
                }
                // The value is still checked, so its errors are found.
                let (_, never) = self.evaluating(|checker| checker.expr(value));
                (vec![], never)
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                // The values the condition binds are only visible in the
                // first block, which is the only one where its pattern
                // matched.
                self.enter_scope();
                let checked = self.condition(cond, "if");
                let candidates = self.in_scope(1);
                let before = self.flow();
                // So it only holds what its value keeps there.
                if let Condition::Match { value, pattern } = cond {
                    self.keep_matched(value, pattern);
                }
                let (mut then_lowered, then_returns) = self.stmts(then_block);
                then_lowered.splice(0..0, checked.dropped);
                then_lowered.extend(self.exit_scope(then_returns));
                let then_flow = self.set_flow(before.clone());
                let (mut lowered, otherwise) = self.otherwise(checked.lowered, checked.matched);
                let (mut else_lowered, else_returns) = match else_block {
                    Some(else_block) => self.block(else_block),
                    None => (vec![], false),
                };
                else_lowered.splice(0..0, otherwise);
                let else_flow = self.flow();
                let paths = vec![(then_flow, then_returns), (else_flow, else_returns)];
                let blocks = vec![&mut then_lowered, &mut else_lowered];
                self.join_blocks(paths, blocks, before, &candidates);
                let lowered = lowered
                    .take()
                    .map(|cond| cond.branch(then_lowered, else_lowered));
                let never = checked.never || then_returns && else_returns;
                (lowered.into_iter().collect(), never)
            }
            // Compiles to an `if` that does nothing when `cond` holds.
            StmtKind::Require { cond, else_block } => {
                // The values the condition binds are only visible after the
                // `else` block, which only runs when they aren't bound, so
                // the code after it is the only place its pattern matched.
                // The `else` block never finishes, so what it consumes is
                // never consumed after it.
                self.enter_scope();
                let checked = self.condition(cond, "require");
                let never = checked.never;
                let bindings = self.cx.scopes.pop().expect("pushed above");
                // Nor are they dropped by what leaves the `else` block, since
                // they're never bound there.
                let bound = self.function().drops.pop().expect("pushed above");
                let before = self.flow();
                let (mut lowered, otherwise) = self.otherwise(checked.lowered, checked.matched);
                let (mut else_lowered, else_returns) = self.block(else_block);
                else_lowered.splice(0..0, otherwise);
                self.set_flow(before);
                // Once the condition is known to be `Never`, the `else` block
                // can never run, so it doesn't matter whether it finishes.
                if !never && !else_returns {
                    self.error(stmt.span, CheckError::RequireElseFinishes);
                }
                self.cx
                    .scopes
                    .last_mut()
                    .expect("statements are only checked inside functions")
                    .extend(bindings);
                self.function()
                    .drops
                    .last_mut()
                    .expect("statements are only checked inside functions")
                    .extend(bound);
                // They hold what its value keeps there too.
                if let Condition::Match { value, pattern } = cond {
                    self.keep_matched(value, pattern);
                }
                let lowered = lowered
                    .take()
                    .map(|cond| cond.branch(checked.dropped, else_lowered));
                (lowered.into_iter().collect(), never)
            }
            StmtKind::Loop { label, body } => {
                let label = label.as_deref();
                if let Some(label) = label
                    && self.loops().iter().any(|outer| outer.label == Some(label))
                {
                    self.error(stmt.span, CheckError::LabelRedeclared(label.to_string()));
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
            StmtKind::Break(label) | StmtKind::Continue(label) => {
                let is_break = matches!(stmt.kind, StmtKind::Break(_));
                let keyword = if is_break { "break" } else { "continue" };
                let Some(index) = self.loop_index(keyword, label.as_deref(), stmt.span) else {
                    // It still can't finish, so the code after it isn't
                    // reported as reachable.
                    return (vec![], true);
                };
                // What's declared inside the loop is dropped as it leaves
                // it, along with anything else the code after it won't drop,
                // which `end_loop` works out.
                let depth = self.loops()[index].scope_depth;
                let inside: Vec<_> = self.function().drops[depth..]
                    .iter()
                    .flatten()
                    .copied()
                    .collect();
                // What's consumed here is consumed after the loop, or in
                // its next run. Nothing after this runs, so it's still
                // checked as though nothing was dropped.
                let after = self.flow();
                let mut lowered = self.drop_locals(&inside, true);
                let flow = self.set_flow(after);
                let loop_ = &mut self.loops()[index];
                lowered.push(if is_break {
                    loop_.broken = true;
                    loop_.breaks.push(flow);
                    ir::Stmt::Break(index)
                } else {
                    loop_.repeats.push(flow);
                    ir::Stmt::Continue(index)
                });
                (lowered, true)
            }
            // Inside functions, functions and groups are only visible after
            // they're declared.
            StmtKind::Fn(function) => {
                // Declared before the body is checked, so it can call itself.
                let index = self.declare_fn(
                    &function.name,
                    function.span,
                    &function.params,
                    &function.ret,
                );
                // Only the top level can have a `primitive fn`, so it has a
                // body.
                let pending = Pending::Fn {
                    index,
                    name: &function.name,
                    span: function.span,
                    body: function.body.as_deref().unwrap_or_default(),
                    kind: FnKind::Function,
                    aliases: None,
                    constraints: None,
                };
                let pending = [(self.cx.file, pending)];
                self.infer_lends(&pending);
                let [(_, pending)] = pending;
                self.pending_fn(&pending);
                (vec![], false)
            }
            StmtKind::Group { name, params, .. } | StmtKind::Choice { name, params, .. }
                if !params.is_empty() =>
            {
                self.error(stmt.span, CheckError::GenericInFunction(name.clone()));
                (vec![], false)
            }
            StmtKind::Group { name, .. } | StmtKind::Choice { name, .. } => {
                let id = self.declare_type(name, stmt);
                self.define_type(id, stmt);
                self.check_not_recursive(id, name, stmt.span);
                (vec![], false)
            }
            // Like other names inside functions, an alias is only visible
            // after it's declared, so it's worked out straight away.
            StmtKind::Alias(ast::Alias {
                name, ty: Some(ty), ..
            }) => {
                let target = self.resolve_type(ty);
                self.declare_alias(name, stmt.span, ty, LazyType::Checked(target));
                (vec![], false)
            }
            // Only a `trait`'s aliases have no type.
            StmtKind::Alias(_) => (vec![], false),
            StmtKind::Match { value, arms } => {
                let (lowered, never) = self.match_(stmt, value, arms);
                (lowered.into_iter().collect(), never)
            }
            StmtKind::Destructure { pattern, value } => {
                let (lowered, never) = self.destructure(pattern, value);
                (lowered.into_iter().collect(), never)
            }
            StmtKind::Return(value) => {
                let FnContext {
                    name,
                    returns,
                    returns_tagged,
                    ..
                } = self
                    .cx
                    .current_fn
                    .clone()
                    .expect("statements are only checked inside functions");
                let mut tagging = vec![];
                let mut tag = None;
                let found = value.as_ref().map(|value| {
                    let found = self.expr_as(value, returns.as_ref());
                    let (stmts, found_tag) = self.return_value(value, found.ty.as_ref());
                    tagging = stmts;
                    tag = Some(found_tag);
                    found
                });

                // A bare `return` returns `Unit`.
                let function = name.to_string();
                match (returns, found.as_ref().map(|found| &found.ty)) {
                    (Some(expected), None) if expected != self.std_type("Unit") => {
                        self.error(
                            stmt.span,
                            CheckError::MissingReturnValue { function, expected },
                        );
                    }
                    (Some(expected), Some(Some(found))) if expected != *found => {
                        self.error(
                            value.as_ref().map_or(stmt.span, |value| value.span),
                            CheckError::ReturnTypeMismatch {
                                function,
                                expected,
                                found: found.clone(),
                            },
                        );
                    }
                    _ => {}
                }
                let lowered = match found {
                    Some(found) => found.expr,
                    None => self.unit(),
                };
                // Everything else is dropped once what it returns has been
                // evaluated, which can use it.
                let all = self.in_scope(0);
                let dropped = self.drop_locals(&all, false);
                // Its callers can only tell what it's part of if it says.
                let returned = |value| match (&returns_tagged, tag) {
                    (Some(ty), Some(tag)) => ir::Stmt::Return(ir::Expr::Construct {
                        group: ty.id,
                        fields: vec![value, tag],
                    }),
                    _ => ir::Stmt::Return(value),
                };
                if dropped.is_empty() && tagging.is_empty() {
                    return (vec![returned(lowered)], true);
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
                (stmts, true)
            }
            StmtKind::Expr(expr) => {
                // A call's return value can be ignored, which drops it if
                // it's a new value that isn't `Copy`.
                let (found, never) = self.evaluating(|checker| checker.expr(expr));
                let unused = found.ty.as_ref().filter(|ty| {
                    !self.is_copy(ty) && self.cx.current_fn.is_some() && self.place(expr).is_none()
                });
                let lowered = match unused {
                    Some(ty) => ir::Expr::Drop {
                        value: Box::new(found.expr),
                        ty: ty.id,
                    },
                    None => found.expr,
                };
                (vec![ir::Stmt::Expr(lowered)], never)
            }
        }
    }
    /// What `lowered`, a condition whose pattern matched `matched`, if it has
    /// one, does when it doesn't hold, which drops what nothing else holds
    /// that it would have matched, as `Checker::otherwise_pattern` says. Returns the
    /// condition, along with what drops that, for the start of the block
    /// that runs then.
    fn otherwise(
        &mut self,
        lowered: Option<CheckedCondition>,
        matched: Option<(Matched, Option<Type>)>,
    ) -> (Option<CheckedCondition>, Vec<ir::Stmt>) {
        let Some((matched, ty)) = matched else {
            return (lowered, vec![]);
        };
        let (pattern, dropped) = self.otherwise_pattern(&matched, ty.as_ref());
        let lowered = lowered.map(|lowered| match lowered {
            CheckedCondition::Match {
                value,
                ty,
                pattern: matching,
                ..
            } => CheckedCondition::Match {
                value,
                ty,
                pattern: matching,
                otherwise: pattern,
            },
            lowered => lowered,
        });
        (lowered, dropped)
    }
    /// The loops that the code being checked is inside, in the function being
    /// checked, from the outermost.
    fn loops(&mut self) -> &mut Vec<LoopContext<'a>> {
        &mut self
            .cx
            .current_fn
            .as_mut()
            .expect("statements are only checked inside functions")
            .loops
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
    /// Checks the condition of the statement starting with `keyword`, which
    /// is either a `Bool`, or a value and a pattern, which doesn't have to
    /// match every value it could be. The values the pattern binds are
    /// declared in the current scope, with `let`s as parts of what the value
    /// is part of, and `var`s taking what they bind out of it.
    /// Returns what it compiles to, or `None` if its pattern has an error or
    /// its value's type is unknown, along with whether it evaluates a
    /// `Never`.
    pub(super) fn condition(&mut self, cond: &'a Condition, keyword: &'static str) -> Checked {
        match cond {
            Condition::Bool(cond) => {
                let (Typed { ty, expr }, never) = self.evaluating(|checker| checker.expr(cond));
                if let Some(found) = ty
                    && found != self.std_type("Bool")
                {
                    self.error(cond.span, CheckError::ConditionNotBool { keyword, found });
                }
                Checked {
                    lowered: Some(CheckedCondition::Bool(expr)),
                    never,
                    matched: None,
                    dropped: vec![],
                }
            }
            Condition::Match { value, pattern } => {
                let (Typed { ty, expr }, never) =
                    self.evaluating(|checker| checker.matching(value));
                let matched = self.matched(value, ty.as_ref());
                let first = self.local_count();
                let (mut checked, _) = self.pattern(pattern, ty.as_ref());
                let dropped =
                    self.bind_matched(&matched, first, (pattern, checked.as_mut()), ty.as_ref());
                let lowered =
                    ty.as_ref()
                        .zip(checked)
                        .map(|(ty, pattern)| CheckedCondition::Match {
                            value: expr,
                            ty: ty.id,
                            pattern,
                            otherwise: ir::Pattern::Any,
                        });
                Checked {
                    lowered,
                    never,
                    matched: Some((matched, ty)),
                    dropped,
                }
            }
        }
    }
    /// How many locals the function being checked has so far, which is the
    /// index of the next one it declares.
    pub(super) fn local_count(&self) -> usize {
        self.cx
            .current_fn
            .as_ref()
            .expect("statements are only checked inside functions")
            .locals
            .len()
    }
    /// Checks expressions with `check`, also returning whether they evaluate
    /// a `Never`.
    pub(super) fn evaluating<T>(&mut self, check: impl FnOnce(&mut Self) -> T) -> (T, bool) {
        self.evaluated_never = false;
        let checked = check(self);
        (checked, self.evaluated_never)
    }
    /// Checks a `match` on `value`, whose arms' patterns must together match
    /// every value it could be, with each matching something the ones before
    /// it don't, returning what it compiles to.
    /// Also returns whether it always returns, as `stmt` does.
    pub(super) fn match_(
        &mut self,
        stmt: &'a Stmt,
        value: &Expr,
        arms: &'a [MatchArm],
    ) -> (Option<ir::Stmt>, bool) {
        let (Typed { ty, expr }, never) = self.evaluating(|checker| checker.matching(value));
        let matched = self.matched(value, ty.as_ref());
        let mut patterns = vec![];
        let mut bodies = vec![];
        let mut spaces = vec![];
        let mut returns = true;
        // Each arm starts with what was consumed before the `match`. Its
        // pattern's `let`s are parts of what the value is part of, and its
        // `var`s take what they bind out of it.
        let candidates = self.in_scope(0);
        let before = self.flow();
        let mut paths = vec![];
        for arm in arms {
            // A pattern's bindings are only visible in its arm's block. Arms
            // are still checked when the type is unknown, so the errors in
            // their blocks are found.
            self.enter_scope();
            self.set_flow(before.clone());
            let first = self.local_count();
            let (mut pattern, space) = self.pattern(&arm.pattern, ty.as_ref());
            let dropped = self.bind_matched(
                &matched,
                first,
                (&arm.pattern, pattern.as_mut()),
                ty.as_ref(),
            );
            self.keep_matched(value, &arm.pattern);
            let (mut body, arm_returns) = self.stmts(&arm.body);
            body.splice(0..0, dropped);
            body.extend(self.exit_scope(arm_returns));
            paths.push((self.flow(), arm_returns));
            spaces.push(space);
            returns &= arm_returns;
            patterns.push(pattern);
            bodies.push(body);
        }
        self.join_blocks(paths, bodies.iter_mut().collect(), before, &candidates);
        let lowered: Vec<_> = patterns
            .into_iter()
            .zip(bodies)
            .filter_map(|(pattern, body)| {
                Some(ir::MatchArm {
                    pattern: pattern?,
                    body,
                })
            })
            .collect();
        let returns = never || returns;

        // Patterns with errors have already been reported, and can't be told
        // apart from patterns that match anything.
        let Some(ty) = ty else {
            return (None, returns);
        };
        if lowered.len() < arms.len() {
            return (None, returns);
        }
        self.check_exhaustive(&ty, stmt.span, arms, spaces);
        let lowered = ir::Stmt::Match {
            value: expr,
            ty: ty.id,
            arms: lowered,
        };
        (Some(lowered), returns)
    }
    /// Checks `pattern = value`, which declares the values that `pattern`
    /// binds in the current scope. With nothing to fall back on, `pattern`
    /// must match every value it could be given. It compiles to a `match`
    /// with one arm, whose block is empty.
    pub(super) fn destructure(
        &mut self,
        pattern: &'a Pattern,
        value: &Expr,
    ) -> (Option<ir::Stmt>, bool) {
        let (Typed { ty, expr }, never) = self.evaluating(|checker| checker.matching(value));
        let matched = self.matched(value, ty.as_ref());
        let first = self.local_count();
        let mut destructured = self.destructured(pattern, ty.clone(), expr);
        let lowered = match &mut destructured {
            Some(ir::Stmt::Match { arms, .. }) => arms.first_mut().map(|arm| &mut arm.pattern),
            _ => None,
        };
        let dropped = self.bind_matched(&matched, first, (pattern, lowered), ty.as_ref());
        if let Some(ir::Stmt::Match { arms, .. }) = &mut destructured
            && let Some(arm) = arms.first_mut()
        {
            arm.body = dropped;
        }
        self.keep_matched(value, pattern);
        (destructured, never)
    }
    /// Checks `pattern = value`, where `value` has the type `ty` and compiles
    /// to `expr`, returning what it compiles to.
    pub(super) fn destructured(
        &mut self,
        pattern: &'a Pattern,
        ty: Option<Type>,
        expr: ir::Expr,
    ) -> Option<ir::Stmt> {
        let (lowered, space) = self.pattern(pattern, ty.as_ref());
        let (ty, lowered) = (ty?, lowered?);
        let tys = std::slice::from_ref(&ty);
        if let Some(values) = self
            .unmatched(&[vec![space]], &[Space::Any], tys, 1)
            .first()
        {
            self.error(
                pattern.span,
                CheckError::RefutablePattern {
                    pattern: pattern.to_string(),
                    missing: self.show_space(&values[0], &ty),
                },
            );
            return None;
        }
        Some(ir::Stmt::Match {
            value: expr,
            ty: ty.id,
            arms: vec![ir::MatchArm {
                pattern: lowered,
                body: vec![],
            }],
        })
    }
    /// Reports an error if a value of type `found`, at `span`, can't be given to
    /// `name`, whose type is `expected`. Unknown types are assumed to be fine.
    pub(super) fn check_assignable(
        &mut self,
        name: &str,
        span: Span,
        expected: Option<Type>,
        found: Option<Type>,
    ) {
        if let (Some(expected), Some(found)) = (expected, found)
            && expected != found
        {
            self.error(
                span,
                CheckError::AssignTypeMismatch {
                    name: name.to_string(),
                    expected,
                    found,
                },
            );
        }
    }
}
