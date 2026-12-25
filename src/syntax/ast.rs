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

use std::{fmt, iter};

/// Where something is written in its file, as a range of bytes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    /// The span from the start of this one to the end of `other`.
    pub fn to(self, other: Self) -> Self {
        Self {
            start: self.start,
            end: other.end,
        }
    }
}

/// The path to a file or a module, as in `use /dir/other` or `use /dir/`. Paths
/// only appear in `use`s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportPath {
    /// `/dir/other`: from the root of the project, or of its package if the
    /// current file is in one.
    Absolute(Vec<String>),
    /// `./dir/other`: from the directory of the current file, within its
    /// package if it's in one.
    Relative(Vec<String>),
    /// `../dir/other`: from this many directories above the directory of the
    /// current file, which can't go above the root of the project or its
    /// package. `..` can only be at the start of a path, so this is the only way
    /// a path can go up.
    Parent(usize, Vec<String>),
    /// `stdlib/core`: from the root of a package, whose name comes first. Only
    /// a directory can have just the one segment, as in `stdlib/`.
    Package(Vec<String>),
    /// `other`: by name alone, which never leads to a file, but is parsed so that
    /// the checker can explain why.
    Named(String),
}

impl fmt::Display for ImportPath {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Absolute(segments) => write!(f, "/{}", segments.join("/")),
            Self::Relative(segments) => write!(f, "./{}", segments.join("/")),
            Self::Parent(up, segments) => write!(f, "{}{}", "../".repeat(*up), segments.join("/")),
            Self::Package(segments) => write!(f, "{}", segments.join("/")),
            Self::Named(name) => write!(f, "{name}"),
        }
    }
}

/// What a `use` imports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Import {
    /// `use /dir/other` or `use /dir/other as renamed`: one file, whose names
    /// are qualified by its alias if it has one, and otherwise by its own name.
    File {
        path: ImportPath,
        alias: Option<String>,
    },
    /// `use /dir/`: a module, which is every file in a directory, including
    /// those in its subdirectories, given the directory's path.
    /// The path can be empty, as in `use ./`, or just a package's name, as in
    /// `use stdlib/`.
    Module(ImportPath),
}

impl fmt::Display for Import {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::File { path, alias: None } => write!(f, "{path}"),
            Self::File {
                path,
                alias: Some(alias),
            } => write!(f, "{path} as {alias}"),
            // An empty path already ends in a `/`.
            Self::Module(
                path @ (ImportPath::Absolute(segments)
                | ImportPath::Relative(segments)
                | ImportPath::Parent(_, segments)),
            ) if segments.is_empty() => {
                write!(f, "{path}")
            }
            Self::Module(path) => write!(f, "{path}/"),
        }
    }
}

/// A name, optionally qualified by the name of the file it's declared in, as
/// in `f` or `other::f`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Name {
    pub file: Option<String>,
    pub name: String,
    pub span: Span,
}

impl Name {
    /// A name without a file.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            file: None,
            name: name.into(),
            span: Span::default(),
        }
    }

    /// Whether this is the keyword `Self`.
    pub fn is_self(&self) -> bool {
        self.file.is_none() && self.name == "Self"
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.file {
            Some(file) => write!(f, "{file}::{}", self.name),
            None => write!(f, "{}", self.name),
        }
    }
}

/// A type as it's written, such as `Int`, `other::User`, the tuple
/// `(x: Int, y: Int)`, or the generic type `Optional<Int>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeName {
    Named(Name),
    Tuple(Vec<TupleElement>),
    /// A generic type, given what its generic parameters stand for: types, or
    /// a `Value` for each parameter written with `let`.
    Generic {
        name: Name,
        args: Vec<TypeName>,
    },
    /// `Self.T`: what the generic parameter `T` of the `impl`'s type stands
    /// for.
    SelfParam(String, Span),
    /// An integer, such as the `3` in `Array<Int, 3>`. It isn't a type, so
    /// it's only ever an argument of a generic type.
    Value(u64, Span),
}

impl TypeName {
    /// The type called `name`, without a file.
    pub fn new(name: impl Into<String>) -> Self {
        Self::Named(Name::new(name))
    }

    /// Whether this is written `Unit`, which is what's meant where no type is
    /// written.
    pub fn is_unit(&self) -> bool {
        matches!(self, Self::Named(name) if name.file.is_none() && name.name == "Unit")
    }
}

