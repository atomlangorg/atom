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
//! The value of an `if` or `match` is that of whichever of its blocks runs. If a
//! block gives something declared outside it, or part of that, the value is
//! only part of it too, so what uses the value decides whether it's borrowed or
//! consumed, as in `count(if c { a } else { b })`. A `let` consumes it if every
//! block gives a whole local or a value of its own. If it can be part of
//! different things, or a value of its own, it's kept with a tag that says
//! which, like what a function that returns different things gives, as below.
//! Something declared inside the block is about to go, so the block consumes it
//! to give it. So does one that gives what another of the blocks consumes, as in
//! `if c { list } else { list.append(1) }`, since it can't be used after either.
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
//! changed, so it needs a value of its own. A `var` declared with something
//! borrowed only ever borrows, so giving it a new value makes it part of that
//! instead, without consuming it.
//!
//! A function that returns what it borrows, or part of it, lends it to its
//! callers, so what a call to it gives is part of what the call was given, as
//! in `let same = whole(list)`, rather than a value of its own. Nothing has to
//! say so, since the function's body does, as `infer_lends` works out. One
//! that implements a trait's function can't lend what it returns, unless it
//! returns `borrowing`, since code constrained to the trait couldn't tell.
//!
//! If it can return part of different things, depending on which `return`
//! runs, as in `longest(a, b)`, or a value of its own, what it gives might be
//! part of any of them, so it can't be used once any is consumed. Which it is
//! is only known when it runs, so the function returns a tag that says so too,
//! which nothing in the program sees. Consuming what it gives consumes the one
//! the tag says it's part of, so none can be used afterwards, and the others
//! are still dropped when they would have been. Returning it works the same
//! way, so what might be part of a function's own local can be returned, which
//! only gives that away if it is. A value whose tags aren't tracked, such as
//! part of different locals on paths that meet, can't be consumed.
//!
//! A value built around something that can't be consumed, since it's borrowed,
//! or since where it is isn't known, as in `(list, 1)` or `.some.new(list)`,
//! only borrows it. Where each part of the value is from is known, so each
//! part is used, ends and is consumed on its own, as in `(old: list, new:
//! List<Int>.new())`, whose `new` can still be used or given away once `list`
//! is gone. What it doesn't borrow is kept in locals of their own, which are
//! dropped like any other, since dropping the value would drop what it borrows
//! too. All of it can only be consumed if every part of it can, as long as
//! none is in it twice.
//!
//! A function can return one, so its callers borrow some of what it returns,
//! and own the rest, without it saying so. They keep it in a local that only
//! drops the parts that are their own, which are among what its tag says.
//!
//! Where a part is in its local is known through fields, tuples' elements and
//! options' values, unless it's from a function whose body doesn't say, or
//! held by a value that keeps what it consumed, or was built around it. Such a
//! part can't be consumed, since what's left of the local couldn't be dropped,
//! and it can't be used once anything's been taken out of the local, since it
//! might overlap that.
//!
//! Each run of a loop's block starts with whatever the last one ended with,
//! but it's only compiled once, so a local must hold a value at the start of
//! every run, or none. If one run consumes a local that's given a new value
//! before it's used again, it's dropped before the loop, and by the runs that
//! don't consume it, and the block is checked again, starting without it.
//! Likewise, if a run makes a part part of a different local, the block is
//! checked again with it being part of either.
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
//! it. So does what a method that borrows `self` gives, if that's all of where
//! it was kept, as `assumeOk` gives `changed` from what `insert` does, as in
//! `lists = lists.insert(list, at: 0)!!`. A trait's `keeping` still has to be written in its `impl`s. A part
//! that's part of different locals on paths that meet might be part of either
//! after that. Where a call that keeps them puts them isn't known, so they
//! can't be consumed then. Only what holds them is, so taking that out of a
//! local takes them with it, as in `lists = inserted!!`, where `inserted` is
//! what `insert` gave.
//!
//! A `consuming fn` only consumes the value it's called on once its arguments
//! have been evaluated, when it's called, so they can still use it, as in
//! `list.append(list.count)`. Everything else is consumed as soon as it's
//! evaluated. A call borrows what it doesn't consume until it's made, so
//! nothing can consume that in the meantime, as in `both(list, list)` where
//! only the second parameter is `consuming`, which would give the call a
//! borrowed list that it had also consumed. Nor can a `var` be given a new value
//! while a call is waiting to use the one it has, which that would drop.
//!
//! What's evaluated can leave the code around it, as in `take(list, if c {
//! return } else { 1 })`, which never calls `take`. So if anything that could
//! comes after it, what's already been consumed for the call is kept in a local
//! until it's made, as `keep_operand` says, which is dropped if it never is.
//!
//! A method that borrows `self` can return `borrowing`, as in `fn first() ->
//! borrowing Option<Self.Element>`, so what it returns is part of `self`, like
//! a field, rather than a value of its own. Elements of a tuple it returns can
//! be `borrowing` instead, as in `-> (first: borrowing Self.Element, rest:
//! Self)`, and the others are given away. Callers treat it as part of what
//! they called it on: using it borrows that, so `list.first()` can be used
//! without consuming `list`, and consuming it takes it out of that, or can't
//! if that's borrowed. That needs where it is in `self` to be known, which it
//! is if every `return` in the method gives what's at the same place in
//! `self`, as `Option.assumeOk` does with its value. Otherwise, as with
//! `List.first`, which reads it through a pointer, it can't be consumed, and a
//! `consuming fn` such as `remove` has to take it out. Called on a new value,
//! such as the result of another call, it's part of that new value. So it's
//! never kept anywhere that `self` might stop existing first, and the method
//! can return part of `self`, including what a pattern binds from it, or a
//! value of its own, but not part of anything else that's borrowed. Only a
//! method that gives part of `self` in a way its body doesn't show, such as
//! through a pointer, or that implements a trait's, has to say `borrowing`. It
//! can also return `Self { ... }` built around part of `self`, as
//! `MutablePointer.offset` does, so an offset address can't be freed itself.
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

/// Stands for a local that was declared inside a loop, once that runs again,
/// which only a part that's ended can be part of.
const GONE: usize = usize::MAX;

/// Where the value is in what a function returns along with a tag, as
/// `Checker::tagged_type` says.
const TAGGED_VALUE: Step = Step::Field(0);

/// The type of the tag a function returns along with its value, from the
/// standard library.
const TAG_TYPE: &str = "IntU16";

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
    /// When it's part of `of`, rather than another local.
    when: When,
    /// Which part of the value is, if it's not all of it, since it was built
    /// around that, as `Checker::view` says.
    at: Vec<Step>,
    /// Why this part of the value can't be used any more, if `of` was
    /// consumed or given a new value on some path to here, for a value whose
    /// parts are from different things, so the others still can be.
    /// Otherwise, that's in `Flow::consumed`.
    ended: Option<Consumed>,
    /// Where in `of` a call that keeps what it consumed put it, if one did,
    /// along with the type of `of`. That's not exactly where it is, which
    /// isn't known, only what holds it, as in the value of `changed` for
    /// `insert`, so it goes with that if that's taken out of `of`.
    kept_in: Option<(Keeps, Option<Type>)>,
}

impl Part {
    /// Whether this and `other` are the same place in the same local, for the
    /// same part of a value.
    fn is_same(&self, other: &Self) -> bool {
        self.of == other.of && self.at == other.at && self.path.is_same(&other.path)
    }
    /// Where the part at `inner` of a value is, if this says where some of
    /// the value is, or `None` if that isn't any of it.
    fn then(&self, inner: &Path) -> Option<Self> {
        let (at, path) = within(&self.at, &self.path, inner)?;
        Some(Self {
            at,
            path,
            ..self.clone()
        })
    }
}

/// For a value whose part at `at` is at `path` in something, which part of
/// what's at `inner` in the value that is, and where it is, or `None` if it
/// isn't any of it.
fn within(at: &[Step], path: &Path, inner: &Path) -> Option<(Vec<Step>, Path)> {
    let Some(steps) = inner.steps() else {
        return Some((vec![], path.then(inner)));
    };
    if let Some(steps) = steps.strip_prefix(at) {
        return Some((vec![], path.then(&Path::Known(steps.to_vec()))));
    }
    Some((at.strip_prefix(steps)?.to_vec(), path.clone()))
}

/// A step from a value to part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Step {
    /// The field of a group, or the element of a tuple or array, at this
    /// index.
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
    /// Held by a choice that was built around it, as `Checker::view` says,
    /// when which option it's the value of isn't known.
    Held,
}

impl Path {
    /// All of the local.
    pub(super) const WHOLE: Self = Self::Known(Vec::new());

    /// Where what's at `inner` in what's here is.
    fn then(&self, inner: &Self) -> Self {
        match (self, inner) {
            (Self::Known(outer), Self::Known(inner)) => Self::Known([&outer[..], inner].concat()),
            (Self::Unknown(by), _) | (_, Self::Unknown(by)) => Self::Unknown(by.clone()),
            (Self::Held, _) | (_, Self::Held) => Self::Held,
        }
    }
    /// Where the part at `step` of what's here is.
    fn step(&self, step: Step) -> Self {
        self.then(&Self::Known(vec![step]))
    }
    /// The steps to it, if where it is is known.
    fn steps(&self) -> Option<&[Step]> {
        match self {
            Self::Known(steps) => Some(steps),
            Self::Unknown(_) | Self::Held => None,
        }
    }
    /// Whether this is the same place as `other`, or neither is known.
    fn is_same(&self, other: &Self) -> bool {
        self.steps() == other.steps()
    }
    /// Whether what's here and what's at `steps` could share anything: if
    /// either holds the other, or where this is isn't known.
    fn overlaps(&self, steps: &[Step]) -> bool {
        match self {
            Self::Known(path) => path.starts_with(steps) || steps.starts_with(path),
            Self::Unknown(_) | Self::Held => true,
        }
    }
    /// Whether what's here and at `other` could share anything.
    fn overlaps_path(&self, other: &Self) -> bool {
        match other {
            Self::Known(steps) => self.overlaps(steps),
            Self::Unknown(_) | Self::Held => true,
        }
    }
}

/// The tags that calls gave, by the locals holding them, and what each has to
/// be, as `Checker::mixed` says.
type Tags = Vec<(usize, usize)>;

/// When a value that might be part of several locals is part of a particular
/// one: when all the tags of any of these are what they say, or `None` if
/// that isn't known, since it depends on which path ran. No more than one of
/// these ever holds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct When(Option<Vec<Tags>>);

impl When {
    /// Always part of it.
    fn always() -> Self {
        Self(Some(vec![vec![]]))
    }
    /// Whether it's always part of it.
    fn is_always(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|any| any.iter().any(Vec::is_empty))
    }
    /// Whether this and `other` could both hold.
    fn overlaps(&self, other: &Self) -> bool {
        let (Some(ours), Some(theirs)) = (&self.0, &other.0) else {
            return true;
        };
        let clash = |ours: &Tags, theirs: &Tags| {
            ours.iter().any(|(tagged, tag)| {
                theirs
                    .iter()
                    .any(|other| other.0 == *tagged && other.1 != *tag)
            })
        };
        ours.iter()
            .any(|ours| theirs.iter().any(|theirs| !clash(ours, theirs)))
    }
    /// When both this and `other` hold.
    fn and(&self, other: &Self) -> Self {
        let (Some(ours), Some(theirs)) = (&self.0, &other.0) else {
            return Self(None);
        };
        let both = ours.iter().flat_map(|ours| {
            theirs
                .iter()
                .map(move |theirs| [&ours[..], theirs].concat())
        });
        Self(Some(both.collect()))
    }
    /// When either this or `other` holds.
    fn or(self, other: Self) -> Self {
        let (Some(mut ours), Some(theirs)) = (self.0, other.0) else {
            return Self(None);
        };
        for tags in theirs {
            if !ours.contains(&tags) {
                ours.push(tags);
            }
        }
        Self(Some(ours))
    }
}

/// A local or top-level value that a value is, or might be, part of.
#[derive(Debug, Clone)]
struct Spot {
    root: Root,
    /// Where it is in `root`.
    path: Path,
    /// When it's part of `root`, rather than another.
    when: When,
    /// Which part of the value is, as `Part::at` says.
    at: Vec<Step>,
}

