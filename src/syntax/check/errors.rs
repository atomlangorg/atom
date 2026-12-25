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

//! The errors the checker reports, and their messages.

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    /// A name was used or assigned without being declared.
    Undeclared(String),
    /// A function used a value declared outside it.
    Captured(String),
    /// A name without a file was declared in more than one of the files
    /// it could come from.
    Ambiguous { name: String, files: Vec<String> },
    /// A `use` named a file that doesn't exist.
    UnknownFile(String),
    /// A `use` named a module that doesn't exist.
    UnknownModule(String),
    /// A `use` named a module without the slash that imports its files.
    ModuleNotFile { path: String, aliased: bool },
    /// A `use` named a path with more `../` than there are directories above
    /// the current file.
    PathAboveRoot(String),
    /// A `use` named a file with the slash that imports a module's files.
    FileNotModule(String),
    /// A `use` named something that exists, but without the `./` or `/` that
    /// every path in the project starts with, given what it could have meant.
    PathWithoutStart(Vec<String>),
    /// A qualified name's file isn't the current file or one it imports.
    NotImported(String),
    /// A `use` gave a file an alias when it already has a different one.
    FileAliasedTwice { file: String, alias: String },
    /// A `use` of a module found no files that could be imported, since the
    /// only one in it is the file importing it.
    EmptyModule(String),
    /// A package was used where one of its files was needed.
    PackageNotFile(String),
    /// A primitive type was constructed, such as `Int`, whose values come
    /// from literals.
    ConstructedPrimitive(Type),
    /// A primitive type was declared outside the standard library.
    PrimitiveOutsideStdlib(String),
    /// A group was constructed outside the file that declares it.
    ConstructedOutsideFile { ty: Type, file: String },
    /// `::` was used after a name that's declared, but isn't a file.
    NotAFile(String),
    /// An alias is the name of another file too, or a qualified name's file
    /// is the name of more than one file.
    FileNameClash { name: String, files: Vec<String> },
    /// A top-level value's initialiser depends on the value itself.
    CyclicValue(String),
    /// An alias is an alias of itself, directly or through other aliases.
    CyclicAlias(String),
    /// A group or choice contains itself, directly or through other types,
    /// so it would be infinitely large.
    RecursiveType(String),
    /// A choice has more than `ir::MAX_OPTIONS` options, which its tag can't
    /// number.
    TooManyOptions(String),
    /// A name was declared twice.
    Redeclared(String),
    /// A `let` constant was assigned to.
    AssignToConstant(String),
    /// An operator was applied to an operand of the wrong type.
    InvalidOperand {
        op: &'static str,
        expected: Type,
        found: Type,
    },
    /// An integer literal doesn't fit in its type, which holds `min` to
    /// `max`.
    IntOutOfRange {
        value: i128,
        ty: Type,
        min: i128,
        max: i128,
    },
    /// A name was given a value of a different type to its declared type,
    /// either in an explicitly typed declaration or a later assignment.
    AssignTypeMismatch {
        name: String,
        expected: Type,
        found: Type,
    },
    /// An `if` or `require` condition, whose keyword it holds, was not a
    /// `Bool`.
    ConditionNotBool { keyword: &'static str, found: Type },
    /// A `require`'s `else` block can finish, so the code after the
    /// `require` would run even though its condition is false.
    RequireElseFinishes,
    /// A `break` or `continue` without a label, whose keyword it holds, isn't
    /// inside a loop in its function.
    LoopNotFound(&'static str),
    /// A `break` or `continue`, whose keyword it holds, has no label, but is
    /// inside more than one loop in its function, so it isn't clear which is
    /// meant.
    LabelRequired(&'static str),
    /// A `break` or `continue`, whose keyword it holds, named a label that
    /// no loop it's inside in its function has.
    LabelNotFound {
        keyword: &'static str,
        label: String,
    },
    /// A loop has the same label as a loop it's inside, which would make
    /// that label ambiguous.
    LabelRedeclared(String),
    /// An explicit type named a type that doesn't exist.
    UnknownType(String),
    /// A value or function was used as a type.
    NotAType(String),
    /// Something that isn't a function was called.
    NotAFunction(String),
    /// A function was assigned to.
    AssignToFunction(String),
    /// A type was used as a value, or assigned to.
    TypeAsValue(String),
    /// A function was called with the wrong number of arguments.
    WrongArgumentCount {
        function: String,
        expected: usize,
        found: usize,
    },
    /// An argument's label didn't match its parameter's label. `None` means
    /// no label.
    WrongLabel {
        function: String,
        expected: Option<String>,
        found: Option<String>,
    },
    /// A group was constructed with the wrong number of fields.
    WrongFieldCount {
        ty: String,
        expected: usize,
        found: usize,
    },
    /// A group was constructed with a field that isn't the next one it
    /// declares, either because the name is wrong or it's out of order.
    WrongField {
        ty: String,
        expected: String,
        found: String,
    },
    /// A group was constructed with a field value of the wrong type.
    FieldTypeMismatch {
        ty: String,
        field: String,
        expected: Type,
        found: Type,
    },
    /// An argument had the wrong type.
    ArgumentTypeMismatch {
        function: String,
        /// The argument's label, or the parameter name if it has none, or
        /// `None` if it has neither, so it's named by its `position`, which
        /// starts at 1.
        param: Option<String>,
        position: usize,
        expected: Type,
        found: Type,
    },
    /// `return` had no value in a function that doesn't return `Unit`.
    MissingReturnValue { function: String, expected: Type },
    /// A returned value had the wrong type.
    ReturnTypeMismatch {
        function: String,
        expected: Type,
        found: Type,
    },
    /// A function that doesn't return `Unit` can finish without returning.
    MissingReturn { function: String, expected: Type },
    /// The value of an expression on its own line isn't used, so the line does
    /// nothing.
    UnusedValue,
    /// The last line of a block looks like it's meant to be the block's value,
    /// or what its function returns if `returned`, but only a block that's a
    /// single expression gives its value.
    LastLineNotValue { returned: bool },
    /// The blocks of an `if` or `match`, whose keyword it holds, give values of
    /// different types.
    BranchTypeMismatch {
        keyword: &'static str,
        expected: Type,
        found: Type,
    },
    /// An `if` without an `else` is used as a value, and its block gives one,
    /// so there isn't one when its condition doesn't hold.
    IfWithoutElse(Type),
    /// A `return` is in a top-level value.
    ReturnOutsideFunction,
    /// A field or method was used that the receiver's type doesn't have.
    NoMember { ty: Type, member: String },
    /// A static function was used that the type doesn't have.
    NoStaticFunction { ty: Type, function: String },
    /// An option or static function was used that the choice doesn't have.
    NoOption { ty: Type, option: String },
    /// A choice was constructed like a group, rather than from an option.
    ConstructedChoice(Type),
    /// A pattern can't match the type of value it's matched against.
    PatternMismatch { pattern: String, ty: Type },
    /// A pattern names an option of a different type to the matched value's.
    WrongPatternType { expected: Type, found: Type },
    /// A pattern names an option that the choice doesn't have.
    UnknownOption { ty: Type, option: String },
    /// A pattern that's assigned a value doesn't match every value, such as
    /// `missing`.
    RefutablePattern { pattern: String, missing: String },
    /// A pattern in a `match` can't be reached, since the ones before it
    /// match everything it does.
    UnreachablePattern(String),
    /// A `match` doesn't match some values, shown as these patterns, with
    /// `more` if there are more than are shown.
    MissingPatterns { patterns: Vec<String>, more: bool },
    /// A value was called whose type doesn't implement `Call`.
    NotCallable { name: String, ty: Type },
    /// A value was called with an input of a different type to its `Input`.
    WrongCallInput {
        name: String,
        expected: Type,
        found: Type,
    },
    /// A method or static function was used without calling it.
    MemberNotValue {
        ty: Type,
        member: String,
        kind: MemberKind,
    },
    /// A static function or option was used on a value, rather than its
    /// type.
    NeedsType {
        ty: Type,
        member: String,
        kind: MemberKind,
    },
    /// A field or method was used on a type, rather than a value of it.
    NeedsValue {
        ty: Type,
        member: String,
        kind: MemberKind,
    },
    /// `.` was used after a file's name, where `::` was probably meant.
    FileNotValue { file: String, member: String },
    /// A member was declared with the same name as another member of its
    /// type that it shares names with. Fields share names with methods, and
    /// options share names with static functions.
    MemberRedeclared {
        ty: Type,
        member: String,
        existing: MemberKind,
    },
    /// `self` was used outside the methods of an `impl`.
    SelfOutsideImpl,
    /// `Self` was used outside an `impl`.
    SelfTypeOutsideImpl,
    /// `self` was used in a static function, which isn't called on a value.
    SelfInStatic,
    /// No trait has this name.
    UnknownTrait(String),
    /// An `impl` is `with` something that isn't a trait.
    NotATrait(String),
    /// A trait's name was used as a value.
    TraitAsValue(String),
    /// A trait declares more than one alias or function with the same name.
    TraitMemberRedeclared { trait_name: String, member: String },
    /// An `impl` with a trait has an alias or function the trait doesn't
    /// declare.
    NotInTrait { trait_name: String, member: String },
    /// An `impl` without a trait has an alias, which only a trait can
    /// declare.
    ImplAliasWithoutTrait(String),
    /// A generic type was used without its arguments.
    GenericArgsNeeded(String),
    /// A type that isn't generic was given generic arguments.
    NotGeneric(String),
    /// A generic type was given the wrong number of arguments.
    WrongGenericCount {
        ty: String,
        expected: usize,
        found: usize,
    },
    /// A generic type was given a type for its parameter `param`, which stands
    /// for an integer if `is_value`, or an integer for one that stands for a
    /// type.
    WrongGenericKind {
        ty: String,
        param: String,
        is_value: bool,
        found: Type,
    },
    /// Something that stands for an integer, such as `Self.count` for an
    /// `Array`, was used as a type.
    ValueAsType(String),
    /// A generic type's `let` parameter `param` has a type other than `IntU`.
    GenericValueNotIntU { param: String, found: Type },
    /// An array has this many elements, including those of the arrays its
    /// elements hold, which is more than `ir::MAX_ELEMENTS`.
    ArrayTooLong(u64),
    /// An array's elements have different types.
    ArrayElementMismatch { expected: Type, found: Type },
    /// `[]` was used where the type of its elements can't be inferred.
    CannotInferElement,
    /// A generic type's name was used without arguments where they can't be
    /// inferred.
    CannotInferGeneric(String),
    /// A member was written without a type, as in `.none`, where the type
    /// can't be inferred.
    CannotInferImplicitType(String),
    /// A type made from a generic type, `ty`, has arguments that don't meet
    /// the generic type's `constraint`, since its parameter `param` is `arg`.
    UnmetTypeConstraint {
        ty: String,
        constraint: String,
        param: String,
        arg: Type,
    },
    /// A constraint in a generic type's `where` is on a type that isn't one
    /// of its parameters.
    TypeConstrainedNotParam { generic: String, ty: Type },
    /// A constraint in a generic type's or trait's `where` says what a type
    /// is, rather than which trait it implements.
    TypeConstraintNotTrait(String),
    /// A constraint in a trait's `where` is on a type that isn't one of its
    /// aliases.
    TraitConstrainedNotAlias { trait_name: String, ty: Type },
    /// `ty` implements `trait_name`, but the type it gives the trait's
    /// `alias`, `arg`, doesn't meet the trait's `constraint`.
    UnmetTraitConstraint {
        ty: Type,
        trait_name: String,
        constraint: String,
        alias: String,
        arg: Type,
    },
    /// An `impl` implements one of the standard library's traits that only
    /// the `implementors` it's named after implement, without one, such as
    /// `Tuple`.
    ImplementedBuiltIn {
        trait_name: &'static str,
        implementors: &'static str,
    },
    /// `Self.T` was used outside the `impl` of a generic type.
    SelfParamOutsideGeneric(String),
    /// `Self.T` names a parameter the `impl`'s generic type doesn't have.
    UnknownSelfParam { ty: Type, param: String },
    /// A constraint in an `impl`'s `where` is on a type that isn't one of
    /// the parameters of the `impl`'s generic type.
    ConstrainedNotParam(Type),
    /// `ty` only has `member` where the arguments of its generic type meet
    /// `constraint`, but its parameter `param` is `arg`, which doesn't.
    UnmetConstraint {
        ty: Type,
        member: String,
        constraint: String,
        param: String,
        arg: Type,
    },
    /// A call has none of the functions that share its name that it could
    /// mean, which are `candidates`.
    NoMatchingOverload {
        function: String,
        candidates: Vec<String>,
    },
    /// A call or a function used as a value could mean more than one of the
    /// functions that share its name, which are `candidates`.
    AmbiguousOverload {
        function: String,
        candidates: Vec<String>,
    },
    /// A generic type was given arguments nested too deeply, which means a
    /// type uses itself with ever larger arguments.
    GenericTooDeep(String),
    /// A generic type was declared inside a function.
    GenericInFunction(String),
    /// The type `ty`, declared inside a function, uses the generic parameter
    /// `param`, from outside it.
    GenericParamInLocalType { ty: String, param: String },
    /// What the generic parameters `params` of `function` stand for can't be
    /// inferred where it's called or used as a value.
    CannotInferGenericFn {
        function: String,
        params: Vec<String>,
    },
    /// An alias that's inferred from an `impl`'s signatures was used in them,
    /// or in another of its aliases, without being given.
    InferredAliasUsed(String),
    /// An `impl` doesn't give one of its trait's aliases, which can't be
    /// inferred since none of the `impl`'s functions use it.
    UninferableAlias {
        ty: String,
        trait_name: String,
        alias: String,
    },
    /// An `impl` with a trait implements one of its functions with a
    /// different signature to the trait's, which is `expected`.
    TraitFnMismatch {
        trait_name: String,
        expected: String,
    },
    /// An operator was used on a type that doesn't implement the trait from
    /// the standard library that it calls a function of, such as `Add` for
    /// `+`.
    NotImplemented {
        op: &'static str,
        trait_name: &'static str,
        found: Type,
    },
    /// `/` was used on an integer, which is `found`, but integers are divided
    /// with `idiv`, so it's clear the result is a whole number.
    DividedInteger { found: Type },
    /// An `impl` with a trait doesn't implement one of its functions, which
    /// is `expected`, as the trait writes it.
    MissingTraitMember {
        ty: String,
        trait_name: String,
        expected: String,
    },
    /// A value of a type that isn't `Copy` was used after `by` consumed it,
    /// which says what did, such as `` `List<Int>.append` ``.
    UsedAfterConsumed {
        name: String,
        by: String,
        when: Consumption,
    },
    /// A value of a type that isn't `Copy`, part of the local `whole`, was
    /// used after `whole` was consumed by what `by` says, or given a new
    /// value if that's `None`, on the paths `when` says.
    UsedAfterWholeConsumed {
        name: String,
        whole: String,
        by: Option<String>,
        when: Consumption,
    },
    /// A value of a type that isn't `Copy` was used after `part`, which
    /// overlaps it as `overlap` says, was consumed by what `by` says, on the
    /// paths `when` says.
    UsedAfterPartConsumed {
        name: String,
        part: String,
        by: String,
        when: Consumption,
        overlap: Overlap,
    },
    /// A value was used after it was dropped, on the paths `when` says.
    UsedAfterDropped { name: String, when: Consumption },
    /// A value of a type that isn't `Copy`, part of the local `whole`, was
    /// used after `whole` was dropped, on the paths `when` says.
    UsedAfterWholeDropped {
        name: String,
        whole: String,
        when: Consumption,
    },
    /// A value of a type that isn't `Copy` was consumed where it's only
    /// borrowed.
    ConsumedBorrowed { name: String, borrowed: Borrowed },
    /// A value of a type that isn't `Copy` was consumed while a call it's
    /// part of borrows it, so the call would get a value that no longer
    /// exists.
    ConsumedWhileLent(String),
    /// A `var` was given a new value by an argument of a call that also uses
    /// the value it had before, or part of a tuple that does, which would be
    /// dropped before it's used.
    AssignedWhileLent(String),
    /// Part of the local `whole`, shown as `name`, was consumed, but `by`,
    /// which gave it, doesn't say where in `whole` it is, so what's left of
    /// `whole` couldn't be dropped.
    ConsumedUnplaced {
        name: String,
        whole: String,
        by: String,
    },
    /// A value shown as `name`, which might be part of any of `wholes`,
    /// depending on which path ran, was consumed, so which of them would
    /// still need dropping isn't known.
    ConsumedEither { name: String, wholes: Vec<String> },
    /// A value shown as `name` was consumed, but it's built around part of
    /// the local `whole`, which it only borrows.
    ConsumedHolder { name: String, whole: String },
    /// A value shown as `name` was consumed, but more than one part of it is
    /// part of the local `whole`, which would be consumed twice.
    ConsumedTwice { name: String, whole: String },
    /// Part of a value of `ty`, which implements `Drop` itself, was
    /// consumed outside the file declaring `ty`, which would stop the value
    /// being dropped as `ty` says.
    TakenApart { name: String, ty: Type },
    /// A method that returns `borrowing` returned a value, part of `name`,
    /// that's borrowed from something other than `self`, which its callers
    /// would keep borrowing after it could have stopped existing.
    ReturnedBorrowed(String),
    /// A function returned a value shown as `name`, which might be part of
    /// what it borrows from its callers, but might also be part of the local
    /// `whole`, or a value of its own if that's `None`, which is dropped when
    /// it returns.
    ReturnedPart { name: String, whole: Option<String> },
    /// A function implementing a trait's, which doesn't return `borrowing`,
    /// returned a value shown as `name`, which it borrows from its callers.
    ReturnedInTraitFn(String),
    /// A method that returns `borrowing` only some of the tuple it returns
    /// returned a value shown as `name`, which borrows something in another
    /// element of it.
    ReturnedUndeclared(String),
    /// A returned value, shown as `name`, is built from calls that can each
    /// give several things, in too many combinations to tell apart.
    TooManyShapes(String),
    /// A function whose parameters, which are `input`, aren't all `Copy` was
    /// used as a value, whose `Fn` would borrow its arguments, which the
    /// function could consume.
    NotCopyFnInput(Type),
    /// An `impl` implements `Copy`, which every type implements unless it
    /// opts out.
    ImplementedCopy,
    /// An `impl` opts out of a trait other than `Copy`, which is the only
    /// one that can be opted out of.
    OptedOutOfTrait(String),
    /// An `impl` opts an alias out of `Copy`, rather than the type it's for.
    OptedOutAlias(String),
    /// An `impl` opts a type out of `Copy` outside the file declaring it.
    OptedOutElsewhere(String),
    /// An `impl` implements `Drop` for an alias, rather than the type it's
    /// for.
    DropForAlias(String),
    /// An `impl` implements `Drop` for a type outside the file declaring it.
    DropElsewhere(String),
    /// An `impl` of `Drop` has a `where`.
    ConstrainedDrop(String),
    /// A method with `Drop`'s `drop`'s name and no parameters was declared
    /// outside an `impl` of `Drop`, for the type shown.
    DropOutsideImpl(String),
}

/// Which paths to where a value is used consumed it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consumption {
    /// Every path, so it's never usable there.
    Always,
    /// Only some, such as only one block of an `if`.
    Sometimes,
    /// A path through an earlier run of the loop it's used in.
    EarlierRun,
}

/// How a value overlaps another that's part of the same local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlap {
    /// The other is part of it.
    Holds,
    /// They're the same value, given different names, as `left` is if it's
    /// bound by `let left = pair.left`.
    Same,
    /// Where it is in the local isn't known, so they might overlap.
    Unknown,
}