impl fmt::Display for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Named(name) => write!(f, "{name}"),
            Self::Tuple(elements) => {
                let elements: Vec<_> = elements.iter().map(ToString::to_string).collect();
                write!(f, "({})", elements.join(", "))
            }
            Self::Generic { name, args } => {
                let args: Vec<_> = args.iter().map(ToString::to_string).collect();
                write!(f, "{name}<{}>", args.join(", "))
            }
            Self::SelfParam(param, _) => write!(f, "Self.{param}"),
            Self::Value(value, _) => write!(f, "{value}"),
        }
    }
}

/// An element of a tuple type, a function's parameters, or an option's
/// value, such as `at x: Int`, `x: Int`, `at _: Int`, `_ x: Int` or `_: Int`.
///
/// Its label and type are its public contract: the label is used to build
/// the tuple or call the function, as in `(at: 1)`, and `_` means it's built
/// without one, as in `(1)`. Its name is what the value is read by, as in
/// `point.x`, or what a parameter is called in its function. `x: Int` has
/// `x` as both, and without a name, it can't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TupleElement {
    pub label: Option<String>,
    pub name: Option<String>,
    pub ty: TypeName,
    /// Whether it's a parameter written `x: consuming Type`, which consumes
    /// its argument, rather than borrowing it. Only a function's parameters
    /// can be.
    pub is_consuming: bool,
    /// Whether it's written `list: keeping Type`, in the tuple a `consuming
    /// fn` returns, so it holds everything the function consumed, as
    /// `Function::returns_kept` says of a whole return type.
    pub is_keeping: bool,
    /// Whether it's written `list: borrowing Type`, in the tuple a method
    /// returns, so it's part of `self`, as `Function::returns_borrowed` says
    /// of a whole return type.
    pub is_borrowing: bool,
    pub span: Span,
}

impl fmt::Display for TupleElement {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let modifier = match self {
            Self {
                is_consuming: true, ..
            } => "consuming ",
            Self {
                is_keeping: true, ..
            } => "keeping ",
            Self {
                is_borrowing: true, ..
            } => "borrowing ",
            _ => "",
        };
        let ty = format!("{modifier}{}", self.ty);
        match (&self.label, &self.name) {
            (Some(label), Some(name)) if label == name => write!(f, "{name}: {ty}"),
            (Some(label), Some(name)) => write!(f, "{label} {name}: {ty}"),
            (None, Some(name)) => write!(f, "_ {name}: {ty}"),
            (Some(label), None) => write!(f, "{label} _: {ty}"),
            (None, None) => write!(f, "_: {ty}"),
        }
    }
}

/// A binary operator, which calls a function of a trait from the standard
/// library, as `trait_function` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ShiftRight,
    And,
    Or,
}

impl BinOp {
    pub const ALL: [Self; 18] = [
        Self::Add,
        Self::Sub,
        Self::Mul,
        Self::Div,
        Self::Rem,
        Self::Eq,
        Self::Ne,
        Self::Lt,
        Self::Le,
        Self::Gt,
        Self::Ge,
        Self::BitAnd,
        Self::BitOr,
        Self::BitXor,
        Self::ShiftLeft,
        Self::ShiftRight,
        Self::And,
        Self::Or,
    ];

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::BitAnd => ".&",
            Self::BitOr => ".|",
            Self::BitXor => ".^",
            Self::ShiftLeft => ".<",
            Self::ShiftRight => ".>",
            Self::And => "&",
            Self::Or => "|",
        }
    }

    /// The trait from the standard library that the operator calls a
    /// function of, and that function's name, such as `Add` and `add` for
    /// `+`.
    pub fn trait_function(self) -> (&'static str, &'static str) {
        match self {
            Self::Add => ("Add", "add"),
            Self::Sub => ("Subtract", "subtract"),
            Self::Mul => ("Multiply", "multiply"),
            Self::Div => ("Divide", "divide"),
            Self::Rem => ("Remainder", "remainder"),
            Self::Eq => ("Equate", "isEqual"),
            Self::Ne => ("Equate", "isNotEqual"),
            Self::Lt => ("Compare", "isLess"),
            Self::Le => ("Compare", "isLessOrEqual"),
            Self::Gt => ("Compare", "isGreater"),
            Self::Ge => ("Compare", "isGreaterOrEqual"),
            Self::BitAnd => ("BitAnd", "bitAnd"),
            Self::BitOr => ("BitOr", "bitOr"),
            Self::BitXor => ("BitXor", "bitXor"),
            Self::ShiftLeft => ("ShiftLeft", "shiftLeft"),
            Self::ShiftRight => ("ShiftRight", "shiftRight"),
            Self::And => ("And", "and"),
            Self::Or => ("Or", "or"),
        }
    }

    /// Whether it compares its operands, producing a `Bool` rather than
    /// something like them. Comparisons can't be chained.
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            Self::Eq | Self::Ne | Self::Lt | Self::Le | Self::Gt | Self::Ge
        )
    }
}

