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
//! or implements `Drop`, which only the file declaring it can do, or holds a
//! type that isn't `Copy` as a field, an option's value or a tuple's element.
//! A value of a type that isn't `Copy` is consumed by anything that takes it:
//! `let` and `var`, assigning it, `return`, building a group or tuple with it,
//! passing it to a `consuming` parameter, or calling a `consuming fn` on it. A
//! local can't be used once it's been consumed on any path to where it's used,
//! until a `var` is given a new value. Consuming part of a local, such as a
//! field, only takes that part out of it. A `let` or `return` of something
//! borrowed only borrows it too.
//!
//! Everything else borrows a value, such as calling a method on it that isn't
//! a `consuming fn`, passing it to a parameter that isn't `consuming`, or
//! reading a field of it that's `Copy`. A parameter that isn't `consuming`,
//! and `self` in a method that isn't a `consuming fn`, are borrowed from the
//! caller, which still has them, so they can't be consumed, and neither can
//! their parts. Nor can top-level values, which other top-level values use
//! in any order. Values of `Copy` types are copied, so nothing about them is
//! tracked, and consuming them copies them.
//!
//! A value that nothing else holds is dropped, as the standard library's
//! `Drop` says, so whatever has a value either consumes it or drops it. A
//! local holds a value of its own unless it's `Copy`, borrowed, part of
//! another local or consumed, and it's dropped when its scope ends, or when
//! a `return`, `break` or `continue` leaves its scope first, and a `var`'s
//! value is dropped when it's given a new one. Where paths meet, a local
//! that some of them consumed is dropped at the end of the others, so after
//! them it's dropped on every path, or none, and so is part of one that some
//! of them took out of it. A new value that's only
//! borrowed, such as a call's result that a method is called on, is kept in
//! a local of its own until its statement has run, or until its scope ends
//! if something is part of it, as in `let inner = lists().first()`. A new
//! value that's matched with patterns belongs to them, so what they bind is
//! dropped along with the bindings, and what they match without binding it,
//! with `_` or by not matching, is dropped straight away. Dropping a value
//! ends its parts, like consuming it does.
//!
//! A `let` of part of a local, as in `let members = team.members`, and what a
//! pattern binds from one, are parts of it rather than values of their own, so
//! they only borrow it, and it can still be used. Consuming part of a local,
//! written as one, as in `take(team.members)`, or as a part, takes it out of
//! the local, which still holds the rest, and drops it when its scope ends,
//! including what a pattern matched with `_`. What doesn't overlap what was
//! taken can still be used, such as other fields and the other parts a pattern
//! binds, but neither what was taken nor all of the local can. Only the file
//! declaring a type that implements `Drop` itself can take its values apart,
//! since that stops them being dropped as it says. And once the local is
//! consumed or given a new value, its parts can't be used, except to copy a
//! `Copy` value out of their own fields, as in `members.count`, which they
//! hold themselves, so it can't have changed or gone, unless part of the part
//! was taken out. Anything else could use what they point to, which whatever
//! has the local now could have changed or freed. A `let` of a whole local
//! still consumes it, unless it's borrowed, and so does a `var`, which can be
//! changed, so it needs a value of its own.
//!
//! A function that returns what it borrows, or part of it, lends it to its
//! callers, so what a call to it gives is part of what the call was given, as
//! in `let same = whole(list)`, rather than a value of its own. Nothing has to
//! say so, since the function's body does, as `infer_lends` works out. If it
//! can return part of different parameters, depending on which `return` runs,
//! as in `longest(a, b)`, what it gives might be part of either, so it can't
//! be used once either is consumed. Nor can it be consumed, since the one it
//! isn't part of would still need dropping, but which that is isn't known. If
//! it can also return a value of its own, it returns whether it did too, which
//! nothing in the program sees, so what called it can drop that. A function
//! can't return what might be part of its own locals, which are dropped when
//! it returns. One that implements a trait's function can't lend what it
//! returns, unless it returns `borrowing`, since code constrained to the trait
//! couldn't tell.
//!
//! Where a part is in its local is known through fields, tuples' elements and
//! options' values, unless it's from a function whose body doesn't always
//! return the same part, or held by a value that keeps what it consumed. Such
//! a part can't be consumed, since what's left of the local couldn't be
//! dropped, and it can't be used once anything's been taken out of the local,
//! since it might overlap that.
//!
//! A tuple written as the value a `match` or other pattern matches is never
//! used as a whole, so it isn't built, and doesn't consume what it's built
//! from. Each element is matched as if on its own instead, so what's bound
//! from it is part of what it is, as in `match (self, rhs)`, where both are
//! only borrowed. A pattern that binds all of it takes everything in it.
//!
//! Some values keep all of what they consume, so its parts become theirs
//! instead of ending, once a local holds them: a whole local moved by `let`,
//! `var` or assigning it, and what a `consuming fn` that returns `keeping`
//! gives when it's called on one, as in `lists = lists.append(list)`, or on
//! another such value. A choice that keeps them is only the value of its
//! option, so binding that with a pattern, as in `.changed.new(let list)` for
//! what `insert` gives, holds them. Where its body says, it's known where in
//! an option's value they are, as with `insert`'s `same`, which holds the list
//! as its `list`, so a pattern binding only that holds them. One element of a
//! tuple returned can be `keeping` instead, as in `(list: keeping Self,
//! inserted: Bool)`, so reading that field of it, or binding it with a
//! pattern, gives what keeps them. Nothing checks that such a function keeps
//! everything that was part of `self`, without freeing or changing it, so it
//! must make sure, like code using `Pointer`. One keeps it without saying so
//! if every `return` gives `self`, or what such a call on it gives, with
//! nothing but conditions before it, which can't change `self`. Or it keeps it
//! in an option of a choice it returns, as all of its value or one element of
//! the tuple it is, if every `return` that could give that option gives `self`
//! there that way, as `remove` does with `same`, so matching that option, with
//! `match`, `if` or `require`, holds what `self` held, while other options end
//! it. A trait's `keeping` still has to be written in its `impl`s. A part
//! that's part of different locals on paths that meet might be part of either
//! after that. Where a call that keeps them puts them isn't known, so they
//! can't be consumed then.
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
//! borrowing Option<Self.Element>`, so what it returns is part of `self`, like
//! a field, rather than a value of its own. Callers treat it as part of what
//! they called it on: using it borrows that, so `list.first()` can be used
//! without consuming `list`, and consuming it takes it out of that, or can't
//! if that's borrowed. That needs where it is in `self` to be known, which it
//! is if every `return` in the method gives what's at the same place in
//! `self`, as `Option.unwrap` does with its value. Otherwise, as with
//! `List.first`, which reads it through a pointer, it can't be consumed, and a
//! `consuming fn` such as `remove` has to take it out. Called on a new value,
//! such as the result of another call, it's part of that new value. So it's
//! never kept anywhere that `self` might stop existing first, and the method
//! can return part of `self`, including what a pattern binds from it, or a
//! value of its own, but not part of anything else that's borrowed. Only a
//! method that gives part of `self` in a way its body doesn't show, such as
//! through a pointer, or that implements a trait's, has to say `borrowing`. It
//! can also return `Self { ... }` built from one part of `self`, without
//! consuming it, since what it builds is part of `self` too, as
//! `MutablePointer.offset` does, though it doesn't say where, so an offset
//! address can't be freed itself. Only one, since parts of `self` can overlap.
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

/// Where the value is in what a function returns if it might be a value of
/// its own, as `Checker::either_type` says.
const EITHER_VALUE: Step = Step::Field(0);

/// Which locals of a function are consumed, where the code being checked is.
#[derive(Debug, Clone, Default)]
pub(super) struct Flow {
    /// The locals consumed on some path to here, by their index, along with
    /// what consumed them.
    consumed: HashMap<usize, Consumed>,
    /// The locals bound by `let`s and patterns from part of another local,
    /// by their index, along with each local they might be part of, since
    /// which one it is can depend on the path taken. A part of a borrowed
    /// value is also in `borrowed`. Moving a local, or a `-> keeping` call
    /// consuming it, can make its parts parts of another local on some
    /// paths.
    parts: HashMap<usize, Vec<Part>>,
    /// The parts of locals consumed on some path to here without the rest
    /// of them, by the locals' indexes. The locals still hold the rest, and
    /// drop it.
    taken: HashMap<usize, Vec<Taken>>,
    /// For each loop around here, from the outermost, the locals given a new
    /// value on every path since its block last started.
    reassigned: Vec<HashSet<usize>>,
}

/// What consumed a local, and on which paths.
#[derive(Debug, Clone)]
struct Consumed {
    why: Ended,
    when: Consumption,
}

/// Why a local can't be used any more.
#[derive(Debug, Clone)]
enum Ended {
    /// It was consumed by what's shown, as messages show it, such as
    /// `` `List<Int>.append` ``.
    Consumed(String),
    /// It's part of the local `whole`, which was consumed by what's shown,
    /// or given a new value if that's `None`.
    Whole { whole: String, by: Option<String> },
    /// It was dropped, since nothing else held its value.
    Dropped,
    /// It's part of the local `whole`, which was dropped.
    WholeDropped(String),
}

impl Consumed {
    /// Ended on every path, as `why` says.
    fn always(why: Ended) -> Self {
        Self {
            why,
            when: Consumption::Always,
        }
    }
    /// Whether it's a part whose whole was consumed or given a new value,
    /// rather than consumed itself.
    fn whole_ended(&self) -> bool {
        matches!(self.why, Ended::Whole { .. } | Ended::WholeDropped(_))
    }
    /// The error for using `name` after it was ended this way, on the paths
    /// `when` says.
    fn used(&self, name: String, when: Consumption) -> CheckError {
        match &self.why {
            Ended::Consumed(by) => CheckError::UsedAfterConsumed {
                name,
                by: by.clone(),
                when,
            },
            Ended::Whole { whole, by } => CheckError::UsedAfterWholeConsumed {
                name,
                whole: whole.clone(),
                by: by.clone(),
                when,
            },
            Ended::Dropped => CheckError::UsedAfterDropped { name, when },
            Ended::WholeDropped(whole) => CheckError::UsedAfterWholeDropped {
                name,
                whole: whole.clone(),
                when,
            },
        }
    }
}

/// A local that a value is, or might be, part of, and where in it. A local
/// that a `let` or a pattern bound from part of another borrows it rather
/// than consuming it. Consuming it takes it out of the other local instead,
/// unless the other local is borrowed, or it might be part of a different
/// one, in which case it can't be consumed.
#[derive(Debug, Clone)]
pub(super) struct Part {
    /// The local it's part of, which isn't part of another.
    of: usize,
    /// What that's called, for messages.
    whole: String,
    /// Where it is in `of`.
    path: Path,
    /// If it was given to `of` by moving the local it was part of before,
    /// or by a `-> keeping` call consuming that, that local's name, and the
    /// move or call, as messages show it.
    moved: Option<(String, String)>,
}

/// A step from a value to part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// The field of a group, or the element of a tuple, at this index.
    Field(usize),
    /// The value of the option of a choice at this index, when the choice
    /// is that option.
    Option(usize),
}

/// Where a value is in the local it's part of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Path {
    /// Reached from the local's value by these steps, or all of it if there
    /// are none.
    Known(Vec<Step>),
    /// Somewhere that isn't known, since what's shown gave it without saying
    /// where, such as `` `List<Int>.first` ``: a function whose body doesn't,
    /// or a call that returns `keeping`.
    Unknown(String),
}

impl Path {
    /// All of the local.
    pub(super) const WHOLE: Self = Self::Known(Vec::new());

    /// Where what's at `inner` in what's here is.
    fn then(&self, inner: &Self) -> Self {
        match (self, inner) {
            (Self::Known(outer), Self::Known(inner)) => Self::Known([&outer[..], inner].concat()),
            (Self::Unknown(by), _) | (_, Self::Unknown(by)) => Self::Unknown(by.clone()),
        }
    }
    /// Where the part at `step` of what's here is.
    fn step(&self, step: Step) -> Self {
        self.then(&Self::Known(vec![step]))
    }
    /// Where something that's either here or at `other` is, which is only
    /// known if they're the same place. Otherwise, `by` gave it without
    /// saying where.
    fn or(&self, other: &Self, by: &str) -> Self {
        match (self, other) {
            (Self::Unknown(_), _) => self.clone(),
            (_, Self::Unknown(_)) => other.clone(),
            _ if self == other => self.clone(),
            _ => Self::Unknown(by.to_string()),
        }
    }
    /// Whether what's here and what's at `steps` could share anything: if
    /// either holds the other, or where this is isn't known.
    fn overlaps(&self, steps: &[Step]) -> bool {
        match self {
            Self::Known(path) => path.starts_with(steps) || steps.starts_with(path),
            Self::Unknown(_) => true,
        }
    }
    /// Whether what's here and at `other` could share anything.
    fn overlaps_path(&self, other: &Self) -> bool {
        match other {
            Self::Known(steps) => self.overlaps(steps),
            Self::Unknown(_) => true,
        }
    }
}

/// Where a value is: the local or top-level value it's part of, and where
/// in that. What a call gives can be part of any of several, as in
/// `longest(a, b)`, depending on what the function returns when it runs. It's
/// part of none if the function never returns, as far as is known while
/// `Checker::infer_lends` works that out.
#[derive(Debug, Clone, Default)]
pub(super) struct Place {
    roots: Vec<(Root, Path)>,
    /// The call that gave it, as messages show it, if one did.
    by: Option<String>,
}