/// Where a value is: the local or top-level value it's part of, and where
/// in that. What a call gives can be part of any of several, as in
/// `longest(a, b)`, depending on what the function returns when it runs, and
/// different parts of a value can be part of different ones, if it was built
/// around them, as `Checker::view` says.
/// It's part of none if it's from a function that never returns, as far as
/// is known while `Checker::infer_lends` works that out.
#[derive(Debug, Clone, Default)]
pub(super) struct Place {
    spots: Vec<Spot>,
}

impl Place {
    /// All of `root`.
    fn whole(root: Root) -> Self {
        Self {
            spots: vec![Spot {
                root,
                path: Path::WHOLE,
                when: When::always(),
                at: vec![],
            }],
        }
    }
    /// Where what's at `path` in what's here is.
    fn then(self, path: &Path) -> Self {
        let spots = self.spots.into_iter().filter_map(|spot| {
            let (at, path) = within(&spot.at, &spot.path, path)?;
            Some(Spot { at, path, ..spot })
        });
        Self {
            spots: spots.collect(),
        }
    }
    /// Where a value whose part at `at` is what's here is.
    fn held(mut self, at: &[Step]) -> Self {
        for spot in &mut self.spots {
            spot.at = [at, &spot.at].concat();
        }
        self
    }
}

/// Where part of what a function returns is from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Origin {
    /// It's a value of its own, which the function gives away.
    Own,
    /// It's part of the parameter that's this local, where `self` is a
    /// method's first, so it's borrowed from whatever that was given. Where
    /// in it is `None` if that isn't known.
    Param(usize, Option<Vec<Step>>),
}

/// Where each part of what a function returns is from. It has every part that
/// isn't `Copy`, apart from those in options that it isn't.
type Shape = BTreeSet<(Vec<Step>, Origin)>;

/// How many shapes one `return` can give, since each combination of what the
/// tags it depends on say is one.
const MAX_SHAPES: usize = 256;

/// What a function returns, some of which can be part of what it borrows,
/// which its body says, as `Checker::infer_lends` works out. Its callers
/// borrow that from what they gave the function, and own the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Lends {
    /// What it can return, each on some path. Only running it says which, so
    /// if there are several, it returns a tag too, which is the index of the
    /// one it was, as `Checker::tagged_type` says.
    shapes: BTreeSet<Shape>,
}

impl Lends {
    fn new(shape: Shape) -> Self {
        Self {
            shapes: BTreeSet::from([shape]),
        }
    }
    /// Only gives values of its own.
    pub(super) fn nothing() -> Self {
        Self::new(Shape::from([(vec![], Origin::Own)]))
    }
    /// What a method that returns `borrowing`, as `borrows` says, gives, where
    /// `count` is how many elements the tuple it returns has. `place` says
    /// where in `self` what's borrowed at some steps in it is, if that's
    /// known.
    fn declared(
        borrows: &Borrows,
        count: usize,
        place: impl Fn(&[Step]) -> Option<Vec<Step>>,
    ) -> Self {
        let borrowed = |at: Vec<Step>| {
            let place = place(&at);
            (at, Origin::Param(SELF, place))
        };
        Self::new(match borrows {
            Borrows::Whole => Shape::from([borrowed(vec![])]),
            Borrows::Elements(elements) => (0..count)
                .map(|index| match elements.contains(&index) {
                    true => borrowed(vec![Step::Field(index)]),
                    false => (vec![Step::Field(index)], Origin::Own),
                })
                .collect(),
        })
    }
    /// Records that it can return whatever `other` says too. A method that
    /// returns `borrowing`, if it's `declared`, never returns a tag, since a
    /// trait can say it does, so it only says where in `self` what it returns
    /// is if it's always there.
    fn join(&mut self, other: Self, declared: bool) {
        self.shapes.extend(other.shapes);
        if !declared || self.shapes.len() < 2 {
            return;
        }
        let mut origins: BTreeMap<Vec<Step>, Origin> = BTreeMap::new();
        for (at, origin) in std::mem::take(&mut self.shapes).into_iter().flatten() {
            origins
                .entry(at)
                .and_modify(|found| {
                    if *found != origin {
                        *found = Origin::Param(SELF, None);
                    }
                })
                .or_insert(origin);
        }
        *self = Self::new(origins.into_iter().collect());
    }
    /// Whether it returns a tag along with what it returns.
    pub(super) fn is_tagged(&self) -> bool {
        self.shapes.len() > 1
    }
    /// The tag for `shape`.
    fn tag(&self, shape: &Shape) -> usize {
        let found = self.shapes.iter().position(|other| other == shape);
        // It's only missing while it's being worked out.
        found.unwrap_or_default()
    }
}

/// A hidden local holding what a call gave, if only some of it might be its
/// own, as `Checker::mixed` says.
#[derive(Debug, Clone)]
pub(super) struct Mixed {
    /// Its type, which is `Checker::tagged_type` if it `is_tagged`.
    ty: Type,
    is_tagged: bool,
    /// For each tag, or only the first if there isn't one, which parts of
    /// what the call gave are its own, so they must be dropped.
    own: Vec<Vec<Vec<Step>>>,
}

impl Mixed {
    /// Where what the call gave is in the local.
    fn value(&self) -> &'static [Step] {
        match self.is_tagged {
            true => &[TAGGED_VALUE],
            false => &[],
        }
    }
    /// Where each part of the local that's its own is, along with its tag.
    fn pieces(&self) -> impl Iterator<Item = (usize, Vec<Step>)> + '_ {
        let own = self.own.iter().enumerate();
        own.flat_map(move |(tag, parts)| {
            parts
                .iter()
                .map(move |at| (tag, [self.value(), at].concat()))
        })
    }
}

/// What works out the tag for a returned value, by reading the tags of the
/// calls that gave it.
enum Decision {
    /// It's always this.
    Tag(usize),
    /// Which of these says depends on the tag in this local.
    Read(usize, Vec<Decision>),
}

/// Part of a returned value, for `Checker::decide`: which part it is, where
/// it's from, and when.
type Piece = (Vec<Step>, Origin, Vec<Tags>);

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
    /// If what was consumed might have been part of another local instead,
    /// when it was part of this one. Otherwise, it's still there.
    only: Option<Vec<Tags>>,
    /// Whether what was consumed only held it, along with something else.
    is_held: bool,
}

/// Where part of a local that was taken out of it was, and when it was, as
/// `Taken::only` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Gone {
    path: Vec<Step>,
    only: Option<Vec<Tags>>,
}

impl Gone {
    /// Whether it's all of what it was taken out of, on every path.
    fn is_everything(&self) -> bool {
        self.path.is_empty() && self.only.is_none()
    }
    /// Whether it could have been taken when the tag in `local` is `tag`.
    fn is_possible(&self, local: usize, tag: usize) -> bool {
        let when = When(self.only.clone());
        when.overlaps(&When(Some(vec![vec![(local, tag)]])))
    }
    /// Which part of what's at `path` was taken, if any of it was, which is
    /// all of it if what was taken held it.
    fn inside(&self, path: &[Step]) -> Option<Self> {
        let inside = match self.path.strip_prefix(path) {
            Some(inside) => inside.to_vec(),
            None if path.starts_with(&self.path) => vec![],
            None => return None,
        };
        Some(Self {
            path: inside,
            only: self.only.clone(),
        })
    }
}