/// An operator before a value, which calls a function of a trait from the
/// standard library, as `trait_function` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

impl UnOp {
    pub const ALL: [Self; 3] = [Self::Neg, Self::Not, Self::BitNot];

    pub fn symbol(self) -> &'static str {
        match self {
            Self::Neg => "-",
            Self::Not => "!",
            Self::BitNot => ".!",
        }
    }

    /// The trait from the standard library that the operator calls a
    /// function of, and that function's name, such as `Negate` and `negate`
    /// for `-`.
    pub fn trait_function(self) -> (&'static str, &'static str) {
        match self {
            Self::Neg => ("Negate", "negate"),
            Self::Not => ("Not", "not"),
            Self::BitNot => ("BitNot", "bitNot"),
        }
    }
}

/// The symbol of the assume operator, which is written after a value, as in
/// `option!!`.
pub const ASSUME_SYMBOL: &str = "!!";

/// The trait from the standard library that the assume operator calls a
/// function of, and that function's name.
pub const ASSUME_FUNCTION: (&str, &str) = ("Assume", "assumeOk");

/// An expression, along with where it's written. For one holding blocks, its
/// span stops before them, like a statement's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprKind {
    /// An integer literal, whose type comes from where it's used.
    Int(u64),
    Bool(bool),
    Var(Name),
    Unary(UnOp, Box<Expr>),
    Binary(Box<Expr>, BinOp, Box<Expr>),
    /// `callee(label: value, ...)`
    Call {
        callee: Name,
        args: Vec<Arg>,
    },
    /// `Self { field: value, ... }`: constructs the group that `Self` is,
    /// giving every field a value in the order they're declared.
    Construct(Vec<FieldValue>),
    /// `Type<Arg, ...>` before a `.`, as in `Optional<Int>.none`: a generic
    /// type given its arguments, whose options and static functions can be
    /// used.
    GenericType {
        name: Name,
        args: Vec<TypeName>,
    },
    /// What's before the `.` of a member written without a type, as in
    /// `.none.new(())` or `.zero()`: the type that the expression it starts is
    /// used as, such as `Optional<Int>` in `let a: Optional<Int> =
    /// .none.new(())`. It's only ever the receiver of a member, and is written
    /// where that member is.
    ImplicitType,
    /// `receiver.method(label: value, ...)`: calls a function from an `impl`
    /// of the receiver's type.
    MethodCall {
        receiver: Box<Expr>,
        method: String,
        args: Vec<Arg>,
    },
    /// `receiver.field`: reads a field of a group.
    Field {
        receiver: Box<Expr>,
        field: String,
    },
    /// `value!!`: calls `assumeOk` from the standard library's `Assume`, as
    /// `ASSUME_FUNCTION` says, like `value.assumeOk()`.
    Assume(Box<Expr>),
    /// `self`: the value a method was called on.
    SelfValue,
    /// `(value)`: a value in brackets, which builds a tuple with one element
    /// without a label when one is expected, and is the value itself
    /// otherwise.
    Paren(Box<Expr>),
    /// `(label: value, ...)` or `()`: builds a tuple, labelling each element
    /// that has a label in its type, like the arguments of a call.
    Tuple(Vec<Arg>),
    /// `[value, ...]` or `[]`: builds an `Array` from the standard library,
    /// whose `count` is how many values there are.
    Array(Vec<Expr>),
    /// `name = value`: reassigns an existing `var`, giving `Unit`.
    Assign {
        name: String,
        value: Box<Expr>,
    },
    /// `if cond { ... } else { ... }`, where the values `cond` binds are
    /// only visible in the first block. It gives the value of whichever block
    /// runs, or `Unit` if there's no `else`.
    ///
    /// `else if` is represented as an `else` block containing a single `If`.
    If {
        cond: Box<Condition>,
        then_block: Block,
        else_block: Option<Block>,
    },
    /// `match value { pattern => { ... } ... }`: runs the block of the first
    /// pattern that `value` matches, giving its value. Together, the patterns
    /// must match every possible value, and each must match something the ones
    /// before it don't.
    Match {
        value: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    /// `loop { ... }`: runs its block over and over. It can have a label, as
    /// in `outer: loop { ... }`, which `break` and `continue` can refer to it
    /// by, and have to from inside a loop nested in it. It gives `Unit` once a
    /// `break` leaves it, or is a `Never` if none does.
    Loop {
        label: Option<String>,
        body: Block,
    },
    /// `break label`: leaves the loop called `label` that it's inside,
    /// carrying on after it. The label can be left out, as in `break`, if it's
    /// only inside one loop. Nothing after it runs, so it's a `Never`.
    Break(Option<String>),
    /// `continue label`: skips the rest of the block of the loop called
    /// `label` that it's inside, starting it again. The label can be left out
    /// when `break`'s can. It's a `Never` too.
    Continue(Option<String>),
    /// `return` or `return value`, which is a `Never` too.
    Return(Option<Box<Expr>>),
}