impl Place {
    /// All of `root`.
    fn whole(root: Root) -> Self {
        Self {
            roots: vec![(root, Path::WHOLE)],
            by: None,
        }
    }
    /// Where what's at `path` in what's here is.
    fn then(mut self, path: &Path) -> Self {
        for (_, root_path) in &mut self.roots {
            *root_path = root_path.then(path);
        }
        self
    }
}

/// What a function returns that it doesn't give away, since it's part of
/// what it borrows, which its body says, as `Checker::infer_lends` works
/// out. Its callers borrow it from what they gave the function.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Lends {
    /// The parameters that what it returns can be part of, by the locals
    /// they are, where `self` is a method's first, along with where in them,
    /// or `None` if that isn't known.
    from: BTreeMap<usize, Option<Vec<Step>>>,
    /// Whether it can return something that isn't part of any of them.
    elsewhere: bool,
    /// Whether that can be a value of its own, which must be dropped. If
    /// it's also `from` somewhere, only running it says whether what it
    /// returned must be, so it returns that too, as `Checker::either_type`
    /// says.
    owned: bool,
}

impl Lends {
    /// Only gives values of its own.
    pub(super) fn nothing() -> Self {
        Self {
            elsewhere: true,
            owned: true,
            ..Self::default()
        }
    }
    /// Gives part of `self`, without saying where in it.
    fn part_of_self() -> Self {
        Self {
            from: BTreeMap::from([(SELF, None)]),
            elsewhere: true,
            owned: false,
        }
    }
    /// Records that it can return what's at `path` in the parameter that's
    /// `local`.
    fn lend(&mut self, local: usize, path: &Path) {
        let place = match path {
            Path::Known(steps) => Some(steps.clone()),
            Path::Unknown(_) => None,
        };
        self.add(local, place);
    }
    fn add(&mut self, local: usize, place: Option<Vec<Step>>) {
        match self.from.entry(local) {
            btree_map::Entry::Vacant(entry) => {
                entry.insert(place);
            }
            btree_map::Entry::Occupied(mut entry) => {
                if *entry.get() != place {
                    entry.insert(None);
                }
            }
        }
    }
    /// Records that it can return a new value or one it's consumed, which
    /// must be dropped if `owned`. A method that `returns_borrowed` gives it
    /// as though it were part of `self`, without saying where.
    fn give(&mut self, owned: bool, returns_borrowed: bool) {
        self.elsewhere = true;
        if returns_borrowed {
            self.add(SELF, None);
        } else {
            self.owned |= owned;
        }
    }
    /// Records that it can return whatever `other` says too.
    fn join(&mut self, other: Self) {
        for (local, place) in other.from {
            self.add(local, place);
        }
        self.elsewhere |= other.elsewhere;
        self.owned |= other.owned;
    }
    /// Whether it can return either part of what it borrows, or a value of
    /// its own.
    pub(super) fn gives_either(&self) -> bool {
        self.owned && !self.from.is_empty()
    }
}

/// What a call gives, if it can be part of what it was given.
#[derive(Debug, Clone)]
pub(super) struct Projection {
    /// What it might be part of: the call's receiver if it's `None`, or its
    /// argument at an index, along with where in that.
    from: Vec<(Option<usize>, Path)>,
    /// The local holding what it gives, if it might be a value of its own,
    /// as `Checker::either` says.
    own: Option<usize>,
    /// What was called, as messages show it.
    by: String,
}

/// Part of a local that was consumed without the rest of it, as in
/// `take(pair.left)`.
#[derive(Debug, Clone)]
pub(super) struct Taken {
    /// Where it was in the local.
    path: Vec<Step>,
    /// How messages show it, as it was written where it was consumed.
    shown: String,
    /// What consumed it, as messages show it, such as `` `take` ``.
    by: String,
    when: Consumption,
}

impl Taken {
    /// The error for using `name`, which is at `path` in the local this was
    /// part of, after this was taken, on the paths `when` says.
    fn used(&self, name: String, path: &Path, when: Consumption) -> CheckError {
        let by = self.by.clone();
        let part = self.shown.clone();
        let overlap = match path {
            Path::Known(path) if *path == self.path && name == part => {
                return CheckError::UsedAfterConsumed { name, by, when };
            }
            Path::Known(path) if *path == self.path => Overlap::Same,
            Path::Known(path) if path.starts_with(&self.path) => {
                return CheckError::UsedAfterWholeConsumed {
                    name,
                    whole: part,
                    by: Some(by),
                    when,
                };
            }
            Path::Known(_) => Overlap::Holds,
            Path::Unknown(_) => Overlap::Unknown,
        };
        CheckError::UsedAfterPartConsumed {
            name,
            part,
            by,
            when,
            overlap,
        }
    }
}

/// Where each part of a local that `flow` says was taken from it was.
pub(super) fn taken_paths(flow: &Flow, local: usize) -> Vec<Vec<Step>> {
    flow.taken
        .get(&local)
        .into_iter()
        .flatten()
        .map(|taken| taken.path.clone())
        .collect()
}

/// Adds where each local that `pattern` binds is in the value it matches,
/// which is at `path` in that, to `bound`.
fn binding_paths(pattern: &ir::Pattern, path: &mut Vec<Step>, bound: &mut Vec<(usize, Path)>) {
    match pattern {
        ir::Pattern::Binding(local) => bound.push((*local, Path::Known(path.clone()))),
        ir::Pattern::Tuple(elements) => {
            for (index, element) in elements.iter().enumerate() {
                path.push(Step::Field(index));
                binding_paths(element, path, bound);
                path.pop();
            }
        }
        ir::Pattern::Option { index, value } => {
            path.push(Step::Option(*index));
            binding_paths(value, path, bound);
            path.pop();
        }
        ir::Pattern::Any | ir::Pattern::Int(_) | ir::Pattern::Bool(_) => {}
    }
}

/// Where each of the locals from `first` to `end`, which `lowered`, if it's
/// known, binds, is in the value it matches. Without it, there are errors,
/// so they're taken to be all of it.
fn bound_paths(first: usize, end: usize, lowered: Option<&ir::Pattern>) -> Vec<(usize, Path)> {
    let mut bound = vec![];
    if let Some(lowered) = lowered {
        binding_paths(lowered, &mut vec![], &mut bound);
    }
    (first..end)
        .map(|local| {
            let found = bound.iter().find(|(binding, _)| *binding == local);
            (local, found.map_or(Path::WHOLE, |(_, path)| path.clone()))
        })
        .collect()
}

/// What a value that keeps what a call or a move consumed holds: the parts
/// of the local consumed, which are parts of whatever holds the value.
#[derive(Debug, Clone)]
pub(super) struct Kept {
    /// Which of the value holds them.
    keeps: Keeps,
    /// The value's type, whose elements and options `keeps` refers to, if
    /// it's known.
    ty: Option<Type>,
    /// The parts, which consuming the local ended, along with the local.
    parts: Vec<(usize, usize)>,
    /// What consumed the local, as messages show it.
    by: String,
    /// Whether the value is the one consumed, moved, so the parts are where
    /// they were in it. A call that keeps them doesn't say where they are.
    moved: bool,
}

impl Kept {
    /// What a value keeps all of, where `parts` were parts of what it
    /// consumed, which `by` consumed by moving it.
    pub(super) fn new(parts: Vec<(usize, usize)>, by: String) -> Self {
        Self {
            keeps: Keeps::Whole,
            ty: None,
            parts,
            by,
            moved: true,
        }
    }
    /// What a call to a `consuming fn` that returns `keeping` as `keeps`
    /// says, giving a value of type `ty`, keeps, if it's called on what
    /// keeps this.
    pub(super) fn called(self, keeps: Keeps, ty: Option<Type>) -> Self {
        Self {
            keeps,
            ty,
            moved: false,
            ..self
        }
    }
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
        for (local, ours) in &mut self.taken {
            let theirs = other.taken.remove(local).unwrap_or_default();
            for taken in ours.iter_mut() {
                match theirs.iter().find(|theirs| theirs.path == taken.path) {
                    None => taken.when = taken.when.sometimes(),
                    Some(theirs) if taken.when == Consumption::Always => *taken = theirs.clone(),
                    Some(_) => {}
                }
            }
            for mut taken in theirs {
                if !ours.iter().any(|ours| ours.path == taken.path) {
                    taken.when = taken.when.sometimes();
                    ours.push(taken);
                }
            }
        }
        for (local, mut theirs) in other.taken {
            for taken in &mut theirs {
                taken.when = taken.when.sometimes();
            }
            self.taken.insert(local, theirs);
        }
        for (ours, theirs) in self.reassigned.iter_mut().zip(other.reassigned) {
            ours.retain(|local| theirs.contains(local));
        }
        // A part of different locals on each path might be part of either
        // where they meet, so what ends either ends it.
        for (local, theirs) in other.parts {
            let ours = self.parts.entry(local).or_default();
            for part in theirs {
                let by = part.moved.clone().map_or_else(String::new, |(_, by)| by);
                add_part(ours, part, &by);
            }
        }
        self
    }
    /// Ends the parts of the local `whole` that `let`s and patterns bound, as
    /// `why` says, given what they're part of. Returns the ones that could
    /// still be used before, along with `whole`.
    fn end_parts(&mut self, whole: usize, why: impl Fn(String) -> Ended) -> Vec<(usize, usize)> {
        self.end_parts_when(whole, why, Consumption::Always)
    }
    /// Ends parts like `end_parts`, on the paths that `when` says.
    fn end_parts_when(
        &mut self,
        whole: usize,
        why: impl Fn(String) -> Ended,
        when: Consumption,
    ) -> Vec<(usize, usize)> {
        let ended: Vec<_> = self
            .parts
            .iter()
            .filter_map(|(&local, parts)| {
                let part = parts.iter().find(|part| part.of == whole)?;
                Some((local, part.whole.clone()))
            })
            .collect();
        let mut usable = vec![];
        for (local, name) in ended {
            if !self.consumed.contains_key(&local) {
                usable.push((local, whole));
            }
            let why = why(name);
            self.end(local, Consumed { why, when });
        }
        usable
    }
    /// Records that `local` is ended on every path as `consumed` says, unless
    /// it already was.
    fn end(&mut self, local: usize, consumed: Consumed) {
        match self.consumed.entry(local) {
            Entry::Occupied(earlier) if earlier.get().when == Consumption::Always => {}
            Entry::Occupied(mut earlier) => {
                earlier.insert(consumed);
            }
            Entry::Vacant(entry) => {
                entry.insert(consumed);
            }
        }
    }
}

/// Adds `part` to `parts`, the locals a value might be part of, which only
/// has one for each. If it might be in two places in one, `by` gave it
/// without saying which.
fn add_part(parts: &mut Vec<Part>, part: Part, by: &str) {
    match parts.iter_mut().find(|other| other.of == part.of) {
        Some(other) => other.path = other.path.or(&part.path, by),
        None => parts.push(part),
    }
}

/// What matching a value with patterns borrows or takes, as
/// `Checker::matched` says.
#[derive(Debug, Clone)]
pub(super) enum Matched {
    /// Where it is, if it's part of a local or top-level value.
    Value(Option<Place>),
    /// For a tuple written there, which isn't built, where each of its
    /// elements is, and what binding all of it consumes.
    Tuple(Vec<(Option<Place>, Option<Move>)>),
}

/// What a `return` keeps of `self`, as `Checker::returned` says.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Returned {
    /// All of it, where this says in what it returns.
    Keeps(Keeps),
    /// It gives the option at this index of the choice it returns, keeping
    /// all of it where this says in the option's value, or not if it's
    /// `None`.
    Gives(usize, Option<Keeps>),
    /// Nothing that's known.
    Unknown,
}

/// How running a block from its start can go, as far as finding the
/// `return`s that only have conditions before them.
enum Leading {
    /// Every way through it returns.
    Ends,
    /// It can finish having only evaluated conditions.
    Clean,
    /// It can run something other than a condition, after which nothing
    /// counts.
    Dirty,
}

/// Where each option of a choice, of which there are `count`, keeps all of
/// `self`, for a function whose `return`s keep it as `returned` says, if
/// every `return` that might give it keeps it in the same place.
fn option_places(returned: &[Returned], count: usize) -> Vec<Option<Keeps>> {
    (0..count)
        .map(|option| {
            let mut place = None;
            for kept in returned {
                // Where it's kept if it might give this option, if it is.
                let given = match kept {
                    Returned::Keeps(Keeps::Whole) => Some(Some(Keeps::Whole)),
                    Returned::Keeps(Keeps::Options(options)) => Some(
                        options
                            .iter()
                            .find(|(kept, _)| *kept == option)
                            .map(|(_, place)| place.clone()),
                    ),
                    Returned::Gives(given, kept) => (*given == option).then(|| kept.clone()),
                    Returned::Keeps(Keeps::Element(_)) | Returned::Unknown => Some(None),
                };
                match given {
                    None => {}
                    Some(Some(kept)) if place.as_ref().is_none_or(|place| *place == kept) => {
                        place = Some(kept);
                    }
                    Some(_) => return None,
                }
            }
            place
        })
        .collect()
}

