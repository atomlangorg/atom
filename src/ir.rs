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

//! The checked program, which the front end produces and the back end
//! compiles. Every name has been resolved to what it refers to, so nothing
//! needs looking up again.

use std::iter;

use crate::syntax::ast::{BinOp, UnOp};

/// Something directly inside a statement or an expression, as
/// `Stmt::inside_mut` gives.
pub enum InsideMut<'s> {
    Expr(&'s mut Expr),
    Block(&'s mut Vec<Stmt>),
}

#[derive(Debug)]
pub struct Program {
    /// Every type, indexed by its `id`.
    pub types: Vec<TypeDef>,
    /// Every function, including methods, static functions and functions
    /// nested in other functions.
    pub functions: Vec<Function>,
    /// Every top-level value.
    pub globals: Vec<Global>,
    /// Indexes into `globals`, ordered so that each value comes after the
    /// values its initialiser uses.
    pub global_order: Vec<usize>,
    /// Calls `fn main() -> Int` from `/main`, or `None` if the project doesn't
    /// declare one.
    pub main: Option<Expr>,
}

#[derive(Debug)]
pub enum TypeDef {
    /// A primitive type, such as `Int`, which the compiler represents itself.
    Primitive(Primitive),
    /// A group made of its fields' types, as indexes into `Program::types`,
    /// in the order they're declared.
    Group { name: String, fields: Vec<usize> },
    /// A choice, with the types of the values its options hold, as indexes
    /// into `Program::types`, in the order they're declared.
    Choice { name: String, options: Vec<usize> },
    /// `count` values of the type at `element` in `Program::types`, next to
    /// each other in the array itself, rather than in memory it points to.
    Array { element: usize, count: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    /// An integer type, such as `IntU8`, which is `width` wide.
    Int {
        width: IntWidth,
        signed: bool,
    },
    Bool,
    /// `ChoiceOption` and `ChoiceTag`, which are the index of an option of
    /// the choice at `choice` in `Program::types`, in the order they're
    /// declared. They're as wide as that choice's tag, which `tag_width`
    /// gives, and have no values if it isn't a choice.
    Tag {
        choice: usize,
    },
}

/// The most elements an array can have, including those of the arrays its
/// elements hold. An array is compiled as a value like any other, which LLVM
/// splits into its elements wherever it's passed around, so how long that
/// takes grows with the square of its length, and much longer ones would take
/// minutes.
pub const MAX_ELEMENTS: u64 = 1 << 10;

/// The most options a choice can have, since its tag is at most 32 bits.
pub const MAX_OPTIONS: u64 = 1 << 32;

/// How wide the tag of a choice with `options` options is, which is the
/// narrowest that can number them all. A choice with at most one option is
/// always the same one, so it needs no tag, and that's `None`.
///
/// Panics if there are more than `MAX_OPTIONS`.
pub fn tag_width(options: usize) -> Option<IntWidth> {
    let options = u64::try_from(options).expect("`usize` is at most 64 bits");
    assert!(
        options <= MAX_OPTIONS,
        "choices have at most {MAX_OPTIONS} options, not {options}"
    );
    // Options are numbered from 0, so the largest tag is one less than
    // their number.
    let largest = options.checked_sub(1).filter(|&largest| largest > 0)?;
    let width = IntWidth::ALL
        .into_iter()
        .find(|width| u128::from(largest) < 1 << width.bits())
        .expect("32 bits can number `MAX_OPTIONS` options");
    Some(width)
}

/// How wide an integer type is, which can only be one of these. Pointers must
/// be one of them too, since `IntS` and `IntU` are as wide as a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IntWidth {
    Bits8,
    Bits16,
    Bits32,
    Bits64,
}

impl IntWidth {
    /// Every width, from narrowest to widest.
    pub const ALL: [Self; 4] = [Self::Bits8, Self::Bits16, Self::Bits32, Self::Bits64];

    /// How many bits wide it is.
    pub fn bits(self) -> u32 {
        match self {
            Self::Bits8 => 8,
            Self::Bits16 => 16,
            Self::Bits32 => 32,
            Self::Bits64 => 64,
        }
    }

    /// The width that's `bits` wide, if there is one.
    pub fn from_bits(bits: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|width| width.bits() == bits)
    }
}