/// The values of `args`.
fn values(args: &[Arg]) -> impl Iterator<Item = Inside<'_>> {
    args.iter().map(|arg| Inside::Expr(&arg.value))
}

/// Something directly inside an expression.
pub enum Inside<'e> {
    Expr(&'e Expr),
    Block(&'e Block),
}

impl Expr {
    /// The expressions and blocks directly inside it, in the order they're
    /// written.
    pub fn inside(&self) -> Vec<Inside<'_>> {
        match &self.kind {
            ExprKind::Int(_)
            | ExprKind::Bool(_)
            | ExprKind::Var(_)
            | ExprKind::GenericType { .. }
            | ExprKind::ImplicitType
            | ExprKind::SelfValue
            | ExprKind::Break(_)
            | ExprKind::Continue(_)
            | ExprKind::Return(None) => vec![],
            ExprKind::Unary(_, value)
            | ExprKind::Field {
                receiver: value, ..
            }
            | ExprKind::Assume(value)
            | ExprKind::Paren(value)
            | ExprKind::Assign { value, .. }
            | ExprKind::Return(Some(value)) => vec![Inside::Expr(value)],
            ExprKind::Binary(lhs, _, rhs) => vec![Inside::Expr(lhs), Inside::Expr(rhs)],
            ExprKind::Call { args: given, .. } | ExprKind::Tuple(given) => values(given).collect(),
            ExprKind::MethodCall {
                receiver,
                args: given,
                ..
            } => iter::once(Inside::Expr(receiver))
                .chain(values(given))
                .collect(),
            ExprKind::Construct(fields) => fields
                .iter()
                .map(|field| Inside::Expr(&field.value))
                .collect(),
            ExprKind::Array(values) => values.iter().map(Inside::Expr).collect(),
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => iter::once(Inside::Expr(cond.value()))
                .chain(iter::once(then_block).chain(else_block).map(Inside::Block))
                .collect(),
            ExprKind::Match { value, arms } => iter::once(Inside::Expr(value))
                .chain(arms.iter().map(|arm| Inside::Block(&arm.body)))
                .collect(),
            ExprKind::Loop { body, .. } => vec![Inside::Block(body)],
        }
    }
    /// Whether it's control flow or an assignment, which run as statements,
    /// rather than only working out a value.
    pub fn is_control(&self) -> bool {
        matches!(
            self.kind,
            ExprKind::Assign { .. }
                | ExprKind::If { .. }
                | ExprKind::Match { .. }
                | ExprKind::Loop { .. }
                | ExprKind::Break(_)
                | ExprKind::Continue(_)
                | ExprKind::Return(_)
        )
    }
    /// Whether it or anything in it is, as `is_control` says, so evaluating it
    /// can change locals, or leave the code around it.
    pub fn has_control(&self) -> bool {
        self.is_control()
            || self.inside().iter().any(|inside| match inside {
                Inside::Expr(expr) => expr.has_control(),
                // Only control flow has blocks.
                Inside::Block(_) => true,
            })
    }
}