/// Adds the values of the `return`s in `stmts` that only have conditions
/// before them to `early`, returning how running `stmts` can go.
fn early_returns<'b>(stmts: &'b [Stmt], early: &mut Vec<&'b Expr>) -> Leading {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Return(value) => {
                early.extend(value.as_ref());
                return Leading::Ends;
            }
            StmtKind::If {
                then_block,
                else_block,
                ..
            } => {
                let then = early_returns(then_block, early);
                let otherwise = match else_block {
                    Some(block) => early_returns(block, early),
                    None => Leading::Clean,
                };
                match (then, otherwise) {
                    (Leading::Dirty, _) | (_, Leading::Dirty) => return Leading::Dirty,
                    (Leading::Ends, Leading::Ends) => return Leading::Ends,
                    _ => {}
                }
            }
            // Its `else` block never finishes, so only its condition runs
            // before what comes after it.
            StmtKind::Require { else_block, .. } => {
                early_returns(else_block, early);
            }
            _ => return Leading::Dirty,
        }
    }
    Leading::Clean
}

/// Adds the values of every `return` in `stmts` to `all`, or `None` for one
/// without a value. Functions declared in them return from themselves.
fn all_returns<'b>(stmts: &'b [Stmt], all: &mut Vec<Option<&'b Expr>>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Return(value) => all.push(value.as_ref()),
            StmtKind::If {
                then_block,
                else_block,
                ..
            } => {
                all_returns(then_block, all);
                if let Some(block) = else_block {
                    all_returns(block, all);
                }
            }
            StmtKind::Require { else_block, .. } => all_returns(else_block, all),
            StmtKind::Loop { body, .. } => all_returns(body, all),
            StmtKind::Match { arms, .. } => {
                for arm in arms {
                    all_returns(&arm.body, all);
                }
            }
            _ => {}
        }
    }
}

/// What drops `value`, of the type with `id`.
pub(super) fn drop_stmt(value: ir::Expr, ty: usize) -> ir::Stmt {
    ir::Stmt::Expr(ir::Expr::Drop {
        value: Box::new(value),
        ty,
    })
}

/// Whether the value in `local`, of type `tuple`, which holds what a call
/// gave, as `Checker::either` says, is its own.
fn either_owned(local: usize, tuple: &Type) -> ir::Expr {
    ir::Expr::Field {
        receiver: Box::new(ir::Expr::Local(local)),
        group: tuple.id,
        index: 1,
    }
}

/// How messages show `expr`, a value that's been stashed, as `Checker::stash`
/// says, leaving out its arguments, as in `List<Int>.new().append(...)`.
fn shown(expr: &Expr) -> String {
    let args = |args: &[Arg]| if args.is_empty() { "()" } else { "(...)" };
    match &expr.kind {
        ExprKind::Var(name) => name.to_string(),
        ExprKind::SelfValue => "self".to_string(),
        ExprKind::ImplicitType => String::new(),
        ExprKind::GenericType { name, args } => {
            let args: Vec<_> = args.iter().map(ToString::to_string).collect();
            format!("{name}<{}>", args.join(", "))
        }
        ExprKind::Paren(value) => format!("({})", shown(value)),
        ExprKind::Field { receiver, field } => format!("{}.{field}", shown(receiver)),
        ExprKind::MethodCall {
            receiver,
            method,
            args: given,
        } => format!("{}.{method}{}", shown(receiver), args(given)),
        ExprKind::Call {
            callee,
            args: given,
        } => format!("{callee}{}", args(given)),
        ExprKind::Construct(_) => "Self { ... }".to_string(),
        _ => "...".to_string(),
    }
}

/// Puts `drops` before each `break` of the loop at `index` in `stmts`, its
/// block, in the order they're written, taking them from the start of
/// `drops`, as `Checker::end_loop` gives them.
pub(super) fn drop_before_breaks(
    stmts: &mut Vec<ir::Stmt>,
    index: usize,
    drops: &mut std::vec::IntoIter<Vec<ir::Stmt>>,
) {
    let mut at = 0;
    while at < stmts.len() {
        match &mut stmts[at] {
            ir::Stmt::If {
                then_block,
                else_block,
                ..
            } => {
                drop_before_breaks(then_block, index, drops);
                drop_before_breaks(else_block, index, drops);
            }
            ir::Stmt::Match { arms, .. } => {
                for arm in arms {
                    drop_before_breaks(&mut arm.body, index, drops);
                }
            }
            ir::Stmt::Loop(body) => drop_before_breaks(body, index, drops),
            &mut ir::Stmt::Break(broken) if broken == index => {
                let dropped = drops.next().unwrap_or_default();
                let count = dropped.len();
                stmts.splice(at..at, dropped);
                at += count;
            }
            _ => {}
        }
        at += 1;
    }
}

/// Where the local or top-level value is written that `expr` reads a field
/// of, or a field of a field of, and so on, if it's one.
pub(super) fn field_path_base(expr: &Expr) -> Option<Span> {
    match &expr.kind {
        ExprKind::Var(_) | ExprKind::SelfValue => Some(expr.span),
        ExprKind::Field { receiver, .. } | ExprKind::Paren(receiver) => field_path_base(receiver),
        _ => None,
    }
}