impl Taken {
    /// The error for using `name`, which `owner` says is part of the local this
    /// was part of, after this was taken, on the paths `when` says.
    fn used(&self, name: String, owner: &Part, when: Consumption) -> CheckError {
        let by = self.by.clone();
        let part = self.shown.clone();
        let holds = !owner.at.is_empty();
        let overlap = match &owner.path {
            Path::Known(path) if self.is_held && path.starts_with(&self.path) => {
                return CheckError::UsedAfterWholeConsumed {
                    name,
                    whole: part,
                    by: Some(by),
                    when,
                };
            }
            _ if self.is_held => Overlap::Unknown,
            Path::Known(_) if holds => Overlap::Holds,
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
            Path::Unknown(_) | Path::Held => Overlap::Unknown,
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
pub(super) fn taken_paths(flow: &Flow, local: usize) -> Vec<Gone> {
    flow.taken
        .get(&local)
        .into_iter()
        .flatten()
        .map(|taken| Gone {
            path: taken.path.clone(),
            only: taken.only.clone(),
        })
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
        for (local, theirs) in other.parts {
            self.join_parts(local, theirs);
        }
        self
    }
    /// Records that `local` is part of what `theirs` says on another path to
    /// here. If that's different, it might be part of any of them, so what
    /// ends one ends it, and which it is isn't known.
    fn join_parts(&mut self, local: usize, theirs: Vec<Part>) {
        let ours = match self.parts.entry(local) {
            Entry::Vacant(entry) => {
                entry.insert(theirs);
                return;
            }
            Entry::Occupied(entry) => entry.into_mut(),
        };
        let is_same = same_parts(ours, &theirs);
        for ours in &mut *ours {
            let theirs = theirs.iter().find(|theirs| ours.is_same(theirs));
            let theirs = theirs.and_then(|theirs| theirs.ended.clone());
            ours.ended = match (ours.ended.take(), theirs) {
                (Some(ours), Some(_)) if ours.when != Consumption::Always => Some(ours),
                (Some(_), Some(theirs)) => Some(theirs),
                (ours, theirs) => ours.or(theirs).map(|ended| Consumed {
                    when: ended.when.sometimes(),
                    ..ended
                }),
            };
        }
        for ours in &mut *ours {
            let mut theirs = theirs.iter().filter(|theirs| ours.is_same(theirs));
            if theirs.any(|theirs| theirs.kept_in != ours.kept_in) {
                ours.kept_in = None;
            }
        }
        if is_same {
            return;
        }
        for mut part in theirs {
            if let Some(ended) = &mut part.ended {
                ended.when = ended.when.sometimes();
            }
            add_part(ours, part);
        }
        for part in ours {
            part.when = When(None);
        }
    }
    /// What a loop that starts with this starts each run with, given what
    /// each run ends with in `repeats`, for the locals before `first_local`,
    /// which are declared outside it, or `None` if that's the same. `entered`
    /// is this once what must be dropped before the loop has been, as
    /// `Checker::meeting_drops` says.
    fn repeated(&self, mut entered: Self, repeats: Vec<Self>, first_local: usize) -> Option<Self> {
        let earlier = Consumption::EarlierRun;
        for (local, consumed) in &mut entered.consumed {
            if !self.consumed.contains_key(local) {
                consumed.when = earlier;
            }
        }
        for (local, taken) in &mut entered.taken {
            let before = taken_paths(self, *local);
            for taken in taken {
                if !before.iter().any(|gone| gone.path == taken.path) {
                    taken.when = earlier;
                }
            }
        }
        for flow in repeats {
            for (local, consumed) in flow.consumed {
                if local < first_local {
                    let why = consumed.why;
                    let consumed = Consumed { why, when: earlier };
                    entered.consumed.entry(local).or_insert(consumed);
                }
            }
            for (local, mut parts) in flow.parts {
                if local < first_local && self.parts.contains_key(&local) {
                    // What's declared inside the loop is gone when it runs
                    // again, and it's a different local each time its block
                    // is checked.
                    for part in parts.iter_mut().filter(|part| part.of >= first_local) {
                        part.of = GONE;
                    }
                    entered.join_parts(local, parts);
                }
            }
        }
        for (local, before) in &self.parts {
            let parts = entered.parts.get_mut(local).into_iter().flatten();
            for part in parts {
                let was = |before: &Part| before.ended.is_some() && before.is_same(part);
                if !before.iter().any(was)
                    && let Some(ended) = &mut part.ended
                {
                    ended.when = earlier;
                }
            }
        }
        let same_taken = self
            .taken
            .keys()
            .chain(entered.taken.keys())
            .all(|local| taken_paths(self, *local) == taken_paths(&entered, *local));
        let same = same_taken
            && self.consumed.len() == entered.consumed.len()
            && self.parts.iter().all(|(local, parts)| {
                let entered = &entered.parts[local];
                let ended =
                    |parts: &[Part]| parts.iter().filter(|part| part.ended.is_some()).count();
                let kept_in =
                    |parts: &[Part]| parts.iter().filter(|part| part.kept_in.is_some()).count();
                same_parts(parts, entered)
                    && ended(parts) == ended(entered)
                    && kept_in(parts) == kept_in(entered)
            });
        (!same).then_some(entered)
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
        let mut usable = vec![];
        let mut ended = vec![];
        for (&local, parts) in &mut self.parts {
            // Only what's part of it ends if the value has other parts.
            let is_mixed = parts.iter().any(|part| !part.at.is_empty());
            for part in parts.iter_mut().filter(|part| part.of == whole) {
                let why = why(part.whole.clone());
                let consumed = Consumed { why, when };
                if !is_mixed {
                    ended.push((local, consumed));
                    break;
                }
                if part.ended.is_none() && !self.consumed.contains_key(&local) {
                    usable.push((local, whole));
                }
                if part
                    .ended
                    .as_ref()
                    .is_none_or(|earlier| earlier.when != Consumption::Always)
                {
                    part.ended = Some(consumed);
                }
            }
        }
        for (local, consumed) in ended {
            if !self.consumed.contains_key(&local) {
                usable.push((local, whole));
            }
            self.end(local, consumed);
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
/// has one for each place it might be in each.
fn add_part(parts: &mut Vec<Part>, part: Part) {
    match parts.iter_mut().find(|other| other.is_same(&part)) {
        Some(other) => {
            other.when = other.when.clone().or(part.when);
            other.ended = other.ended.take().or(part.ended);
            if other.kept_in != part.kept_in {
                other.kept_in = None;
            }
        }
        None => parts.push(part),
    }
}

/// Whether `a` and `b` say that a value might be part of the same places, at
/// the same times.
fn same_parts(a: &[Part], b: &[Part]) -> bool {
    let matches = |a: &Part| b.iter().any(|b| a.is_same(b) && a.when == b.when);
    a.len() == b.len() && a.iter().all(matches)
}

/// One of `parts` that holds something another does too, at the same time, if
/// any do, so consuming all of them would consume it twice.
fn held_twice(parts: &[Part]) -> Option<&Part> {
    parts.iter().enumerate().find_map(|(index, part)| {
        let twice = parts[..index].iter().any(|other| {
            other.of == part.of
                && other.path.overlaps_path(&part.path)
                && other.when.overlaps(&part.when)
        });
        twice.then_some(part)
    })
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

/// Adds the values that `stmts` return with only conditions before them to
/// `early`, returning how running `stmts` can go. If `is_tail`, they end a
/// function's body, so the value they end with is returned too.
fn early_returns<'b>(stmts: &'b [Stmt], is_tail: bool, early: &mut Vec<&'b Expr>) -> Leading {
    for (index, stmt) in stmts.iter().enumerate() {
        let is_tail = is_tail && index + 1 == stmts.len();
        match &stmt.kind {
            StmtKind::Expr(expr) => match early_return(expr, is_tail, early) {
                Leading::Clean => {}
                leading => return leading,
            },
            // Its `else` block never finishes, so only its condition runs
            // before what comes after it.
            StmtKind::Require { cond, else_block } if !cond.value().has_control() => {
                early_returns(else_block, false, early);
            }
            _ => return Leading::Dirty,
        }
    }
    Leading::Clean
}

/// Adds what `expr`, which is on its own line, returns, like
/// `early_returns`, where a function returns its value if `is_tail`.
fn early_return<'b>(expr: &'b Expr, is_tail: bool, early: &mut Vec<&'b Expr>) -> Leading {
    match &expr.kind {
        ExprKind::Return(None) => Leading::Ends,
        ExprKind::Return(Some(value)) => match branching(value) {
            // It returns even if none of its blocks do.
            Some(value) => match early_return(value, true, early) {
                Leading::Dirty => Leading::Dirty,
                Leading::Ends | Leading::Clean => Leading::Ends,
            },
            None => {
                early.push(value);
                Leading::Ends
            }
        },
        // Nothing in a condition but another block could change anything.
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } if !cond.value().has_control() => {
            let then = early_returns(then_block, is_tail, early);
            let otherwise = match else_block {
                Some(block) => early_returns(block, is_tail, early),
                None => Leading::Clean,
            };
            match (then, otherwise) {
                (Leading::Dirty, _) | (_, Leading::Dirty) => Leading::Dirty,
                (Leading::Ends, Leading::Ends) => Leading::Ends,
                _ => Leading::Clean,
            }
        }
        ExprKind::Paren(_) if let Some(value) = branching(expr) => {
            early_return(value, is_tail, early)
        }
        _ if is_tail && !expr.is_control() => {
            early.push(expr);
            Leading::Ends
        }
        _ => Leading::Dirty,
    }
}

/// Adds the values of everything `stmts` return to `all`, or `None` for a
/// `return` without a value. If `is_tail`, they end a function's body, so the
/// value they end with is returned too. Functions declared in them return from
/// themselves.
fn all_returns<'b>(stmts: &'b [Stmt], is_tail: bool, all: &mut Vec<Option<&'b Expr>>) {
    for (index, stmt) in stmts.iter().enumerate() {
        match &stmt.kind {
            StmtKind::Expr(expr) if is_tail && index + 1 == stmts.len() => tail_returns(expr, all),
            StmtKind::Expr(value)
            | StmtKind::Decl { value, .. }
            | StmtKind::Destructure { value, .. } => returns_in(value, all),
            StmtKind::Require { cond, else_block } => {
                returns_in(cond.value(), all);
                all_returns(else_block, false, all);
            }
            _ => {}
        }
    }
}

/// Adds what returning `expr` returns to `all`, along with any `return`s in it:
/// its value, or those of its blocks if it's an `if` or `match`.
fn tail_returns<'b>(expr: &'b Expr, all: &mut Vec<Option<&'b Expr>>) {
    let branching = branching(expr);
    for inside in branching.unwrap_or(expr).inside() {
        match inside {
            Inside::Expr(expr) => returns_in(expr, all),
            Inside::Block(block) => all_returns(block, branching.is_some(), all),
        }
    }
    if let ExprKind::Return(value) = &expr.kind {
        returned_by(value.as_deref(), all);
    } else if branching.is_none() {
        all.push(Some(expr));
    }
}

/// Adds the values of the `return`s anywhere in `expr` to `all`.
fn returns_in<'b>(expr: &'b Expr, all: &mut Vec<Option<&'b Expr>>) {
    if let ExprKind::Return(value) = &expr.kind {
        return returned_by(value.as_deref(), all);
    }
    for inside in expr.inside() {
        match inside {
            Inside::Expr(expr) => returns_in(expr, all),
            Inside::Block(block) => all_returns(block, false, all),
        }
    }
}

/// Adds what a `return` of `value` returns to `all`.
fn returned_by<'b>(value: Option<&'b Expr>, all: &mut Vec<Option<&'b Expr>>) {
    match value {
        Some(value) => tail_returns(value, all),
        None => all.push(None),
    }
}

/// What drops `value`, of the type with `id`.
pub(super) fn drop_stmt(value: ir::Expr, ty: usize) -> ir::Stmt {
    ir::Stmt::Expr(ir::Expr::Drop {
        value: Box::new(value),
        ty,
    })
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
        ExprKind::Assume(value) => format!("{}{}", shown(value), ast::ASSUME_SYMBOL),
        ExprKind::Call {
            callee,
            args: given,
        } => format!("{callee}{}", args(given)),
        ExprKind::Construct(_) => "Self { ... }".to_string(),
        ExprKind::Tuple(_) => "(...)".to_string(),
        ExprKind::Array(_) => "[...]".to_string(),
        ExprKind::If { .. } => "if ... { ... }".to_string(),
        ExprKind::Match { .. } => "match ... { ... }".to_string(),
        _ => "...".to_string(),
    }
}

/// Puts `drops` before each statement in `stmts`, the block of a loop, that
/// `leaves` says ends a run of it, such as each `break` that leaves it, in
/// the order they're written, taking them from the start of `drops`, as
/// `Checker::end_loop` gives them.
pub(super) fn drop_before(
    stmts: &mut Vec<ir::Stmt>,
    leaves: &impl Fn(&ir::Stmt) -> bool,
    drops: &mut std::vec::IntoIter<Vec<ir::Stmt>>,
) {
    let mut at = 0;
    while at < stmts.len() {
        if leaves(&stmts[at]) {
            let dropped = drops.next().unwrap_or_default();
            let count = dropped.len();
            stmts.splice(at..at, dropped);
            at += count + 1;
            continue;
        }
        drop_before_inside(stmts[at].inside_mut(), leaves, drops);
        at += 1;
    }
}

/// Does what `drop_before` does for the blocks in `inside`, including those
/// in expressions, in the order they run.
fn drop_before_inside(
    inside: Vec<ir::InsideMut<'_>>,
    leaves: &impl Fn(&ir::Stmt) -> bool,
    drops: &mut std::vec::IntoIter<Vec<ir::Stmt>>,
) {
    for inside in inside {
        match inside {
            ir::InsideMut::Expr(expr) => drop_before_inside(expr.inside_mut(), leaves, drops),
            ir::InsideMut::Block(block) => drop_before(block, leaves, drops),
        }
    }
}

/// How each run of a loop's block ends, as `Checker::end_loop` says.
pub(super) enum Looped {
    /// Runs after the first start with something else consumed, or something
    /// part of something else, so its block must be checked again, starting
    /// with `flow`, which is so for every run once `drops` have run before
    /// it.
    Again { flow: Flow, drops: Vec<ir::Stmt> },
    /// Every run starts the same, once what's dropped at the end of each has
    /// been.
    Done {
        /// What must be dropped before each `break` that leaves it, in the
        /// order they're written.
        breaks: Vec<Vec<ir::Stmt>>,
        /// What must be dropped before each `continue` that starts it again,
        /// in the order they're written, then at the end of its block, if
        /// that finishes.
        repeats: Vec<Vec<ir::Stmt>>,
    },
}