/// A field's value when constructing a group, such as `age: 42`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldValue {
    pub name: String,
    pub value: Expr,
    pub span: Span,
}

/// An argument in a function call, such as `to: 3` or `3`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arg {
    pub label: Option<String>,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mutability {
    /// `let`: a constant that cannot be assigned to again.
    Let,
    /// `var`: a variable that can be reassigned.
    Var,
}

impl fmt::Display for Mutability {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Let => write!(f, "let"),
            Self::Var => write!(f, "var"),
        }
    }
}

/// A statement, along with where it's written. For one holding a block or a
/// list of declarations, its span stops before them, at the part that says
/// what it is, such as `fn f()`, `require x` or `group Point`, so that's what errors
/// point at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StmtKind {
    /// `use /dir/other` or `use /dir/`: makes the names declared at the top
    /// level of other files visible. Only allowed at the top level.
    Use(Import),
    /// `let name = value` or `var name = value`
    ///
    /// Either can have an explicit type, as in `let name: Int = value`.
    Decl {
        mutability: Mutability,
        name: String,
        /// The explicit type, if there is one.
        ty: Option<TypeName>,
        value: Expr,
    },
    /// `require cond else { ... }`: runs the `else` block if `cond` doesn't
    /// hold, like an `if` with only an `else`. The `else` block must not
    /// finish, such as by returning, so the code after it only runs if `cond`
    /// holds. The values `cond` binds are visible after it, but not in the
    /// `else` block.
    Require { cond: Condition, else_block: Block },
    /// A function, which can be a `primitive fn` at the top level of the
    /// standard library, such as `exit`.
    Fn(Function),
    /// `impl Type { fn ... }`: adds methods and static functions to a type.
    /// Only allowed at the top level.
    ///
    /// `impl Type with Trait { alias ... fn ... }` implements a trait's
    /// aliases and functions, and only those.
    ///
    /// Either can have a `where`, as in `impl Optional with Equate where
    /// Self.T == some Equate<Rhs = Self.T> { ... }` or `impl ChoiceOption
    /// where Self.Value == Unit { ... }`, so that it's only for the types
    /// made from a generic type whose arguments meet its constraints.
    ///
    /// `impl Type with ~Copy {}` opts a type out of `Copy`, which every
    /// other type implements, as `opts_out` says.
    Impl {
        ty: Name,
        with: Option<Name>,
        /// Whether it's `with ~Trait`, which opts `ty` out of the trait
        /// rather than implementing it, so it has no `where`, aliases or
        /// functions. Only `Copy` can be opted out of, since every type
        /// implements it unless it does.
        opts_out: bool,
        /// Its `where` clause's constraints, separated by commas.
        constraints: Vec<Constraint>,
        /// `alias Name = Type`, giving the type of one of the trait's aliases.
        aliases: Vec<Alias>,
        functions: Vec<Function>,
    },
    /// `trait Name { alias ... fn ... }`: functions that a type can
    /// implement, declared without bodies, and aliases, such as `alias Rhs`,
    /// whose types each implementation gives. Only allowed at the top level.
    ///
    /// It can have a `where`, as in `trait Call where Input == some Tuple {
    /// ... }`, so that each implementation must give its aliases types that
    /// meet its constraints. In the trait, the aliases they constrain
    /// implement their traits.
    Trait {
        name: String,
        /// Its `where` clause's constraints, separated by commas, which can
        /// only be on its aliases.
        constraints: Vec<Constraint>,
        aliases: Vec<Alias>,
        functions: Vec<Function>,
    },
    /// `group Name { field: Type ... }`, or `group Name<T, ...> { ... }`
    /// for a generic group, whose fields can use its generic parameters as
    /// types.
    ///
    /// A generic type can have a `where`, as in `group Fn<Input, Output>
    /// where Input == some Tuple { ... }`, so that it can only be made with
    /// arguments that meet its constraints. In its fields and every `impl` of
    /// it, the parameters they constrain implement their traits.
    Group {
        name: String,
        /// Its generic parameters, if it's generic.
        params: Vec<GenericParam>,
        /// Its `where` clause's constraints, separated by commas, which only
        /// a generic type can have.
        constraints: Vec<Constraint>,
        fields: Vec<Field>,
    },
    /// `alias Name = Type`: another name for a type, which can be used in
    /// place of it anywhere.
    Alias(Alias),
    /// `primitive Name`: a type that the compiler represents itself, such as
    /// `Int`, which can be generic, as in `primitive ChoiceOption<Base, Value>`. Only
    /// allowed at the top level of the standard library. Like a group, a
    /// generic one can have a `where`.
    Primitive {
        name: String,
        /// Its generic parameters, if it's generic.
        params: Vec<GenericParam>,
        /// Its `where` clause's constraints, as a group's are.
        constraints: Vec<Constraint>,
    },
    /// `choice Name { option: Type ... }`: a value that's exactly one of its
    /// options, each holding a value of its own type. Like a group, it can be
    /// generic, as in `choice Optional<T> { ... }`, and have a `where`.
    Choice {
        name: String,
        /// Its generic parameters, if it's generic.
        params: Vec<GenericParam>,
        /// Its `where` clause's constraints, as a group's are.
        constraints: Vec<Constraint>,
        options: Vec<ChoiceOption>,
    },
    /// `(let a, var b) = value`: matches `value` against a tuple pattern,
    /// declaring the values it binds as `let` constants or `var` variables,
    /// as it says. The pattern must match every value it could be given.
    Destructure { pattern: Pattern, value: Expr },
    /// An expression on its own line. If it's all there is in its block, it's
    /// the value of the block, as `Block` says. Otherwise, its value isn't used,
    /// so the checker makes sure that it does something.
    Expr(Expr),
}