/// Whether `expr` is a whole local or top-level value, rather than part of
/// one.
pub(super) fn is_whole(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Var(_) | ExprKind::SelfValue => true,
        ExprKind::Paren(value) => is_whole(value),
        _ => false,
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
    place: Place,
    /// Where the value is written, as in `team.members`.
    span: Span,
    /// How messages show it, as it's written.
    shown: String,
    /// Whether it was usable when it was evaluated. If not, that's already
    /// been reported, and otherwise something has consumed it since.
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
    /// Where `expr` is, if it's a local or top-level value, or part of one
    /// through its fields and calls whose values are part of what they're
    /// given, as `infer_lends` says, or `None` if it's a new value, such as
    /// the result of any other call.
    pub(super) fn place(&mut self, expr: &Expr) -> Option<Place> {
        // A new value that's been stashed is the local it's in.
        if let Some(function) = &self.cx.current_fn
            && let Some(&local) = function.stashed.get(&expr.span)
        {
            let name = shown(expr);
            return Some(Place::whole(Root::Local { local, name }));
        }
        let name = match &expr.kind {
            ExprKind::Var(name) => name.clone(),
            ExprKind::SelfValue => Name {
                span: expr.span,
                ..Name::new("self")
            },
            ExprKind::Field { receiver, .. } => {
                let place = self.place(receiver)?;
                let path = match self.fields_read.get(&(self.cx.file, expr.span)) {
                    Some(&index) => Path::Known(vec![Step::Field(index)]),
                    // It's an error, which has been reported.
                    None => Path::Unknown(shown(expr)),
                };
                return Some(place.then(&path));
            }
            ExprKind::MethodCall { receiver, args, .. } => {
                return self.projected(expr, Some(receiver), args);
            }
            ExprKind::Call { args, .. } => return self.projected(expr, None, args),
            ExprKind::Paren(value) => return self.place(value),
            _ => return None,
        };
        let root = match self.lookup(&name) {
            Ok(Binding::Value { local, .. }) => Root::Local {
                local,
                name: name.to_string(),
            },
            Ok(Binding::Global(_)) => Root::Global(name.to_string()),
            _ => return None,
        };
        Some(Place::whole(root))
    }
    /// Where what `call` gives, a call on `receiver`, if it's on a value,
    /// with `args`, is, if it's part of any of them, like a field, or `None`
    /// if it's a new value.
    fn projected(&mut self, call: &Expr, receiver: Option<&Expr>, args: &[Arg]) -> Option<Place> {
        let Projection { from, own, by } =
            self.projections.get(&(self.cx.file, call.span)).cloned()?;
        let mut place = Place {
            roots: vec![],
            by: Some(by),
        };
        // Outside a function, a new value isn't held by a local.
        let mut is_new = !from.is_empty() && own.is_none();
        for (operand, path) in &from {
            let operand = match operand {
                Some(index) => args.get(*index).map(|arg| &arg.value),
                None => receiver,
            };
            if let Some(operand) = operand.and_then(|operand| self.place(operand)) {
                place.roots.extend(operand.then(path).roots);
                is_new = false;
            }
        }
        if let Some(local) = own {
            let name = shown(call);
            let value = Path::Known(vec![EITHER_VALUE]);
            place.roots.push((Root::Local { local, name }, value));
        }
        (!is_new).then_some(place)
    }
    /// Each local that what's at `path` in `local`, which is called `name`,
    /// might be part of, which is `local` itself if that isn't part of
    /// another, and where in that it is.
    fn whole_of(&self, local: usize, name: &str, path: &Path) -> Vec<Part> {
        let parts = self
            .cx
            .current_fn
            .as_ref()
            .and_then(|function| function.flow.parts.get(&local));
        match parts {
            Some(parts) => parts
                .iter()
                .map(|part| Part {
                    path: part.path.then(path),
                    ..part.clone()
                })
                .collect(),
            None => vec![Part {
                of: local,
                whole: name.to_string(),
                path: path.clone(),
                moved: None,
            }],
        }
    }
    /// Each local that what's at `place` might be part of, as `whole_of`
    /// says, which is empty if it's only part of top-level values.
    fn owners(&self, place: &Place) -> Vec<Part> {
        let by = place.by.as_deref().unwrap_or_default();
        let mut owners = vec![];
        for (root, path) in &place.roots {
            if let Root::Local { local, name } = root {
                for part in self.whole_of(*local, name, path) {
                    add_part(&mut owners, part, by);
                }
            }
        }
        owners
    }
    /// Why what's at `place` can't be consumed, if it might be part of a
    /// value that's borrowed, along with what that's called.
    fn borrowed(&self, place: &Place) -> Option<(String, Borrowed)> {
        place.roots.iter().find_map(|(root, _)| match root {
            Root::Local { local, name } => {
                let function = self.cx.current_fn.as_ref()?;
                let &borrowed = function.borrowed.get(local)?;
                Some((name.clone(), borrowed))
            }
            Root::Global(name) => Some((name.clone(), Borrowed::TopLevel)),
        })
    }
    /// Whether `expr`, which has just been checked, is borrowed, so it can't
    /// be consumed.
    pub(super) fn is_borrowed(&mut self, expr: &Expr) -> bool {
        self.place(expr)
            .is_some_and(|place| self.borrowed(&place).is_some())
    }
    /// The value that `expr`, of type `ty`, is about to consume, if it isn't
    /// `Copy` and is part of a local or top-level value, which must be found
    /// straight after `expr` is evaluated.
    pub(super) fn moved(&mut self, expr: &Expr, ty: Option<&Type>) -> Option<Move> {
        if ty.is_none_or(|ty| self.is_copy(ty)) {
            return None;
        }
        let place = self.place(expr)?;
        let live = self.place_ended(&place, "").is_none();
        Some(Move {
            place,
            span: expr.span,
            shown: shown(expr),
            live,
        })
    }
    /// The error for using what's at `place`, shown as `name`, if it can't be
    /// used, as `ended` says of any local it might be part of.
    fn place_ended(&self, place: &Place, name: &str) -> Option<CheckError> {
        place.roots.iter().find_map(|(root, path)| match root {
            Root::Local { local, name: whole } => self.ended(*local, (whole, path), name),
            Root::Global(_) => None,
        })
    }
    /// The error for using what's at `path` in `local`, which is called
    /// `whole`, shown as `name`, if it can't be used, since it was consumed
    /// or given a new value on some path to here, or what it's part of was,
    /// or part of it was. If all of `local` was, that's what it's about.
    fn ended(&self, local: usize, (whole, path): (&str, &Path), name: &str) -> Option<CheckError> {
        let function = self.cx.current_fn.as_ref()?;
        let copying_out = function.copying_out == Some(local);
        if let Some(consumed) = function.flow.consumed.get(&local)
            && !(copying_out && consumed.whole_ended())
        {
            return Some(consumed.used(whole.to_string(), consumed.when));
        }
        let parts = function.flow.parts.get(&local);
        self.whole_of(local, whole, path).iter().find_map(|owner| {
            // What a part holds itself can't have changed or gone, unless
            // part of the part was taken.
            let part = parts
                .into_iter()
                .flatten()
                .find(|part| copying_out && part.of == owner.of);
            let held = |taken: &Taken| match part.map(|part| &part.path) {
                Some(Path::Known(steps)) => steps.starts_with(&taken.path),
                Some(Path::Unknown(_)) => true,
                None => false,
            };
            let taken = function.flow.taken.get(&owner.of)?;
            let taken = taken
                .iter()
                .find(|taken| owner.path.overlaps(&taken.path) && !held(taken))?;
            Some(taken.used(name.to_string(), &owner.path, taken.when))
        })
    }
    /// Consumes `moved` with what's shown as `by`, such as
    /// `` `List<Int>.append` ``, which must own it. Returns the parts of it
    /// that consuming it ended, if it's a whole local, along with the local,
    /// for whatever keeps them, as `keep_parts` says.
    pub(super) fn consume(&mut self, moved: Move, by: &str) -> Vec<(usize, usize)> {
        if let Some((name, borrowed)) = self.borrowed(&moved.place) {
            self.error(moved.span, CheckError::ConsumedBorrowed { name, borrowed });
            return vec![];
        }
        let mut owners = self.owners(&moved.place);
        if owners
            .iter()
            .any(|owner| self.lent_overlaps(owner.of, &owner.path))
        {
            self.error(moved.span, CheckError::ConsumedWhileLent(moved.shown));
            return vec![];
        }
        // Whichever of them it isn't part of would still need dropping.
        let either = &self.function().either;
        let (own, wholes): (Vec<_>, Vec<_>) = owners
            .iter()
            .partition(|owner| either.contains_key(&owner.of));
        if !own.is_empty() || wholes.len() > 1 {
            let error = CheckError::ConsumedEither {
                name: moved.shown,
                wholes: wholes.into_iter().map(|part| part.whole.clone()).collect(),
                own: !own.is_empty(),
            };
            self.error(moved.span, error);
            return vec![];
        }
        let Some(owner) = owners.pop() else {
            return vec![];
        };
        // What's left of its local once it's taken out couldn't be dropped.
        let steps = match owner.path {
            Path::Known(steps) => steps,
            Path::Unknown(by) => {
                let (name, whole) = (moved.shown, owner.whole);
                self.error(moved.span, CheckError::ConsumedUnplaced { name, whole, by });
                return vec![];
            }
        };
        // It was consumed after it was evaluated, such as by another of a
        // call's arguments, so the value being consumed may no longer exist.
        let earlier = match moved.live {
            true => self.place_ended(&moved.place, &moved.shown),
            false => None,
        };
        if let Some(earlier) = earlier {
            self.error(moved.span, earlier);
        }
        let consumed = Consumed::always(Ended::Consumed(by.to_string()));
        let flow = &self.function().flow;
        // The parts it is, or is part of, and whether it's all of them.
        let parts: Vec<_> = moved
            .place
            .roots
            .iter()
            .filter_map(|(root, path)| match root {
                Root::Local { local, .. } if flow.parts.contains_key(local) => {
                    Some((*local, *path == Path::WHOLE))
                }
                _ => None,
            })
            .collect();
        if !steps.is_empty() {
            self.take(owner.of, steps, moved.shown, moved.span, by);
            // A part taken out of its local is gone, along with what it
            // holds, while one that has part of it taken out still holds
            // the rest.
            for (local, _) in parts.into_iter().filter(|(_, all)| *all) {
                let flow = &mut self.function().flow;
                flow.consumed.insert(local, consumed.clone());
            }
            return vec![];
        }
        let flow = &mut self.function().flow;
        for (local, _) in &parts {
            flow.consumed.insert(*local, consumed.clone());
        }
        // Consuming all of the local a part is part of consumes the local,
        // along with its other parts.
        match parts.is_empty() {
            true => {
                flow.consumed.insert(owner.of, consumed);
            }
            false => flow.end(owner.of, consumed),
        }
        let ended = self.end_parts(owner.of, Some(by));
        // Parts of the local a part is part of overlap it in ways that
        // aren't tracked, so nothing can keep them.
        match parts.is_empty() {
            true => ended,
            false => vec![],
        }
    }
    /// Records that what's at `steps` in `local`, which is shown as `shown`,
    /// written at `span`, was consumed by what `by` shows, leaving the rest
    /// of `local` there, which it still drops. Only the file declaring a type
    /// that implements `Drop` itself can take its values apart, since that
    /// stops them being dropped as it says.
    fn take(&mut self, local: usize, steps: Vec<Step>, shown: String, span: Span, by: &str) {
        let ty = self.function().locals[local].clone();
        if let Some(ty) = ty
            && let Some(ty) = self.drops_itself(ty, &steps)
        {
            self.error(span, CheckError::TakenApart { name: shown, ty });
            return;
        }
        let taken = Taken {
            path: steps,
            shown,
            by: by.to_string(),
            when: Consumption::Always,
        };
        let flow = &mut self.function().flow;
        flow.taken.entry(local).or_default().push(taken);
    }
    /// The first type outside the file declaring it, of `ty` and the types
    /// of what's at each of `steps` in a value of it before the last, that
    /// implements `Drop` itself, if any.
    fn drops_itself(&mut self, mut ty: Type, steps: &[Step]) -> Option<Type> {
        for step in steps {
            let file = match self.types[ty.id].instance {
                Some((template, _)) => self.templates[template].file,
                None => self.types[ty.id].file,
            };
            if file != self.cx.file && self.custom_drop(ty.id).is_some() {
                return Some(ty);
            }
            ty = match *step {
                Step::Field(index) => self.field_type(&ty, index, Span::default())?,
                Step::Option(index) => self.option_type(&ty, index, Span::default())?,
            };
        }
        None
    }
    /// Ends the parts of the local `whole` that `let`s and patterns bound,
    /// since `whole` was consumed by what `by` shows, or given a new value if
    /// that's `None`. Returns the ones that could still be used before, along
    /// with `whole`.
    fn end_parts(&mut self, whole: usize, by: Option<&str>) -> Vec<(usize, usize)> {
        let by = by.map(str::to_string);
        self.function().flow.end_parts(whole, |whole| Ended::Whole {
            whole,
            by: by.clone(),
        })
    }
    /// Makes the parts that `kept` keeps parts of `local`, called `name`,
    /// which holds what keeps them, so they can be used again. Where they
    /// are in it is only known if it's the value they were part of, moved.
    /// One that might be part of something else too still can't be used if
    /// that's gone, including if it's the value `local` had before.
    pub(super) fn keep_parts(&mut self, kept: Kept, local: usize, name: &str) {
        let flow = &mut self.function().flow;
        for (kept_part, of) in kept.parts {
            let Some(parts) = flow.parts.get_mut(&kept_part) else {
                continue;
            };
            let gone = |part: &Part| part.of == local || flow.consumed.contains_key(&part.of);
            if parts.iter().any(|part| part.of != of && gone(part)) {
                continue;
            }
            flow.consumed.remove(&kept_part);
            if let Some(part) = parts.iter_mut().find(|part| part.of == of) {
                let whole = std::mem::replace(&mut part.whole, name.to_string());
                part.of = local;
                if !kept.moved {
                    part.path = Path::Unknown(kept.by.clone());
                }
                part.moved = Some((whole, kept.by.clone()));
            }
        }
    }
    /// Works out which `consuming fn`s keep all of `self` without saying so,
    /// as `body_keeps` says, such as `List`'s `remove`, whose `same` is
    /// `self`, and `removeLast`, which gives what `remove` does. Each one
    /// found can let others be found. Then, for a `consuming fn` that says it
    /// returns `keeping` a choice, works out where in its options' values,
    /// where its body says, as in `insert`, whose `same` holds `self` as its
    /// `list`.
    pub(super) fn infer_keeping(&mut self) {
        let methods: Vec<_> = self
            .pending
            .iter()
            .filter_map(|(_, pending)| match pending {
                Pending::Fn {
                    index,
                    body,
                    kind: FnKind::Method(Some(owner)),
                    ..
                } => Some((*index, *body, owner.clone())),
                _ => None,
            })
            .filter(|(index, ..)| self.functions[*index].consuming)
            .collect();
        let mut unknown: Vec<_> = methods
            .iter()
            .filter(|(index, ..)| self.functions[*index].keeps.is_none())
            .cloned()
            .collect();
        loop {
            let before = unknown.len();
            let mut still = vec![];
            for (index, body, owner) in unknown {
                let returns = self.functions[index].returns.clone();
                let returned = self.body_returned(body, &owner, returns.as_ref());
                match self.inferred_keeps(&returned, returns.as_ref()) {
                    Some(keeps) => self.functions[index].keeps = Some(keeps),
                    None => still.push((index, body, owner)),
                }
            }
            unknown = still;
            if unknown.len() == before {
                break;
            }
        }
        for (index, body, owner) in methods {
            let signature = &self.functions[index];
            let returns = signature.returns.clone();
            let Some(count) = returns
                .as_ref()
                .and_then(|ty| Some(self.options(ty.id)?.len()))
            else {
                continue;
            };
            if signature.keeps != Some(Keeps::Whole) {
                continue;
            }
            // It keeps all of `self` in whichever option it gives, so in all
            // of its value, unless its body says where in it.
            let returned = self.body_returned(body, &owner, returns.as_ref());
            let places = option_places(&returned, count);
            let options = places
                .into_iter()
                .enumerate()
                .map(|(option, place)| (option, place.unwrap_or(Keeps::Whole)))
                .collect();
            self.functions[index].keeps = Some(Keeps::Options(options));
        }
    }
    /// What each `return` in `body`, of a `consuming fn` that returns
    /// `returns`, keeps of `self`, whose type is `owner`. Only a `return`
    /// with nothing but conditions before it counts, since nothing can have
    /// changed `self` before it, as anything else could, such as code using
    /// pointers freeing part of it. A condition only borrows `self`, or
    /// consumes it, after which it can't be returned.
    fn body_returned(
        &mut self,
        body: &[Stmt],
        owner: &Type,
        returns: Option<&Type>,
    ) -> Vec<Returned> {
        let mut early = vec![];
        early_returns(body, &mut early);
        let mut all = vec![];
        all_returns(body, &mut all);
        all.into_iter()
            .map(|value| {
                let is_early = value
                    .is_some_and(|value| early.iter().any(|early| std::ptr::eq(*early, value)));
                self.returned(value, is_early, owner, returns)
            })
            .collect()
    }
    /// Where a `consuming fn` whose `return`s keep `self` as `returned` says,
    /// and which returns `returns`, keeps all of it, if it does: where every
    /// `return` keeps it, or for a choice, the options that every `return`
    /// that might give them keeps it in the same place in.
    fn inferred_keeps(&self, returned: &[Returned], returns: Option<&Type>) -> Option<Keeps> {
        if let Some(count) = returns.and_then(|ty| Some(self.options(ty.id)?.len())) {
            let options: Vec<_> = option_places(returned, count)
                .into_iter()
                .enumerate()
                .filter_map(|(option, place)| Some((option, place?)))
                .collect();
            return (!options.is_empty()).then_some(Keeps::Options(options));
        }
        let Some(Returned::Keeps(first)) = returned.first() else {
            return None;
        };
        returned
            .iter()
            .all(|kept| *kept == Returned::Keeps(first.clone()))
            .then(|| first.clone())
    }
    /// What a `return` of `value`, or of nothing if it's `None`, which only
    /// has conditions before it if `is_early`, keeps of `self`, whose type
    /// is `owner`, where it returns `returns`.
    fn returned(
        &mut self,
        value: Option<&Expr>,
        is_early: bool,
        owner: &Type,
        returns: Option<&Type>,
    ) -> Returned {
        let Some(value) = value else {
            return Returned::Unknown;
        };
        // `.option.new(value)` gives that option of the choice it returns.
        if let ExprKind::MethodCall {
            receiver,
            method,
            args,
        } = &value.kind
            && method == "new"
            && let [arg] = args.as_slice()
            && let ExprKind::Field { receiver, field } = &receiver.kind
            && let ExprKind::ImplicitType = receiver.kind
        {
            let Some((index, _)) = returns.and_then(|returns| self.option(returns, field)) else {
                return Returned::Unknown;
            };
            let place = if is_early {
                self.place_of_self(&arg.value, owner)
            } else {
                None
            };
            return Returned::Gives(index, place);
        }
        if !is_early {
            return Returned::Unknown;
        }
        if let Some(place) = self.place_of_self(value, owner) {
            return Returned::Keeps(place);
        }
        // So does a call that keeps all of `self` somewhere.
        if let ExprKind::MethodCall {
            receiver, method, ..
        } = &value.kind
            && let Some(ty) = self.keeps_self(receiver, owner)
            && let Some(keeps) = self.called_keeps(&ty, method)
        {
            return Returned::Keeps(keeps);
        }
        Returned::Unknown
    }
    /// Where `value` holds all of `self`, whose type is `owner`, if it does:
    /// all of it, as `keeps_self` says, or an element of a tuple it builds.
    fn place_of_self(&mut self, value: &Expr, owner: &Type) -> Option<Keeps> {
        if self.keeps_self(value, owner).is_some() {
            return Some(Keeps::Whole);
        }
        let ExprKind::Tuple(elements) = &value.kind else {
            return None;
        };
        let mut found = None;
        for (index, element) in elements.iter().enumerate() {
            if self.keeps_self(&element.value, owner).is_some() {
                // It can't be in two, which would consume it twice.
                found = found.is_none().then_some(index);
            }
        }
        found.map(Keeps::Element)
    }
    /// Where calling `method` on a value of `ty` keeps all of it, if every
    /// method of `ty` called that keeps it in the same place.
    fn called_keeps(&mut self, ty: &Type, method: &str) -> Option<Keeps> {
        let mut kept = None;
        for function in self.declared_methods(ty, method, false) {
            let keeps = self.functions[function.index].keeps.clone()?;
            if kept.as_ref().is_some_and(|kept| *kept != keeps) {
                return None;
            }
            kept = Some(keeps);
        }
        kept
    }
    /// The type of `value`, if it keeps all of `self`, whose type is `owner`:
    /// `self` itself, or what a call that keeps all of what it's called on
    /// gives when called on that, which can be the element of the tuple it
    /// gives that keeps it.
    fn keeps_self(&mut self, value: &Expr, owner: &Type) -> Option<Type> {
        match &value.kind {
            ExprKind::SelfValue => Some(owner.clone()),
            ExprKind::Paren(value) => self.keeps_self(value, owner),
            ExprKind::MethodCall {
                receiver, method, ..
            } => {
                let ty = self.keeps_self(receiver, owner)?;
                self.kept_return(&ty, method, None)
            }
            ExprKind::Field { receiver, field } => {
                let ExprKind::MethodCall {
                    receiver, method, ..
                } = &receiver.kind
                else {
                    return None;
                };
                let ty = self.keeps_self(receiver, owner)?;
                self.kept_return(&ty, method, Some(field))
            }
            _ => None,
        }
    }
    /// What calling `method` on a value of `ty` gives, if every method of
    /// `ty` called that keeps all of the value it's called on, in all of what
    /// it returns, or if `field` is given, in the element of the tuple it
    /// returns with that label, which is what's given.
    fn kept_return(&mut self, ty: &Type, method: &str, field: Option<&str>) -> Option<Type> {
        let mut kept: Option<Type> = None;
        for function in self.declared_methods(ty, method, false) {
            let signature = self.signature_of(&function, Span::default());
            let returns = signature.returns?;
            let ty = match (signature.keeps?, field) {
                (Keeps::Whole, None) => returns,
                (Keeps::Element(index), Some(field)) => {
                    let element = self.elements(returns.id)?.get(index)?.clone();
                    (element.label.as_deref() == Some(field)).then_some(element.ty)?
                }
                _ => return None,
            };
            if kept.as_ref().is_some_and(|kept| *kept != ty) {
                return None;
            }
            kept = Some(ty);
        }
        kept
    }
    /// What `expr`, which has just been checked, keeps all of, if it's a
    /// call to a `consuming fn` that returns `keeping` whatever it returns,
    /// or an element of a tuple one returns that's `keeping`.
    pub(super) fn kept(&self, expr: &Expr) -> Option<Kept> {
        match &expr.kind {
            ExprKind::Paren(value) => self.kept(value),
            ExprKind::Field { receiver, field } => {
                let kept = self.kept_call(receiver)?;
                let Keeps::Element(index) = kept.keeps else {
                    return None;
                };
                let elements = self.elements(kept.ty.as_ref()?.id)?;
                (elements.get(index)?.label.as_deref() == Some(field.as_str()))
                    .then(|| kept.called(Keeps::Whole, None))
            }
            _ => self
                .kept_call(expr)
                .filter(|kept| self.holds_all(&kept.keeps, kept.ty.as_ref())),
        }
    }
    /// Whether a value of type `ty` that keeps everything as `keeps` says
    /// holds it, whichever option it is, if it's a choice.
    fn holds_all(&self, keeps: &Keeps, ty: Option<&Type>) -> bool {
        match keeps {
            Keeps::Whole | Keeps::Element(_) => true,
            Keeps::Options(options) => ty
                .and_then(|ty| self.options(ty.id))
                .is_some_and(|all| all.len() == options.len()),
        }
    }
    /// What in `pattern`, which matches a value of type `ty` that keeps
    /// everything as `keeps` says, binds what holds it, if anything does.
    fn holder<'p>(
        &self,
        keeps: &Keeps,
        ty: Option<&Type>,
        pattern: &'p Pattern,
    ) -> Option<&'p Pattern> {
        match (&pattern.kind, keeps) {
            (PatternKind::Binding { .. }, _) => self.holds_all(keeps, ty).then_some(pattern),
            // A choice is only the value of its option.
            (PatternKind::Option { value, .. }, Keeps::Whole) => {
                self.holder(&Keeps::Whole, None, value)
            }
            (PatternKind::Option { option, value, .. }, Keeps::Options(options)) => {
                let (index, value_ty) = self.option(ty?, option)?;
                let (_, place) = options.iter().find(|(kept, _)| *kept == index)?;
                self.holder(place, value_ty.as_ref(), value)
            }
            (PatternKind::Tuple(elements), Keeps::Element(index)) => {
                self.holder(&Keeps::Whole, None, &elements.get(*index)?.pattern)
            }
            _ => None,
        }
    }
    /// Makes the local that `pattern` binds to what keeps what `value`,
    /// which it matched, keeps, if it binds one, hold them, as `keep_parts`
    /// says.
    pub(super) fn keep_matched(&mut self, value: &Expr, pattern: &Pattern) {
        let Some(kept) = self.kept_call(value).or_else(|| self.kept(value)) else {
            return;
        };
        let Some(pattern) = self.holder(&kept.keeps, kept.ty.as_ref(), pattern) else {
            return;
        };
        let PatternKind::Binding { name, .. } = &pattern.kind else {
            return;
        };
        let binding = Name {
            span: pattern.span,
            ..Name::new(name)
        };
        // One that's part of something else isn't what holds them.
        if let Ok(Binding::Value { local, .. }) = self.lookup(&binding)
            && !self.function().flow.parts.contains_key(&local)
        {
            self.keep_parts(kept, local, name);
        }
    }
    /// What `expr`, which has just been checked, keeps, if it's a call to a
    /// `consuming fn` that returns `keeping`.
    pub(super) fn kept_call(&self, expr: &Expr) -> Option<Kept> {
        match &expr.kind {
            ExprKind::Paren(value) => self.kept_call(value),
            ExprKind::MethodCall { .. } => self.kept_calls.get(&(self.cx.file, expr.span)).cloned(),
            _ => None,
        }
    }
    /// Whether the calls being checked borrow anything that overlaps what's
    /// at `path` in `local`, which isn't part of another local.
    fn lent_overlaps(&self, local: usize, path: &Path) -> bool {
        let function = self
            .cx
            .current_fn
            .as_ref()
            .expect("only functions have locals");
        function
            .lent
            .iter()
            .any(|(lent, lent_path)| *lent == local && lent_path.overlaps_path(path))
    }
    /// Consumes `expr`, of type `ty`, with what's shown as `by`, straight
    /// after it's evaluated, if it isn't `Copy` and is part of a local or
    /// top-level value. Returns what it keeps, which is the parts of a local
    /// it moves, as moving a value keeps all of it, or what a call that
    /// returns `keeping` kept, as `kept` says.
    pub(super) fn consume_expr(
        &mut self,
        expr: &Expr,
        ty: Option<&Type>,
        by: &str,
    ) -> Option<Kept> {
        let Some(moved) = self.moved(expr, ty) else {
            return self.kept(expr);
        };
        let parts = self.consume(moved, by);
        is_whole(expr).then(|| Kept::new(parts, by.to_string()))
    }
    /// Records that the call whose operands are being checked borrows
    /// `expr`, of type `ty`, if it isn't `Copy` and is part of a local, so
    /// nothing can consume it until the call is made.
    pub(super) fn lend(&mut self, expr: &Expr, ty: Option<&Type>) {
        if ty.is_none_or(|ty| self.is_copy(ty)) {
            return;
        }
        if self.cx.current_fn.is_some()
            && let Some(place) = self.place(expr)
        {
            let owners = self.owners(&place);
            let lent = owners.into_iter().map(|owner| (owner.of, owner.path));
            self.function().lent.extend(lent);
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
    /// Checks that `local`, called `name`, can be used at `span`, since
    /// neither it nor any part of it has been consumed on any path to here.
    pub(super) fn use_local(&mut self, local: usize, name: &str, span: Span) {
        self.use_place(local, (name, &Path::WHOLE), name, span);
    }
    /// Whether the local written at `span` is used by reading a field of it,
    /// which checks that only that part of it is used, as `use_path` says.
    pub(super) fn path_base(&self, span: Span) -> bool {
        self.cx
            .current_fn
            .as_ref()
            .is_some_and(|function| function.path_base == Some(span))
    }
    /// Checks that the part of a local that reading `field` of `receiver`,
    /// the local or a field of it, at `span`, reads can be used, as
    /// `use_place` says, where `index` is the field's, or all of the local
    /// if it has no such field.
    pub(super) fn use_path(
        &mut self,
        receiver: &Expr,
        field: &str,
        index: Option<usize>,
        span: Span,
    ) {
        let root = self
            .place(receiver)
            .and_then(|place| place.roots.into_iter().next());
        let Some((Root::Local { local, name }, path)) = root else {
            return;
        };
        // If all of the local was consumed, that's what's reported, where
        // it's written.
        let base = field_path_base(receiver).unwrap_or(span);
        let function = self.function();
        let ended =
            function.flow.consumed.get(&local).is_some_and(|consumed| {
                function.copying_out != Some(local) || !consumed.whole_ended()
            });
        match index {
            Some(index) if !ended => {
                let shown = format!("{}.{field}", shown(receiver));
                let path = path.step(Step::Field(index));
                self.use_place(local, (&name, &path), &shown, span);
            }
            _ => self.use_local(local, &name, base),
        }
    }
    /// Checks that what's at `path` in `local`, which is called `whole`,
    /// shown as `name`, can be used at `span`, since neither it, nor what
    /// it's part of, nor any part of it, has been consumed on any path to
    /// here.
    fn use_place(&mut self, local: usize, (whole, path): (&str, &Path), name: &str, span: Span) {
        if self.cx.current_fn.is_none() {
            return;
        }
        if let Some(error) = self.ended(local, (whole, path), name) {
            self.error(span, error);
            return;
        }
        let owners = self.whole_of(local, whole, path);
        let function = self.function();
        let copying_out = function.copying_out == Some(local);
        // If a loop around it consumes it after this, this use comes after
        // that in the loop's next run.
        let reassigned = &function.flow.reassigned;
        for (index, outer) in function.loops.iter_mut().enumerate() {
            if local < outer.first_local && !reassigned[index].contains(&local) {
                let uses = match copying_out {
                    true => &mut outer.copied,
                    false => &mut outer.exposed,
                };
                uses.entry(local)
                    .or_insert_with(|| (name.to_string(), span));
            }
            // So does one that takes part of it.
            for owner in &owners {
                let outside = owner.of < outer.first_local;
                if !copying_out && outside && !reassigned[index].contains(&owner.of) {
                    let used = (owner.of, owner.path.clone(), name.to_string(), span);
                    outer.used.push(used);
                }
            }
        }
    }
    /// Checks the receiver of a read of its field `field` with `check`. If
    /// it's a part, as `bind_part` says, or a field of one, as `pair.left`
    /// is in `pair.left.id`, and that reads a `Copy` value, the value is
    /// held by the part itself, so it's copied out without using what the
    /// part is part of, which can have been consumed or given a new value.
    pub(super) fn reading_field<T>(
        &mut self,
        receiver: &Expr,
        field: &str,
        check: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let Some(local) = self.copied_out(receiver, field) else {
            return check(self);
        };
        let outer = self.function().copying_out.replace(local);
        let checked = check(self);
        self.function().copying_out = outer;
        checked
    }
    /// The part that reading `field` of `receiver` copies a `Copy` value out
    /// of, if it does, as `reading_field` says.
    fn copied_out(&mut self, receiver: &Expr, field: &str) -> Option<usize> {
        let mut base = receiver;
        while let ExprKind::Field {
            receiver: value, ..
        }
        | ExprKind::Paren(value) = &base.kind
        {
            base = value;
        }
        let ExprKind::Var(name) = &base.kind else {
            return None;
        };
        let Ok(Binding::Value { local, .. }) = self.lookup(name) else {
            return None;
        };
        if !self.cx.current_fn.as_ref()?.flow.parts.contains_key(&local) {
            return None;
        }
        // Its type is found without reporting its errors, which checking it
        // reports.
        let (ty, _) = self.trial(|checker| {
            let ty = checker.field_path_type(receiver)?;
            let Some(Member::Field(index)) = checker.member(&ty, field) else {
                return None;
            };
            checker.field_type(&ty, index, receiver.span)
        });
        ty.filter(|ty| self.is_copy(ty)).map(|_| local)
    }
    /// The type of `expr`, a local or a field of one, or `None` if it's
    /// unknown or something else.
    fn field_path_type(&mut self, expr: &Expr) -> Option<Type> {
        match &expr.kind {
            ExprKind::Var(name) => match self.lookup(name) {
                Ok(Binding::Value { ty, .. }) => ty,
                _ => None,
            },
            ExprKind::Paren(value) => self.field_path_type(value),
            ExprKind::Field { receiver, field } => {
                let ty = self.field_path_type(receiver)?;
                let Some(Member::Field(index)) = self.member(&ty, field) else {
                    return None;
                };
                self.field_type(&ty, index, expr.span)
            }
            _ => None,
        }
    }
    /// Records that `local` has been given a new value, so it can be used
    /// again even if it, or part of it, was consumed. Its parts are part of
    /// the value it had before, so they can't be.
    pub(super) fn reassign(&mut self, local: usize) {
        let flow = &mut self.function().flow;
        flow.consumed.remove(&local);
        flow.taken.remove(&local);
        for reassigned in &mut flow.reassigned {
            reassigned.insert(local);
        }
        self.end_parts(local, None);
    }
    /// The function whose body is being checked.
    pub(super) fn function(&mut self) -> &mut FnContext<'a> {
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
    /// Makes `local`, which a `let` bound from a value at `place`, found
    /// before it was declared, part of what that's part of too, unless it's
    /// `Copy`, as `bind_parts_of` says.
    pub(super) fn bind_part(&mut self, place: Option<Place>, local: usize) {
        self.bind_parts_of(place, vec![(local, Path::WHOLE)]);
    }
    /// Makes `bound`, the locals that `bindings` in a pattern bound from a
    /// value at `place`, found before they were declared, along with where
    /// each is in that value, part of it, as `bind_parts_of` says, if they're
    /// `let`s. A `var` can be changed, so it needs a value of its own, and
    /// takes what it binds out of the value instead, consuming it, as
    /// `var name = value` does, unless it's `Copy`. Nothing else has a new
    /// value, without a place, so what's bound from that is already theirs.
    fn bind_pattern(
        &mut self,
        place: Option<Place>,
        bound: Vec<(usize, Path)>,
        bindings: &[(&str, Mutability, Span)],
    ) {
        let (lets, vars): (Vec<_>, Vec<_>) = bound
            .into_iter()
            .zip(bindings)
            .partition(|(_, (_, mutability, _))| *mutability == Mutability::Let);
        let lets = lets.into_iter().map(|(bound, _)| bound).collect();
        self.bind_parts_of(place.clone(), lets);
        let Some(place) = place else {
            return;
        };
        for ((local, inner), (name, _, span)) in vars {
            let ty = self.function().locals[local].clone();
            if ty.is_none_or(|ty| self.is_copy(&ty)) {
                continue;
            }
            // Using what it matched was checked when it was matched, which
            // was just before.
            let moved = Move {
                place: place.clone().then(&inner),
                span: *span,
                shown: name.to_string(),
                live: false,
            };
            let by = format!("`var {name}`");
            let parts = self.consume(moved, &by);
            // All of a local moved into it keeps what's part of that.
            self.keep_parts(Kept::new(parts, by), local, name);
        }
    }
    /// Makes `bound`, locals that a `let` or a pattern bound from a value at
    /// `place`, found before they were declared, along with where each is in
    /// that value, parts of what it's part of too, unless they're `Copy`. So
    /// they borrow it rather than consuming it, and can't be consumed if
    /// it's borrowed. A new value, without a place, is theirs.
    fn bind_parts_of(&mut self, place: Option<Place>, bound: Vec<(usize, Path)>) {
        let function = self.function();
        let typed: Vec<_> = bound
            .into_iter()
            .map(|(local, path)| (local, path, function.locals[local].clone()))
            .collect();
        let bound: Vec<_> = typed
            .into_iter()
            .filter(|(.., ty)| ty.as_ref().is_some_and(|ty| !self.is_copy(ty)))
            .map(|(local, path, _)| (local, path))
            .collect();
        let Some(place) = place else {
            return;
        };
        let borrowed = self.borrowed(&place).is_some();
        // Part of a part of a local is part of that local.
        let owners = self.owners(&place);
        let function = self.function();
        for (local, inner) in bound {
            if borrowed {
                function.borrowed.insert(local, Borrowed::Part);
            }
            let parts = owners.iter().map(|owner| Part {
                path: owner.path.then(&inner),
                moved: None,
                ..owner.clone()
            });
            function.flow.parts.insert(local, parts.collect());
        }
    }
    /// Whether `value`, of type `ty`, which has just been checked, is part of
    /// `self`, which a method that borrows it hasn't consumed, and isn't
    /// `Copy`.
    pub(super) fn part_of_self(&mut self, value: &Expr, ty: Option<&Type>) -> bool {
        let Some(Move { place, .. }) = self.moved(value, ty) else {
            return false;
        };
        let owners = self.owners(&place);
        self.borrowed(&place).is_some() && owners.iter().all(|owner| owner.of == SELF)
    }
    /// Checks `value`, the value matched with patterns, which consumes
    /// nothing itself, as `matched` says.
    pub(super) fn matching(&mut self, value: &Expr) -> Typed {
        let outer = self.function().matching.replace(value.span);
        let checked = self.expr(value);
        self.function().matching = outer;
        checked
    }
    /// What matching `value`, of type `ty`, which has just been checked, with
    /// patterns borrows or takes. A tuple written there is never used as a
    /// whole, so it isn't built, and doesn't consume what it's built from.
    /// Each of its elements is matched as if on its own instead, unless a
    /// pattern binds all of it, which takes them.
    pub(super) fn matched(&mut self, value: &Expr, ty: Option<&Type>) -> Matched {
        let ExprKind::Tuple(elements) = &value.kind else {
            return Matched::Value(self.place(value));
        };
        let types = ty.map(|ty| self.element_types(ty)).unwrap_or_default();
        let elements = elements
            .iter()
            .enumerate()
            .map(|(index, element)| {
                let place = self.place(&element.value);
                (place, self.moved(&element.value, types.get(index)))
            })
            .collect();
        Matched::Tuple(elements)
    }
    /// Makes the locals from `first` on, which `pattern` bound from the value
    /// that's `matched`, of type `ty`, part of what it borrows from, where
    /// they are in it, or takes what it takes, as `matched` says. `lowered`
    /// is what `pattern` compiles to, if it has no errors. What it matches
    /// in a new value, which nothing else has, is its own, and where that's
    /// with a `_` and isn't `Copy`, it's bound too, as `wildcards` says, so
    /// what's returned can drop it as soon as it's matched. What it matches
    /// in a local is still the local's, which drops what isn't taken out.
    pub(super) fn bind_matched(
        &mut self,
        matched: &Matched,
        first: usize,
        (pattern, lowered): (&Pattern, Option<&mut ir::Pattern>),
        ty: Option<&Type>,
    ) -> Vec<ir::Stmt> {
        let mut unused = vec![];
        let elements = match matched {
            Matched::Value(place) => {
                let bindings = bindings(pattern);
                let bound = bound_paths(first, first + bindings.len(), lowered.as_deref());
                self.bind_pattern(place.clone(), bound, &bindings);
                if place.is_none()
                    && let Some((lowered, ty)) = lowered.zip(ty)
                {
                    unused = self.wildcards(lowered, ty);
                }
                return self.drop_locals(&unused, true);
            }
            Matched::Tuple(elements) => elements,
        };
        let types = ty.map(|ty| self.element_types(ty)).unwrap_or_default();
        match (&pattern.kind, lowered) {
            (PatternKind::Tuple(patterns), lowered) if patterns.len() == elements.len() => {
                let mut lowered = match lowered {
                    Some(ir::Pattern::Tuple(lowered)) => Some(lowered),
                    _ => None,
                };
                let mut start = first;
                for (index, ((place, _), element)) in elements.iter().zip(patterns).enumerate() {
                    let bindings = bindings(&element.pattern);
                    let end = start + bindings.len();
                    let mut found = lowered.as_mut().and_then(|lowered| lowered.get_mut(index));
                    let bound = bound_paths(start, end, found.as_deref());
                    self.bind_pattern(place.clone(), bound, &bindings);
                    if place.is_none()
                        && let Some((lowered, ty)) = found.take().zip(types.get(index))
                    {
                        unused.extend(self.wildcards(lowered, ty));
                    }
                    start = end;
                }
            }
            (PatternKind::Binding { .. }, _) => {
                let by = format!("the pattern `{pattern}`");
                for (_, moved) in elements {
                    if let Some(moved) = moved.clone() {
                        self.consume(moved, &by);
                    }
                }
            }
            // The new values in it aren't held by anything else.
            (PatternKind::Any, Some(lowered)) => {
                let (whole, dropped) = self.unmatched_elements(elements, &types);
                if !dropped.is_empty() {
                    *lowered = whole;
                    unused = dropped;
                }
            }
            _ => {}
        }
        self.drop_locals(&unused, true)
    }
    /// Makes what `_`s in `pattern`, which matches a new value of type `ty`,
    /// match bind locals of their own, where they match a value that isn't
    /// `Copy`, returning those locals. Nothing else holds what they bind, so
    /// it can be dropped straight away.
    fn wildcards(&mut self, pattern: &mut ir::Pattern, ty: &Type) -> Vec<usize> {
        match pattern {
            ir::Pattern::Any if !self.is_copy(ty) => {
                let local = self.push_local(Some(ty.clone()));
                *pattern = ir::Pattern::Binding(local);
                vec![local]
            }
            ir::Pattern::Tuple(elements) => {
                let types = self.element_types(ty);
                let mut bound = vec![];
                for (element, ty) in elements.iter_mut().zip(types) {
                    bound.extend(self.wildcards(element, &ty));
                }
                bound
            }
            ir::Pattern::Option { index, value } => {
                match self.option_type(ty, *index, Span::default()) {
                    Some(value_ty) => self.wildcards(value, &value_ty),
                    None => vec![],
                }
            }
            _ => vec![],
        }
    }
    /// What matches every value of `elements`, a tuple written as the value
    /// matched, whose elements are of types `types`, binding the new values
    /// among them, along with those bindings, which nothing else holds.
    fn unmatched_elements(
        &mut self,
        elements: &[(Option<Place>, Option<Move>)],
        types: &[Type],
    ) -> (ir::Pattern, Vec<usize>) {
        let mut patterns = vec![ir::Pattern::Any; types.len()];
        let mut bound = vec![];
        for (index, (place, _)) in elements.iter().enumerate() {
            if place.is_none()
                && let Some(ty) = types.get(index)
            {
                bound.extend(self.wildcards(&mut patterns[index], ty));
            }
        }
        (ir::Pattern::Tuple(patterns), bound)
    }
    /// What matches what `matched`, of type `ty`, is when a condition's
    /// pattern doesn't match it, along with what drops the new values in it,
    /// which nothing else holds.
    pub(super) fn otherwise_pattern(
        &mut self,
        matched: &Matched,
        ty: Option<&Type>,
    ) -> (ir::Pattern, Vec<ir::Stmt>) {
        let Some(ty) = ty else {
            return (ir::Pattern::Any, vec![]);
        };
        let (pattern, bound) = match matched {
            Matched::Value(None) => {
                let mut pattern = ir::Pattern::Any;
                let bound = self.wildcards(&mut pattern, ty);
                (pattern, bound)
            }
            Matched::Value(Some(_)) => (ir::Pattern::Any, vec![]),
            Matched::Tuple(elements) => {
                let types = self.element_types(ty);
                match self.unmatched_elements(elements, &types) {
                    (_, bound) if bound.is_empty() => (ir::Pattern::Any, bound),
                    found => found,
                }
            }
        };
        (pattern, self.drop_locals(&bound, true))
    }
    /// Checks `value`, of type `ty`, which the function being checked returns.
    /// Part of what it borrows from its callers is still theirs, so they
    /// borrow what it returns from that, which is recorded in
    /// `FnContext::lends`, and anything else is given away, so it's consumed.
    ///
    /// Traits don't say what their functions lend, unless they return
    /// `borrowing`, so what implements one can only return what it can give
    /// away. A method that returns `borrowing` only returns part of `self`,
    /// and what else it returns is given away as though it were.
    ///
    /// Returns whether what's returned is given away, and must be dropped, as
    /// what it compiles to, which reads what `either` gave if `value` came
    /// from that.
    pub(super) fn return_value(&mut self, value: &Expr, ty: Option<&Type>) -> ir::Expr {
        let returns_borrowed = self.function().returns_borrowed;
        let Some(moved) = self.moved(value, ty) else {
            let owned = !self.holds_nothing(value, ty);
            self.function().lends.give(owned, returns_borrowed);
            return ir::Expr::Bool(owned);
        };
        let owners = self.owners(&moved.place);
        let function = self.function();
        let (lent, others): (Vec<_>, Vec<_>) = owners
            .into_iter()
            .partition(|owner| function.borrowed.contains_key(&owner.of));
        if lent.is_empty() && others.is_empty() {
            return ir::Expr::Bool(false);
        }
        if !lent.is_empty() && !function.can_lend {
            self.error(moved.span, CheckError::ReturnedInTraitFn(moved.shown));
            return ir::Expr::Error;
        }
        if lent.is_empty() {
            self.consume(moved, "`return`");
            self.function().lends.give(true, returns_borrowed);
            return ir::Expr::Bool(true);
        }
        if returns_borrowed && let Some(other) = lent.iter().find(|owner| owner.of != SELF) {
            let name = self.root_in(&moved.place, other.of);
            self.error(moved.span, CheckError::ReturnedBorrowed(name));
            return ir::Expr::Error;
        }
        // It might be a value that a call says whether it gave away, in
        // which case that's given away here too.
        let mut owned = ir::Expr::Bool(false);
        if let Some(other) = others.first() {
            let tuple = function.either.get(&other.of).cloned();
            match tuple {
                Some(tuple)
                    if others.len() == 1
                        && !returns_borrowed
                        && other.path == Path::Known(vec![EITHER_VALUE]) =>
                {
                    let consumed = Consumed::always(Ended::Consumed("`return`".to_string()));
                    function.flow.consumed.insert(other.of, consumed);
                    function.lends.give(true, false);
                    owned = either_owned(other.of, &tuple);
                }
                tuple => {
                    let whole = tuple.is_none().then(|| other.whole.clone());
                    let name = moved.shown;
                    self.error(moved.span, CheckError::ReturnedPart { name, whole });
                    return ir::Expr::Error;
                }
            }
        }
        for owner in lent {
            self.function().lends.lend(owner.of, &owner.path);
        }
        owned
    }
    /// What the local is called that made what's at `place` part of `owner`,
    /// for messages.
    fn root_in(&self, place: &Place, owner: usize) -> String {
        let root = place.roots.iter().find_map(|(root, path)| match root {
            Root::Local { local, name } => self
                .whole_of(*local, name, path)
                .iter()
                .any(|part| part.of == owner)
                .then(|| name.clone()),
            Root::Global(_) => None,
        });
        root.unwrap_or_default()
    }
    /// Whether `value`, a new value of type `ty`, is written as an option of
    /// a choice that holds nothing to drop, as in `.none.new()`, so it doesn't
    /// matter whether it's dropped.
    fn holds_nothing(&mut self, value: &Expr, ty: Option<&Type>) -> bool {
        let ExprKind::MethodCall {
            receiver, method, ..
        } = &value.kind
        else {
            return false;
        };
        let ExprKind::Field { receiver, field } = &receiver.kind else {
            return false;
        };
        let names_type = match &receiver.kind {
            ExprKind::ImplicitType | ExprKind::GenericType { .. } => true,
            ExprKind::Var(name) => matches!(
                self.lookup(name),
                Ok(Binding::Type(_) | Binding::Generic(_))
            ),
            _ => false,
        };
        method == "new"
            && names_type
            && ty
                .and_then(|ty| self.option(ty, field))
                .and_then(|(_, value)| value)
                .is_some_and(|value| self.is_copy(&value))
    }
    /// What the function at `index` in `functions` lends its callers, as its
    /// body says. One without a body that returns `borrowing` doesn't say
    /// where in `self` what it returns is.
    pub(super) fn lends_of(&self, index: usize) -> Lends {
        match self.lends.get(&index) {
            Some(lends) => lends.clone(),
            None if self.functions[index].returns_borrowed => Lends::part_of_self(),
            None => Lends::nothing(),
        }
    }
    /// Works out what each function in `pending` lends its callers, whose
    /// bodies say, as `return_value` finds, since checking a call to one needs
    /// to know. What one lends can depend on what others do, or on itself, so
    /// they start out lending nothing, and never returning, and their bodies
    /// are checked, forgetting the errors, until nothing more is found.
    pub(super) fn infer_lends(&mut self, pending: &[(usize, Pending<'a>)]) {
        let pending: Vec<_> = pending
            .iter()
            .filter_map(|(file, pending)| match pending {
                Pending::Fn { index, .. } if self.might_lend(*index) => {
                    Some((*index, *file, pending))
                }
                _ => None,
            })
            .collect();
        for (index, ..) in &pending {
            self.lends.insert(*index, Lends::default());
        }
        loop {
            let mut changed = false;
            for &(index, file, body) in &pending {
                self.cx.file = file;
                // What it declares is declared again whenever it's checked.
                let (functions, callees) = (self.functions.len(), self.callees.len());
                let (found, _) = self.trial(|checker| checker.pending_fn(body));
                self.functions.truncate(functions);
                self.lowered_functions.truncate(functions);
                self.callees.truncate(callees);
                self.callee_ids.retain(|_, callee| *callee < callees);
                self.lends.retain(|index, _| *index < functions);
                let lends = self.lends.entry(index).or_default();
                let before = lends.clone();
                lends.join(found);
                changed |= *lends != before;
            }
            if !changed {
                break;
            }
        }
        // One that never returns is like any other function without a body
        // that says.
        for (index, ..) in pending {
            if self.lends.get(&index) == Some(&Lends::default()) {
                self.lends.remove(&index);
            }
        }
    }
    /// Whether the function at `index` in `functions` borrows something that
    /// what it returns could be part of, as far as its signature says.
    fn might_lend(&self, index: usize) -> bool {
        let signature = &self.functions[index];
        signature.returns_borrowed
            || self.can_lend(index)
                && signature
                    .returns
                    .as_ref()
                    .is_some_and(|returns| !self.is_copy(returns))
    }
    /// Whether the function at `index` in `functions` can return part of what
    /// it borrows. One that implements a trait's can't, unless it returns
    /// `borrowing`, since code that only knows of the trait couldn't tell.
    pub(super) fn can_lend(&self, index: usize) -> bool {
        self.functions[index].returns_borrowed
            || !self
                .implementations
                .values()
                .any(|implementation| implementation.functions.values().any(|f| *f == index))
    }
    /// The type that a function returns rather than `ty`, if what it returns
    /// can be either part of what it borrows or a value of its own: a tuple
    /// of the value and whether it's its own, so whoever calls it can tell
    /// whether to drop it.
    pub(super) fn either_type(&mut self, ty: Type) -> Type {
        let element = |label: &str, ty| TupleElementType {
            label: Some(label.to_string()),
            ty,
        };
        let owned = self.std_type("Bool");
        self.tuple_type(vec![element("value", ty), element("owned", owned)], None)
    }
    /// Reads the value, of type `ty`, that `call` gives, which can be either
    /// part of what it was given or a value of its own, as `either_type`
    /// says. In a function, what it gives is kept in a local, which is
    /// returned too, like `stash` does, so it can be dropped if it's its own.
    fn either(&mut self, call: ir::Expr, ty: &Type) -> (ir::Expr, Option<usize>) {
        let tuple = self.either_type(ty.clone());
        let read = |receiver| ir::Expr::Field {
            receiver: Box::new(receiver),
            group: tuple.id,
            index: 0,
        };
        if self.cx.current_fn.is_none() || self.is_copy(ty) {
            return (read(call), None);
        }
        let local = self.push_local(Some(tuple.clone()));
        let function = self.function();
        let scope = function.statement_scope;
        function.drops[scope].push(local);
        function.temps.push(local);
        let value = Box::new(call);
        let lowered = read(ir::Expr::Stash { local, value });
        function.either.insert(local, tuple);
        (lowered, Some(local))
    }
    /// Records what the call at `span`, to what's shown as `by`, gives, of
    /// type `returns`, is part of, where the function called lends `lends`,
    /// and was given values of the types `given`, starting with its receiver
    /// if it's a method. Returns what the call, which compiles to `call`,
    /// compiles to then.
    pub(super) fn project(
        &mut self,
        (call, returns): (ir::Expr, Option<&Type>),
        lends: Lends,
        given: &[(Option<usize>, Option<Type>)],
        by: &str,
        span: Span,
    ) -> ir::Expr {
        let Some(returns) = returns else {
            return call;
        };
        let (call, own) = match lends.gives_either() {
            true => self.either(call, returns),
            false => (call, None),
        };
        if self.is_copy(returns) || lends.from.is_empty() && lends.elsewhere {
            return call;
        }
        let by = format!("`{by}`");
        let never_returns = lends.from.is_empty();
        let mut from = vec![];
        for (local, place) in lends.from {
            // A `Copy` value only holds `Copy` values, so one that isn't is
            // a value of its own.
            if let Some((operand, Some(ty))) = given.get(local)
                && !self.is_copy(ty)
            {
                // Taking it out of there would be wrong if it might not have
                // been there.
                let path = match place {
                    Some(steps) if !lends.elsewhere => Path::Known(steps),
                    _ => Path::Unknown(by.clone()),
                };
                from.push((*operand, path));
            }
        }
        if never_returns || own.is_some() || !from.is_empty() {
            let projection = Projection { from, own, by };
            self.projections.insert((self.cx.file, span), projection);
        }
        call
    }
    /// Starts a scope, whose locals are dropped when `exit_scope` ends it.
    pub(super) fn enter_scope(&mut self) {
        self.cx.scopes.push(HashMap::new());
        if let Some(function) = self.cx.current_fn.as_mut() {
            function.drops.push(vec![]);
        }
    }
    /// Ends the scope that `enter_scope` started, returning what drops its
    /// locals that hold values of their own, as `drop_locals` says, unless
    /// its code `never` finishes, in which case whatever leaves it does.
    pub(super) fn exit_scope(&mut self, never: bool) -> Vec<ir::Stmt> {
        self.cx.scopes.pop();
        let Some(function) = self.cx.current_fn.as_mut() else {
            return vec![];
        };
        let locals = function.drops.pop().expect("scopes start before they end");
        let dropped = if never {
            vec![]
        } else {
            self.drop_locals(&locals, true)
        };
        // Nothing can use them once they're out of scope, so they no longer
        // keep anything they're part of from being dropped.
        let flow = &mut self.function().flow;
        for local in &locals {
            flow.parts.remove(local);
            flow.taken.remove(local);
        }
        dropped
    }
    /// The locals declared in the scopes around the code being checked,
    /// apart from the `inner`most ones, which each hold a value if their
    /// scopes have started.
    pub(super) fn in_scope(&self, inner: usize) -> Vec<usize> {
        let Some(function) = &self.cx.current_fn else {
            return vec![];
        };
        let outer = function.drops.len().saturating_sub(inner);
        function.drops[..outer].iter().flatten().copied().collect()
    }
    /// Whether `local` holds a value of its own where `flow` says what's
    /// consumed, which nothing else will drop: one that isn't `Copy`, and
    /// isn't borrowed, part of another local or consumed.
    pub(super) fn holds_own(&self, local: usize, flow: &Flow) -> bool {
        let Some(function) = &self.cx.current_fn else {
            return false;
        };
        !function.borrowed.contains_key(&local)
            && !flow.parts.contains_key(&local)
            && !flow.consumed.contains_key(&local)
            && function.locals[local]
                .as_ref()
                .is_some_and(|ty| !self.is_copy(ty))
    }
    /// What drops each of `locals` that holds a value of its own, as
    /// `holds_own` says, the latest declared first, or what's left of it if
    /// parts of it were taken. If `record`, they're recorded as dropped, so
    /// what's part of them ends. A `return` doesn't, since nothing after it
    /// runs.
    pub(super) fn drop_locals(&mut self, locals: &[usize], record: bool) -> Vec<ir::Stmt> {
        let mut dropped = vec![];
        let mut locals = locals.to_vec();
        locals.sort_unstable_by(|a, b| b.cmp(a));
        for local in locals {
            let flow = &self
                .cx
                .current_fn
                .as_ref()
                .expect("only functions have locals")
                .flow;
            if !self.holds_own(local, flow) {
                continue;
            }
            let taken = taken_paths(flow, local);
            dropped.extend(self.drop_local(local, &taken));
            if record {
                let flow = &mut self.function().flow;
                flow.consumed
                    .insert(local, Consumed::always(Ended::Dropped));
                flow.end_parts(local, Ended::WholeDropped);
            }
        }
        dropped
    }
    /// What drops the value of `local`, apart from what's at each of
    /// `taken` in it, which has been taken out of it. The `drop` of an
    /// `impl` of `Drop` drops what its `self` holds instead, since dropping
    /// `self` would run it again.
    pub(super) fn drop_local(&mut self, local: usize, taken: &[Vec<Step>]) -> Vec<ir::Stmt> {
        let function = self.function();
        let ty = function.locals[local]
            .clone()
            .expect("only locals of known types are dropped");
        let value = ir::Expr::Local(local);
        if let Some(tuple) = function.either.get(&local).cloned() {
            return self.drop_either(local, &tuple);
        }
        match function.drops_self && local == SELF {
            true => self.drop_held(value, &ty, taken),
            false => self.drop_rest(value, &ty, taken),
        }
    }
    /// What drops the value that `local`, of type `tuple`, holds what a call
    /// gave of, as `either` says, if it's its own.
    fn drop_either(&mut self, local: usize, tuple: &Type) -> Vec<ir::Stmt> {
        let Some(ty) = self.field_type(tuple, 0, Span::default()) else {
            return vec![];
        };
        let value = ir::Expr::Field {
            receiver: Box::new(ir::Expr::Local(local)),
            group: tuple.id,
            index: 0,
        };
        vec![ir::Stmt::If {
            cond: either_owned(local, tuple),
            then_block: vec![drop_stmt(value, ty.id)],
            else_block: vec![],
        }]
    }
    /// What drops `value`, of type `ty`, apart from what's at each of
    /// `taken` in it, which has been taken out of it.
    fn drop_rest(&mut self, value: ir::Expr, ty: &Type, taken: &[Vec<Step>]) -> Vec<ir::Stmt> {
        if self.is_copy(ty) || taken.iter().any(Vec::is_empty) {
            return vec![];
        }
        if taken.is_empty() {
            return vec![drop_stmt(value, ty.id)];
        }
        // What's left of it is dropped bit by bit, since its own `drop`
        // would drop all of it.
        self.drop_held(value, ty, taken)
    }
    /// What drops what `value`, of type `ty`, holds, without anything its
    /// type's own `drop` would do: a group's fields, a tuple's elements, or
    /// the value of a choice's option, apart from what's at each of `taken`
    /// in it, which has been taken out of it.
    fn drop_held(&mut self, value: ir::Expr, ty: &Type, taken: &[Vec<Step>]) -> Vec<ir::Stmt> {
        let inside = |step: Step| -> Vec<Vec<Step>> {
            let paths = taken.iter().filter(|path| path.first() == Some(&step));
            paths.map(|path| path[1..].to_vec()).collect()
        };
        if let Some(count) = self.options(ty.id).map(<[_]>::len) {
            let mut arms = vec![];
            for index in 0..count {
                let taken = inside(Step::Option(index));
                let value_ty = self.option_type(ty, index, Span::default());
                let (pattern, body) = match value_ty {
                    Some(value_ty)
                        if !self.is_copy(&value_ty) && !taken.iter().any(Vec::is_empty) =>
                    {
                        let local = self.push_local(Some(value_ty.clone()));
                        let body = self.drop_rest(ir::Expr::Local(local), &value_ty, &taken);
                        (ir::Pattern::Binding(local), body)
                    }
                    _ => (ir::Pattern::Any, vec![]),
                };
                let pattern = ir::Pattern::Option {
                    index,
                    value: Box::new(pattern),
                };
                arms.push(ir::MatchArm { pattern, body });
            }
            if arms.iter().all(|arm| arm.body.is_empty()) {
                return vec![];
            }
            return vec![ir::Stmt::Match {
                value,
                ty: ty.id,
                arms,
            }];
        }
        let count = match self.elements(ty.id) {
            Some(elements) => elements.len(),
            None => self.fields(ty.id).len(),
        };
        let mut dropped = vec![];
        for index in 0..count {
            let Some(field_ty) = self.field_type(ty, index, Span::default()) else {
                continue;
            };
            let field = ir::Expr::Field {
                receiver: Box::new(value.clone()),
                group: ty.id,
                index,
            };
            dropped.extend(self.drop_rest(field, &field_ty, &inside(Step::Field(index))));
        }
        dropped
    }
    /// What drops what's at `path` in `value`, of type `ty`, apart from
    /// what's at each of `taken` in that, which has been taken out of it.
    /// What's in an option is only there if `value` is that option.
    fn drop_at(
        &mut self,
        value: ir::Expr,
        ty: &Type,
        path: &[Step],
        taken: &[Vec<Step>],
    ) -> Vec<ir::Stmt> {
        let Some((&step, path)) = path.split_first() else {
            return self.drop_rest(value, ty, taken);
        };
        match step {
            Step::Field(index) => {
                let Some(field_ty) = self.field_type(ty, index, Span::default()) else {
                    return vec![];
                };
                let field = ir::Expr::Field {
                    receiver: Box::new(value),
                    group: ty.id,
                    index,
                };
                self.drop_at(field, &field_ty, path, taken)
            }
            Step::Option(index) => {
                let (Some(value_ty), Some(count)) = (
                    self.option_type(ty, index, Span::default()),
                    self.options(ty.id).map(<[_]>::len),
                ) else {
                    return vec![];
                };
                let local = self.push_local(Some(value_ty.clone()));
                let mut body = self.drop_at(ir::Expr::Local(local), &value_ty, path, taken);
                if body.is_empty() {
                    return vec![];
                }
                let arms = (0..count)
                    .map(|option| {
                        let (value, body) = match option == index {
                            true => (ir::Pattern::Binding(local), std::mem::take(&mut body)),
                            false => (ir::Pattern::Any, vec![]),
                        };
                        let pattern = ir::Pattern::Option {
                            index: option,
                            value: Box::new(value),
                        };
                        ir::MatchArm { pattern, body }
                    })
                    .collect();
                vec![ir::Stmt::Match {
                    value,
                    ty: ty.id,
                    arms,
                }]
            }
        }
    }
    /// Keeps the new value that `expr`, of type `ty`, which compiles to
    /// `lowered`, gives in a local of its own, if it isn't `Copy`, since it's
    /// only borrowed where it's written, so nothing else will drop it. It's
    /// dropped once the statement it's in has run, unless something's still
    /// part of it, as `drop_temps` says. What's part of it is part of that
    /// local, as `place` says. Returns what `expr` compiles to then.
    pub(super) fn stash(&mut self, expr: &Expr, ty: Option<&Type>, lowered: ir::Expr) -> ir::Expr {
        let Some(ty) = ty else {
            return lowered;
        };
        if self.cx.current_fn.is_none() || self.is_copy(ty) || self.place(expr).is_some() {
            return lowered;
        }
        let local = self.push_local(Some(ty.clone()));
        let function = self.function();
        let scope = function.statement_scope;
        function.drops[scope].push(local);
        function.temps.push(local);
        function.stashed.insert(expr.span, local);
        ir::Expr::Stash {
            local,
            value: Box::new(lowered),
        }
    }
    /// What drops `temps`, which the statement just checked stashed values
    /// in, as `stash` says, apart from those that something is still part
    /// of, which are dropped once their scope ends instead.
    pub(super) fn drop_temps(&mut self, temps: &[usize]) -> Vec<ir::Stmt> {
        let flow = &self.function().flow;
        let unused: Vec<_> = temps
            .iter()
            .copied()
            .filter(|temp| {
                !flow.parts.iter().any(|(local, parts)| {
                    parts.iter().any(|part| part.of == *temp) && !flow.consumed.contains_key(local)
                })
            })
            .collect();
        self.drop_locals(&unused, true)
    }
    /// What each of the paths at `finishing` in `flows`, which consumed what
    /// those say, must drop at its end, where the code after them starts,
    /// so that each local among `candidates`, which were declared before
    /// they split, holds a value of its own on every path that meets there,
    /// or none. One consumed on some of them, but not others, would
    /// otherwise only be dropped on some. Dropping a local ends what's part
    /// of it on that path, which can mean more must be dropped. Likewise,
    /// part of one taken out of it on some of them is dropped on the others,
    /// so the rest of it is the same on each.
    fn meeting_drops(
        &mut self,
        flows: &mut [Flow],
        finishing: &[usize],
        candidates: &[usize],
    ) -> Vec<Vec<ir::Stmt>> {
        let mut dropped: Vec<Vec<usize>> = vec![vec![]; finishing.len()];
        loop {
            let mut changed = false;
            for &local in candidates {
                let ended = finishing.iter().zip(&dropped).any(|(&path, dropped)| {
                    flows[path].consumed.contains_key(&local) || dropped.contains(&local)
                });
                if !ended {
                    continue;
                }
                // It's only dropped because of what ended it on another
                // path, which is why what's part of it can't be used where
                // they meet.
                let why = finishing
                    .iter()
                    .find_map(|&path| flows[path].consumed.get(&local))
                    .map(|consumed| consumed.why.clone());
                let why = |whole| match &why {
                    Some(Ended::Consumed(by)) => Ended::Whole {
                        whole,
                        by: Some(by.clone()),
                    },
                    Some(Ended::Whole { by, .. }) => Ended::Whole {
                        whole,
                        by: by.clone(),
                    },
                    _ => Ended::WholeDropped(whole),
                };
                for (&path, dropped) in finishing.iter().zip(&mut dropped) {
                    if dropped.contains(&local) || !self.holds_own(local, &flows[path]) {
                        continue;
                    }
                    dropped.push(local);
                    let sometimes = Consumption::Sometimes;
                    flows[path].end_parts_when(local, why, sometimes);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut drops: Vec<Vec<ir::Stmt>> = finishing
            .iter()
            .zip(&dropped)
            .map(|(&path, locals)| {
                let mut locals = locals.clone();
                locals.sort_unstable_by(|a, b| b.cmp(a));
                locals
                    .into_iter()
                    .flat_map(|local| self.drop_local(local, &taken_paths(&flows[path], local)))
                    .collect()
            })
            .collect();
        for &local in candidates {
            let holding: Vec<_> = (0..finishing.len())
                .filter(|&at| {
                    !dropped[at].contains(&local) && self.holds_own(local, &flows[finishing[at]])
                })
                .collect();
            let mut all: Vec<Taken> = vec![];
            for &at in &holding {
                for taken in flows[finishing[at]].taken.get(&local).into_iter().flatten() {
                    if !all.iter().any(|seen| seen.path == taken.path) {
                        all.push(taken.clone());
                    }
                }
            }
            for taken in all {
                for &at in &holding {
                    let flow = &mut flows[finishing[at]];
                    let own = taken_paths(flow, local);
                    if own.iter().any(|own| taken.path.starts_with(own)) {
                        continue;
                    }
                    let inside: Vec<_> = own
                        .iter()
                        .filter_map(|own| own.strip_prefix(&taken.path[..]))
                        .map(<[_]>::to_vec)
                        .collect();
                    // It's only dropped because another path took it.
                    let sometimes = Taken {
                        when: Consumption::Sometimes,
                        ..taken.clone()
                    };
                    flow.taken.entry(local).or_default().push(sometimes);
                    let ty = self.function().locals[local]
                        .clone()
                        .expect("only locals of known types hold values of their own");
                    let value = ir::Expr::Local(local);
                    drops[at].extend(self.drop_at(value, &ty, &taken.path, &inside));
                }
            }
        }
        drops
    }
    /// Sets which locals are consumed after code that splits into `paths`,
    /// as `join_paths` does, where `blocks` are what each compiles to, which
    /// first drop what they must so that what's dropped is the same on each,
    /// as `meeting_drops` says, for the locals among `candidates`.
    pub(super) fn join_blocks(
        &mut self,
        paths: Vec<(Flow, bool)>,
        mut blocks: Vec<&mut Vec<ir::Stmt>>,
        before: Flow,
        candidates: &[usize],
    ) {
        let (mut flows, nevers): (Vec<_>, Vec<_>) = paths.into_iter().unzip();
        let finishing: Vec<_> = (0..flows.len()).filter(|&path| !nevers[path]).collect();
        let drops = self.meeting_drops(&mut flows, &finishing, candidates);
        for (&path, dropped) in finishing.iter().zip(drops) {
            if let Some(block) = blocks.get_mut(path) {
                block.extend(dropped);
            }
        }
        self.join_paths(flows.into_iter().zip(nevers).collect(), before);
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
    ///
    /// Returns what must be dropped before each `break`, as `meeting_drops`
    /// says, in the order they're written, for `drop_before_breaks`.
    pub(super) fn end_loop(
        &mut self,
        before: Flow,
        mut loop_: LoopContext<'a>,
        finishes: bool,
    ) -> Vec<Vec<ir::Stmt>> {
        if finishes {
            loop_.repeats.push(self.flow());
        }
        let depth = before.reassigned.len();
        // Parts taken from locals declared outside it are gone when it runs
        // again too.
        let mut retaken: Vec<(usize, Taken)> = vec![];
        for flow in &loop_.repeats {
            for (&local, taken) in &flow.taken {
                let earlier = before.taken.get(&local).into_iter().flatten();
                let earlier: Vec<_> = earlier.map(|taken| &taken.path).collect();
                for taken in taken {
                    let seen = retaken
                        .iter()
                        .any(|(seen, retaken)| *seen == local && retaken.path == taken.path);
                    if local < loop_.first_local && !earlier.contains(&&taken.path) && !seen {
                        retaken.push((local, taken.clone()));
                    }
                }
            }
        }
        retaken.sort_by_key(|(local, _)| *local);
        let mut repeated: HashMap<usize, Consumed> = HashMap::new();
        for flow in &loop_.repeats {
            for (&local, consumed) in &flow.consumed {
                if local < loop_.first_local && !before.consumed.contains_key(&local) {
                    repeated.entry(local).or_insert_with(|| consumed.clone());
                }
            }
        }
        // A part that one run makes part of another local, with a call that
        // keeps it, starts the next as part of that, which anything before
        // the call could have ended, since the code there was checked as
        // though it was still part of what it was before.
        for flow in &loop_.repeats {
            for (&local, parts) in &flow.parts {
                let Some(earlier) = before.parts.get(&local) else {
                    continue;
                };
                let moved = parts
                    .iter()
                    .filter(|part| !earlier.iter().any(|earlier| earlier.of == part.of))
                    .find_map(|part| part.moved.clone());
                if let Some((whole, by)) = moved {
                    let by = Some(by);
                    repeated
                        .entry(local)
                        .or_insert_with(|| Consumed::always(Ended::Whole { whole, by }));
                }
            }
        }
        let mut repeated: Vec<_> = repeated.into_iter().collect();
        // Sorted so that errors are always found in the same order.
        repeated.sort_by_key(|(local, _)| *local);
        let mut reported = vec![];
        for (local, consumed) in &repeated {
            // Copying a `Copy` value out of a part is fine once what it's
            // part of has gone.
            let copied = loop_.copied.remove(local);
            let copied = copied.filter(|_| !consumed.whole_ended());
            let first = [loop_.exposed.remove(local), copied]
                .into_iter()
                .flatten()
                .min_by_key(|(_, span)| span.start);
            if let Some((name, span)) = first {
                self.error(span, consumed.used(name, Consumption::EarlierRun));
                reported.push(span);
            }
        }
        for (local, taken) in &retaken {
            let used = loop_
                .used
                .iter()
                .find(|(used, path, ..)| *used == *local && path.overlaps(&taken.path));
            if let Some((_, path, name, span)) = used
                && !reported.contains(span)
            {
                let error = taken.used(name.clone(), path, Consumption::EarlierRun);
                self.error(*span, error);
                reported.push(*span);
            }
        }
        // So can a `break` or `continue` of a loop around it, which leaves it
        // from inside it, since its `reassigned` includes this loop's.
        let earlier_runs = |flow: &mut Flow| {
            for (local, consumed) in &repeated {
                if !flow.reassigned[depth].contains(local) {
                    flow.consumed.entry(*local).or_insert_with(|| Consumed {
                        why: consumed.why.clone(),
                        when: Consumption::EarlierRun,
                    });
                }
            }
            for (local, taken) in &retaken {
                if !flow.reassigned[depth].contains(local) {
                    let all = flow.taken.entry(*local).or_default();
                    if !all.iter().any(|other| other.path == taken.path) {
                        let when = Consumption::EarlierRun;
                        all.push(Taken {
                            when,
                            ..taken.clone()
                        });
                    }
                }
            }
        };
        for outer in &mut self.function().loops {
            let left = outer.breaks.iter_mut().chain(&mut outer.repeats);
            left.filter(|flow| flow.reassigned.len() > depth)
                .for_each(earlier_runs);
        }
        let mut breaks: Vec<_> = loop_
            .breaks
            .into_iter()
            .map(|mut flow| {
                earlier_runs(&mut flow);
                flow.reassigned.truncate(depth);
                flow
            })
            .collect();
        let finishing: Vec<_> = (0..breaks.len()).collect();
        let candidates: Vec<_> = self.function().drops[..loop_.scope_depth]
            .iter()
            .flatten()
            .copied()
            .collect();
        let drops = self.meeting_drops(&mut breaks, &finishing, &candidates);
        let breaks = breaks.into_iter().map(|flow| (flow, false));
        self.join_paths(breaks.collect(), before);
        drops
    }
}