#[derive(Debug, Clone)]
pub struct Function {
    /// Its full name, such as `/main::f`, `/main::f::nested`, or
    /// `/main::Int.doubled` for a method from an `impl Int` in `/main`.
    pub name: String,
    /// The types of its local values, as indexes into `Program::types`. A
    /// method's `self` comes first, then the parameters in order.
    pub locals: Vec<usize>,
    /// How many of the first `locals` are given by the caller.
    pub params: usize,
    /// The return type, as an index into `Program::types`.
    pub returns: usize,
    pub body: Body,
}

#[derive(Debug, Clone)]
pub enum Body {
    /// Every path through the statements ends with a `return`, or a call to
    /// a function that never returns.
    Stmts(Vec<Stmt>),
    /// A function that the compiler implements itself, such as `exit`.
    Primitive(PrimitiveFn),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimitiveFn {
    /// Stops the program with exit code 1.
    Exit,
    /// The function that a binary operator calls on two integers, `Bool`s or
    /// `ChoiceTag`s of the same type, such as `add` for `+`. Shifts are only
    /// on unsigned integers, by an integer of any type. It's never `/`, since
    /// integers divide with `idiv`.
    Binary {
        op: BinOp,
        /// Whether the operands are signed integers, which decides when
        /// arithmetic overflows, and how integers are ordered.
        signed: bool,
    },
    /// `idiv` on an integer type, which divides by another of the same type,
    /// rounding towards zero.
    IntDivide {
        /// Whether they're signed integers, for which dividing the smallest
        /// one by -1 overflows.
        signed: bool,
    },
    /// The function that an operator before a value calls on an integer or a
    /// `Bool`, such as `negate` for `-`, which is only on signed integers.
    Unary(UnOp),
    /// `Fn.call`, which calls the function at the address in the `Fn`'s
    /// `RawPointer`, with the elements of the input as its arguments.
    CallFn,
    /// `ChoiceTag.new`, which is the option that a choice is.
    ChoiceTag,
    /// `ChoiceOption.new`, which creates the choice as that option, holding
    /// the value.
    NewChoice,
    /// `ChoiceOption.tag`, which is the option it already is.
    OptionTag,
    /// `new` on an integer type, from an integer of a type whose values it
    /// can all hold, keeping its value. Whether it's from a signed integer
    /// decides how it's widened.
    ConvertInt { from_signed: bool },
    /// `new` on an integer type, from an integer of a type whose values it
    /// can't all hold, giving an `Option`: the choice with an option holding
    /// the integer, for a value it can hold, and an option holding `Unit`,
    /// for one it can't.
    TryConvertInt { from_signed: bool, to_signed: bool },
    /// `size`, `stride` or `alignment` on `MemoryLayout`, which measures the
    /// type at `ty` in `Program::types`, in bytes, as an `IntU`.
    Layout { measure: Measure, ty: usize },
    /// `MutableRawPointer.allocate`, which allocates the number of bytes it's
    /// given, an `IntU`, with C's `malloc`, giving a `MutableRawPointer` to
    /// them. It
    /// allocates at least one byte, since `malloc` can give null for none,
    /// and traps if it can't allocate them.
    Allocate,
    /// `MutableRawPointer.allocateZeroed`, which allocates like `Allocate`, but with
    /// C's `calloc`, which sets every byte to 0.
    AllocateZeroed,
    /// `MutableRawPointer.reallocate`, which resizes the memory it points to
    /// with C's `realloc` to the number of bytes it's given, an `IntU`, giving
    /// a `MutableRawPointer` to it. Like `Allocate`, it asks for at least one
    /// byte, and
    /// traps if it can't allocate them.
    Reallocate,
    /// `MutableRawPointer.deallocate`, which frees the memory it points to
    /// with C's `free`.
    Deallocate,
    /// `copy` on a `RawPointer` or `MutableRawPointer`, which copies the
    /// number of bytes it's given, an `IntU`, from where it points to the
    /// `MutableRawPointer` it's given, like C's `memmove`, so they can
    /// overlap. Both raw pointers only hold their address.
    Copy,
    /// `read` on a `Pointer` or `MutablePointer`, which loads the value at
    /// the address in its raw pointer, of the type it returns.
    Read,
    /// `MutablePointer.write`, which stores the value it's given at the
    /// address in its `MutableRawPointer`.
    Write,
    /// `Array.element`, which gives an `Option` holding the element at the
    /// index it's given, an `IntU`, as the option at `some`, in the order
    /// they're declared, or the other option, holding `Unit`, if that's past
    /// the end.
    Element { some: usize },
    /// `Array.swap`, which gives a tuple of the array with the element at the
    /// index it's given, an `IntU`, replaced with the one it's given, and the
    /// element it replaced. If the index is past the end, they're what it was
    /// given.
    Swap,
}

/// What `PrimitiveFn::Layout` measures about a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    /// The bytes a value takes up, without padding after it.
    Size,
    /// The bytes between the starts of values next to each other in memory,
    /// which is the size rounded up to the alignment.
    Stride,
    /// What a value's address is always a multiple of.
    Alignment,
}