/// `fn name<T, let n: IntU>(label param: Type, ...) -> Type { ... }`. In an
/// `impl` or a `trait`, it can be a `static fn` or a `consuming fn`, and in the
/// standard library, it can be a `primitive fn`, which has no body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    /// Whether it's a `static fn`, which is called on the type itself, as in
    /// `Int.zero()`, rather than a method, which is called on a value.
    pub is_static: bool,
    /// Whether it's a `consuming fn`, a method that consumes the value it's
    /// called on, so a value of a type that isn't `Copy` can't be used
    /// afterwards. Other methods borrow it, so they can't consume it
    /// themselves.
    pub is_consuming: bool,
    pub name: String,
    /// Its generic parameters, which each call works out from its arguments
    /// and what it's used as.
    pub generics: Vec<GenericParam>,
    pub params: Vec<TupleElement>,
    /// The return type. `fn f()` is the same as `fn f() -> Unit`,
    /// so this is `Unit` when no type is written.
    pub ret: TypeName,
    /// Whether the return type is written `-> borrowing Type`, so what it
    /// returns is part of `self`, which callers borrow from the value they
    /// called it on, like a field, rather than a value of its own. Only a
    /// method that borrows `self` can, or elements of a tuple it returns can
    /// be `borrowing` instead, as `borrows` says. It only needs to say so
    /// where its body doesn't show it, or it's in a `trait`.
    pub returns_borrowed: bool,
    /// Whether the return type is written `-> keeping Type`, so what it
    /// returns holds everything that was part of `self`, which it consumes,
    /// without having freed or changed any of it. So values that were part of
    /// `self` are part of what it returns instead. Only a `consuming fn` can
    /// return one, or one element of a tuple it returns can be `keeping`
    /// instead. Nothing checks that it does, so it must make sure of it,
    /// like code using `Pointer`. A `consuming fn` whose `return`s only give
    /// `self`, or what a call that keeps it gives, with nothing but
    /// conditions before them, keeps it without saying so, as can one option
    /// of a choice it returns.
    pub returns_kept: bool,
    /// `None` for a `primitive fn`, which the compiler implements itself.
    /// In a `trait`, it's the default implementation, which an `impl` uses
    /// unless it implements the function itself, or `None` if every `impl`
    /// must implement it.
    pub body: Option<Block>,
    /// Its signature, without its body.
    pub span: Span,
}

impl Function {
    /// Which of what it returns is part of `self`, if it returns
    /// `borrowing`: all of it, or some elements of the tuple it returns.
    pub fn borrows(&self) -> Option<Borrows> {
        if self.returns_borrowed {
            return Some(Borrows::Whole);
        }
        let TypeName::Tuple(elements) = &self.ret else {
            return None;
        };
        let borrowing = elements.iter().enumerate();
        let borrowing: Vec<_> = borrowing
            .filter(|(_, element)| element.is_borrowing)
            .map(|(index, _)| index)
            .collect();
        (!borrowing.is_empty()).then_some(Borrows::Elements(borrowing))
    }

