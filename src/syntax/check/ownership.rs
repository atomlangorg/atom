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

//! Types that aren't `Copy`, whose values can't be copied, only consumed, so
//! there's only ever one of each.
//!
//! Every type is `Copy` unless it opts out, as in `impl List with ~Copy {}`,
//! which only the file declaring it can do, or holds a type that isn't
//! `Copy` as a field, an option's value or a tuple's element. A value of a
//! type that isn't `Copy` is consumed by anything that takes it: `let` and
//! `var`, assigning it, `return`, building a group or tuple with it, passing
//! it to a `consuming` parameter, calling a `consuming fn` on it, or matching
//! it with a pattern that binds a part of it that isn't `Copy`. A local
//! can't be used once it's been consumed on any path to where it's used,
//! until a `var` is given a new value. Consuming part of a local, such as a
//! field, consumes all of it.
//!
//! Everything else borrows a value, such as calling a method on it that isn't
//! a `consuming fn`, passing it to a parameter that isn't `consuming`, or
//! reading a field of it that's `Copy`. A parameter that isn't `consuming`,
//! and `self` in a method that isn't a `consuming fn`, are borrowed from the
//! caller, which still has them, so they can't be consumed, and neither can
//! what a pattern binds from them. Nor can top-level values, which other
//! top-level values use in any order. Values of `Copy` types are copied, so
//! nothing about them is tracked, and consuming them copies them.
//!
//! A `consuming fn` only consumes the value it's called on once its arguments
//! have been evaluated, when it's called, so they can still use it, as in
//! `list.append(list.count)`. Everything else is consumed as soon as it's
//! evaluated. A call borrows what it doesn't consume until it's made, so
//! nothing can consume that in the meantime, as in `both(list, list)` where
//! only the second parameter is `consuming`, which would give the call a
//! borrowed list that it had also consumed.
//!
//! A method that borrows `self` can return `borrowing`, as in `fn first() ->
//! borrowing Option<Self.Element>`, so what it returns is part of `self`,
//! like a field, rather than a value of its own. Callers treat it as part of
//! what they called it on: using it borrows that, so `list.first()` can be
//! used without consuming `list`, and consuming it consumes that, or can't
//! if that's borrowed. Called on a new value, such as the result of another
//! call, it's a new value too. So it's never kept anywhere that `self` might
//! stop existing first, and the method can return part of `self`, including
//! what a pattern binds from it, which it otherwise couldn't, since it only
//! borrows `self`, or a value of its own, but not part of anything else
//! that's borrowed.
//!
//! A generic type's code is checked once, for any arguments, which can be
//! types that aren't `Copy`, so it treats its parameters as not `Copy`
//! unless it, or the `impl` the code is in, constrains them to `Copy`. So
//! does code constrained to a trait with the trait's aliases, which any
//! `impl` can give types that aren't `Copy`, unless the trait constrains
//! them. A method in an `impl` constrained to `Copy` can share its name
//! with one that isn't, which is used for arguments that aren't `Copy`. A
//! function used as a value must have `Copy` parameters, since its `Fn`'s
//! `call` borrows its arguments.

use super::*;

/// The local that a method's `self` is, since it's declared first.
const SELF: usize = 0;

/// Which locals of a function are consumed, where the code being checked is.
#[derive(Debug, Clone, Default)]
pub(super) struct Flow {
    /// The locals consumed on some path to here, by their index, along with
    /// what consumed them.
    consumed: HashMap<usize, Consumed>,
    /// For each loop around here, from the outermost, the locals given a new
    /// value on every path since its block last started.
    reassigned: Vec<HashSet<usize>>,
}

/// What consumed a local, and on which paths.
#[derive(Debug, Clone)]
struct Consumed {
    /// What consumed it, as messages show it, such as `` `List<Int>.append` ``.
    by: String,
    when: Consumption,
}

impl Flow {
    /// What's consumed where paths with `self` and `other` meet. A local
    /// consumed on only one of them might have been consumed, and a local is
    /// only reassigned if it is on both.
    fn join(mut self, mut other: Self) -> Self {
        for (local, consumed) in &mut self.consumed {
            match other.consumed.remove(local) {
                None => consumed.when = consumed.when.sometimes(),
                Some(theirs) if consumed.when == Consumption::Always => *consumed = theirs,
                Some(_) => {}
            }
        }
        for (local, mut consumed) in other.consumed {
            consumed.when = consumed.when.sometimes();
            self.consumed.insert(local, consumed);
        }
        for (ours, theirs) in self.reassigned.iter_mut().zip(other.reassigned) {
            ours.retain(|local| theirs.contains(local));
        }
        self
    }
}

impl Consumption {
    /// How a local consumed this way is consumed on a path that's joined
    /// with one where it isn't.
    fn sometimes(self) -> Self {
        match self {
            Self::Always => Self::Sometimes,
            when => when,
        }
    }
}