/// Why a value is borrowed, so it can't be consumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Borrowed {
    /// It's a parameter that isn't `consuming`, so the caller still has it.
    Parameter,
    /// It's `self` in a method that isn't a `consuming fn`.
    SelfValue,
    /// It's bound by a pattern from part of a borrowed value.
    Part,
    /// It's a top-level value, which other top-level values can use in any
    /// order.
    TopLevel,
}

/// What kind of member of a type something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    Field,
    Method,
    StaticFunction,
    /// An option of a choice.
    Option,
}

impl MemberKind {
    /// The kind with "a" or "an" before it, such as "an option".
    fn with_article(self) -> String {
        match self {
            Self::Option => format!("an {self}"),
            _ => format!("a {self}"),
        }
    }
}

impl fmt::Display for MemberKind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Field => write!(f, "field"),
            Self::Method => write!(f, "method"),
            Self::StaticFunction => write!(f, "static function"),
            Self::Option => write!(f, "option"),
        }
    }
}

/// `name`, without the end of it if it's too long to read.
fn shortened(name: &str) -> String {
    const MAX_CHARS: usize = 100;

    match name.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => format!("{}...", &name[..end]),
        None => name.to_string(),
    }
}

/// Formats `items` as "`a`", "`a` and `b`", or "`a`, `b` and `c`", using
/// `conjunction` in place of "and".
fn quoted_list(items: &[String], conjunction: &str) -> String {
    let quoted: Vec<_> = items.iter().map(|item| format!("`{item}`")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} {conjunction} {last}", rest.join(", ")),
        None => String::new(),
    }
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Undeclared(name) => write!(f, "`{name}` is not declared"),
            Self::Captured(name) => write!(
                f,
                "functions can't use `{name}`, because it is declared outside the function"
            ),
            Self::Ambiguous { name, files } => write!(
                f,
                "`{name}` is declared in {}, so it must be qualified",
                quoted_list(files, "and")
            ),
            Self::UnknownFile(path) => write!(f, "cannot find file `{path}`"),
            Self::UnknownModule(path) => write!(f, "cannot find module `{path}`"),
            Self::ModuleNotFile {
                path,
                aliased: false,
            } => write!(
                f,
                "`{path}` is a module, so use `{path}/` to import every file in it"
            ),
            Self::ModuleNotFile {
                path,
                aliased: true,
            } => write!(
                f,
                "`{path}` is a module, so it can't have an alias, but `{path}/` imports every file in it"
            ),
            Self::PathAboveRoot(path) => write!(f, "`{path}` goes above the root directory"),
            Self::FileNotModule(path) => {
                write!(
                    f,
                    "`{path}` is a file, so use it without the trailing slash"
                )
            }
            Self::PathWithoutStart(paths) => write!(
                f,
                "paths start with `./` or `/`, so use {}",
                quoted_list(paths, "or")
            ),
            Self::NotImported(path) => write!(f, "`{path}` is not an imported file"),
            Self::FileAliasedTwice { file, alias } => {
                write!(f, "`{file}` is already imported as `{alias}`")
            }
            Self::EmptyModule(import) => {
                write!(
                    f,
                    "`{import}` doesn't contain any files that can be imported"
                )
            }
            Self::PackageNotFile(package) => write!(
                f,
                "`{package}` is a package, so use one of its files, such as `{package}/bool`"
            ),
            Self::ConstructedOutsideFile { ty, file } => write!(
                f,
                "`{ty}` can only be constructed in `{file}`, which declares it"
            ),
            Self::ConstructedPrimitive(ty) => write!(
                f,
                "`{ty}` is a primitive, so it can only be created by the compiler, such as with a literal"
            ),
            Self::PrimitiveOutsideStdlib(name) => write!(
                f,
                "`{name}` can't be a primitive, since only the standard library can declare them"
            ),
            Self::NotAFile(name) => {
                write!(f, "`{name}` is not a file, so it can't be followed by `::`")
            }
            Self::FileNameClash { name, files } => write!(
                f,
                "`{name}` is the name of {}, so use `as` to give them different names",
                quoted_list(files, "and")
            ),
            Self::CyclicValue(name) => write!(f, "`{name}` depends on its own value"),
            Self::CyclicAlias(name) => write!(f, "`{name}` is an alias of itself"),
            Self::RecursiveType(name) => write!(f, "`{name}` contains itself"),
            Self::TooManyOptions(name) => write!(
                f,
                "`{name}` has more than {} options, which is the most a choice can have",
                ir::MAX_OPTIONS
            ),
            Self::Redeclared(name) => write!(f, "`{name}` is already declared"),
            Self::AssignToConstant(name) => {
                write!(
                    f,
                    "cannot assign to `{name}` because it was declared with `let`"
                )
            }
            Self::InvalidOperand {
                op,
                expected,
                found,
            } => write!(f, "operator `{op}` expects `{expected}`, found `{found}`"),
            Self::IntOutOfRange {
                value,
                ty,
                min,
                max,
            } => write!(
                f,
                "`{value}` doesn't fit in `{ty}`, which holds `{min}` to `{max}`"
            ),
            Self::AssignTypeMismatch {
                name,
                expected,
                found,
            } => write!(
                f,
                "cannot assign `{found}` to `{name}`, which has type `{expected}`"
            ),
            Self::ConditionNotBool { keyword, found } => {
                write!(f, "`{keyword}` condition must be `Bool`, found `{found}`")
            }
            Self::RequireElseFinishes => write!(
                f,
                "the `else` of `require` must not finish, so it needs to `return`, `break`, \
                 `continue`, or call a function that returns `Never`, such as `exit()`, on \
                 every path"
            ),
            Self::LoopNotFound(keyword) => {
                write!(f, "`{keyword}` isn't inside a loop in the same function")
            }
            Self::LabelRequired(keyword) => write!(
                f,
                "`{keyword}` needs a loop's label when it's inside more than one, as in \
                 `{keyword} outer`"
            ),
            Self::LabelNotFound { keyword, label } => write!(
                f,
                "`{keyword} {label}` isn't inside a loop labelled `{label}` in the same function"
            ),
            Self::LabelRedeclared(label) => {
                write!(f, "`{label}` already labels a loop that this one is inside")
            }
            Self::UnknownType(name) => write!(f, "unknown type `{name}`"),
            Self::NotAFunction(name) => write!(f, "`{name}` is not a function"),
            Self::NotAType(name) => write!(f, "`{name}` is not a type"),
            Self::AssignToFunction(name) => {
                write!(f, "cannot assign to `{name}`, since it's a function")
            }
            Self::TypeAsValue(name) => write!(f, "`{name}` is a type, not a value"),
            Self::WrongArgumentCount {
                function,
                expected,
                found,
            } => {
                let s = if *expected == 1 { "" } else { "s" };
                write!(
                    f,
                    "`{function}` takes {expected} argument{s}, found {found}"
                )
            }
            Self::WrongLabel {
                function,
                expected,
                found,
            } => match (expected, found) {
                (Some(expected), Some(found)) => write!(
                    f,
                    "argument to `{function}` should be labelled `{expected}`, found `{found}`"
                ),
                (Some(expected), None) => write!(
                    f,
                    "argument to `{function}` is missing the label `{expected}`"
                ),
                (None, Some(found)) => write!(
                    f,
                    "argument to `{function}` should not have a label, found `{found}`"
                ),
                (None, None) => write!(f, "argument to `{function}` has the wrong label"),
            },
            Self::WrongFieldCount {
                ty,
                expected,
                found,
            } => {
                let s = if *expected == 1 { "" } else { "s" };
                write!(f, "`{ty}` has {expected} field{s}, found {found}")
            }
            Self::WrongField {
                ty,
                expected,
                found,
            } => write!(f, "expected field `{expected}` of `{ty}`, found `{found}`"),
            Self::FieldTypeMismatch {
                ty,
                field,
                expected,
                found,
            } => write!(
                f,
                "field `{field}` of `{ty}` expects `{expected}`, found `{found}`"
            ),
            Self::ArgumentTypeMismatch {
                function,
                param,
                position,
                expected,
                found,
            } => match param {
                Some(param) => write!(
                    f,
                    "argument `{param}` of `{function}` expects `{expected}`, found `{found}`"
                ),
                None => write!(
                    f,
                    "argument {position} of `{function}` expects `{expected}`, found `{found}`"
                ),
            },
            Self::MissingReturnValue { function, expected } => {
                write!(f, "`{function}` must return a value of type `{expected}`")
            }
            Self::ReturnTypeMismatch {
                function,
                expected,
                found,
            } => write!(f, "`{function}` must return `{expected}`, found `{found}`"),
            Self::MissingReturn { function, expected } => write!(
                f,
                "`{function}` must return a value of type `{expected}` on every path"
            ),
            Self::UnusedValue => write!(
                f,
                "this value isn't used, so it does nothing, and only a call's can be left unused"
            ),
            Self::LastLineNotValue { returned: true } => write!(
                f,
                "this needs a `return`, since a value is only returned without one if it's all \
                 there is in the function or block"
            ),
            Self::LastLineNotValue { returned: false } => write!(
                f,
                "this isn't the block's value, since only a block that's a single expression \
                 gives one"
            ),
            Self::BranchTypeMismatch {
                keyword,
                expected,
                found,
            } => write!(
                f,
                "every block of this `{keyword}` must give the same type, but others give \
                 `{expected}`, and this gives `{found}`"
            ),
            Self::IfWithoutElse(found) => write!(
                f,
                "this `if` gives `{found}`, so it needs an `else` to give a value when its \
                 condition isn't met"
            ),
            Self::ReturnOutsideFunction => write!(f, "`return` isn't inside a function"),
            Self::NoStaticFunction { ty, function } => {
                write!(f, "`{ty}` has no static function `{function}`")
            }
            Self::NoOption { ty, option } => {
                write!(f, "`{ty}` has no option or static function `{option}`")
            }
            Self::PatternMismatch { pattern, ty } => {
                write!(f, "pattern `{pattern}` can't match `{ty}`")
            }
            Self::WrongPatternType { expected, found } => write!(
                f,
                "`match` is on `{expected}`, so it can't match an option of `{found}`"
            ),
            Self::UnknownOption { ty, option } => {
                write!(f, "`{ty}` has no option `{option}`")
            }
            Self::RefutablePattern { pattern, missing } => write!(
                f,
                "pattern `{pattern}` doesn't match every value, such as `{missing}`, so it can only be used in a `match`"
            ),
            Self::UnreachablePattern(pattern) => write!(
                f,
                "pattern `{pattern}` can't be reached, since the patterns before it match everything it does"
            ),
            Self::MissingPatterns { patterns, more } => {
                let s = if patterns.len() == 1 && !more {
                    ""
                } else {
                    "s"
                };
                let patterns = if *more {
                    let quoted: Vec<_> = patterns
                        .iter()
                        .map(|pattern| format!("`{pattern}`"))
                        .collect();
                    format!("{} and others", quoted.join(", "))
                } else {
                    quoted_list(patterns, "and")
                };
                write!(f, "`match` is missing the pattern{s} {patterns}")
            }
            Self::ConstructedChoice(ty) => write!(
                f,
                "`{ty}` is a choice, so it can only be created from one of its options"
            ),
            Self::NoMember { ty, member } => {
                write!(f, "`{ty}` has no field or method `{member}`")
            }
            Self::NotCallable { name, ty } => write!(
                f,
                "`{name}` is `{ty}`, which doesn't implement `Call`, so it can't be called"
            ),
            Self::WrongCallInput {
                name,
                expected,
                found,
            } => write!(
                f,
                "`{name}` is called with `{expected}`, but was given `{found}`"
            ),
            Self::MemberNotValue { ty, member, kind } => {
                write!(f, "`{ty}.{member}` is {}, not a value", kind.with_article())
            }
            Self::NeedsType { ty, member, kind } => write!(
                f,
                "`{ty}.{member}` is {}, so it must be used on `{ty}` itself rather than a value",
                kind.with_article()
            ),
            Self::NeedsValue { ty, member, kind } => write!(
                f,
                "`{ty}.{member}` is {}, so it must be used on a value of `{ty}` rather than `{ty}` itself",
                kind.with_article()
            ),
            Self::FileNotValue { file, member } => write!(
                f,
                "`{file}` is a file, not a value, so use `{file}::{member}` to refer to a name in it"
            ),
            Self::MemberRedeclared {
                ty,
                member,
                existing,
            } => write!(
                f,
                "`{ty}` already has {} `{member}`",
                existing.with_article()
            ),
            Self::SelfOutsideImpl => write!(f, "`self` can only be used inside an `impl`"),
            Self::SelfTypeOutsideImpl => {
                write!(f, "`Self` can only be used inside an `impl` or a `trait`")
            }
            Self::SelfInStatic => write!(f, "`self` can't be used in a static function"),
            Self::UnknownTrait(name) => write!(f, "unknown trait `{name}`"),
            Self::NotATrait(name) => write!(f, "`{name}` is not a trait"),
            Self::TraitAsValue(name) => write!(f, "`{name}` is a trait, not a value"),
            Self::TraitMemberRedeclared { trait_name, member } => {
                write!(f, "trait `{trait_name}` already declares `{member}`")
            }
            Self::NotInTrait { trait_name, member } => {
                write!(f, "`{member}` is not declared by trait `{trait_name}`")
            }
            Self::ImplAliasWithoutTrait(name) => write!(
                f,
                "`alias {name}` can only be given in an `impl` with a trait that declares it"
            ),
            Self::GenericArgsNeeded(name) => write!(
                f,
                "`{name}` is generic, so it needs arguments, as in `{name}<...>`"
            ),
            Self::NotGeneric(name) => {
                write!(f, "`{name}` isn't generic, so it can't be given arguments")
            }
            Self::WrongGenericCount {
                ty,
                expected,
                found,
            } => {
                let s = if *expected == 1 { "" } else { "s" };
                write!(
                    f,
                    "`{ty}` has {expected} generic parameter{s}, but was given {found}"
                )
            }
            Self::WrongGenericKind {
                ty,
                param,
                is_value,
                found,
            } => {
                let expected = if *is_value { "an integer" } else { "a type" };
                write!(f, "`{ty}` needs {expected} for `{param}`, not `{found}`")
            }
            Self::ValueAsType(name) => write!(
                f,
                "`{name}` is an integer rather than a type, so it can only be given to a \
                 generic type, as in `Array<Int, {name}>`"
            ),
            Self::GenericValueNotIntU { param, found } => write!(
                f,
                "generic parameters that are integers can only be `IntU`, so `{param}` can't be \
                 `{found}`"
            ),
            Self::ArrayTooLong(count) => write!(
                f,
                "an `Array` can have at most {} elements, including those of arrays inside it, \
                 not {count}, but a `List` can have more",
                ir::MAX_ELEMENTS
            ),
            Self::ArrayElementMismatch { expected, found } => write!(
                f,
                "every element of an array must have the same type, but this is `{found}` and \
                 the first is `{expected}`"
            ),
            Self::CannotInferElement => write!(
                f,
                "the type of the elements of `[]` can't be inferred here, so it must be given, \
                 as in `let name: Array<Int, 0> = []`"
            ),
            Self::CannotInferGeneric(name) => write!(
                f,
                "the arguments of `{name}` can't be inferred here, so they must be given, as in `{name}<...>`"
            ),
            Self::CannotInferImplicitType(member) => write!(
                f,
                "the type of `.{member}` can't be inferred here, so it must be given, as in `Type.{member}`"
            ),
            Self::UnmetTypeConstraint {
                ty,
                constraint,
                param,
                arg,
            } => write!(
                f,
                "`{ty}` can only be used where `{constraint}`, but its `{param}` is `{arg}`"
            ),
            Self::TypeConstrainedNotParam { generic, ty } => write!(
                f,
                "only the generic parameters of `{generic}` can be constrained, not `{ty}`"
            ),
            Self::TypeConstraintNotTrait(constraint) => write!(
                f,
                "only an `impl`'s constraints can say exactly what a type is, so this must say \
                 which trait it implements, as in `T == some Equate`, not `{constraint}`"
            ),
            Self::TraitConstrainedNotAlias { trait_name, ty } => write!(
                f,
                "only the aliases of `{trait_name}` can be constrained, not `{ty}`"
            ),
            Self::UnmetTraitConstraint {
                ty,
                trait_name,
                constraint,
                alias,
                arg,
            } => write!(
                f,
                "`{ty}` can only implement `{trait_name}` where `{constraint}`, but its `{alias}` \
                 is `{arg}`"
            ),
            Self::ImplementedBuiltIn {
                trait_name,
                implementors,
            } => write!(
                f,
                "`{trait_name}` can't be implemented, since every {implementors} implements it, \
                 and nothing else can"
            ),
            Self::SelfParamOutsideGeneric(param) => write!(
                f,
                "`Self.{param}` can only be used in the `impl` of a generic type"
            ),
            Self::UnknownSelfParam { ty, param } => {
                write!(f, "`{ty}` has no generic parameter `{param}`")
            }
            Self::ConstrainedNotParam(ty) => write!(
                f,
                "only the generic parameters of the `impl`'s type, such as `Self.T`, can be \
                 constrained, not `{ty}`"
            ),
            Self::NoMatchingOverload {
                function,
                candidates,
            } => write!(
                f,
                "no `{function}` takes these arguments, since it can only be {}",
                quoted_list(candidates, "or")
            ),
            Self::AmbiguousOverload {
                function,
                candidates,
            } => write!(
                f,
                "`{function}` is ambiguous here, since it could be {}",
                quoted_list(candidates, "or")
            ),
            Self::UnmetConstraint {
                ty,
                member,
                constraint,
                param,
                arg,
            } => write!(
                f,
                "`{ty}` only has `{member}` where `{constraint}`, but its `{param}` is `{arg}`"
            ),
            Self::GenericTooDeep(ty) => write!(
                f,
                "`{}` nests generic types too deeply, which usually means something generic uses itself with different arguments",
                shortened(ty)
            ),
            Self::GenericInFunction(name) => write!(
                f,
                "`{name}` can't be generic, since only types at the top level can be"
            ),
            Self::GenericParamInLocalType { ty, param } => write!(
                f,
                "`{ty}` can't use the generic parameter `{param}`, since it's declared inside a \
                 function, and only types at the top level can be generic"
            ),
            Self::CannotInferGenericFn { function, params } => write!(
                f,
                "{} of `{function}` can't be inferred here, from what it's given or what it's \
                 used as",
                quoted_list(params, "and")
            ),
            Self::InferredAliasUsed(name) => write!(
                f,
                "`{name}` is inferred from this `impl`'s signatures, so they can't use it unless it's given with `alias {name} = ...`"
            ),
            Self::UninferableAlias {
                ty,
                trait_name,
                alias,
            } => write!(
                f,
                "`impl {ty} with {trait_name}` must give `alias {alias}`, since it can't be inferred from the `impl`'s functions"
            ),
            Self::TraitFnMismatch {
                trait_name,
                expected,
            } => write!(
                f,
                "trait `{trait_name}` declares this function as `{expected}`"
            ),
            Self::MissingTraitMember {
                ty,
                trait_name,
                expected,
            } => write!(f, "`impl {ty} with {trait_name}` is missing `{expected}`"),
            Self::NotImplemented {
                op,
                trait_name,
                found,
            } => write!(
                f,
                "operator `{op}` expects a type that implements `{trait_name}`, found `{found}`"
            ),
            Self::DividedInteger { found } => write!(
                f,
                "`{found}` is an integer, so it's divided with `idiv` rather than `/`, as in \
                 `a.idiv(b)`, which rounds towards zero"
            ),
            Self::UsedAfterConsumed { name, by, when } => match when {
                Consumption::Always => {
                    write!(f, "cannot use `{name}` because it was consumed by {by}")
                }
                Consumption::Sometimes => write!(
                    f,
                    "cannot use `{name}` because it might have been consumed by {by}"
                ),
                Consumption::EarlierRun => write!(
                    f,
                    "cannot use `{name}` because it was consumed by {by} in an earlier run of \
                     the loop"
                ),
            },
            Self::UsedAfterWholeConsumed {
                name,
                whole,
                by,
                when,
            } => {
                let what = match by {
                    Some(by) => format!("consumed by {by}"),
                    None => "given a new value".to_string(),
                };
                match when {
                    Consumption::Always => write!(
                        f,
                        "cannot use `{name}` because it's part of `{whole}`, which was {what}"
                    ),
                    Consumption::Sometimes => write!(
                        f,
                        "cannot use `{name}` because it's part of `{whole}`, which might have \
                         been {what}"
                    ),
                    Consumption::EarlierRun => write!(
                        f,
                        "cannot use `{name}` because it's part of `{whole}`, which was {what} in \
                         an earlier run of the loop"
                    ),
                }
            }
            Self::UsedAfterPartConsumed {
                name,
                part,
                by,
                when,
                overlap,
            } => {
                let what = match when {
                    Consumption::Always => format!("was consumed by {by}"),
                    Consumption::Sometimes => format!("might have been consumed by {by}"),
                    Consumption::EarlierRun => {
                        format!("was consumed by {by} in an earlier run of the loop")
                    }
                };
                match overlap {
                    Overlap::Holds => write!(
                        f,
                        "cannot use `{name}` because `{part}`, which is part of it, {what}"
                    ),
                    Overlap::Same => write!(
                        f,
                        "cannot use `{name}` because `{part}`, which is the same value, {what}"
                    ),
                    Overlap::Unknown => write!(
                        f,
                        "cannot use `{name}` because it might overlap `{part}`, which {what}"
                    ),
                }
            }
            Self::UsedAfterDropped { name, when } => match when {
                Consumption::Always => write!(f, "cannot use `{name}` because it was dropped"),
                Consumption::Sometimes => {
                    write!(f, "cannot use `{name}` because it might have been dropped")
                }
                Consumption::EarlierRun => write!(
                    f,
                    "cannot use `{name}` because it was dropped in an earlier run of the loop"
                ),
            },
            Self::UsedAfterWholeDropped { name, whole, when } => match when {
                Consumption::Always => write!(
                    f,
                    "cannot use `{name}` because it's part of `{whole}`, which was dropped"
                ),
                Consumption::Sometimes => write!(
                    f,
                    "cannot use `{name}` because it's part of `{whole}`, which might have been \
                     dropped"
                ),
                Consumption::EarlierRun => write!(
                    f,
                    "cannot use `{name}` because it's part of `{whole}`, which was dropped in an \
                     earlier run of the loop"
                ),
            },
            Self::ConsumedBorrowed { name, borrowed } => match borrowed {
                Borrowed::Parameter => write!(
                    f,
                    "cannot consume `{name}` because it's a parameter, which is borrowed \
                     unless it's declared `consuming`"
                ),
                Borrowed::SelfValue => write!(
                    f,
                    "cannot consume `{name}` because it's borrowed in a method that isn't a \
                     `consuming fn`"
                ),
                Borrowed::Part => write!(
                    f,
                    "cannot consume `{name}` because it's part of a borrowed value"
                ),
                Borrowed::TopLevel => write!(
                    f,
                    "cannot consume the top-level value `{name}`, since top-level values are \
                     only borrowed"
                ),
            },
            Self::ConsumedWhileLent(name) => write!(
                f,
                "cannot consume `{name}` because the call or tuple it's in also borrows it"
            ),
            Self::AssignedWhileLent(name) => write!(
                f,
                "cannot assign to `{name}` because the call or tuple it's in uses the value it \
                 already has"
            ),
            Self::ConsumedUnplaced { name, whole, by } => write!(
                f,
                "cannot consume `{name}` because {by} doesn't say where in `{whole}` it is, \
                 so what's left of `{whole}` couldn't be dropped"
            ),
            Self::ConsumedEither { name, wholes } => write!(
                f,
                "cannot consume `{name}` because it could be part of {}, so which of them would \
                 still need dropping isn't known",
                quoted_list(wholes, "or")
            ),
            Self::ConsumedHolder { name, whole } => write!(
                f,
                "cannot consume `{name}` because it only borrows what it holds from `{whole}`"
            ),
            Self::ConsumedTwice { name, whole } => write!(
                f,
                "cannot consume `{name}` because it holds the same part of `{whole}` more than once"
            ),
            Self::TakenApart { name, ty } => write!(
                f,
                "cannot consume `{name}` because it's part of a `{ty}`, which implements \
                 `Drop` itself, so it can only be taken apart in the file declaring it"
            ),
            Self::ReturnedBorrowed(name) => write!(
                f,
                "a method that returns `borrowing` can only return part of `self`, which its \
                 callers borrow it from, but `{name}` is borrowed from somewhere else"
            ),
            Self::ReturnedPart { name, whole } => {
                let what = match whole {
                    Some(whole) => format!("borrow from `{whole}`"),
                    None => "be a value of its own".to_string(),
                };
                write!(
                    f,
                    "cannot return `{name}` because it might {what}, which is dropped when the \
                     function returns"
                )
            }
            Self::ReturnedInTraitFn(name) => write!(
                f,
                "cannot return `{name}` because it's borrowed, and the trait this function \
                 implements doesn't say that what it returns is"
            ),
            Self::ReturnedUndeclared(name) => write!(
                f,
                "cannot return `{name}` because it's borrowed in an element that the return type \
                 doesn't say is `borrowing`"
            ),
            Self::TooManyShapes(name) => write!(
                f,
                "cannot return `{name}` because what it's built from could be borrowed or new in \
                 too many different ways"
            ),
            Self::NotCopyFnInput(input) => write!(
                f,
                "a function used as a value can only have `Copy` parameters, since an `Fn`'s \
                 `call` borrows its arguments, but its parameters are `{input}`"
            ),
            Self::ImplementedCopy => write!(
                f,
                "`Copy` can't be implemented, since every type implements it unless it opts \
                 out, as in `impl Name with ~Copy {{}}`"
            ),
            Self::OptedOutOfTrait(trait_name) => {
                write!(f, "only `Copy` can be opted out of, not `{trait_name}`")
            }
            Self::OptedOutAlias(alias) => write!(
                f,
                "`{alias}` is an alias, so it can't opt out of `Copy`, but the type it's for \
                 can, in the file declaring it"
            ),
            Self::OptedOutElsewhere(ty) => write!(
                f,
                "`{ty}` can only opt out of `Copy` in the file declaring it"
            ),
            Self::DropForAlias(alias) => write!(
                f,
                "`{alias}` is an alias, so it can't implement `Drop`, but the type it's for can, \
                 in the file declaring it"
            ),
            Self::DropElsewhere(ty) => {
                write!(
                    f,
                    "`{ty}` can only implement `Drop` in the file declaring it"
                )
            }
            Self::ConstrainedDrop(ty) => write!(
                f,
                "`impl {ty} with Drop` can't have a `where`, since every value of a type is \
                 dropped the same way"
            ),
            Self::DropOutsideImpl(ty) => write!(
                f,
                "`fn drop()` is `Drop`'s, so it can only be declared in `impl {ty} with Drop`"
            ),
        }
    }
}