    /// Whether it says all of what it returns is `borrowing`, and that some
    /// of its elements are, which says it twice.
    pub fn borrows_more_than_once(&self) -> bool {
        let TypeName::Tuple(elements) = &self.ret else {
            return false;
        };
        self.returns_borrowed && elements.iter().any(|element| element.is_borrowing)
    }

    /// What holds everything it consumes, if it returns `keeping`: all of
    /// what it returns, or the element at an index of the tuple it returns.
    pub fn keeps(&self) -> Option<Keeps> {
        if self.returns_kept {
            return Some(Keeps::Whole);
        }
        let TypeName::Tuple(elements) = &self.ret else {
            return None;
        };
        elements
            .iter()
            .position(|element| element.is_keeping)
            .map(Keeps::Element)
    }

    /// Whether it says it returns `keeping` more than once, which can only be
    /// said once.
    pub fn keeps_more_than_once(&self) -> bool {
        let elements = match &self.ret {
            TypeName::Tuple(elements) => elements.as_slice(),
            _ => &[],
        };
        let kept = elements.iter().filter(|element| element.is_keeping).count();
        kept + usize::from(self.returns_kept) > 1
    }
}

/// Which of what a method that returns `borrowing` returns is part of `self`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Borrows {
    /// All of what it returns.
    Whole,
    /// The elements at these indexes of the tuple it returns. The others are
    /// given away, as they are by any other function.
    Elements(Vec<usize>),
}

/// What holds everything a `consuming fn` that returns `keeping` consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Keeps {
    /// All of what it returns.
    Whole,
    /// The element at this index of the tuple it returns.
    Element(usize),
    /// When it returns some options of the choice it returns, by their
    /// index, where in their values: all of it, or an element of the tuple it
    /// is. It's only ever worked out from its body, which can also say where
    /// in each option a function that returns `keeping` a choice keeps it.
    Options(Vec<(usize, Keeps)>),
}

/// `alias Name = Type`: another name for a type, or in a `trait`, `alias
/// Name`, whose type each `impl` gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alias {
    pub name: String,
    /// `None` only in a `trait`.
    pub ty: Option<TypeName>,
    pub span: Span,
}

/// A constraint in an `impl`'s `where`, such as `Self.T == some Equate<Rhs =
/// Self.T>` or `Self.T == Unit`, which the generic parameter `ty` must meet.
/// A generic type's own `where` names its parameters without `Self.`, as in
/// `Input == some Tuple`, and a trait's names its aliases, and they can only
/// constrain them to implement traits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Constraint {
    pub ty: TypeName,
    pub bound: Bound,
    pub span: Span,
}

/// What a constraint's generic parameter must be, after its `==`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bound {
    /// `some Equate<Rhs = Self.T>`: a type that implements the trait, whose
    /// implementation gives the trait's `aliases` these types. The trait's
    /// other aliases can be any type.
    Trait {
        name: Name,
        /// Each is written `Rhs = Self.T`, and always has a type.
        aliases: Vec<Alias>,
    },
    /// `Unit`: exactly this type, which it is in the `impl`.
    Type(TypeName),
}

impl fmt::Display for Constraint {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (name, aliases) = match &self.bound {
            Bound::Trait { name, aliases } => (name, aliases),
            Bound::Type(ty) => return write!(f, "{} == {ty}", self.ty),
        };
        write!(f, "{} == some {name}", self.ty)?;
        if aliases.is_empty() {
            return Ok(());
        }
        let aliases: Vec<_> = aliases
            .iter()
            .map(|alias| match &alias.ty {
                Some(ty) => format!("{} = {ty}", alias.name),
                None => alias.name.clone(),
            })
            .collect();
        write!(f, "<{}>", aliases.join(", "))
    }
}

/// A parameter of a generic type or function: `T`, which stands for a type, or
/// `let count: IntU`, which stands for an integer that's known when the program
/// is compiled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenericParam {
    pub name: String,
    /// The type of the integer it stands for, if it's written with `let`.
    pub value: Option<TypeName>,
    pub span: Span,
}