/// The local or top-level value that a value is part of, as in `team` for
/// `team.members`.
#[derive(Debug, Clone)]
pub(super) enum Root {
    Local { local: usize, name: String },
    Global(String),
}

/// A value about to be consumed, found by `Checker::moved` once it's been
/// evaluated, which `Checker::consume` consumes.
#[derive(Debug, Clone)]
pub(super) struct Move {
    root: Root,
    /// Where the value is written, as in `team.members`.
    span: Span,
    /// Whether its root was usable when it was evaluated. If not, that's
    /// already been reported, and otherwise something has consumed it since.
    live: bool,
}

impl<'a> Checker<'a> {
    /// Whether values of `ty` can be copied, which they can unless it opts
    /// out of `Copy`, or holds a type that does. A parameter the code being
    /// checked constrains to `Copy` can be copied even if its type doesn't
    /// have to be.
    pub(super) fn is_copy(&self, ty: &Type) -> bool {
        let copy = self.std_trait("Copy");
        let mut seen = HashSet::new();
        let mut unvisited = vec![ty.clone()];
        while let Some(ty) = unvisited.pop() {
            if !seen.insert(ty.id) || self.constraint_on(&ty, copy).is_some() {
                continue;
            }
            let not_copy = match &self.types[ty.id].instance {
                Some((template, _)) => self.templates[*template].not_copy,
                None => self.types[ty.id].not_copy,
            };
            if not_copy {
                return false;
            }
            unvisited.extend(self.contained_types(ty.id).into_iter().map(|id| Type {
                id,
                name: String::new(),
                parts: None,
            }));
        }
        true
    }
    /// The local or top-level value that `expr` is, or is part of through its
    /// fields, or `None` if it's a new value, such as the result of a call.
    pub(super) fn root(&mut self, expr: &Expr) -> Option<Root> {
        let name = match &expr.kind {
            ExprKind::Var(name) => name.clone(),
            ExprKind::SelfValue => Name {
                span: expr.span,
                ..Name::new("self")
            },
            ExprKind::Field { receiver, .. } => return self.root(receiver),
            // A method that returns `borrowing` gives part of its receiver,
            // like a field.
            ExprKind::MethodCall { receiver, .. }
                if self.projections.contains(&(self.cx.file, expr.span)) =>
            {
                return self.root(receiver);
            }
            ExprKind::Paren(value) => return self.root(value),
            _ => return None,
        };
        match self.lookup(&name) {
            Ok(Binding::Value { local, .. }) => Some(Root::Local {
                local,
                name: name.to_string(),
            }),
            Ok(Binding::Global(_)) => Some(Root::Global(name.to_string())),
            _ => None,
        }
    }
    /// The value that `expr`, of type `ty`, is about to consume, if it isn't
    /// `Copy` and is part of a local or top-level value, which must be found
    /// straight after `expr` is evaluated.
    pub(super) fn moved(&mut self, expr: &Expr, ty: Option<&Type>) -> Option<Move> {
        if ty.is_none_or(|ty| self.is_copy(ty)) {
            return None;
        }
        let root = self.root(expr)?;
        let live = match &root {
            Root::Local { local, .. } => self.consumed(*local).is_none(),
            Root::Global(_) => true,
        };
        Some(Move {
            root,
            span: expr.span,
            live,
        })
    }
    /// Consumes `moved` with what's shown as `by`, such as
    /// `` `List<Int>.append` ``, which must own it.
    pub(super) fn consume(&mut self, moved: Move, by: &str) {
        let (local, name) = match moved.root {
            Root::Local { local, name } => (local, name),
            Root::Global(name) => {
                let borrowed = Borrowed::TopLevel;
                self.error(moved.span, CheckError::ConsumedBorrowed { name, borrowed });
                return;
            }
        };
        let function = self
            .cx
            .current_fn
            .as_mut()
            .expect("only functions have locals");
        if let Some(&borrowed) = function.borrowed.get(&local) {
            self.error(moved.span, CheckError::ConsumedBorrowed { name, borrowed });
            return;
        }
        if function.lent.contains(&local) {
            self.error(moved.span, CheckError::ConsumedWhileLent(name));
            return;
        }
        let consumed = Consumed {
            by: by.to_string(),
            when: Consumption::Always,
        };
        // It was consumed after it was evaluated, such as by another of a
        // call's arguments, so the value being consumed may no longer exist.
        if let Some(earlier) = function.flow.consumed.insert(local, consumed)
            && moved.live
        {
            let error = CheckError::UsedAfterConsumed {
                name,
                by: earlier.by,
                when: earlier.when,
            };
            self.error(moved.span, error);
        }
    }
    /// Consumes `expr`, of type `ty`, with what's shown as `by`, straight
    /// after it's evaluated, if it isn't `Copy` and is part of a local or
    /// top-level value.
    pub(super) fn consume_expr(&mut self, expr: &Expr, ty: Option<&Type>, by: &str) {
        if let Some(moved) = self.moved(expr, ty) {
            self.consume(moved, by);
        }
    }
    /// Records that the call whose operands are being checked borrows
    /// `expr`, of type `ty`, if it isn't `Copy` and is part of a local, so
    /// nothing can consume it until the call is made.
    pub(super) fn lend(&mut self, expr: &Expr, ty: Option<&Type>) {
        if ty.is_none_or(|ty| self.is_copy(ty)) {
            return;
        }
        if let Some(Root::Local { local, .. }) = self.root(expr)
            && let Some(function) = self.cx.current_fn.as_mut()
        {
            function.lent.push(local);
        }
    }
    /// Checks a call with `check`, so what its operands borrow is only
    /// borrowed until it's made.
    pub(super) fn calling<T>(&mut self, check: impl FnOnce(&mut Self) -> T) -> T {
        let lent = self.lent_count();
        let checked = check(self);
        self.forget_lent(lent);
        checked
    }
    /// How many locals the calls being checked borrow.
    pub(super) fn lent_count(&self) -> usize {
        self.cx
            .current_fn
            .as_ref()
            .map_or(0, |function| function.lent.len())
    }
    /// Forgets the locals borrowed by calls since there were `count`.
    pub(super) fn forget_lent(&mut self, count: usize) {
        if let Some(function) = self.cx.current_fn.as_mut() {
            function.lent.truncate(count);
        }
    }
    /// What consumed `local` on some path to here, if anything has.
    fn consumed(&self, local: usize) -> Option<&Consumed> {
        self.cx.current_fn.as_ref()?.flow.consumed.get(&local)
    }
    /// Checks that `local`, called `name`, can be used at `span`, since it
    /// hasn't been consumed on any path to here.
    pub(super) fn use_local(&mut self, local: usize, name: &str, span: Span) {
        let Some(function) = self.cx.current_fn.as_mut() else {
            return;
        };
        if let Some(consumed) = function.flow.consumed.get(&local) {
            let error = CheckError::UsedAfterConsumed {
                name: name.to_string(),
                by: consumed.by.clone(),
                when: consumed.when,
            };
            self.error(span, error);
            return;
        }
        // If a loop around it consumes it after this, this use comes after
        // that in the loop's next run.
        let reassigned = &function.flow.reassigned;
        for (index, outer) in function.loops.iter_mut().enumerate() {
            if local < outer.first_local && !reassigned[index].contains(&local) {
                outer
                    .exposed
                    .entry(local)
                    .or_insert_with(|| (name.to_string(), span));
            }
        }
    }
    /// Records that `local` has been given a new value, so it can be used
    /// again even if it was consumed.
    pub(super) fn reassign(&mut self, local: usize) {
        let flow = &mut self.function().flow;
        flow.consumed.remove(&local);
        for reassigned in &mut flow.reassigned {
            reassigned.insert(local);
        }
    }
    /// The function whose body is being checked.
    fn function(&mut self) -> &mut FnContext<'a> {
        self.cx
            .current_fn
            .as_mut()
            .expect("statements are only checked inside functions")
    }
    /// Which locals are consumed where the code being checked is.
    pub(super) fn flow(&mut self) -> Flow {
        self.function().flow.clone()
    }
    /// Sets which locals are consumed where the code being checked is,
    /// returning which were before.
    pub(super) fn set_flow(&mut self, flow: Flow) -> Flow {
        std::mem::replace(&mut self.function().flow, flow)
    }
    /// Sets which locals are consumed after code that splits into `paths`,
    /// each with whether it never finishes, where they meet again. Paths that
    /// never finish don't meet the others, and if none finish, the code after
    /// them can't run, so it's checked as though they consumed nothing, which
    /// `before` says.
    pub(super) fn join_paths(&mut self, paths: Vec<(Flow, bool)>, before: Flow) {
        let joined = paths
            .into_iter()
            .filter(|(_, never)| !never)
            .map(|(flow, _)| flow)
            .reduce(Flow::join);
        self.set_flow(joined.unwrap_or(before));
    }
    /// Marks every local from `first` on as part of a borrowed value: the
    /// local `of`, or a top-level value if that's `None`.
    fn borrow_locals(&mut self, first: usize, of: Option<usize>) {
        let function = self.function();
        // Part of a part of a value is part of that value.
        let of = of.map(|of| function.parts_of.get(&of).copied().unwrap_or(of));
        for local in first..function.locals.len() {
            function.borrowed.insert(local, Borrowed::Part);
            if let Some(of) = of {
                function.parts_of.insert(local, of);
            }
        }
    }
    /// Checks `value`, of type `ty`, returned by a method that returns
    /// `borrowing`, whose callers borrow it as part of what they called it
    /// on. So it can be part of `self`, but not of anything else that's
    /// borrowed, which could stop existing while they still have it. A
    /// value of its own is consumed, as `return` usually does, and given
    /// away like a new one.
    pub(super) fn return_borrowed(&mut self, value: &Expr, ty: Option<&Type>) {
        let Some(moved) = self.moved(value, ty) else {
            return;
        };
        let name = match &moved.root {
            Root::Local { local, name } => {
                let function = self.function();
                if *function.parts_of.get(local).unwrap_or(local) == SELF {
                    return;
                }
                if !function.borrowed.contains_key(local) {
                    self.consume(moved, "`return`");
                    return;
                }
                name.clone()
            }
            Root::Global(name) => name.clone(),
        };
        self.error(moved.span, CheckError::ReturnedBorrowed(name));
    }
    /// What matching `value` with `pattern` consumes when it matches, along
    /// with how that's shown, where the values the pattern binds are the
    /// locals from `first` on. If it binds a part of a local that isn't
    /// `Copy`, it consumes the local, unless the local is borrowed, in which
    /// case its bindings are borrowed too. Patterns only borrow other
    /// values, and a new value isn't anywhere else to consume.
    pub(super) fn pattern_move(
        &mut self,
        value: &Expr,
        first: usize,
        pattern: &Pattern,
    ) -> Option<(Move, String)> {
        let bound: Vec<_> = self.function().locals[first..]
            .iter()
            .flatten()
            .cloned()
            .collect();
        if bound.iter().all(|ty| self.is_copy(ty)) {
            return None;
        }
        let root = self.root(value)?;
        let local = match &root {
            Root::Local { local, .. } => *local,
            Root::Global(_) => {
                self.borrow_locals(first, None);
                return None;
            }
        };
        if self.function().borrowed.contains_key(&local) {
            self.borrow_locals(first, Some(local));
            return None;
        }
        let moved = Move {
            root,
            span: value.span,
            live: self.consumed(local).is_none(),
        };
        Some((moved, format!("the pattern `{pattern}`")))
    }
    /// Starts checking the block of a loop, returning which locals were
    /// consumed before it, for `end_loop`.
    pub(super) fn start_loop(&mut self) -> Flow {
        let flow = &mut self.function().flow;
        let before = flow.clone();
        flow.reassigned.push(HashSet::new());
        before
    }
    /// Finishes checking the block of `loop_`, which `start_loop` started
    /// when `before` was consumed, and which finishes as `finishes` says.
    ///
    /// Its block runs again with what's consumed at the end of each run, so
    /// a local consumed then, and used in the block before it's given a new
    /// value, is used after it's consumed. And a `break` before a local is
    /// given a new value might leave the loop after a run that consumed it.
    pub(super) fn end_loop(&mut self, before: Flow, mut loop_: LoopContext<'a>, finishes: bool) {
        if finishes {
            loop_.repeats.push(self.flow());
        }
        let depth = before.reassigned.len();
        let mut repeated: HashMap<usize, Consumed> = HashMap::new();
        for flow in loop_.repeats {
            for (local, consumed) in flow.consumed {
                if local < loop_.first_local && !before.consumed.contains_key(&local) {
                    repeated.entry(local).or_insert(consumed);
                }
            }
        }
        let mut repeated: Vec<_> = repeated.into_iter().collect();
        // Sorted so that errors are always found in the same order.
        repeated.sort_by_key(|(local, _)| *local);
        for (local, consumed) in &repeated {
            if let Some((name, span)) = loop_.exposed.remove(local) {
                let error = CheckError::UsedAfterConsumed {
                    name,
                    by: consumed.by.clone(),
                    when: Consumption::EarlierRun,
                };
                self.error(span, error);
            }
        }
        // So can a `break` or `continue` of a loop around it, which leaves it
        // from inside it, since its `reassigned` includes this loop's.
        let earlier_runs = |flow: &mut Flow| {
            for (local, consumed) in &repeated {
                if !flow.reassigned[depth].contains(local) {
                    flow.consumed.entry(*local).or_insert_with(|| Consumed {
                        by: consumed.by.clone(),
                        when: Consumption::EarlierRun,
                    });
                }
            }
        };
        for outer in &mut self.function().loops {
            let left = outer.breaks.iter_mut().chain(&mut outer.repeats);
            left.filter(|flow| flow.reassigned.len() > depth)
                .for_each(earlier_runs);
        }
        let breaks = loop_.breaks.into_iter().map(|mut flow| {
            earlier_runs(&mut flow);
            flow.reassigned.truncate(depth);
            (flow, false)
        });
        self.join_paths(breaks.collect(), before);
    }
}