/// What's known before something is checked, to check it again, as
/// `Checker::checkpoint` says.
pub(super) struct Checkpoint<'a> {
    function: Option<FnContext<'a>>,
    functions: usize,
    callees: usize,
    evaluated_never: bool,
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
            ExprKind::MethodCall { .. }
            | ExprKind::Assume(_)
            | ExprKind::Call { .. }
            | ExprKind::Tuple(_)
            | ExprKind::Array(_)
            | ExprKind::Construct(_)
            | ExprKind::If { .. }
            | ExprKind::Match { .. } => {
                let key = (self.cx.file, expr.span);
                return self.projections.get(&key).cloned().flatten();
            }
            // A tuple with one element is written like a value in brackets.
            ExprKind::Paren(value) => {
                return match self.projections.get(&(self.cx.file, expr.span)) {
                    Some(place) => place.clone(),
                    None => self.place(value),
                };
            }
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
            Some(parts) => parts.iter().filter_map(|part| part.then(path)).collect(),
            None => vec![Part {
                of: local,
                whole: name.to_string(),
                path: path.clone(),
                when: When::always(),
                at: vec![],
                ended: None,
                kept_in: None,
            }],
        }
    }
    /// Each local that what's at `place` might be part of, as `whole_of`
    /// says, which is empty if it's only part of top-level values.
    fn owners(&self, place: &Place) -> Vec<Part> {
        let mut owners = vec![];
        for spot in &place.spots {
            if let Root::Local { local, name } = &spot.root {
                for part in self.whole_of(*local, name, &spot.path) {
                    let when = spot.when.and(&part.when);
                    let at = [&spot.at[..], &part.at].concat();
                    add_part(&mut owners, Part { when, at, ..part });
                }
            }
        }
        owners
    }
    /// Why what's at `place` can't be consumed, if any of it might be part of
    /// a value that's borrowed, along with what that's called.
    fn borrowed(&self, place: &Place) -> Option<(String, Borrowed)> {
        place.spots.iter().find_map(|spot| match &spot.root {
            Root::Local { local, name } => {
                let function = self.cx.current_fn.as_ref()?;
                let borrowed = &function.borrowed;
                let because = borrowed.get(local).copied().or_else(|| {
                    let owners = self.whole_of(*local, name, &spot.path);
                    let is_borrowed = |owner: &Part| borrowed.contains_key(&owner.of);
                    owners.iter().any(is_borrowed).then_some(Borrowed::Part)
                });
                Some((name.clone(), because?))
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
        place.spots.iter().find_map(|spot| match &spot.root {
            Root::Local { local, name: whole } => self.ended(*local, (whole, &spot.path), name),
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
            let held = |taken: &Taken| {
                let mut parts = parts.into_iter().flatten();
                parts.any(|part| {
                    let path = part.path.steps();
                    copying_out
                        && part.of == owner.of
                        && path.is_none_or(|steps| steps.starts_with(&taken.path))
                })
            };
            if let Some(ended) = &owner.ended
                && !copying_out
            {
                // What ended is only part of what's being used.
                if !owner.at.is_empty()
                    && let Ended::Whole {
                        whole,
                        by: Some(by),
                    } = &ended.why
                {
                    return Some(CheckError::UsedAfterPartConsumed {
                        name: name.to_string(),
                        part: whole.clone(),
                        by: by.clone(),
                        when: ended.when,
                        overlap: Overlap::Holds,
                    });
                }
                return Some(ended.used(name.to_string(), ended.when));
            }
            let taken = function.flow.taken.get(&owner.of)?;
            let taken = taken
                .iter()
                .find(|taken| owner.path.overlaps(&taken.path) && !held(taken))?;
            Some(taken.used(name.to_string(), owner, taken.when))
        })
    }
    /// Consumes `moved` with what's shown as `by`, such as
    /// `` `List<Int>.append` ``, which must own it. Returns the parts of it
    /// that consuming it ended, along with the local, for whatever keeps
    /// them, as `keep_parts` says. If it's only part of a local, they're
    /// those known to be in it, as `taken_with` says.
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
        // What's left of its local once it's taken out couldn't be dropped.
        for owner in &owners {
            let (name, whole) = (moved.shown.clone(), owner.whole.clone());
            let error = match &owner.path {
                Path::Known(_) => continue,
                Path::Unknown(by) => {
                    let by = by.clone();
                    CheckError::ConsumedUnplaced { name, whole, by }
                }
                Path::Held => CheckError::ConsumedHolder { name, whole },
            };
            self.error(moved.span, error);
            return vec![];
        }
        // Nor could the ones it isn't part of.
        let known = owners.iter().all(|owner| owner.when.0.is_some());
        if owners.len() > 1 && !known {
            let mut wholes: Vec<_> = owners.into_iter().map(|owner| owner.whole).collect();
            wholes.dedup();
            let name = moved.shown;
            self.error(moved.span, CheckError::ConsumedEither { name, wholes });
            return vec![];
        }
        if let Some(twice) = held_twice(&owners) {
            let (name, whole) = (moved.shown, twice.whole.clone());
            self.error(moved.span, CheckError::ConsumedTwice { name, whole });
            return vec![];
        }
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
            .spots
            .iter()
            .filter_map(|spot| match &spot.root {
                Root::Local { local, .. } if flow.parts.contains_key(local) => {
                    Some((*local, spot.path == Path::WHOLE))
                }
                _ => None,
            })
            .collect();
        let several = owners.len() > 1;
        let is_whole = |owner: &Part| owner.path == Path::WHOLE && owner.at.is_empty();
        let all = owners.iter().all(is_whole) && parts.iter().all(|(_, all)| *all);
        if several || !all {
            // If it might be part of any of several, each is only consumed
            // when it's that one it's part of, and still has it otherwise.
            let mut ended = vec![];
            for mut owner in owners {
                if !several {
                    owner.when = When::always();
                    if owner.at.is_empty() {
                        ended = self.taken_with(&owner);
                    }
                }
                self.take(owner, &moved.shown, moved.span, by);
            }
            // A part taken out of its local is gone, along with what it
            // holds, while one that has part of it taken out still holds
            // the rest.
            for (local, _) in parts.into_iter().filter(|(_, all)| *all) {
                let flow = &mut self.function().flow;
                flow.consumed.insert(local, consumed.clone());
            }
            return ended;
        }
        let Some(owner) = owners.pop() else {
            return vec![];
        };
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
    /// The parts of the local that `taken` is part of that go with it when
    /// it's taken out of that, along with the local, for whatever keeps them:
    /// those that can still be used, which a call that kept them put where
    /// `taken` is, as in `lists = inserted!!`, where `inserted` is what
    /// `insert` gave. Where they are in it isn't known.
    fn taken_with(&mut self, taken: &Part) -> Vec<(usize, usize)> {
        let Some(steps) = taken.path.steps() else {
            return vec![];
        };
        let Some(function) = &self.cx.current_fn else {
            return vec![];
        };
        let flow = &function.flow;
        let mut found = vec![];
        for (&local, parts) in &flow.parts {
            let mut of = parts.iter().filter(|part| part.of == taken.of).peekable();
            let goes = of.peek().is_some()
                && of.all(|part| {
                    let kept_in = part.kept_in.as_ref();
                    part.ended.is_none()
                        && part.at.is_empty()
                        && kept_in
                            .is_some_and(|(keeps, ty)| self.holds_at(keeps, ty.as_ref(), steps))
                });
            if goes && !flow.consumed.contains_key(&local) {
                found.push((local, taken.of));
            }
        }
        // They're in whatever holds it now, but not where they were kept.
        let flow = &mut self.function().flow;
        for (local, of) in &found {
            let parts = flow.parts.get_mut(local).into_iter().flatten();
            for part in parts.filter(|part| part.of == *of) {
                part.kept_in = None;
            }
        }
        found
    }
    /// Records that what's part of `owner`, which is shown as `shown`, written
    /// at `span`, was consumed by what `by` shows, leaving the rest of that
    /// local there, which it still drops, as it does all of it unless `owner`
    /// says it was part of it. Only the file declaring a type that implements
    /// `Drop` itself can take its values apart, since that stops them being
    /// dropped as it says.
    fn take(&mut self, owner: Part, shown: &str, span: Span, by: &str) {
        let Path::Known(path) = owner.path else {
            return;
        };
        // It can't be used, which has been reported.
        if owner.of == GONE {
            return;
        }
        // Only parts of what a call gave might be its own, which are dropped
        // on their own, so what holds them never is.
        let function = self.function();
        let piece = function.mixed.get(&owner.of).and_then(|mixed| {
            let mut pieces = mixed.pieces().map(|(_, piece)| piece);
            pieces.find(|piece| path.starts_with(piece))
        });
        let (piece, inside) = path.split_at(piece.map_or(0, |piece| piece.len()));
        let ty = function.locals[owner.of].clone();
        if let Some(ty) = ty.and_then(|ty| self.type_at(ty, piece))
            && let Some(ty) = self.drops_itself(ty, inside)
        {
            let name = shown.to_string();
            self.error(span, CheckError::TakenApart { name, ty });
            return;
        }
        let is_always = owner.when.is_always();
        let taken = Taken {
            path,
            shown: shown.to_string(),
            by: by.to_string(),
            when: match is_always {
                true => Consumption::Always,
                false => Consumption::Sometimes,
            },
            only: owner.when.0.filter(|_| !is_always),
            is_held: !owner.at.is_empty(),
        };
        let all = self.function().flow.taken.entry(owner.of).or_default();
        // It can be taken in more than one way, as long as only one of them
        // ever happens.
        match all.iter_mut().find(|other| other.path == taken.path) {
            Some(other) => {
                let either = When(other.only.take()).or(When(taken.only));
                other.only = either.0;
            }
            None => all.push(taken),
        }
    }
    /// The type of what's at `steps` in a value of `ty`, if it's known.
    fn type_at(&mut self, ty: Type, steps: &[Step]) -> Option<Type> {
        steps.iter().try_fold(ty, |ty, step| match *step {
            Step::Field(index) => self.field_type(&ty, index, Span::default()),
            Step::Option(index) => self.option_type(&ty, index, Span::default()),
        })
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
            ty = self.type_at(ty, &[*step])?;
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
            // The parts of one with several each end on their own.
            let is_mixed = parts.iter().any(|part| !part.at.is_empty());
            if !is_mixed {
                if parts.iter().any(|part| part.of != of && gone(part)) {
                    continue;
                }
                flow.consumed.remove(&kept_part);
            }
            for mut part in std::mem::take(parts) {
                if part.of == of {
                    part.ended = None;
                    part.of = local;
                    part.whole = name.to_string();
                    if !kept.moved {
                        part.path = Path::Unknown(kept.by.clone());
                        part.kept_in = Some((kept.keeps.clone(), kept.ty.clone()));
                    }
                }
                add_part(parts, part);
            }
        }
    }
    /// Works out which `consuming fn`s keep all of `self` without saying so,
    /// as `body_keeps` says, such as `List`'s `remove`, whose `same` is
    /// `self`, and `removeLast`, which gives what `remove` does. Each one
    /// found can let others be found. Then, for a `consuming fn` that says it
    /// returns `keeping` a choice, works out where in its options' values,
    /// where its body says, as in `insert`, whose `same` holds `self` as its
    /// `list`. The functions are those in `pending`, whose bodies haven't been
    /// checked yet, though what they lend must be known.
    pub(super) fn infer_keeping(&mut self, pending: &[(usize, Pending<'a>)]) {
        let methods: Vec<_> = pending
            .iter()
            .filter_map(|(file, pending)| match pending {
                Pending::Fn {
                    index,
                    body,
                    kind: FnKind::Method(Some(owner)),
                    ..
                } => Some((*index, (*file, *body), owner.clone())),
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
    /// What each `return` in `body`, which is in `file`, and the value it ends
    /// with, for a `consuming fn` that returns `returns`, keeps of `self`,
    /// whose type is `owner`. Only a `return`
    /// with nothing but conditions before it counts, since nothing can have
    /// changed `self` before it, as anything else could, such as code using
    /// pointers freeing part of it. A condition only borrows `self`, or
    /// consumes it, after which it can't be returned.
    fn body_returned(
        &mut self,
        (file, body): (usize, &[Stmt]),
        owner: &Type,
        returns: Option<&Type>,
    ) -> Vec<Returned> {
        // What a function that returns `Unit` ends with isn't used.
        let has_tail = returns != Some(&self.std_type("Unit"));
        let mut early = vec![];
        early_returns(body, has_tail, &mut early);
        let mut all = vec![];
        all_returns(body, has_tail, &mut all);
        // What never finishes never returns anything.
        let finishes = |value: &Option<&Expr>| {
            value.is_none_or(|value| !self.never_tails.contains(&(file, value.span)))
        };
        all.retain(finishes);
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
                if let Some(ty) = self.keeps_self(receiver, owner) {
                    return self.kept_return(&ty, method, None);
                }
                self.lent_return(receiver, method, owner)
            }
            ExprKind::Assume(value) => self.lent_return(value, ast::ASSUME_FUNCTION.1, owner),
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
    /// What calling `method`, which borrows what it's called on, on `value`
    /// gives, if `value` is a call that keeps all of `self`, whose type is
    /// `owner`, and `method` gives what's where that keeps it, as in
    /// `self.insert(element, at: 0).assumeOk()`.
    fn lent_return(&mut self, value: &Expr, method: &str, owner: &Type) -> Option<Type> {
        let (receiver, called) = match &value.kind {
            ExprKind::Paren(value) => return self.lent_return(value, method, owner),
            ExprKind::MethodCall {
                receiver, method, ..
            } => (receiver, method),
            _ => return None,
        };
        let ty = self.keeps_self(receiver, owner)?;
        let keeps = self.called_keeps(&ty, called)?;
        let [called] = &self.declared_methods(&ty, called, false)[..] else {
            return None;
        };
        let kept = self.signature_of(called, Span::default()).returns?;
        let [method] = &self.declared_methods(&kept, method, false)[..] else {
            return None;
        };
        let steps = self.lent_steps(method.index)?;
        if !self.holds_at(&keeps, Some(&kept), &steps) {
            return None;
        }
        self.signature_of(method, Span::default()).returns
    }
    /// Where in `self` what the method at `index` in `functions` gives is, if
    /// it borrows `self`, and always gives what's at the same place in it.
    fn lent_steps(&self, index: usize) -> Option<Vec<Step>> {
        let lends = self.lends_of(index);
        if lends.is_tagged() {
            return None;
        }
        let shape: Vec<_> = lends.shapes.into_iter().next()?.into_iter().collect();
        match &shape[..] {
            [(at, Origin::Param(SELF, Some(steps)))] if at.is_empty() => Some(steps.clone()),
            _ => None,
        }
    }
    /// Whether what's at `steps` in a value of type `ty` that keeps
    /// everything as `keeps` says holds it, when it's there, like `holder`.
    fn holds_at(&self, keeps: &Keeps, ty: Option<&Type>, steps: &[Step]) -> bool {
        let Some((step, inside)) = steps.split_first() else {
            return self.holds_all(keeps, ty);
        };
        match (step, keeps) {
            // A choice is only the value of its option.
            (Step::Option(_), Keeps::Whole) => self.holds_at(&Keeps::Whole, None, inside),
            (Step::Option(index), Keeps::Options(options)) => {
                let value = ty
                    .and_then(|ty| self.options(ty.id)?.get(*index))
                    .and_then(|option| option.ty.as_ref());
                let place = options.iter().find(|(kept, _)| kept == index);
                place.is_some_and(|(_, place)| self.holds_at(place, value, inside))
            }
            (Step::Field(index), Keeps::Element(kept)) if index == kept => {
                self.holds_at(&Keeps::Whole, None, inside)
            }
            _ => false,
        }
    }
    /// Records what the call at `span`, which has just been checked, keeps,
    /// if it called the method at `index` in `functions`, which borrows
    /// `receiver`, and that gave what's where `receiver` keeps what it
    /// consumed. If `receiver` was stashed, the local it's in holds that,
    /// until this is taken out of it.
    pub(super) fn keep_lent(&mut self, receiver: &Expr, index: usize, span: Span) {
        let Some(mut kept) = self.kept_call(receiver) else {
            return;
        };
        let Some(steps) = self.lent_steps(index) else {
            return;
        };
        if self.cx.current_fn.is_none() || !self.holds_at(&kept.keeps, kept.ty.as_ref(), &steps) {
            return;
        }
        if let Some(&local) = self.function().stashed.get(&receiver.span) {
            self.keep_parts(kept.clone(), local, &shown(receiver));
            for (_, of) in &mut kept.parts {
                *of = local;
            }
        }
        let kept = kept.called(Keeps::Whole, None);
        self.kept_calls.insert((self.cx.file, span), kept);
    }
    /// Whether `expr`, which has just been checked, keeps all of what a call
    /// consumed, as `kept` says, and can be taken out of the new value it's
    /// part of, as in `list.insert(1, at: 0)!!`.
    pub(super) fn takes_kept(&mut self, expr: &Expr) -> bool {
        if self.kept(expr).is_none() {
            return false;
        }
        let Some(place) = self.place(expr) else {
            return false;
        };
        let [owner] = &self.owners(&place)[..] else {
            return false;
        };
        let function = self.function();
        let ty = function.locals[owner.of].clone();
        let is_new = function.stashed.values().any(|local| *local == owner.of);
        let (Some(ty), Some(steps)) = (ty, owner.path.steps()) else {
            return false;
        };
        is_new && owner.at.is_empty() && self.drops_itself(ty, steps).is_none()
    }
    /// What `expr`, which has just been checked, keeps all of, if it's a
    /// call to a `consuming fn` that returns `keeping` whatever it returns,
    /// or an element of a tuple one returns that's `keeping`, or a call that
    /// gives where one keeps it, as `keep_lent` says.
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
            self.keep_parts(kept.called(Keeps::Whole, None), local, name);
        }
    }
    /// What `expr`, which has just been checked, keeps, if it's a call to a
    /// `consuming fn` that returns `keeping`, or to a method that gives where
    /// one keeps it, as `keep_lent` says.
    pub(super) fn kept_call(&self, expr: &Expr) -> Option<Kept> {
        match &expr.kind {
            ExprKind::Paren(value) => self.kept_call(value),
            ExprKind::MethodCall { .. } | ExprKind::Assume(_) => {
                self.kept_calls.get(&(self.cx.file, expr.span)).cloned()
            }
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
        match is_whole(expr) {
            true => Some(Kept::new(parts, by.to_string())),
            false => self
                .kept(expr)
                .or_else(|| (!parts.is_empty()).then(|| Kept::new(parts, by.to_string()))),
        }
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
    /// Checks the arguments of a call to a `consuming fn` on `receiver`, which
    /// it consumes once they've been evaluated, with `check`, so they can't
    /// give what it's called on a new value in the meantime.
    pub(super) fn receiving<T>(
        &mut self,
        receiver: Option<&Move>,
        check: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let Some(receiver) = receiver.filter(|_| self.cx.current_fn.is_some()) else {
            return check(self);
        };
        let owners = self.owners(&receiver.place);
        let receivers = &mut self.function().receivers;
        let count = receivers.len();
        receivers.extend(owners.into_iter().map(|owner| owner.of));
        let checked = check(self);
        self.function().receivers.truncate(count);
        checked
    }
    /// Whether something that's being evaluated around the code being checked
    /// is going to use the value that `local` has now.
    pub(super) fn is_pending(&mut self, local: usize) -> bool {
        self.lent_overlaps(local, &Path::WHOLE) || self.function().receivers.contains(&local)
    }
    /// Keeps the value of an operand, of type `ty`, which compiles to
    /// `lowered`, in a local while the operands after it are evaluated, if
    /// `later`, which says whether any of those can run statements, as
    /// `Expr::has_control` says. So they can't change it, and if they leave
    /// without finishing, such as with a `return`, it's dropped, if what it's
    /// an operand of `owns` it. That's until `settle` is called with the locals
    /// this adds to `kept`, once they've all been evaluated.
    pub(super) fn keep_operand(
        &mut self,
        (lowered, ty): (ir::Expr, Option<&Type>),
        owns: bool,
        later: bool,
        kept: &mut Vec<usize>,
    ) -> ir::Expr {
        let is_constant = matches!(
            lowered,
            ir::Expr::Int { .. } | ir::Expr::Bool(_) | ir::Expr::Tag { .. } | ir::Expr::Error
        );
        let Some(ty) = ty.filter(|_| later && !is_constant) else {
            return lowered;
        };
        let owns = owns && !self.is_copy(ty);
        let local = self.push_local(Some(ty.clone()));
        if owns {
            let function = self.function();
            let scope = function.statement_scope;
            function.drops[scope].push(local);
            kept.push(local);
        }
        ir::Expr::Stash {
            local,
            value: Box::new(lowered),
        }
    }
    /// Gives away what's in each of `kept`, which `keep_operand` kept, to what
    /// it's an operand of.
    pub(super) fn settle(&mut self, kept: Vec<usize>) {
        for local in kept {
            let consumed = Consumed::always(Ended::Consumed(String::new()));
            self.function().flow.consumed.insert(local, consumed);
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
            .and_then(|place| place.spots.into_iter().next());
        let Some(Spot {
            root: Root::Local { local, name },
            path,
            ..
        }) = root
        else {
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
                    let used = (owner.clone(), name.to_string(), span);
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
            match checker.member(&ty, field)? {
                Member::Field(index) => checker.field_type(&ty, index, receiver.span),
                Member::Value(_) => Some(checker.std_type("IntU")),
                Member::Method => None,
            }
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
    /// `let`s, or if it's borrowed. Otherwise, a `var` can be changed, so it
    /// needs a value of its own, and takes what it binds out of the value
    /// instead, consuming it, as `var name = value` does, unless it's `Copy`.
    /// Nothing else has a new value, without a place, so what's bound from
    /// that is already theirs.
    fn bind_pattern(
        &mut self,
        place: Option<Place>,
        bound: Vec<(usize, Path)>,
        bindings: &[(&str, Mutability, Span)],
    ) {
        let (lets, vars): (Vec<_>, Vec<_>) =
            bound
                .into_iter()
                .zip(bindings)
                .partition(|((local, inner), (_, mutability, _))| {
                    if *mutability == Mutability::Let {
                        return true;
                    }
                    let bound = place.clone().map(|place| place.then(inner));
                    let borrows = bound.is_some_and(|bound| self.borrowed(&bound).is_some());
                    if borrows {
                        self.only_borrows(*local);
                    }
                    borrows
                });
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
        // Part of a part of a local is part of that local.
        let owners = self.owners(&place);
        let function = self.function();
        for (local, inner) in bound {
            let parts = owners.iter().filter_map(|owner| owner.then(&inner));
            function.flow.parts.insert(local, parts.collect());
        }
    }
    /// Records that `local` is a `var` that was given something borrowed, so
    /// it only ever borrows, as `borrow_again` says, whatever it's given.
    pub(super) fn only_borrows(&mut self, local: usize) {
        self.function().borrowed.insert(local, Borrowed::Part);
    }
    /// Gives `local`, a `var` that borrows, as `decl_type` says, a new value,
    /// `value`, which has just been checked, is of type `ty`, and compiles to
    /// `lowered`, returning what that compiles to then. It's part of whatever
    /// `value` is part of instead, without consuming that. A new value is
    /// kept in a local of its own, as `stash` says, so it's dropped when this
    /// scope ends, after which the `var` can't be used.
    pub(super) fn borrow_again(
        &mut self,
        local: usize,
        value: &Expr,
        ty: Option<&Type>,
        lowered: ir::Expr,
    ) -> ir::Expr {
        let lowered = self.stash(value, ty, lowered);
        let owners = match self.place(value) {
            Some(place) => self.owners(&place),
            None => vec![],
        };
        // In a loop, the tags that say which it's part of could be from
        // different runs, so that isn't tracked.
        let parts = owners.into_iter().map(|part| Part {
            when: When(None),
            ..part
        });
        let parts = parts.collect();
        self.reassign(local);
        self.function().flow.parts.insert(local, parts);
        lowered
    }
    /// Gives `value`, which has just been checked and is of type `ty`, to
    /// something that's being built, which is shown as `by`, consuming it. If
    /// it can't be consumed, since it's borrowed, or where it is isn't known,
    /// what's being built borrows it instead, so where it is is returned, for
    /// `view`, and nothing can consume it until `forget_lent` is called.
    pub(super) fn hold(&mut self, value: &Expr, ty: Option<&Type>, by: &str) -> Option<Place> {
        if self.cx.current_fn.is_some()
            && ty.is_some_and(|ty| !self.is_copy(ty))
            && let Some(place) = self.place(value)
        {
            let owners = self.owners(&place);
            let known = owners.iter().all(|owner| {
                owner.path.steps().is_some() && (owners.len() == 1 || owner.when.0.is_some())
            });
            if owners.is_empty()
                || !known
                || held_twice(&owners).is_some()
                || self.borrowed(&place).is_some()
            {
                self.lend(value, ty);
                return Some(place);
            }
        }
        self.consume_expr(value, ty, by);
        None
    }
    /// Records where each part of what's built at `span` is, if it was built
    /// around something it only borrows, as `held` says, where `hold` gave
    /// it. Each of `values`, of types `types`, which compile to `lowered`, is
    /// the part of it that `steps` says, or could be any of it if that's
    /// `None`. The ones it doesn't borrow are its own, but it isn't dropped,
    /// since that would drop everything it holds, so they're kept in locals
    /// that are.
    pub(super) fn view<'e>(
        &mut self,
        span: Span,
        held: Vec<Option<Place>>,
        values: impl Iterator<Item = (Option<Step>, &'e Expr)>,
        types: &[Option<Type>],
        lowered: &mut [ir::Expr],
    ) {
        let mut place = None;
        if held.iter().any(Option::is_some) {
            let mut spots = vec![];
            for (index, (held, (step, value))) in held.into_iter().zip(values).enumerate() {
                let held = match held {
                    Some(held) => held,
                    None => {
                        let Some(ty) = types[index].clone().filter(|ty| !self.is_copy(ty)) else {
                            continue;
                        };
                        let local = self.hidden_local(ty);
                        let given = std::mem::replace(&mut lowered[index], ir::Expr::Error);
                        lowered[index] = ir::Expr::Stash {
                            local,
                            value: Box::new(given),
                        };
                        let name = shown(value);
                        Place::whole(Root::Local { local, name })
                    }
                };
                let held = match step {
                    Some(step) => held.held(&[step]),
                    None => held.then(&Path::Held),
                };
                spots.extend(held.spots);
            }
            place = Some(Place { spots });
        }
        self.projections.insert((self.cx.file, span), place);
    }
    /// Gives `value`, of type `ty`, which has just been checked, as the value
    /// of one of the blocks of the `if` or `match` that `by` says. If it's part
    /// of something declared outside it, it still is, so where it is is
    /// returned, and it's only borrowed. Otherwise, what it's part of is about
    /// to go, so it's consumed.
    pub(super) fn give(&mut self, value: &Expr, ty: Option<&Type>, by: Giver) -> Option<Move> {
        let moved = self.moved(value, ty)?;
        let owners = self.owners(&moved.place);
        let mut inside = self.function().drops[by.depth..].iter().flatten();
        if inside.any(|local| owners.iter().any(|owner| owner.of == *local)) {
            self.consume(moved, &format!("`{}`", by.keyword));
            return None;
        }
        // The locals it's found through are about to go too.
        let globals = moved.place.spots.iter();
        let globals = globals.filter(|spot| matches!(spot.root, Root::Global(_)));
        let locals = owners.into_iter().map(|owner| Spot {
            root: Root::Local {
                local: owner.of,
                name: owner.whole,
            },
            path: owner.path,
            when: owner.when,
            at: owner.at,
        });
        let spots = globals.cloned().chain(locals).collect();
        Some(Move {
            place: Place { spots },
            ..moved
        })
    }
    /// Whether what `flow` says was consumed includes any of what's at
    /// `place`.
    fn consumes(&self, flow: &Flow, place: &Place) -> bool {
        let mut owners = self.owners(place).into_iter();
        owners.any(|owner| {
            let mut taken = flow.taken.get(&owner.of).into_iter().flatten();
            flow.consumed.contains_key(&owner.of)
                || taken.any(|taken| owner.path.overlaps(&taken.path))
        })
    }
    /// Puts the value of `expr`, an `if` or `match`, of type `ty`, together
    /// from those of `branches`, its blocks, which `by` gives, in a local that
    /// each stores its own in. If one gives part of something that another
    /// consumes, it consumes it too, since it's gone after them either way.
    /// Otherwise, it's part of whatever it was in the block that ran. If that
    /// can be different things, it's kept with a tag that says which, like
    /// what a function that lends its callers different things gives.
    pub(super) fn meet_values(
        &mut self,
        expr: &Expr,
        branches: &mut [Branch],
        ty: Type,
        by: Giver,
    ) -> Typed {
        let finishing: Vec<_> = (0..branches.len())
            .filter(|&index| !branches[index].never)
            .collect();
        loop {
            let taken = finishing.iter().copied().find(|&index| {
                let given = branches[index].given.as_ref();
                let lent = given.and_then(|given| given.lent.as_ref());
                lent.is_some_and(|lent| {
                    let mut others = finishing.iter().filter(|&&other| other != index);
                    others.any(|&other| self.consumes(&branches[other].flow, &lent.place))
                })
            });
            let Some(taken) = taken else {
                break;
            };
            let branch = &mut branches[taken];
            let lent = branch.given.as_mut().and_then(|given| given.lent.take());
            let outer = self.set_flow(branch.flow.clone());
            self.consume(lent.expect("found above"), &format!("`{}`", by.keyword));
            branch.flow = self.set_flow(outer);
        }

        let mut lent: Vec<_> = finishing
            .iter()
            .map(|&index| {
                let given = branches[index].given.as_mut();
                given.and_then(|given| given.lent.take())
            })
            .collect();
        let key = (self.cx.file, expr.span);
        let mut tags = None;
        let place;
        let local = match lent.iter().any(Option::is_some) && lent.len() > 1 {
            true => {
                // Every block that gives a value of its own can share a tag.
                let mut own_tag = None;
                let mut own = vec![];
                let mut found = vec![];
                for lent in &lent {
                    let tag = match (lent, own_tag) {
                        (None, Some(tag)) => tag,
                        _ => own.len(),
                    };
                    if tag == own.len() {
                        own.push(match lent {
                            Some(_) => vec![],
                            None => vec![vec![]],
                        });
                    }
                    if lent.is_none() {
                        own_tag = Some(tag);
                    }
                    found.push(tag);
                }
                let mixed = Mixed {
                    ty: self.tagged_type(ty.clone()),
                    is_tagged: true,
                    own,
                };
                let local = self.hidden_local(mixed.ty.clone());
                self.function().mixed.insert(local, mixed);
                let when = |tag| When(Some(vec![vec![(local, tag)]]));
                let mut spots = vec![];
                for (lent, &tag) in lent.into_iter().zip(&found) {
                    let given = lent.map(|lent| lent.place.spots);
                    for mut spot in given.unwrap_or_default() {
                        spot.when = spot.when.and(&when(tag));
                        spots.push(spot);
                    }
                }
                if let Some(tag) = own_tag {
                    let name = shown(expr);
                    spots.push(Spot {
                        root: Root::Local { local, name },
                        path: Path::Known(vec![TAGGED_VALUE]),
                        when: when(tag),
                        at: vec![],
                    });
                }
                place = Some(Place { spots });
                tags = Some(found);
                local
            }
            false => {
                place = lent.pop().flatten().map(|lent| lent.place);
                self.push_local(Some(ty.clone()))
            }
        };
        self.projections.insert(key, place);

        // Each block stores its value along with its tag, if it has one.
        let tagged_ty = tags.as_ref().map(|_| self.function().mixed[&local].ty.id);
        let mut tags = tags.into_iter().flatten();
        for branch in branches.iter_mut() {
            let given = branch.given.as_mut().expect("their values are used");
            let value = std::mem::replace(&mut given.expr, ir::Expr::Error);
            branch.stmts.push(match (branch.never, tagged_ty) {
                (true, _) => ir::Stmt::Expr(value),
                (false, None) => ir::Stmt::Assign { local, value },
                (false, Some(group)) => {
                    let tag = tags.next().expect("each that finishes has one");
                    let fields = vec![value, self.tag_value(tag)];
                    let value = ir::Expr::Construct { group, fields };
                    ir::Stmt::Assign { local, value }
                }
            });
        }
        let value = ir::Expr::Local(local);
        let expr = match tagged_ty {
            Some(group) => ir::Expr::Field {
                receiver: Box::new(value),
                group,
                index: 0,
            },
            None => value,
        };
        Typed { ty: Some(ty), expr }
    }
    /// Whether what `expr` gives, if it's an `if` or `match`, which has just
    /// been checked, is always all of a local, or a value of its own, rather
    /// than part of a local, so a `let` consumes it, as it does a local.
    pub(super) fn gives_wholes(&mut self, expr: &Expr) -> bool {
        if branching(expr).is_none() {
            return false;
        }
        let Some(place) = self.place(expr) else {
            return true;
        };
        place.spots.iter().all(|spot| match &spot.root {
            Root::Local { local, .. } => {
                let is_whole = spot.path == Path::WHOLE && spot.at.is_empty();
                is_whole || self.function().mixed.contains_key(local)
            }
            Root::Global(_) => false,
        })
    }
    /// Checks `value`, the value matched with patterns, which consumes
    /// nothing itself, as `matched` says.
    pub(super) fn matching(&mut self, value: &'a Expr) -> Typed {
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
    /// Parts of it that are part of what the function borrows from its callers
    /// are still theirs, so they borrow those from that, and the rest is given
    /// away, so it's consumed, both of which are recorded in
    /// `FnContext::lends`.
    ///
    /// Traits don't say what their functions lend, unless they return
    /// `borrowing`, so what implements one can only return what it can give
    /// away otherwise. What a method says it returns `borrowing` can only be
    /// part of `self`, or a new value, which is given away as though it were.
    ///
    /// If it can return values whose parts are from different things, callers
    /// need to know which it was, so this returns what works that out, once
    /// `value` has been evaluated, along with the tag that says so.
    pub(super) fn return_value(
        &mut self,
        value: &Expr,
        ty: Option<&Type>,
    ) -> (Vec<ir::Stmt>, ir::Expr) {
        let Some(moved) = self.moved(value, ty) else {
            return self.return_new();
        };
        // A `var` that borrows doesn't have what it's part of to give away.
        let borrows = self.borrowed(&moved.place).is_some();
        let owners = self.owners(&moved.place);
        let function = self.function();
        let borrowed = &function.borrowed;
        let is_lent = |owner: &Part| borrowed.contains_key(&owner.of);
        let lent = owners.iter().any(is_lent);
        let failed = (vec![], ir::Expr::Error);
        if lent && !function.can_lend {
            self.error(moved.span, CheckError::ReturnedInTraitFn(moved.shown));
            return failed;
        }
        if !lent && !borrows {
            // It never returns if it's part of nothing.
            if owners.is_empty() {
                return failed;
            }
            self.consume(moved, "`return`");
            return self.return_new();
        }
        let declared = function.borrows.clone();
        // What's given away must be known to be theirs to give, or it's
        // dropped before callers can use it. They can't tell which it was if
        // the function says what it returns, so it must always be.
        let ends = owners.iter().find(|owner| {
            let given_away = match &declared {
                None => lent && owner.when.0.is_some(),
                Some(Borrows::Whole) => false,
                Some(Borrows::Elements(elements)) => match owner.at.first() {
                    Some(Step::Field(index)) if elements.contains(index) => {
                        owner.when.is_always() && owner.at.len() == 1
                    }
                    Some(_) => owner.when.0.is_some(),
                    None => false,
                },
            };
            !is_lent(owner) && !(given_away && owner.path.steps().is_some())
        });
        if let Some(owner) = ends {
            let is_mixed = function.mixed.contains_key(&owner.of);
            let whole = (!is_mixed).then(|| owner.whole.clone());
            let name = moved.shown;
            self.error(moved.span, CheckError::ReturnedPart { name, whole });
            return failed;
        }
        if let Some(declared) = &declared
            && let Some(error) = self.undeclared(declared, &owners, &moved)
        {
            self.error(moved.span, error);
            return failed;
        }
        let function = self.function();
        let (lent, given): (Vec<_>, Vec<_>) = owners
            .into_iter()
            .partition(|owner| function.borrowed.contains_key(&owner.of));
        if let Some(twice) = held_twice(&given) {
            let (name, whole) = (moved.shown, twice.whole.clone());
            self.error(moved.span, CheckError::ConsumedTwice { name, whole });
            return failed;
        }
        for owner in &given {
            self.take(owner.clone(), &moved.shown, moved.span, "`return`");
        }
        if let Some(declared) = declared {
            let lends = Lends::declared(&declared, self.returned_count(), |at| {
                let is_there =
                    |owner: &&Part| owner.at.starts_with(at) || at.starts_with(&owner.at);
                if given.iter().any(|owner| is_there(&owner)) {
                    return None;
                }
                let mut there = lent.iter().filter(is_there);
                let (Some(owner), None) = (there.next(), there.next()) else {
                    return None;
                };
                let inside = at.strip_prefix(&owner.at[..])?;
                Some([owner.path.steps()?, inside].concat())
            });
            self.function().lends.join(lends, true);
            return (vec![], ir::Expr::Error);
        }
        let given = given
            .into_iter()
            .map(|owner| (owner.at, Origin::Own, owner.when));
        let lent = lent.into_iter().map(|owner| {
            // Where it is isn't known if which it's part of isn't.
            let steps = owner.path.steps().filter(|_| owner.when.0.is_some());
            let origin = Origin::Param(owner.of, steps.map(<[_]>::to_vec));
            (owner.at, origin, owner.when)
        });
        let pieces: Vec<Piece> = given
            .chain(lent)
            .map(|(at, origin, when)| (at, origin, when.0.unwrap_or_else(|| vec![vec![]])))
            .collect();
        let mut left = MAX_SHAPES;
        let Some(decision) = self.decide(pieces, &mut left) else {
            self.error(moved.span, CheckError::TooManyShapes(moved.shown));
            return failed;
        };
        self.returned_tag(decision)
    }
    /// Records that the function being checked returns a new value, or one
    /// it's consumed, all of which it gives away, or gives as part of `self`
    /// where it says it returns `borrowing`. Returns its tag, like
    /// `return_value`.
    fn return_new(&mut self) -> (Vec<ir::Stmt>, ir::Expr) {
        let count = self.returned_count();
        let function = self.function();
        match function.borrows.clone() {
            Some(borrows) => {
                let lends = Lends::declared(&borrows, count, |_| None);
                function.lends.join(lends, true);
                (vec![], ir::Expr::Error)
            }
            None => {
                let lends = Lends::nothing();
                let tag = lends.shapes.iter().map(|shape| function.sources.tag(shape));
                let tag = tag.sum();
                function.lends.join(lends, false);
                (vec![], self.tag_value(tag))
            }
        }
    }
    /// How many elements the tuple that the function being checked returns
    /// has, if it returns one.
    fn returned_count(&mut self) -> usize {
        let returns = self.function().returns.clone();
        returns
            .and_then(|returns| self.elements(returns.id).map(<[_]>::len))
            .unwrap_or_default()
    }
    /// What's wrong with a method that returns `borrowing`, as `declared`
    /// says, returning `moved`, which is part of `owners`, if it borrows
    /// anything but part of `self`, or where the method doesn't say so.
    fn undeclared(
        &mut self,
        declared: &Borrows,
        owners: &[Part],
        moved: &Move,
    ) -> Option<CheckError> {
        let borrowed = &self.function().borrowed;
        let lent: Vec<_> = owners
            .iter()
            .filter(|owner| borrowed.contains_key(&owner.of))
            .cloned()
            .collect();
        if let Some(other) = lent.iter().find(|owner| owner.of != SELF) {
            let name = self.root_in(&moved.place, other.of);
            return Some(CheckError::ReturnedBorrowed(name));
        }
        let Borrows::Elements(elements) = declared else {
            return None;
        };
        // All of the tuple is only part of `self` if every element can be.
        let returns = self.function().returns.clone()?;
        let mut types = self.element_types(&returns).into_iter().enumerate();
        let all = types.all(|(index, ty)| elements.contains(&index) || self.is_copy(&ty));
        let is_declared = |owner: &Part| match owner.at.first() {
            Some(Step::Field(index)) => elements.contains(index),
            Some(Step::Option(_)) => false,
            None => all,
        };
        (!lent.iter().all(is_declared)).then(|| CheckError::ReturnedUndeclared(moved.shown.clone()))
    }
    /// Works out which shape a returned value has, given `pieces`, its parts,
    /// where each is only there when any of its tags say. Each is recorded in
    /// `FnContext::lends`. Returns `None` if there are more than `left`.
    fn decide(&mut self, pieces: Vec<Piece>, left: &mut usize) -> Option<Decision> {
        // Reading the tag that the most depend on first leaves the least to
        // decide, since it often says what the others are for.
        let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
        let unsure = pieces
            .iter()
            .filter(|(.., any)| !any.iter().any(Vec::is_empty));
        for (local, _) in unsure.flat_map(|(.., any)| any).flatten() {
            *counts.entry(*local).or_default() += 1;
        }
        let Some((&local, _)) = counts.iter().max_by_key(|(_, count)| **count) else {
            *left = left.checked_sub(1)?;
            let shape: Shape = pieces
                .into_iter()
                .map(|(at, origin, _)| (at, origin))
                .collect();
            let function = self.function();
            let tag = function.sources.tag(&shape);
            function.lends.join(Lends::new(shape), false);
            return Some(Decision::Tag(tag));
        };
        let count = self.function().mixed[&local].own.len();
        let mut decisions = vec![];
        for tag in 0..count {
            let pieces = pieces.iter().filter_map(|(at, origin, any)| {
                let any: Vec<Tags> = any
                    .iter()
                    .filter(|tags| tags.iter().all(|other| other.0 != local || other.1 == tag))
                    .map(|tags| {
                        tags.iter()
                            .filter(|other| other.0 != local)
                            .copied()
                            .collect()
                    })
                    .collect();
                (!any.is_empty()).then(|| (at.clone(), origin.clone(), any))
            });
            decisions.push(self.decide(pieces.collect(), left)?);
        }
        // It doesn't matter if they all say the same.
        if let Decision::Tag(first) = decisions[0]
            && decisions
                .iter()
                .all(|other| matches!(other, Decision::Tag(tag) if *tag == first))
        {
            return Some(Decision::Tag(first));
        }
        Some(Decision::Read(local, decisions))
    }
    /// The tag for a returned value, as `decision` says, along with what works
    /// it out, if the function returns one.
    fn returned_tag(&mut self, decision: Decision) -> (Vec<ir::Stmt>, ir::Expr) {
        if self.function().returns_tagged.is_none() {
            return (vec![], ir::Expr::Error);
        }
        if let Decision::Tag(tag) = decision {
            return (vec![], self.tag_value(tag));
        }
        let local = self.push_local(Some(self.std_type(TAG_TYPE)));
        (self.decided(decision, local), ir::Expr::Local(local))
    }
    /// What gives `local` the tag that `decision` says.
    fn decided(&self, decision: Decision, local: usize) -> Vec<ir::Stmt> {
        let (read, decisions) = match decision {
            Decision::Tag(tag) => {
                let value = self.tag_value(tag);
                return vec![ir::Stmt::Assign { local, value }];
            }
            Decision::Read(read, decisions) => (read, decisions),
        };
        let last = decisions.len() - 1;
        let arms = decisions.into_iter().enumerate();
        let arms = arms.map(|(tag, decision)| ir::MatchArm {
            pattern: match tag == last {
                true => ir::Pattern::Any,
                false => ir::Pattern::Int(tag as u64),
            },
            body: self.decided(decision, local),
        });
        vec![ir::Stmt::Match {
            value: self.read_tag(read),
            ty: self.std_type(TAG_TYPE).id,
            arms: arms.collect(),
        }]
    }
    /// Reads the tag in `local`, which `mixed` says is there.
    fn read_tag(&self, local: usize) -> ir::Expr {
        let function = self.cx.current_fn.as_ref();
        let mixed = &function.expect("only functions have locals").mixed;
        ir::Expr::Field {
            receiver: Box::new(ir::Expr::Local(local)),
            group: mixed[&local].ty.id,
            index: 1,
        }
    }
    /// A tag of `tag`.
    fn tag_value(&self, tag: usize) -> ir::Expr {
        ir::Expr::Int {
            value: tag as u64,
            ty: self.std_type(TAG_TYPE).id,
        }
    }
    /// What the local is called that made what's at `place` part of `owner`,
    /// for messages.
    fn root_in(&self, place: &Place, owner: usize) -> String {
        let root = place.spots.iter().find_map(|spot| match &spot.root {
            Root::Local { local, name } => self
                .whole_of(*local, name, &spot.path)
                .iter()
                .any(|part| part.of == owner)
                .then(|| name.clone()),
            Root::Global(_) => None,
        });
        root.unwrap_or_default()
    }
    /// What the function at `index` in `functions` lends its callers, as its
    /// body says. One without a body that returns `borrowing` doesn't say
    /// where in `self` what it returns is.
    pub(super) fn lends_of(&self, index: usize) -> Lends {
        if let Some(lends) = self.lends.get(&index) {
            return lends.clone();
        }
        let Signature {
            borrows, returns, ..
        } = &self.functions[index];
        let elements = returns.as_ref().and_then(|ty| self.elements(ty.id));
        let count = elements.map_or(0, <[_]>::len);
        match borrows {
            Some(borrows) => Lends::declared(borrows, count, |_| None),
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
                let (functions, callees) = (self.functions.len(), self.callees.len());
                let (found, _) = self.trial(|checker| checker.pending_fn(body));
                self.undeclare(functions, callees);
                let declared = self.functions[index].borrows.is_some();
                let lends = self.lends.entry(index).or_default();
                let before = lends.clone();
                lends.join(found, declared);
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
    /// Forgets the functions declared since there were `functions` of them, and
    /// what's been called since there were `callees`, since what declares and
    /// calls them will be checked again, which declares them again.
    pub(super) fn undeclare(&mut self, functions: usize, callees: usize) {
        let functions = functions.max(self.declared_once.0);
        let callees = callees.max(self.declared_once.1);
        self.functions.truncate(functions);
        self.lowered_functions.truncate(functions);
        self.callees.truncate(callees);
        self.callee_ids.retain(|_, callee| *callee < callees);
        self.lends.retain(|index, _| *index < functions);
    }
    /// What's known now, for `restart`.
    pub(super) fn checkpoint(&self) -> Checkpoint<'a> {
        Checkpoint {
            function: self.cx.current_fn.clone(),
            functions: self.functions.len(),
            callees: self.callees.len(),
            evaluated_never: self.evaluated_never,
        }
    }
    /// Goes back to what was known at `checkpoint`, but with what's consumed
    /// as `flow` says, to check what's been checked since again. The locals
    /// it declared still exist, since what drops some of what it dropped can
    /// use them.
    pub(super) fn restart(&mut self, checkpoint: Checkpoint<'a>, flow: Flow) {
        self.undeclare(checkpoint.functions, checkpoint.callees);
        self.evaluated_never = checkpoint.evaluated_never;
        let locals = std::mem::take(&mut self.function().locals);
        self.cx.current_fn = checkpoint.function.map(|function| FnContext {
            locals,
            flow,
            ..function
        });
    }
    /// Whether the function at `index` in `functions` borrows something that
    /// what it returns could be part of, as far as its signature says.
    fn might_lend(&self, index: usize) -> bool {
        let signature = &self.functions[index];
        signature.borrows.is_some()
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
        self.functions[index].borrows.is_some()
            || !self
                .implementations
                .values()
                .any(|implementation| implementation.functions.values().any(|f| *f == index))
    }
    /// The type that a function returns rather than `ty`, if what each part of
    /// what it returns is from depends on what runs: a tuple of the value and
    /// a tag saying which of its shapes it was, so whoever calls it can tell
    /// what to drop.
    pub(super) fn tagged_type(&mut self, ty: Type) -> Type {
        let element = |label: &str, ty| TupleElementType {
            label: Some(label.to_string()),
            ty,
        };
        let tag = self.std_type(TAG_TYPE);
        self.tuple_type(vec![element("value", ty), element("tag", tag)], None)
    }
    /// Adds a local of type `ty` that nothing in the program sees, which is
    /// dropped once the statement being checked has run, unless something's
    /// still part of it, as `drop_temps` says.
    fn hidden_local(&mut self, ty: Type) -> usize {
        let local = self.push_local(Some(ty));
        let function = self.function();
        let scope = function.statement_scope;
        function.drops[scope].push(local);
        function.temps.push(local);
        local
    }
    /// Reads the value, of type `ty`, that `call` gives, whose parts that are
    /// its own are those `own` says for each tag, which it gives along with it
    /// if there are several, as `tagged_type` says. In a function, what it
    /// gives is kept in a local, which is returned too, so the tag can be
    /// read, and what's its own dropped.
    fn mixed(
        &mut self,
        call: ir::Expr,
        ty: &Type,
        own: Vec<Vec<Vec<Step>>>,
    ) -> (ir::Expr, Option<usize>) {
        let is_tagged = own.len() > 1;
        let mixed = Mixed {
            ty: match is_tagged {
                true => self.tagged_type(ty.clone()),
                false => ty.clone(),
            },
            is_tagged,
            own,
        };
        let tuple = mixed.ty.id;
        let read = |receiver| match is_tagged {
            true => ir::Expr::Field {
                receiver: Box::new(receiver),
                group: tuple,
                index: 0,
            },
            false => receiver,
        };
        if self.cx.current_fn.is_none() || self.is_copy(ty) {
            return (read(call), None);
        }
        let local = self.hidden_local(mixed.ty.clone());
        self.function().mixed.insert(local, mixed);
        let value = Box::new(call);
        (read(ir::Expr::Stash { local, value }), Some(local))
    }
    /// What runs `body` when any of `tags` say, reading the tags in the locals
    /// they name.
    fn when_tagged(&self, tags: &[Tags], body: Vec<ir::Stmt>) -> Vec<ir::Stmt> {
        if body.is_empty() {
            return vec![];
        }
        let tag_ty = self.std_type(TAG_TYPE).id;
        let mut lowered = vec![];
        for tags in tags {
            let mut body = body.clone();
            for (local, tag) in tags {
                let matching = ir::MatchArm {
                    pattern: ir::Pattern::Int(*tag as u64),
                    body,
                };
                let otherwise = ir::MatchArm {
                    pattern: ir::Pattern::Any,
                    body: vec![],
                };
                body = vec![ir::Stmt::Match {
                    value: self.read_tag(*local),
                    ty: tag_ty,
                    arms: vec![matching, otherwise],
                }];
            }
            lowered.extend(body);
        }
        lowered
    }
    /// What runs `body` unless any of `tags` say, like `when_tagged`.
    fn unless_tagged(&mut self, tags: &[Tags], body: Vec<ir::Stmt>) -> Vec<ir::Stmt> {
        if body.is_empty() {
            return vec![];
        }
        let local = self.push_local(Some(self.std_type("Bool")));
        let assign = |value| ir::Stmt::Assign {
            local,
            value: ir::Expr::Bool(value),
        };
        let mut lowered = vec![assign(false)];
        lowered.extend(self.when_tagged(tags, vec![assign(true)]));
        lowered.push(ir::Stmt::If {
            cond: ir::Expr::Local(local),
            then_block: vec![],
            else_block: body,
        });
        lowered
    }
    /// Records what the call at `span`, to what's shown as `by`, gives, of
    /// type `returns`, is part of, where the function called lends `lends`,
    /// and was given values at the places `given`, starting with its receiver
    /// if it's a method. A new value, or one that's `Copy`, has no place.
    /// Returns what the call, which compiles to `call`, compiles to then.
    pub(super) fn project(
        &mut self,
        (call, returns): (ir::Expr, Option<&Type>),
        lends: Lends,
        given: &[Option<Place>],
        by: &str,
        span: Span,
    ) -> ir::Expr {
        let Some(returns) = returns else {
            return call;
        };
        // A `Copy` value only holds `Copy` values, so what's part of one that
        // isn't is a value of its own.
        let in_function = self.cx.current_fn.is_some();
        let is_own = |origin: &Origin| match origin {
            Origin::Own => true,
            Origin::Param(param, _) => in_function && !matches!(given.get(*param), Some(Some(_))),
        };
        let own: Vec<Vec<Vec<Step>>> = lends
            .shapes
            .iter()
            .map(|shape| {
                let own = shape.iter().filter(|(_, origin)| is_own(origin));
                own.map(|(at, _)| at.clone()).collect()
            })
            .collect();
        let is_new = lends
            .shapes
            .iter()
            .flatten()
            .all(|(_, origin)| is_own(origin));
        let is_tagged = lends.is_tagged();
        let has_own = own.iter().any(|own| !own.is_empty());
        let (call, local) = match is_tagged || has_own && !is_new {
            true => self.mixed(call, returns, own),
            false => (call, None),
        };
        // It's never returned if it has no shapes.
        let never_returns = lends.shapes.is_empty();
        if self.is_copy(returns) || is_new && !is_tagged && !never_returns {
            return call;
        }
        let when = |tag| match local {
            Some(local) if is_tagged => When(Some(vec![vec![(local, tag)]])),
            _ => When::always(),
        };
        let value: &[Step] = match is_tagged {
            true => &[TAGGED_VALUE],
            false => &[],
        };
        let mut spots = vec![];
        for (tag, shape) in lends.shapes.iter().enumerate() {
            for (at, origin) in shape {
                let place = match origin {
                    Origin::Param(param, steps) if !is_own(origin) => {
                        let Some(Some(place)) = given.get(*param) else {
                            continue;
                        };
                        place.clone().then(&match steps {
                            Some(steps) => Path::Known(steps.clone()),
                            None => Path::Unknown(format!("`{by}`")),
                        })
                    }
                    _ => {
                        let Some(local) = local else {
                            continue;
                        };
                        let name = format!("{by}(...)");
                        let path = Path::Known([value, at].concat());
                        Place::whole(Root::Local { local, name }).then(&path)
                    }
                };
                for mut spot in place.held(at).spots {
                    spot.when = spot.when.and(&when(tag));
                    spots.push(spot);
                }
            }
        }
        if never_returns || !spots.is_empty() {
            let place = Some(Place { spots });
            self.projections.insert((self.cx.file, span), place);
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
    pub(super) fn drop_local(&mut self, local: usize, taken: &[Gone]) -> Vec<ir::Stmt> {
        let function = self.function();
        let ty = function.locals[local]
            .clone()
            .expect("only locals of known types are dropped");
        let value = ir::Expr::Local(local);
        if function.mixed.contains_key(&local) {
            return self.drop_in(local, &[], taken);
        }
        match function.drops_self && local == SELF {
            true => self.drop_held(value, &ty, taken),
            false => self.drop_rest(value, &ty, taken),
        }
    }
    /// What drops `value`, of type `ty`, apart from what's at each of
    /// `taken` in it, which has been taken out of it.
    fn drop_rest(&mut self, value: ir::Expr, ty: &Type, taken: &[Gone]) -> Vec<ir::Stmt> {
        if self.is_copy(ty) || taken.iter().any(Gone::is_everything) {
            return vec![];
        }
        // All of it might have been taken, unless its tags say otherwise.
        if let Some(at) = taken.iter().position(|gone| gone.path.is_empty()) {
            let mut taken = taken.to_vec();
            let only = taken.remove(at).only.unwrap_or_default();
            let dropped = self.drop_rest(value, ty, &taken);
            return self.unless_tagged(&only, dropped);
        }
        if taken.is_empty() {
            return vec![drop_stmt(value, ty.id)];
        }
        // What's left of it is dropped bit by bit, since its own `drop`
        // would drop all of it.
        self.drop_held(value, ty, taken)
    }
    /// What drops what `value`, of type `ty`, holds, without anything its
    /// type's own `drop` would do: a group's fields, a tuple's or array's
    /// elements, or the value of a choice's option, apart from what's at each
    /// of `taken` in it, which has been taken out of it.
    fn drop_held(&mut self, value: ir::Expr, ty: &Type, taken: &[Gone]) -> Vec<ir::Stmt> {
        let inside = |step: Step| -> Vec<Gone> {
            let inside = taken.iter().filter(|gone| gone.path.first() == Some(&step));
            let inside = inside.map(|gone| Gone {
                path: gone.path[1..].to_vec(),
                only: gone.only.clone(),
            });
            inside.collect()
        };
        if let Some(count) = self.options(ty.id).map(<[_]>::len) {
            let mut arms = vec![];
            for index in 0..count {
                let taken = inside(Step::Option(index));
                let value_ty = self.option_type(ty, index, Span::default());
                let (pattern, body) = match value_ty {
                    Some(value_ty)
                        if !self.is_copy(&value_ty) && !taken.iter().any(Gone::is_everything) =>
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
        let count = match (self.elements(ty.id), self.array_count(ty.id)) {
            (Some(elements), _) => elements.len(),
            (None, Some(count)) => usize::try_from(count).expect("it's at most `ir::MAX_ELEMENTS`"),
            (None, None) => self.fields(ty.id).len(),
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
    /// What drops what's at `path` in `local`, as `drop_at` says. If it holds
    /// what a call gave, as `mixed` says, that's only the parts of it that are
    /// its own, when its tag says they are.
    fn drop_in(&mut self, local: usize, path: &[Step], taken: &[Gone]) -> Vec<ir::Stmt> {
        let ty = self.function().locals[local]
            .clone()
            .expect("only locals of known types hold values of their own");
        let value = ir::Expr::Local(local);
        let Some(mixed) = self.function().mixed.get(&local).cloned() else {
            return self.drop_at(value, &ty, path, taken);
        };
        let mut dropped = vec![];
        for (tag, piece) in mixed.pieces() {
            // Each could hold the other.
            let (path, taken) = match piece.strip_prefix(path) {
                Some(inside) => {
                    let taken = taken.iter().filter_map(|gone| gone.inside(inside));
                    (piece.clone(), taken.collect())
                }
                None if path.starts_with(&piece) => (path.to_vec(), taken.to_vec()),
                None => continue,
            };
            let taken: Vec<_> = taken
                .into_iter()
                .filter(|gone| !mixed.is_tagged || gone.is_possible(local, tag))
                .collect();
            let body = self.drop_at(value.clone(), &ty, &path, &taken);
            dropped.extend(match mixed.is_tagged {
                true => self.when_tagged(&[vec![(local, tag)]], body),
                false => body,
            });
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
        taken: &[Gone],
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
        let local = self.hidden_local(ty.clone());
        self.function().stashed.insert(expr.span, local);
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
                    let mut parts = parts.iter();
                    parts.any(|part| part.of == *temp && part.ended.is_none())
                        && !flow.consumed.contains_key(local)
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
            // What was only taken when its tags say is settled first, unless
            // that's the same on each, so it's gone whatever they say. That
            // includes anything else taken from inside it.
            for &at in &holding {
                let path = finishing[at];
                let gone = taken_paths(&flows[path], local);
                for outer in &gone {
                    let holds = |gone: &&Gone| gone.path.starts_with(&outer.path);
                    let inside = |flow: &Flow| -> Vec<Gone> {
                        taken_paths(flow, local)
                            .iter()
                            .filter(holds)
                            .cloned()
                            .collect()
                    };
                    let ours = inside(&flows[path]);
                    let is_outermost = !gone
                        .iter()
                        .any(|other| other != outer && outer.path.starts_with(&other.path));
                    let same = |&other: &usize| {
                        let theirs = inside(&flows[finishing[other]]);
                        ours.iter().all(|gone| theirs.contains(gone)) && ours.len() == theirs.len()
                    };
                    if !is_outermost
                        || ours.iter().all(|gone| gone.only.is_none())
                        || holding.iter().all(same)
                    {
                        continue;
                    }
                    let taken: Vec<_> = ours
                        .iter()
                        .filter_map(|gone| gone.inside(&outer.path))
                        .collect();
                    drops[at].extend(self.drop_in(local, &outer.path, &taken));
                    let taken = flows[path].taken.entry(local).or_default();
                    for taken in taken {
                        if taken.path.starts_with(&outer.path) {
                            taken.only = None;
                        }
                    }
                }
            }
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
                    if own.iter().any(|own| taken.path.starts_with(&own.path)) {
                        continue;
                    }
                    let inside: Vec<_> = own
                        .iter()
                        .filter_map(|own| {
                            Some(Gone {
                                path: own.path.strip_prefix(&taken.path[..])?.to_vec(),
                                only: own.only.clone(),
                            })
                        })
                        .collect();
                    // It's only dropped because another path took it.
                    let sometimes = Taken {
                        when: Consumption::Sometimes,
                        ..taken.clone()
                    };
                    flow.taken.entry(local).or_default().push(sometimes);
                    drops[at].extend(self.drop_in(local, &taken.path, &inside));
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
    /// Its block is checked as though each run starts with what was consumed
    /// before it, so if one ends with anything else, what must be dropped for
    /// it to be the same is, as `meeting_drops` says, and it's checked again,
    /// as `Looped` says. That isn't worth doing if there have been errors
    /// since there were `errors`.
    pub(super) fn end_loop(
        &mut self,
        before: Flow,
        mut loop_: LoopContext<'a>,
        finishes: bool,
        errors: usize,
    ) -> Looped {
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
                .find(|(used, ..)| used.of == *local && used.path.overlaps(&taken.path));
            if let Some((owner, name, span)) = used
                && !reported.contains(span)
            {
                let error = taken.used(name.clone(), owner, Consumption::EarlierRun);
                self.error(*span, error);
                reported.push(*span);
            }
        }
        let candidates: Vec<_> = self.function().drops[..loop_.scope_depth]
            .iter()
            .flatten()
            .copied()
            .collect();
        let mut repeats = vec![];
        if self.errors.len() == errors && !loop_.repeats.is_empty() {
            let mut flows = vec![before.clone()];
            flows.append(&mut loop_.repeats);
            let finishing: Vec<_> = (0..flows.len()).collect();
            repeats = self.meeting_drops(&mut flows, &finishing, &candidates);
            let drops = repeats.remove(0);
            let entered = flows.remove(0);
            if let Some(flow) = before.repeated(entered, flows, loop_.first_local) {
                return Looped::Again { flow, drops };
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
        let drops = self.meeting_drops(&mut breaks, &finishing, &candidates);
        let breaks = breaks.into_iter().map(|flow| (flow, false));
        self.join_paths(breaks.collect(), before);
        Looped::Done {
            breaks: drops,
            repeats,
        }
    }
}