impl fmt::Display for GenericParam {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.value {
            Some(ty) => write!(f, "let {}: {ty}", self.name),
            None => write!(f, "{}", self.name),
        }
    }
}

/// How `params` are written after the name of what they're the generic
/// parameters of, as in `<T, let count: IntU>`, which is nothing if there
/// aren't any.
pub fn generics_text(params: &[GenericParam]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let params: Vec<_> = params.iter().map(ToString::to_string).collect();
    format!("<{}>", params.join(", "))
}

/// A group field, such as `age: Int`. Fields can't have values, and can't be
/// reassigned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    /// The field's type.
    pub ty: TypeName,
    pub span: Span,
}

/// An option of a choice, such as `circle: Int` or `empty: Unit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceOption {
    pub name: String,
    /// The type of the value it holds.
    pub ty: TypeName,
    pub span: Span,
}

/// What an `if` or `require` checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// A `Bool`, which holds if it's `true`, as in `if ready`.
    Bool(Expr),
    /// `value => pattern`, which holds if `value` matches `pattern`, binding
    /// the values it binds like a `match` arm, as in
    /// `if user => .some.new(let u)`.
    Match { value: Expr, pattern: Pattern },
}

impl Condition {
    /// The value it checks.
    pub fn value(&self) -> &Expr {
        match self {
            Self::Bool(value) | Self::Match { value, .. } => value,
        }
    }
}

/// A pattern in a `match`, and the block run when it's the first to match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Block,
}

/// What a value is matched against in a `match`, along with where it's written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternKind {
    /// `_`: matches anything.
    Any,
    /// `let name` or `var name`: matches anything, giving it a name in the
    /// block. A `var` can be given a new value, so it needs a value of its
    /// own, rather than being part of what's matched, like a `var` declared
    /// with `var name = value`.
    Binding {
        mutability: Mutability,
        name: String,
    },
    /// An integer, such as `0` or `-1`, which matches only itself.
    Int { value: u64, negative: bool },
    /// `true` or `false`.
    Bool(bool),
    /// `(label: pattern, ...)`: matches a tuple whose elements each match,
    /// with the labels its type builds it with.
    Tuple(Vec<TuplePattern>),
    /// `Type.option.new(pattern)`: matches the option of a choice whose
    /// value matches the pattern in brackets, as in `Shape.circle.new(_)`,
    /// like it's created. The type is a name, which can be given generic
    /// arguments.
    Option {
        /// `None` when it's left out, as in `.circle.new(_)`, where it's the
        /// type of the matched value, like the type of a member written
        /// without one is in `shape == .circle.new(1)`.
        ty: Option<TypeName>,
        option: String,
        value: Box<Pattern>,
    },
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match &self.kind {
            PatternKind::Any => write!(f, "_"),
            PatternKind::Binding { mutability, name } => write!(f, "{mutability} {name}"),
            PatternKind::Int { value, negative } => {
                write!(f, "{}{value}", if *negative { "-" } else { "" })
            }
            PatternKind::Bool(value) => write!(f, "{value}"),
            PatternKind::Tuple(elements) => write!(f, "{}", show_tuple(elements)),
            PatternKind::Option { ty, option, value } => {
                if let Some(ty) = ty {
                    write!(f, "{ty}")?;
                }
                write!(f, ".{option}.new({value})")
            }
        }
    }
}

/// How the tuple pattern with `elements` is written, as in `(x: 0, _)`.
fn show_tuple(elements: &[TuplePattern]) -> String {
    let elements: Vec<_> = elements
        .iter()
        .map(|element| match &element.label {
            Some(label) => format!("{label}: {}", element.pattern),
            None => element.pattern.to_string(),
        })
        .collect();
    format!("({})", elements.join(", "))
}

/// An element of a tuple pattern, such as `x: let x` or `_`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuplePattern {
    pub label: Option<String>,
    pub pattern: Pattern,
}

/// A sequence of statements with its own scope, written `{ ... }`. If it's a
/// single expression, the block's value is its value, and it's `Unit` otherwise.
/// A function's body gives the value it returns the same way, so with anything
/// else in it, it needs a `return`.
pub type Block = Vec<Stmt>;

/// The statements in a file. Only declarations are allowed at the top level.
pub type Program = Vec<Stmt>;