#[derive(Debug)]
pub struct Global {
    /// Its full name, such as `/main::x`.
    pub name: String,
    /// Its type, as an index into `Program::types`.
    pub ty: usize,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    /// Stores a value in a local, which is how both declarations and
    /// assignments compile.
    Assign {
        local: usize,
        value: Expr,
    },
    /// `cond` is a `Bool`.
    If {
        cond: Expr,
        then_block: Vec<Stmt>,
        else_block: Vec<Stmt>,
    },
    /// Runs the block of the first arm whose pattern matches `value`, whose
    /// type is at `ty` in `Program::types`. Some arm always matches.
    Match {
        value: Expr,
        ty: usize,
        arms: Vec<MatchArm>,
    },
    Return(Expr),
    Expr(Expr),
    /// Runs its statements over and over, until a `Break` leaves it.
    Loop(Vec<Stmt>),
    /// Leaves a loop that it's inside, carrying on after it. The loop is
    /// the one at this index among the loops it's inside in its function,
    /// from the outermost.
    Break(usize),
    /// Skips the rest of a loop's statements, starting them again. The loop is
    /// the one at this index, like `Break`'s.
    Continue(usize),
}

impl Stmt {
    /// The expressions and blocks directly inside it, in the order they run.
    pub fn inside_mut(&mut self) -> Vec<InsideMut<'_>> {
        match self {
            Self::Assign { value, .. } | Self::Return(value) | Self::Expr(value) => {
                vec![InsideMut::Expr(value)]
            }
            Self::If {
                cond,
                then_block,
                else_block,
            } => vec![
                InsideMut::Expr(cond),
                InsideMut::Block(then_block),
                InsideMut::Block(else_block),
            ],
            Self::Match { value, arms, .. } => iter::once(InsideMut::Expr(value))
                .chain(arms.iter_mut().map(|arm| InsideMut::Block(&mut arm.body)))
                .collect(),
            Self::Loop(body) => vec![InsideMut::Block(body)],
            Self::Break(_) | Self::Continue(_) => vec![],
        }
    }
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Vec<Stmt>,
}

/// What a value is matched against, which gives the locals it binds their
/// values when it matches.
#[derive(Debug, Clone)]
pub enum Pattern {
    Any,
    /// Matches anything, storing it in the local at this index.
    Binding(usize),
    /// An integer's bits, like `Expr::Int`.
    Int(u64),
    Bool(bool),
    /// A tuple, matching each element in order.
    Tuple(Vec<Pattern>),
    /// The option of a choice at `index`, in the order they're declared, and
    /// its value.
    Option {
        index: usize,
        value: Box<Pattern>,
    },
}

#[derive(Debug, Clone)]
pub enum Expr {
    /// An integer of the integer type at an index into `Program::types`.
    /// `value` is its bits, so a negative value is in two's complement, and
    /// it's never wider than the type.
    Int {
        value: u64,
        ty: usize,
    },
    Bool(bool),
    /// An index into the current function's `locals`.
    Local(usize),
    /// An index into `Program::globals`.
    Global(usize),
    /// Calls the function at an index into `Program::functions`. A method's
    /// receiver is its first argument.
    Call {
        function: usize,
        args: Vec<Expr>,
    },
    /// The address of the function at an index into `Program::functions`,
    /// as an `IntU`. It's only used for the `RawPointer` in an `Fn`.
    FunctionAddress(usize),
    /// Creates a group, as an index into `Program::types`, from its fields'
    /// values in the order they're declared, or an array from its elements.
    Construct {
        group: usize,
        fields: Vec<Expr>,
    },
    /// The option at `index` of a choice, in the order they're declared,
    /// which is a value of the `ChoiceOption` at `ty` in `Program::types`.
    Tag {
        index: usize,
        ty: usize,
    },
    /// Reads the field at `index`, in the order they're declared, of
    /// `receiver`, which is the group at `group` in `Program::types`, or the
    /// element at `index` if that's an array, which it's never past the end
    /// of.
    Field {
        receiver: Box<Expr>,
        group: usize,
        index: usize,
    },
    /// Stores `value` in the local at this index of the current function's
    /// `locals`, giving it too, so a value that's only borrowed where it's
    /// made can be dropped once it's no longer needed.
    Stash {
        local: usize,
        value: Box<Expr>,
    },
    /// The integer that a generic type's `let` parameter stands for, as an
    /// `IntU`, once `receiver`, of the type at `ty` in `Program::types`, which
    /// is made from the generic type, has been evaluated. `value` is what
    /// stands for the integer among the types. Only the checker makes it,
    /// before it's replaced with the integer, so the back end never sees one.
    GenericValue {
        receiver: Box<Expr>,
        ty: usize,
        value: usize,
    },
    /// Drops `value`, of the type at `ty` in `Program::types`, giving a
    /// `Unit`. Only the checker makes it, before it's replaced with a call
    /// to the function that drops a value of that type, so the back end
    /// never sees one.
    Drop {
        value: Box<Expr>,
        ty: usize,
    },
    /// Runs its statements, then gives `value`. They can leave it before it
    /// gives anything, such as with a `Return`.
    Block {
        stmts: Vec<Stmt>,
        value: Box<Expr>,
    },
    /// Stands for a value of the type at an index into `Program::types`, after
    /// something that never finishes, so it's never evaluated.
    Unreachable(usize),
    /// Where the checker found a mistake. A program with mistakes is never
    /// compiled, so the back end never sees one.
    Error,
}

impl Expr {
    /// The expressions and blocks directly inside it, in the order they're
    /// evaluated.
    pub fn inside_mut(&mut self) -> Vec<InsideMut<'_>> {
        match self {
            Self::Int { .. }
            | Self::Bool(_)
            | Self::Local(_)
            | Self::Global(_)
            | Self::FunctionAddress(_)
            | Self::Tag { .. }
            | Self::Unreachable(_)
            | Self::Error => vec![],
            Self::Call { args: values, .. } | Self::Construct { fields: values, .. } => {
                values.iter_mut().map(InsideMut::Expr).collect()
            }
            Self::Field {
                receiver: value, ..
            }
            | Self::Stash { value, .. }
            | Self::GenericValue {
                receiver: value, ..
            }
            | Self::Drop { value, .. } => vec![InsideMut::Expr(value)],
            Self::Block { stmts, value } => vec![InsideMut::Block(stmts), InsideMut::Expr(value)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_the_narrowest_width_that_numbers_every_option() {
        assert_eq!(tag_width(0), None);
        assert_eq!(tag_width(1), None);
        assert_eq!(tag_width(2), Some(IntWidth::Bits8));
        assert_eq!(tag_width(256), Some(IntWidth::Bits8));
        assert_eq!(tag_width(257), Some(IntWidth::Bits16));
        assert_eq!(tag_width(65536), Some(IntWidth::Bits16));
        assert_eq!(tag_width(65537), Some(IntWidth::Bits32));
        assert_eq!(tag_width(1 << 32), Some(IntWidth::Bits32));
    }

    #[test]
    #[should_panic(expected = "choices have at most 4294967296 options, not 4294967297")]
    fn tags_are_at_most_32_bits() {
        tag_width((1 << 32) + 1);
    }
}
