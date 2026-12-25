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

//! A back end of the compiler that turns a checked program into a WebAssembly
//! module. Unlike `codegen`, it doesn't need LLVM, so the whole compiler can
//! itself be built for WebAssembly, and compile and run programs in a browser.
//!
//! WebAssembly only has values that are single numbers, so every other value
//! is split into its scalars: the integers, `Bool`s and tags it's made of. A
//! group's are its fields', in the order they're declared, so `Unit` has none,
//! and an array's are its elements'.
//! A choice's are its tag, if it has one, then slots that its options' values
//! share, each as wide as the widest scalar any of them puts there. A local, a
//! parameter, a result or a top-level value takes up one of WebAssembly's for
//! each of its scalars. Those of 64 bits are `i64`s, and the rest are `i32`s,
//! whose unused high bits are always 0, even for signed integers.
//!
//! In memory, which is only used for what programs allocate, values are laid
//! out in the same way as `codegen` lays them out, so `MemoryLayout` gives the
//! same sizes. WebAssembly has no libc, so the module has its own allocator.
//!
//! The module imports nothing. It exports `main`, which sets every top-level
//! value, then calls Atom's `main`, returning its `Int`. A program that stops
//! early, such as by calling `exit`, does so by trapping, after setting the
//! exported global `stop` to why, which is one of `Stop`'s codes.
//!
//! Browsers limit how many parameters, results and locals a function can
//! have, to 1000 of the first two, so a module using types with more scalars
//! than that is refused when it's loaded.

use std::{borrow::Cow, cmp::Reverse, collections::HashMap};

use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, ElementSection, Elements, Encode, ExportKind, ExportSection,
    Function, FunctionSection, GlobalSection, GlobalType, Instruction as Op, MemArg, MemArgTarget,
    MemorySection, MemoryType, Module, RefType, TableSection, TableType, TypeSection, ValType,
};

use crate::{
    ir::{
        Body, Expr, IntWidth, MatchArm, Measure, Pattern, Primitive, PrimitiveFn, Program, Stmt,
        TypeDef, tag_width,
    },
    syntax::ast::{BinOp, UnOp},
};

/// The name of the exported function that runs the program.
pub const MAIN: &str = "main";

/// The name of the exported global that says why the program stopped early,
/// which is 0 unless it did.
pub const STOP: &str = "stop";

/// Why a program stopped before `main` returned. A program can also run out
/// of stack, which traps without setting `stop`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// It called `exit`.
    Exit = 1,
    /// Arithmetic gave a result its type can't hold, or `.<` shifted off a
    /// `1`.
    Overflow = 2,
    DivisionByZero = 3,
    /// An integer was shifted by a negative amount, or by at least its width.
    ShiftTooFar = 4,
    /// It allocated more memory than there is.
    OutOfMemory = 5,
}

impl Stop {
    const ALL: [Self; 5] = [
        Self::Exit,
        Self::Overflow,
        Self::DivisionByZero,
        Self::ShiftTooFar,
        Self::OutOfMemory,
    ];

    /// The reason that `stop` being `code` means, if there is one.
    pub fn from_code(code: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|&stop| stop as i32 == code)
    }
}

/// The most memory a program can have, in pages of 64 KiB, which is 1 GiB.
const MAX_PAGES: u64 = 1 << 14;

/// The address of the first function whose address is used, with each of the
/// rest one after the last. WebAssembly keeps functions out of memory, so
/// these are past the end of it, which means they're never the address of
/// something in memory too.
const FUNCTIONS_START: u32 = (MAX_PAGES as u32) << 16;

/// Every block of memory's size is a power of 2, from 2^5 bytes, and starts
/// with a header of this many bytes, which holds that power. It's a multiple
/// of every type's alignment, so what's after it is aligned for any of them.
const HEADER: i32 = 16;
const MIN_BLOCK: i32 = 32;

/// The start of memory holds, for each power of 2, the address of the first
/// free block of that size, as an `i32`, or 0 if there isn't one. Blocks start
/// after them, so nothing's ever allocated at 0.
const BLOCKS_START: i32 = 4 * 32;

/// The indexes of the module's own globals, which come before the program's.
const STOP_GLOBAL: u32 = 0;
/// The end of the last block, where the next one goes.
const BLOCKS_END_GLOBAL: u32 = 1;
const OWN_GLOBALS: u32 = 2;

/// Compiles `program`, which must have a `main`, into a WebAssembly module.
/// `pointer_width` is what it was checked for, and must be 32 or 64 bits.
/// WebAssembly's own addresses are 32 bits, so a 64-bit pointer just has high
/// bits that are never used, which lets `Int` be as wide as it is on most
/// computers.
pub fn compile(program: &Program, pointer_width: IntWidth) -> Vec<u8> {
    assert!(
        pointer_width >= IntWidth::Bits32,
        "WebAssembly's addresses don't fit in {} bits",
        pointer_width.bits()
    );
    Codegen::new(program, pointer_width).build()
}

/// How values of a type are represented.
#[derive(Debug, Clone)]
struct Layout {
    scalars: Vec<ValType>,
    /// How many bytes it takes up in memory, including the padding after it
    /// that keeps the next one aligned.
    stride: u32,
    /// How many bytes it takes up in memory, without that padding.
    size: u32,
    alignment: u32,
    /// Where each of a group's fields is, in the order they're declared, or
    /// where the value of a choice's option is, which is the same for all of
    /// them. It's empty for other types.
    parts: Vec<Part>,
}

/// Where a value is in the value that holds it.
#[derive(Debug, Clone, Copy)]
struct Part {
    /// How many bytes it is from the start in memory.
    offset: u32,
    /// The index of its first scalar.
    first: usize,
}

/// A function in the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Callee {
    Main,
    /// The function at this index in `Program::functions`.
    Atom(usize),
    /// Multiplies `i64`s, stopping if it overflows.
    Multiply {
        signed: bool,
    },
    /// Gives the address, an `i32`, of newly allocated memory, of as many
    /// bytes as an `i64`.
    Allocate,
    AllocateZeroed,
    /// Resizes the memory at an address, an `i32`, to as many bytes as an
    /// `i64`, giving its new address.
    Reallocate,
    /// Frees the memory at an address, an `i32`.
    Deallocate,
}

/// The function being built.
#[derive(Default)]
struct Building {
    /// Its instructions so far.
    code: Vec<u8>,
    /// The types of its WebAssembly locals, with its parameters first.
    locals: Vec<ValType>,
    /// For each Atom local, the index of its first scalar's local.
    firsts: Vec<u32>,
    /// The types of its Atom locals.
    types: Vec<usize>,
    /// Locals that held a value that's no longer needed.
    free: Vec<u32>,
    /// How many blocks the code being built is inside.
    depth: u32,
    /// For each loop that the statement being built is inside, from the
    /// outermost, the depths inside the blocks to branch out of to start it
    /// again and to leave it.
    loops: Vec<(u32, u32)>,
}

/// A value stored in locals.
struct Stored {
    /// The local holding each scalar.
    locals: Vec<u32>,
    /// Whether they're only for this value, so are free once it isn't needed.
    temporary: bool,
}

struct Codegen<'a> {
    program: &'a Program,
    pointer: IntWidth,
    /// For each type in `program`, how it's represented.
    layouts: Vec<Layout>,
    /// For each top-level value in `program`, the index of its first scalar's
    /// global.
    globals: Vec<u32>,
    global_types: Vec<ValType>,
    /// The signatures used, and the index of each.
    signatures: HashMap<(Vec<ValType>, Vec<ValType>), u32>,
    signature_section: TypeSection,
    /// Every function that's used, in the order they're in the module, which
    /// leaves out what programs don't use, such as most of the standard
    /// library.
    callees: Vec<Callee>,
    callee_indexes: HashMap<Callee, u32>,
    /// The functions in `Program::functions` whose address is used, in the
    /// order of their addresses, from `FUNCTIONS_START`.
    addressed: Vec<usize>,
    building: Building,
}

impl<'a> Codegen<'a> {
    fn new(program: &'a Program, pointer: IntWidth) -> Self {
        Self {
            program,
            pointer,
            layouts: layouts(&program.types),
            globals: vec![],
            global_types: vec![],
            signatures: HashMap::new(),
            signature_section: TypeSection::new(),
            callees: vec![],
            callee_indexes: HashMap::new(),
            addressed: vec![],
            building: Building::default(),
        }
    }

    fn build(mut self) -> Vec<u8> {
        for global in &self.program.globals {
            self.globals
                .push(OWN_GLOBALS + self.global_types.len() as u32);
            self.global_types.extend(&self.layouts[global.ty].scalars);
        }

        let mut functions = FunctionSection::new();
        let mut code = CodeSection::new();
        let main = self.callee(Callee::Main);
        // Building a function can add more to the end.
        let mut index = 0;
        while let Some(&callee) = self.callees.get(index) {
            let (params, results) = self.callee_types(callee);
            functions.function(self.signature(params.clone(), results));
            code.function(&self.define(callee, params));
            index += 1;
        }

        let addresses = self.addressed.len() as u64;
        let mut tables = TableSection::new();
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            table64: false,
            minimum: addresses,
            maximum: Some(addresses),
            shared: false,
        });
        let addressed: Vec<_> = self
            .addressed
            .iter()
            .map(|&function| self.callee_indexes[&Callee::Atom(function)])
            .collect();
        let mut elements = ElementSection::new();
        elements.active(
            None,
            &ConstExpr::i32_const(0),
            Elements::Functions(Cow::Owned(addressed)),
        );

        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1,
            maximum: Some(MAX_PAGES),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });

        let mut globals = GlobalSection::new();
        let mut global = |val_type, value: &ConstExpr| {
            let global_type = GlobalType {
                val_type,
                mutable: true,
                shared: false,
            };
            globals.global(global_type, value);
        };
        global(ValType::I32, &ConstExpr::i32_const(0));
        global(ValType::I32, &ConstExpr::i32_const(BLOCKS_START));
        for &ty in &self.global_types {
            match ty {
                ValType::I64 => global(ty, &ConstExpr::i64_const(0)),
                _ => global(ty, &ConstExpr::i32_const(0)),
            }
        }

        let mut exports = ExportSection::new();
        exports.export(MAIN, ExportKind::Func, main);
        exports.export(STOP, ExportKind::Global, STOP_GLOBAL);

        let mut module = Module::new();
        module
            .section(&self.signature_section)
            .section(&functions)
            .section(&tables)
            .section(&memories)
            .section(&globals)
            .section(&exports)
            .section(&elements)
            .section(&code);
        module.finish()
    }

    /// The index of `callee` in the module, adding it if it isn't there yet.
    fn callee(&mut self, callee: Callee) -> u32 {
        *self.callee_indexes.entry(callee).or_insert_with(|| {
            self.callees.push(callee);
            self.callees.len() as u32 - 1
        })
    }

    /// The types of `callee`'s parameters and results.
    fn callee_types(&self, callee: Callee) -> (Vec<ValType>, Vec<ValType>) {
        use ValType::{I32, I64};
        match callee {
            Callee::Main => (vec![], self.expr_scalars(self.main())),
            Callee::Atom(index) => {
                let function = &self.program.functions[index];
                let params = function.locals[..function.params]
                    .iter()
                    .flat_map(|&ty| self.layouts[ty].scalars.iter().copied())
                    .collect();
                (params, self.layouts[function.returns].scalars.clone())
            }
            Callee::Multiply { .. } => (vec![I64, I64], vec![I64]),
            Callee::Allocate | Callee::AllocateZeroed => (vec![I64], vec![I32]),
            Callee::Reallocate => (vec![I32, I64], vec![I32]),
            Callee::Deallocate => (vec![I32], vec![]),
        }
    }

    fn main(&self) -> &'a Expr {
        self.program
            .main
            .as_ref()
            .expect("only programs with a `main` are compiled")
    }

    /// The index of the signature with these parameters and results.
    fn signature(&mut self, params: Vec<ValType>, results: Vec<ValType>) -> u32 {
        let next = self.signatures.len() as u32;
        *self
            .signatures
            .entry((params, results))
            .or_insert_with_key(|(params, results)| {
                self.signature_section
                    .ty()
                    .function(params.iter().copied(), results.iter().copied());
                next
            })
    }

    /// Builds `callee`, whose parameters are `params`.
    fn define(&mut self, callee: Callee, params: Vec<ValType>) -> Function {
        let params_count = params.len();
        self.building = Building {
            locals: params,
            ..Building::default()
        };
        match callee {
            Callee::Main => self.define_main(),
            Callee::Atom(index) => self.define_function(index),
            Callee::Multiply { signed } => self.define_multiply(signed),
            Callee::Allocate => self.define_allocate(),
            Callee::AllocateZeroed => self.define_allocate_zeroed(),
            Callee::Reallocate => self.define_reallocate(),
            Callee::Deallocate => self.define_deallocate(),
        }
        self.emit(Op::End);

        let locals = self.building.locals[params_count..].iter().copied();
        let mut function = Function::new_with_locals_types(locals);
        function.raw(std::mem::take(&mut self.building.code));
        function
    }

    /// Sets every top-level value, then calls Atom's `main`.
    fn define_main(&mut self) {
        let program = self.program;
        for &index in &program.global_order {
            let global = &program.globals[index];
            self.expr(&global.value);
            let first = self.globals[index];
            let count = self.layouts[global.ty].scalars.len() as u32;
            for scalar in (first..first + count).rev() {
                self.emit(Op::GlobalSet(scalar));
            }
        }
        self.expr(self.main());
    }

    /// Builds the function at `index` in `program.functions`.
    fn define_function(&mut self, index: usize) {
        let function = &self.program.functions[index];
        let mut next = 0;
        for &ty in &function.locals {
            self.building.firsts.push(next);
            next += self.layouts[ty].scalars.len() as u32;
        }
        // The parameters' locals are already there.
        let locals = function.locals[function.params..]
            .iter()
            .flat_map(|&ty| &self.layouts[ty].scalars);
        self.building.locals.extend(locals);
        self.building.types.clone_from(&function.locals);

        match &function.body {
            Body::Stmts(body) => {
                self.block(body);
                // Every path returns, so the end can't be reached, such as
                // after an `if` whose branches both return, or a call to a
                // function that never returns.
                self.emit(Op::Unreachable);
            }
            Body::Primitive(PrimitiveFn::Exit) => self.stop(Stop::Exit),
            // Calls are built as the instructions themselves, but a primitive
            // can still be used as a value, which needs a function.
            &Body::Primitive(primitive) => {
                let args: Vec<_> = (0..function.params).map(Expr::Local).collect();
                self.primitive(primitive, &args, index);
            }
        }
    }

    fn emit(&mut self, op: Op) {
        op.encode(&mut self.building.code);
    }

    fn emit_all<const N: usize>(&mut self, ops: [Op; N]) {
        for op in ops {
            self.emit(op);
        }
    }

    /// Starts a block with `op`, giving the depth inside it, which `branch`
    /// takes.
    fn open(&mut self, op: Op) -> u32 {
        self.emit(op);
        self.building.depth += 1;
        self.building.depth
    }

    fn close(&mut self) {
        self.emit(Op::End);
        self.building.depth -= 1;
    }

    /// The label that branches out of the block that's `depth` deep inside,
    /// or to its start if it's a loop.
    fn label(&self, depth: u32) -> u32 {
        self.building.depth - depth
    }

    /// Stops the program because of `stop`.
    fn stop(&mut self, stop: Stop) {
        self.emit_all([
            Op::I32Const(stop as i32),
            Op::GlobalSet(STOP_GLOBAL),
            Op::Unreachable,
        ]);
    }

    /// Stops the program because of `stop` if the `Bool` on the stack is true.
    fn stop_if(&mut self, stop: Stop) {
        self.emit(Op::If(BlockType::Empty));
        self.stop(stop);
        self.emit(Op::End);
    }

    /// A local of type `ty` that nothing else is using.
    fn temporary(&mut self, ty: ValType) -> u32 {
        let building = &mut self.building;
        let free = building
            .free
            .iter()
            .position(|&local| building.locals[local as usize] == ty);
        match free {
            Some(index) => building.free.swap_remove(index),
            None => {
                building.locals.push(ty);
                building.locals.len() as u32 - 1
            }
        }
    }

    /// Lets the locals of `stored` be used for something else, if they were
    /// only for it.
    fn release(&mut self, stored: Stored) {
        if stored.temporary {
            self.building.free.extend(stored.locals);
        }
    }

    /// Moves the scalars on the stack, of types `scalars`, to locals.
    fn store_stack(&mut self, scalars: &[ValType]) -> Stored {
        let locals: Vec<_> = scalars.iter().map(|&ty| self.temporary(ty)).collect();
        self.set_locals(&locals);
        Stored {
            locals,
            temporary: true,
        }
    }

    /// Moves the scalars on the stack to `locals`.
    fn set_locals(&mut self, locals: &[u32]) {
        for &local in locals.iter().rev() {
            self.emit(Op::LocalSet(local));
        }
    }

    /// Puts a scalar of type `ty` on the stack from `local`, which can be an
    /// `i64` holding an `i32` if it's a choice's slot.
    fn get(&mut self, local: u32, ty: ValType) {
        self.emit(Op::LocalGet(local));
        self.convert(self.building.locals[local as usize], ty);
    }

    /// Changes the type of the unsigned scalar on the stack.
    fn convert(&mut self, from: ValType, to: ValType) {
        match (from, to) {
            (ValType::I64, ValType::I32) => self.emit(Op::I32WrapI64),
            (ValType::I32, ValType::I64) => self.emit(Op::I64ExtendI32U),
            _ => {}
        }
    }

    /// The locals holding the Atom local at `index`.
    fn local(&self, index: usize) -> Vec<u32> {
        let first = self.building.firsts[index];
        let count = self.layouts[self.building.types[index]].scalars.len() as u32;
        (first..first + count).collect()
    }

    /// The range of the scalars of the field at `index` of the group at
    /// `group` in `program.types`, or of the element there if it's an array.
    fn field_range(&self, group: usize, index: usize) -> std::ops::Range<usize> {
        match &self.program.types[group] {
            TypeDef::Group { fields, .. } => {
                let first = self.layouts[group].parts[index].first;
                first..first + self.layouts[fields[index]].scalars.len()
            }
            &TypeDef::Array { element, .. } => {
                let count = self.layouts[element].scalars.len();
                index * count..(index + 1) * count
            }
            TypeDef::Primitive(_) | TypeDef::Choice { .. } => {
                unreachable!("only groups and arrays have fields")
            }
        }
    }

    /// The locals already holding the value of `expr`, if it's a local, or
    /// part of one.
    fn place(&self, expr: &Expr) -> Option<Vec<u32>> {
        match expr {
            Expr::Local(index) => Some(self.local(*index)),
            Expr::Field {
                receiver,
                group,
                index,
            } => Some(self.place(receiver)?[self.field_range(*group, *index)].to_vec()),
            _ => None,
        }
    }

    /// Evaluates `expr`, storing it in locals if it isn't in some already.
    fn stored(&mut self, expr: &Expr) -> Stored {
        match self.place(expr) {
            Some(locals) => Stored {
                locals,
                temporary: false,
            },
            None => {
                self.expr(expr);
                let scalars = self.expr_scalars(expr);
                self.store_stack(&scalars)
            }
        }
    }

    /// The types of the scalars that `expr` leaves on the stack.
    fn expr_scalars(&self, expr: &Expr) -> Vec<ValType> {
        let ty = match expr {
            Expr::Bool(_) => return vec![ValType::I32],
            Expr::FunctionAddress(_) => return vec![value_type(self.pointer)],
            &Expr::Int { ty, .. } | &Expr::Tag { ty, .. } => ty,
            &Expr::Local(index) => self.building.types[index],
            &Expr::Global(index) => self.program.globals[index].ty,
            &Expr::Call { function, .. } => self.program.functions[function].returns,
            &Expr::Construct { group, .. } => group,
            &Expr::Field { group, index, .. } => {
                return self.layouts[group].scalars[self.field_range(group, index)].to_vec();
            }
            Expr::Stash { value, .. } | Expr::Block { value, .. } => {
                return self.expr_scalars(value);
            }
            &Expr::Unreachable(ty) => ty,
            Expr::GenericValue { .. } => {
                unreachable!("generic values are integers by the time they're compiled")
            }
            Expr::Drop { .. } => unreachable!("drops are calls by the time they're compiled"),
            Expr::Error => unreachable!("programs with mistakes aren't compiled"),
        };
        self.layouts[ty].scalars.clone()
    }

    /// Builds `stmts`, giving whether the end can't be reached because one of
    /// them leaves it.
    fn block(&mut self, stmts: &[Stmt]) -> bool {
        for stmt in stmts {
            self.stmt(stmt);
            // Statements after these can't be reached, so they're left out.
            if let Stmt::Return(_) | Stmt::Break(_) | Stmt::Continue(_) = stmt {
                return true;
            }
        }
        false
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Assign { local, value } => {
                self.expr(value);
                self.set_locals(&self.local(*local));
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
            } => {
                self.expr(cond);
                self.open(Op::If(BlockType::Empty));
                self.block(then_block);
                if !else_block.is_empty() {
                    self.emit(Op::Else);
                    self.block(else_block);
                }
                self.close();
            }
            Stmt::Match { value, ty, arms } => {
                let value = self.stored(value);
                self.match_(*ty, &value.locals, arms);
                self.release(value);
            }
            Stmt::Return(value) => {
                self.expr(value);
                self.emit(Op::Return);
            }
            Stmt::Expr(expr) => {
                self.expr(expr);
                for _ in self.expr_scalars(expr) {
                    self.emit(Op::Drop);
                }
            }
            Stmt::Loop(body) => {
                let after = self.open(Op::Block(BlockType::Empty));
                let start = self.open(Op::Loop(BlockType::Empty));
                self.building.loops.push((start, after));
                if !self.block(body) {
                    self.emit(Op::Br(self.label(start)));
                }
                self.building.loops.pop();
                self.close();
                self.close();
            }
            &Stmt::Break(index) => {
                let (_, after) = self.building.loops[index];
                self.emit(Op::Br(self.label(after)));
            }
            &Stmt::Continue(index) => {
                let (start, _) = self.building.loops[index];
                self.emit(Op::Br(self.label(start)));
            }
        }
    }

    /// Runs the block of the first arm in `arms` whose pattern matches the
    /// value in `locals`, of the type at `ty` in `program.types`, checking
    /// each arm in turn. Some arm always matches, so the end of the last can't
    /// be reached.
    fn match_(&mut self, ty: usize, locals: &[u32], arms: &[MatchArm]) {
        let after = self.open(Op::Block(BlockType::Empty));
        for arm in arms {
            let unmatched = self.open(Op::Block(BlockType::Empty));
            self.test(&arm.pattern, locals, ty, unmatched);
            if !self.block(&arm.body) {
                self.emit(Op::Br(self.label(after)));
            }
            self.close();
        }
        self.emit(Op::Unreachable);
        self.close();
    }

    /// Checks that the value in `locals`, of the type at `ty` in
    /// `program.types`, matches `pattern`, branching out of the block that's
    /// `unmatched` deep inside as soon as it doesn't. The values it binds are
    /// stored as it goes.
    fn test(&mut self, pattern: &Pattern, locals: &[u32], ty: usize, unmatched: u32) {
        let program = self.program;
        match pattern {
            Pattern::Any => {}
            &Pattern::Binding(local) => {
                for (&from, to) in locals.iter().zip(self.local(local)) {
                    self.get(from, self.building.locals[to as usize]);
                    self.emit(Op::LocalSet(to));
                }
            }
            &Pattern::Int(bits) => {
                let width = self.width(ty).expect("integers have a width");
                self.check(locals[0], width, bits, unmatched);
            }
            &Pattern::Bool(value) => {
                self.check(locals[0], IntWidth::Bits8, value.into(), unmatched);
            }
            Pattern::Tuple(elements) => {
                let TypeDef::Group { fields, .. } = &program.types[ty] else {
                    unreachable!("only tuples are matched with tuple patterns");
                };
                for (index, (element, &field)) in elements.iter().zip(fields).enumerate() {
                    let locals = &locals[self.field_range(ty, index)];
                    self.test(element, locals, field, unmatched);
                }
            }
            Pattern::Option { index, value } => {
                let TypeDef::Choice { options, .. } = &program.types[ty] else {
                    unreachable!("only choices are matched with option patterns");
                };
                // Without a tag, it's always the same option.
                if let Some(width) = tag_width(options.len()) {
                    self.check(locals[0], width, *index as u64, unmatched);
                }
                let first = self.layouts[ty].parts[0].first;
                self.test(value, &locals[first..], options[*index], unmatched);
            }
        }
    }

    /// Branches out of the block that's `unmatched` deep inside unless `local`
    /// is `expected`, an integer that's `width` wide.
    fn check(&mut self, local: u32, width: IntWidth, expected: u64, unmatched: u32) {
        self.get(local, value_type(width));
        self.int(width, expected);
        self.not_equal(width);
        self.emit(Op::BrIf(self.label(unmatched)));
    }

    /// Puts the scalars of the value of `expr` on the stack.
    fn expr(&mut self, expr: &Expr) {
        match expr {
            &Expr::Int { value, ty } => {
                let width = self.width(ty).expect("integers have a width");
                self.int(width, value);
            }
            &Expr::Bool(value) => self.emit(Op::I32Const(value.into())),
            &Expr::Local(index) => {
                for local in self.local(index) {
                    self.emit(Op::LocalGet(local));
                }
            }
            &Expr::Global(index) => {
                let first = self.globals[index];
                let ty = self.program.globals[index].ty;
                let count = self.layouts[ty].scalars.len() as u32;
                for global in first..first + count {
                    self.emit(Op::GlobalGet(global));
                }
            }
            Expr::Call { function, args } => {
                match self.program.functions[*function].body {
                    // A primitive, such as `==` on integers, is built in place
                    // rather than called.
                    Body::Primitive(primitive) if primitive != PrimitiveFn::Exit => {
                        self.primitive(primitive, args, *function);
                    }
                    Body::Primitive(_) | Body::Stmts(_) => {
                        for arg in args {
                            self.expr(arg);
                        }
                        self.call(Callee::Atom(*function));
                    }
                }
            }
            &Expr::FunctionAddress(function) => {
                self.callee(Callee::Atom(function));
                let index = self
                    .addressed
                    .iter()
                    .position(|&addressed| addressed == function)
                    .unwrap_or_else(|| {
                        self.addressed.push(function);
                        self.addressed.len() - 1
                    });
                self.int(self.pointer, u64::from(FUNCTIONS_START) + index as u64);
            }
            Expr::Construct { fields, .. } => {
                for field in fields {
                    self.expr(field);
                }
            }
            &Expr::Tag { index, ty } => {
                if let Some(width) = self.width(ty) {
                    self.int(width, index as u64);
                }
            }
            &Expr::Field {
                ref receiver,
                group,
                index,
            } => {
                let range = self.field_range(group, index);
                let receiver = self.stored(receiver);
                for &local in &receiver.locals[range] {
                    self.emit(Op::LocalGet(local));
                }
                self.release(receiver);
            }
            &Expr::Stash { local, ref value } => {
                self.expr(value);
                let locals = self.local(local);
                self.set_locals(&locals);
                for local in locals {
                    self.emit(Op::LocalGet(local));
                }
            }
            Expr::Block { stmts, value } => {
                self.block(stmts);
                self.expr(value);
            }
            // Nothing after it is checked against what's on the stack, so its
            // scalars don't need to be there.
            Expr::Unreachable(_) => self.emit(Op::Unreachable),
            Expr::GenericValue { .. } => {
                unreachable!("generic values are integers by the time they're compiled")
            }
            Expr::Drop { .. } => unreachable!("drops are calls by the time they're compiled"),
            Expr::Error => unreachable!("programs with mistakes aren't compiled"),
        }
    }

    fn call(&mut self, callee: Callee) {
        let index = self.callee(callee);
        self.emit(Op::Call(index));
    }

    /// Puts `bits`, an integer that's `width` wide, on the stack.
    fn int(&mut self, width: IntWidth, bits: u64) {
        match width {
            IntWidth::Bits64 => self.emit(Op::I64Const(bits as i64)),
            _ => self.emit(Op::I32Const(bits as u32 as i32)),
        }
    }

    /// How wide the type at `ty` in `program.types` is, if it's one scalar
    /// that isn't in a group or choice. `Bool`s take up 8 bits, though only
    /// one is ever set. The tag of a choice that doesn't need one has none.
    fn width(&self, ty: usize) -> Option<IntWidth> {
        width(&self.program.types, ty)
    }

    /// Builds the instructions that `primitive` is, on `args`, where a
    /// method's `self` comes first. It's the body of the function at
    /// `function` in `program.functions`.
    fn primitive(&mut self, primitive: PrimitiveFn, args: &[Expr], function: usize) {
        let function = &self.program.functions[function];
        let returns = function.returns;
        let arg_width = |codegen: &Self, index: usize| {
            codegen
                .width(function.locals[index])
                .expect("the argument is one scalar")
        };
        match primitive {
            PrimitiveFn::Exit => unreachable!("`exit` is called rather than built in place"),
            PrimitiveFn::Binary { op, signed } => match self.width(function.locals[0]) {
                Some(_) if matches!(op, BinOp::ShiftLeft | BinOp::ShiftRight) => {
                    let widths = [arg_width(self, 0), arg_width(self, 1)];
                    self.shift(op == BinOp::ShiftLeft, widths, args);
                }
                Some(width) => self.binary(op, signed, width, args),
                // Tags of a choice without a tag are always the same option.
                None => {
                    for arg in args {
                        self.expr(arg);
                    }
                    self.emit(Op::I32Const((op == BinOp::Eq).into()));
                }
            },
            PrimitiveFn::IntDivide { signed } => {
                self.divide(false, signed, arg_width(self, 0), args);
            }
            PrimitiveFn::Unary(op) => {
                let width = arg_width(self, 0);
                match op {
                    UnOp::Not => {
                        self.expr(&args[0]);
                        self.emit(Op::I32Eqz);
                    }
                    UnOp::BitNot => {
                        self.expr(&args[0]);
                        self.int(width, u64::MAX >> (64 - width.bits()));
                        self.op(width, Op::I32Xor, Op::I64Xor);
                    }
                    UnOp::Neg => {
                        // Negating the smallest integer overflows.
                        let value = self.stored(&args[0]);
                        self.is(width, value.locals[0], smallest(width));
                        self.stop_if(Stop::Overflow);
                        self.int(width, 0);
                        self.emit(Op::LocalGet(value.locals[0]));
                        self.op(width, Op::I32Sub, Op::I64Sub);
                        self.truncate(width);
                        self.release(value);
                    }
                }
            }
            PrimitiveFn::CallFn => {
                // An `Fn` only holds its `RawPointer`, which only holds its
                // address. Its `Input` is a tuple of its parameters, so it has
                // the same scalars as they do.
                let address = self.stored(&args[0]);
                self.expr(&args[1]);
                self.get(address.locals[0], ValType::I32);
                self.emit_all([Op::I32Const(FUNCTIONS_START as i32), Op::I32Sub]);
                let params = self.layouts[function.locals[1]].scalars.clone();
                let results = self.layouts[returns].scalars.clone();
                let type_index = self.signature(params, results);
                self.emit(Op::CallIndirect {
                    type_index,
                    table_index: 0,
                });
                self.release(address);
            }
            PrimitiveFn::ChoiceTag => {
                let value = self.stored(&args[0]);
                if self.width(returns).is_some() {
                    self.emit(Op::LocalGet(value.locals[0]));
                }
                self.release(value);
            }
            PrimitiveFn::NewChoice => {
                self.expr(&args[0]);
                self.expr(&args[1]);
                self.fill_slots(function.locals[1], returns);
            }
            // A `ChoiceOption` is already the tag of its option.
            PrimitiveFn::OptionTag => self.expr(&args[0]),
            PrimitiveFn::ConvertInt { from_signed } => {
                self.expr(&args[0]);
                let to = self.width(returns).expect("it gives an integer");
                self.cast(arg_width(self, 0), to, from_signed);
            }
            PrimitiveFn::TryConvertInt {
                from_signed,
                to_signed,
            } => self.try_convert_int(
                &args[0],
                arg_width(self, 0),
                from_signed,
                to_signed,
                returns,
            ),
            PrimitiveFn::Layout { measure, ty } => {
                let layout = &self.layouts[ty];
                let bytes = match measure {
                    Measure::Size => layout.size,
                    Measure::Stride => layout.stride,
                    Measure::Alignment => layout.alignment,
                };
                let width = self.width(returns).expect("it gives an integer");
                self.int(width, bytes.into());
            }
            PrimitiveFn::Allocate => self.allocator(Callee::Allocate, args),
            PrimitiveFn::AllocateZeroed => self.allocator(Callee::AllocateZeroed, args),
            PrimitiveFn::Reallocate => self.allocator(Callee::Reallocate, args),
            PrimitiveFn::Deallocate => {
                self.address(&args[0]);
                self.call(Callee::Deallocate);
            }
            PrimitiveFn::Copy => {
                self.address(&args[0]);
                self.address(&args[1]);
                self.address(&args[2]);
                let copied = self.store_stack(&[ValType::I32; 3]);
                let &[from, bytes, to] = copied.locals.as_slice() else {
                    unreachable!("there are as many locals as scalars");
                };
                self.emit_all([
                    Op::LocalGet(to),
                    Op::LocalGet(from),
                    Op::LocalGet(bytes),
                    Op::MemoryCopy {
                        src_mem: 0,
                        dst_mem: 0,
                    },
                ]);
                self.release(copied);
            }
            PrimitiveFn::Read => {
                self.address(&args[0]);
                let address = self.store_stack(&[ValType::I32]);
                let scalars = self.layouts[returns].scalars.clone();
                self.load(returns, address.locals[0], 0, &scalars);
                self.release(address);
            }
            PrimitiveFn::Write => {
                self.address(&args[0]);
                let address = self.store_stack(&[ValType::I32]);
                let value = self.stored(&args[1]);
                self.store(function.locals[1], address.locals[0], 0, &value.locals);
                self.release(value);
                self.release(address);
            }
            PrimitiveFn::Element { some } => {
                let (element, count) = self.array(function.locals[0]);
                let TypeDef::Choice { options, .. } = &self.program.types[returns] else {
                    unreachable!("it gives an `Option`");
                };
                let width = tag_width(options.len()).expect("`Option` has two options");
                let array = self.stored(&args[0]);
                let index = self.stored(&args[1]);

                self.int(width, 1 - some as u64);
                let tag = self.store_stack(&[value_type(width)]);
                let scalars = self.layouts[element].scalars.clone();
                let found: Vec<_> = scalars.iter().map(|&ty| self.temporary(ty)).collect();
                self.at_index(index.locals[0], count, |codegen, index| {
                    codegen.int(width, some as u64);
                    codegen.set_locals(&tag.locals);
                    let range = codegen.field_range(function.locals[0], index);
                    for (&from, &to) in array.locals[range].iter().zip(&found) {
                        codegen.emit_all([Op::LocalGet(from), Op::LocalSet(to)]);
                    }
                });
                self.emit(Op::LocalGet(tag.locals[0]));
                // They aren't read if it's `none`.
                for &local in &found {
                    self.emit(Op::LocalGet(local));
                }
                self.fill_slots(element, returns);
                self.building.free.extend(found);
                self.release(tag);
                self.release(index);
                self.release(array);
            }
            PrimitiveFn::Swap => {
                let (element, count) = self.array(function.locals[0]);
                // They're changed, so they need locals of their own.
                self.expr(&args[0]);
                let array = self.store_stack(&self.layouts[function.locals[0]].scalars.clone());
                self.expr(&args[1]);
                let replaced = self.store_stack(&self.layouts[element].scalars.clone());
                let index = self.stored(&args[2]);
                self.at_index(index.locals[0], count, |codegen, index| {
                    let range = codegen.field_range(function.locals[0], index);
                    for (&a, &b) in array.locals[range].iter().zip(&replaced.locals) {
                        codegen.emit_all([
                            Op::LocalGet(a),
                            Op::LocalGet(b),
                            Op::LocalSet(a),
                            Op::LocalSet(b),
                        ]);
                    }
                });
                for &local in array.locals.iter().chain(&replaced.locals) {
                    self.emit(Op::LocalGet(local));
                }
                self.release(index);
                self.release(replaced);
                self.release(array);
            }
        }
    }

    /// The type of the elements of the array at `ty` in `program.types`, and
    /// how many there are.
    fn array(&self, ty: usize) -> (usize, u64) {
        match self.program.types[ty] {
            TypeDef::Array { element, count } => (element, count),
            _ => unreachable!("only `Array`'s functions use its elements"),
        }
    }

    /// Runs what `each` builds for the number that `index`, an `IntU`, is, as
    /// long as it's less than `count`, and otherwise nothing. Locals can only
    /// be chosen when the module is built, so there's code for each number,
    /// and this jumps to the right one.
    fn at_index(&mut self, index: u32, count: u64, mut each: impl FnMut(&mut Self, usize)) {
        let after = self.open(Op::Block(BlockType::Empty));
        self.emit(Op::LocalGet(index));
        self.int(self.pointer, count);
        self.op(self.pointer, Op::I32GeU, Op::I64GeU);
        self.emit(Op::BrIf(self.label(after)));
        if count > 0 {
            // Each block ends at the code for its number, so the innermost,
            // which ends first, is for 0, and is the closest label.
            for _ in 0..count {
                self.open(Op::Block(BlockType::Empty));
            }
            self.get(index, ValType::I32);
            let labels: Vec<_> = (0..count as u32).collect();
            self.emit(Op::BrTable(Cow::Owned(labels), count as u32 - 1));
            for number in 0..count as usize {
                self.close();
                each(self, number);
                self.emit(Op::Br(self.label(after)));
            }
        }
        self.close();
    }

    /// Puts the integer or pointer `expr`, which is as wide as a pointer, on
    /// the stack as one of WebAssembly's addresses.
    fn address(&mut self, expr: &Expr) {
        self.expr(expr);
        self.convert(value_type(self.pointer), ValType::I32);
    }

    /// Calls an allocator with `args`, where the last is a number of bytes and
    /// any before it is a pointer, giving a pointer. The number of bytes is
    /// kept as an `i64`, so the allocator can tell if it's too many.
    fn allocator(&mut self, allocator: Callee, args: &[Expr]) {
        let (bytes, pointers) = args.split_last().expect("allocators take a size");
        for pointer in pointers {
            self.address(pointer);
        }
        self.expr(bytes);
        self.convert(value_type(self.pointer), ValType::I64);
        self.call(allocator);
        self.convert(ValType::I32, value_type(self.pointer));
    }

    /// Emits `narrow` for an integer that's at most 32 bits, or `wide` for one
    /// of 64 bits.
    fn op(&mut self, width: IntWidth, narrow: Op, wide: Op) {
        self.emit(match value_type(width) {
            ValType::I64 => wide,
            _ => narrow,
        });
    }

    fn not_equal(&mut self, width: IntWidth) {
        self.op(width, Op::I32Ne, Op::I64Ne);
    }

    /// Puts whether `local`, an integer that's `width` wide, is `bits` on the
    /// stack.
    fn is(&mut self, width: IntWidth, local: u32, bits: u64) {
        self.emit(Op::LocalGet(local));
        self.int(width, bits);
        self.op(width, Op::I32Eq, Op::I64Eq);
    }

    /// Clears the bits of the scalar on the stack past `width`.
    fn truncate(&mut self, width: IntWidth) {
        if width < IntWidth::Bits32 {
            self.int(IntWidth::Bits32, (1 << width.bits()) - 1);
            self.emit(Op::I32And);
        }
    }

    /// Copies the sign of the integer on the stack, which is `width` wide,
    /// to the bits past `width`, which is how WebAssembly's instructions
    /// expect signed integers. `truncate` undoes it.
    fn extend_sign(&mut self, width: IntWidth) {
        match width {
            IntWidth::Bits8 => self.emit(Op::I32Extend8S),
            IntWidth::Bits16 => self.emit(Op::I32Extend16S),
            IntWidth::Bits32 | IntWidth::Bits64 => {}
        }
    }

    /// Converts the integer on the stack to one that's `to` wide, keeping its
    /// low bits if that's narrower, or its value if it's wider.
    fn cast(&mut self, from: IntWidth, to: IntWidth, from_signed: bool) {
        if from_signed && to > from {
            self.extend_sign(from);
            if value_type(from) != value_type(to) {
                self.emit(Op::I64ExtendI32S);
            }
        } else {
            self.convert(value_type(from), value_type(to));
        }
        self.truncate(to);
    }

    /// Converts `value`, an integer that's `from` wide, to the integer type
    /// held by the `Option` at `returns` in `program.types`, giving `none` if
    /// it's outside that type's range.
    fn try_convert_int(
        &mut self,
        value: &Expr,
        from: IntWidth,
        from_signed: bool,
        to_signed: bool,
        returns: usize,
    ) {
        let TypeDef::Choice { options, .. } = &self.program.types[returns] else {
            unreachable!("lossy conversions give an `Option`");
        };
        // The option holding the integer is `some`, and the other, holding
        // `Unit`, is `none`.
        let (some, to) = options
            .iter()
            .enumerate()
            .find_map(|(index, &ty)| Some((index, self.width(ty)?)))
            .expect("`Option` has an option holding the integer");
        let none = 1 - some;

        let value = self.stored(value);
        self.emit(Op::LocalGet(value.locals[0]));
        self.cast(from, to, from_signed);
        let converted = self.store_stack(&[value_type(to)]);

        self.int(IntWidth::Bits32, some as u64);
        self.int(IntWidth::Bits32, none as u64);
        // `value` fits if converting it back gives it again, and it keeps its
        // sign, which only changes between signed and unsigned integers.
        self.emit(Op::LocalGet(converted.locals[0]));
        self.cast(to, from, to_signed);
        self.emit(Op::LocalGet(value.locals[0]));
        self.op(from, Op::I32Eq, Op::I64Eq);
        let signed = match (from_signed, to_signed) {
            (true, false) => Some((&value, from)),
            (false, true) => Some((&converted, to)),
            _ => None,
        };
        if let Some((int, width)) = signed {
            self.emit(Op::LocalGet(int.locals[0]));
            self.extend_sign(width);
            self.int(width, 0);
            self.op(width, Op::I32GeS, Op::I64GeS);
            self.emit(Op::I32And);
        }
        self.emit(Op::Select);
        // It isn't read if it's `none`.
        self.emit(Op::LocalGet(converted.locals[0]));
        self.release(converted);
        self.release(value);
    }

    /// Turns the scalars on the stack, of a value of the type at `ty` in
    /// `program.types`, into the slots of the choice at `choice`, which has an
    /// option holding that type.
    fn fill_slots(&mut self, ty: usize, choice: usize) {
        let scalars = self.layouts[ty].scalars.clone();
        let layout = &self.layouts[choice];
        let slots = layout.scalars[layout.parts[0].first..].to_vec();
        if slots[..scalars.len()] != scalars {
            let value = self.store_stack(&scalars);
            for (&local, &slot) in value.locals.iter().zip(&slots) {
                self.get(local, slot);
            }
            self.release(value);
        }
        for &slot in &slots[scalars.len()..] {
            self.emit(match slot {
                ValType::I64 => Op::I64Const(0),
                _ => Op::I32Const(0),
            });
        }
    }

    /// Builds `op`, which isn't a shift, on `args`, which are integers or
    /// `Bool`s that are `width` wide, and signed if `signed` is set.
    fn binary(&mut self, op: BinOp, signed: bool, width: IntWidth, args: &[Expr]) {
        let (narrow, wide) = match (op, signed) {
            (BinOp::Add | BinOp::Sub | BinOp::Mul, _) => {
                return self.arithmetic(op, signed, width, args);
            }
            (BinOp::Rem, _) => return self.divide(true, signed, width, args),
            (BinOp::Eq, _) => (Op::I32Eq, Op::I64Eq),
            (BinOp::Ne, _) => (Op::I32Ne, Op::I64Ne),
            (BinOp::Lt, true) => (Op::I32LtS, Op::I64LtS),
            (BinOp::Lt, false) => (Op::I32LtU, Op::I64LtU),
            (BinOp::Le, true) => (Op::I32LeS, Op::I64LeS),
            (BinOp::Le, false) => (Op::I32LeU, Op::I64LeU),
            (BinOp::Gt, true) => (Op::I32GtS, Op::I64GtS),
            (BinOp::Gt, false) => (Op::I32GtU, Op::I64GtU),
            (BinOp::Ge, true) => (Op::I32GeS, Op::I64GeS),
            (BinOp::Ge, false) => (Op::I32GeU, Op::I64GeU),
            (BinOp::BitAnd | BinOp::And, _) => (Op::I32And, Op::I64And),
            (BinOp::BitOr | BinOp::Or, _) => (Op::I32Or, Op::I64Or),
            (BinOp::BitXor, _) => (Op::I32Xor, Op::I64Xor),
            (BinOp::ShiftLeft | BinOp::ShiftRight, _) => unreachable!("shifts have two widths"),
            (BinOp::Div, _) => {
                unreachable!("integers divide with `idiv`, which isn't an operator")
            }
        };
        let ordered = matches!(op, BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge);
        for arg in args {
            self.expr(arg);
            if signed && ordered {
                self.extend_sign(width);
            }
        }
        self.op(width, narrow, wide);
    }

    /// Adds, subtracts or multiplies `args`, stopping if it overflows.
    fn arithmetic(&mut self, op: BinOp, signed: bool, width: IntWidth, args: &[Expr]) {
        if width == IntWidth::Bits64 {
            return self.wide_arithmetic(op, signed, args);
        }
        // An `i64` can hold any result of narrower integers, so it overflows
        // if the result changes when it's narrowed.
        for arg in args {
            self.expr(arg);
            self.cast(width, IntWidth::Bits64, signed);
        }
        self.emit(match op {
            BinOp::Add => Op::I64Add,
            BinOp::Sub => Op::I64Sub,
            _ => Op::I64Mul,
        });
        let result = self.store_stack(&[ValType::I64]);
        self.emit(Op::LocalGet(result.locals[0]));
        self.cast(IntWidth::Bits64, width, signed);
        self.cast(width, IntWidth::Bits64, signed);
        self.emit_all([Op::LocalGet(result.locals[0]), Op::I64Ne]);
        self.stop_if(Stop::Overflow);
        self.emit(Op::LocalGet(result.locals[0]));
        self.cast(IntWidth::Bits64, width, signed);
        self.release(result);
    }

    /// Like `arithmetic`, for integers of 64 bits.
    fn wide_arithmetic(&mut self, op: BinOp, signed: bool, args: &[Expr]) {
        for arg in args {
            self.expr(arg);
        }
        if op == BinOp::Mul {
            return self.call(Callee::Multiply { signed });
        }
        let operands = self.store_stack(&[ValType::I64; 2]);
        let &[lhs, rhs] = operands.locals.as_slice() else {
            unreachable!("there are as many locals as scalars");
        };
        let add = op == BinOp::Add;
        let result = self.temporary(ValType::I64);
        self.emit_all([
            Op::LocalGet(lhs),
            Op::LocalGet(rhs),
            if add { Op::I64Add } else { Op::I64Sub },
            Op::LocalSet(result),
        ]);
        if signed {
            // It overflows if the result's sign is different to `lhs`'s, and,
            // when adding, `rhs`'s, or, when subtracting, the opposite of
            // `rhs`'s.
            self.emit_all([
                Op::LocalGet(lhs),
                Op::LocalGet(result),
                Op::I64Xor,
                Op::LocalGet(rhs),
                Op::LocalGet(if add { result } else { lhs }),
                Op::I64Xor,
                Op::I64And,
                Op::I64Const(0),
                Op::I64LtS,
            ]);
        } else {
            // It wraps around if it overflows.
            self.emit_all([
                Op::LocalGet(result),
                Op::LocalGet(lhs),
                if add { Op::I64LtU } else { Op::I64GtU },
            ]);
        }
        self.stop_if(Stop::Overflow);
        self.emit(Op::LocalGet(result));
        self.building.free.push(result);
        self.release(operands);
    }

    /// Divides `args`, rounding towards zero, giving what's left over if
    /// `remainder` is set. Dividing by zero stops the program, and so does
    /// dividing the smallest signed integer by -1, which overflows, though
    /// its remainder is just 0.
    fn divide(&mut self, remainder: bool, signed: bool, width: IntWidth, args: &[Expr]) {
        for arg in args {
            self.expr(arg);
        }
        let operands = self.store_stack(&[value_type(width); 2]);
        let &[lhs, rhs] = operands.locals.as_slice() else {
            unreachable!("there are as many locals as scalars");
        };
        self.is(width, rhs, 0);
        self.stop_if(Stop::DivisionByZero);
        if signed && !remainder {
            self.is(width, lhs, smallest(width));
            // -1 is all ones.
            self.is(width, rhs, u64::MAX >> (64 - width.bits()));
            self.emit(Op::I32And);
            self.stop_if(Stop::Overflow);
        }
        for operand in [lhs, rhs] {
            self.emit(Op::LocalGet(operand));
            if signed {
                self.extend_sign(width);
            }
        }
        match (remainder, signed) {
            (false, true) => self.op(width, Op::I32DivS, Op::I64DivS),
            (false, false) => self.op(width, Op::I32DivU, Op::I64DivU),
            (true, true) => self.op(width, Op::I32RemS, Op::I64RemS),
            (true, false) => self.op(width, Op::I32RemU, Op::I64RemU),
        }
        if signed {
            self.truncate(width);
        }
        self.release(operands);
    }

    /// Shifts the first of `args`, an unsigned integer, by the second, which
    /// are `widths` wide, filling with zeros. Stops unless it's from 0 to one
    /// less than the width of what's being shifted, or if shifting `left`
    /// shifts any `1`s off the end.
    fn shift(&mut self, left: bool, widths: [IntWidth; 2], args: &[Expr]) {
        let [width, amount_width] = widths;
        for arg in args {
            self.expr(arg);
        }
        let operands = self.store_stack(&widths.map(value_type));
        let &[value, amount] = operands.locals.as_slice() else {
            unreachable!("there are as many locals as scalars");
        };
        // A negative amount is too large when taken as unsigned.
        self.emit(Op::LocalGet(amount));
        self.int(amount_width, width.bits().into());
        self.op(amount_width, Op::I32GeU, Op::I64GeU);
        self.stop_if(Stop::ShiftTooFar);

        if left {
            self.emit(Op::LocalGet(value));
            self.get(amount, value_type(width));
            self.op(width, Op::I32Shl, Op::I64Shl);
            self.truncate(width);
            let shifted = self.store_stack(&[value_type(width)]);
            self.emit(Op::LocalGet(shifted.locals[0]));
            self.get(amount, value_type(width));
            self.op(width, Op::I32ShrU, Op::I64ShrU);
            self.emit(Op::LocalGet(value));
            self.not_equal(width);
            self.stop_if(Stop::Overflow);
            self.emit(Op::LocalGet(shifted.locals[0]));
            self.release(shifted);
        } else {
            self.emit(Op::LocalGet(value));
            self.get(amount, value_type(width));
            self.op(width, Op::I32ShrU, Op::I64ShrU);
        }
        self.release(operands);
    }

    /// Puts the scalars of the value at `offset` bytes after `address`, of the
    /// type at `ty` in `program.types`, on the stack, as `scalars`. Those are
    /// the slots it's going in if it's held by a choice.
    fn load(&mut self, ty: usize, address: u32, offset: u32, scalars: &[ValType]) {
        let program = self.program;
        match &program.types[ty] {
            TypeDef::Primitive(_) => {
                if let Some(width) = self.width(ty) {
                    self.load_int(width, address, offset);
                    self.convert(value_type(width), scalars[0]);
                }
            }
            TypeDef::Group { fields, .. } => {
                for (index, &field) in fields.iter().enumerate() {
                    let offset = offset + self.layouts[ty].parts[index].offset;
                    self.load(
                        field,
                        address,
                        offset,
                        &scalars[self.field_range(ty, index)],
                    );
                }
            }
            &TypeDef::Array { element, count } => {
                let stride = self.layouts[element].stride;
                for index in 0..count as usize {
                    let offset = offset + index as u32 * stride;
                    let range = self.field_range(ty, index);
                    self.load(element, address, offset, &scalars[range]);
                }
            }
            TypeDef::Choice { options, .. } => {
                let Part {
                    offset: value_offset,
                    first,
                } = self.layouts[ty].parts[0];
                let value_offset = offset + value_offset;
                let slots = &scalars[first..];
                let tag = tag_width(options.len());
                if let Some(width) = tag {
                    self.load_int(width, address, offset);
                    self.convert(value_type(width), scalars[0]);
                }
                let holding = self.holding(options);
                // If only one option holds anything, it can be read even if
                // it's another, since there's always space for it.
                if let [(_, option)] = holding[..] {
                    self.load(option, address, value_offset, slots);
                    return;
                }
                let Some(width) = tag.filter(|_| !holding.is_empty()) else {
                    return;
                };
                let locals: Vec<_> = slots.iter().map(|&slot| self.temporary(slot)).collect();
                for (index, option) in holding {
                    self.load_int(width, address, offset);
                    self.int(width, index as u64);
                    self.op(width, Op::I32Eq, Op::I64Eq);
                    self.emit(Op::If(BlockType::Empty));
                    let count = self.layouts[option].scalars.len();
                    self.load(option, address, value_offset, &slots[..count]);
                    self.set_locals(&locals[..count]);
                    self.emit(Op::End);
                }
                for &local in &locals {
                    self.emit(Op::LocalGet(local));
                }
                self.building.free.extend(locals);
            }
        }
    }

    /// Stores the value in `locals`, of the type at `ty` in `program.types`,
    /// at `offset` bytes after `address`.
    fn store(&mut self, ty: usize, address: u32, offset: u32, locals: &[u32]) {
        let program = self.program;
        match &program.types[ty] {
            TypeDef::Primitive(_) => {
                if let Some(width) = self.width(ty) {
                    self.store_int(width, address, offset, locals[0]);
                }
            }
            TypeDef::Group { fields, .. } => {
                for (index, &field) in fields.iter().enumerate() {
                    let offset = offset + self.layouts[ty].parts[index].offset;
                    self.store(field, address, offset, &locals[self.field_range(ty, index)]);
                }
            }
            &TypeDef::Array { element, count } => {
                let stride = self.layouts[element].stride;
                for index in 0..count as usize {
                    let offset = offset + index as u32 * stride;
                    let range = self.field_range(ty, index);
                    self.store(element, address, offset, &locals[range]);
                }
            }
            TypeDef::Choice { options, .. } => {
                let Part {
                    offset: value_offset,
                    first,
                } = self.layouts[ty].parts[0];
                let value_offset = offset + value_offset;
                let slots = &locals[first..];
                let tag = tag_width(options.len());
                if let Some(width) = tag {
                    self.store_int(width, address, offset, locals[0]);
                }
                let holding = self.holding(options);
                // If only one option holds anything, it can be written even if
                // it's another, since there's always space for it.
                if let [(_, option)] = holding[..] {
                    self.store(option, address, value_offset, slots);
                    return;
                }
                for (index, option) in holding {
                    let width = tag.expect("choices with many options have a tag");
                    self.get(locals[0], value_type(width));
                    self.int(width, index as u64);
                    self.op(width, Op::I32Eq, Op::I64Eq);
                    self.emit(Op::If(BlockType::Empty));
                    self.store(option, address, value_offset, slots);
                    self.emit(Op::End);
                }
            }
        }
    }

    /// The indexes and types of those of a choice's `options` whose values
    /// have any scalars.
    fn holding(&self, options: &[usize]) -> Vec<(usize, usize)> {
        options
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, ty)| !self.layouts[ty].scalars.is_empty())
            .collect()
    }

    fn load_int(&mut self, width: IntWidth, address: u32, offset: u32) {
        let memarg = memarg(width, offset);
        self.emit(Op::LocalGet(address));
        self.emit(match width {
            IntWidth::Bits8 => Op::I32Load8U(memarg),
            IntWidth::Bits16 => Op::I32Load16U(memarg),
            IntWidth::Bits32 => Op::I32Load(memarg),
            IntWidth::Bits64 => Op::I64Load(memarg),
        });
    }

    fn store_int(&mut self, width: IntWidth, address: u32, offset: u32, local: u32) {
        let memarg = memarg(width, offset);
        self.emit(Op::LocalGet(address));
        self.get(local, value_type(width));
        self.emit(match width {
            IntWidth::Bits8 => Op::I32Store8(memarg),
            IntWidth::Bits16 => Op::I32Store16(memarg),
            IntWidth::Bits32 => Op::I32Store(memarg),
            IntWidth::Bits64 => Op::I64Store(memarg),
        });
    }

    fn define_multiply(&mut self, signed: bool) {
        let (lhs, rhs) = (0, 1);
        // Dividing is slow, so it's only used to check for overflow if either
        // integer needs more than 32 bits, since the result can't overflow
        // otherwise. Adding 2^31 to a signed integer that only needs 32 bits
        // clears its high bits.
        let high_bits = |codegen: &mut Self, local| {
            codegen.emit(Op::LocalGet(local));
            if signed {
                codegen.emit_all([Op::I64Const(1 << 31), Op::I64Add]);
            }
        };
        high_bits(self, lhs);
        high_bits(self, rhs);
        self.emit_all([
            Op::I64Or,
            Op::I64Const(32),
            Op::I64ShrU,
            Op::I64Eqz,
            Op::LocalGet(lhs),
            Op::I64Eqz,
            Op::I32Or,
            Op::If(BlockType::Empty),
            Op::LocalGet(lhs),
            Op::LocalGet(rhs),
            Op::I64Mul,
            Op::Return,
            Op::End,
        ]);
        if signed {
            // This would overflow the division too.
            self.is(IntWidth::Bits64, lhs, u64::MAX);
            self.is(IntWidth::Bits64, rhs, smallest(IntWidth::Bits64));
            self.emit(Op::I32And);
            self.stop_if(Stop::Overflow);
        }
        self.emit_all([
            Op::LocalGet(lhs),
            Op::LocalGet(rhs),
            Op::I64Mul,
            Op::LocalGet(lhs),
            if signed { Op::I64DivS } else { Op::I64DivU },
            Op::LocalGet(rhs),
            Op::I64Ne,
        ]);
        self.stop_if(Stop::Overflow);
        self.emit_all([Op::LocalGet(lhs), Op::LocalGet(rhs), Op::I64Mul]);
    }

    /// Allocates the first free block of the smallest size that's big enough,
    /// or a new one after all the others if there are none.
    fn define_allocate(&mut self) {
        let bytes = 0;
        let [size, power, block, end] = [(); 4].map(|()| self.temporary(ValType::I32));
        let most = (MAX_PAGES << 16) as i64 - i64::from(HEADER);
        self.emit_all([Op::LocalGet(bytes), Op::I64Const(most), Op::I64GtU]);
        self.stop_if(Stop::OutOfMemory);

        self.emit_all([
            // `size` is `max(bytes + HEADER, MIN_BLOCK)`.
            Op::LocalGet(bytes),
            Op::I32WrapI64,
            Op::I32Const(HEADER),
            Op::I32Add,
            Op::LocalTee(size),
            Op::I32Const(MIN_BLOCK),
            Op::LocalGet(size),
            Op::I32Const(MIN_BLOCK),
            Op::I32GtU,
            Op::Select,
            Op::LocalSet(size),
            // `power` is the smallest where 2^`power` is at least `size`.
            Op::I32Const(32),
            Op::LocalGet(size),
            Op::I32Const(1),
            Op::I32Sub,
            Op::I32Clz,
            Op::I32Sub,
            Op::LocalTee(power),
            Op::I32Const(4),
            Op::I32Mul,
            Op::I32Load(memarg(IntWidth::Bits32, 0)),
            Op::LocalTee(block),
            Op::If(BlockType::Empty),
            // A free block's header is followed by the next one's address.
            Op::LocalGet(power),
            Op::I32Const(4),
            Op::I32Mul,
            Op::LocalGet(block),
            Op::I32Load(memarg(IntWidth::Bits32, HEADER as u32)),
            Op::I32Store(memarg(IntWidth::Bits32, 0)),
            Op::Else,
            Op::GlobalGet(BLOCKS_END_GLOBAL),
            Op::LocalTee(block),
            Op::I32Const(1),
            Op::LocalGet(power),
            Op::I32Shl,
            Op::I32Add,
            Op::LocalTee(end),
            // Neither of these is more than 1 GiB, so adding them can't
            // overflow. `size` is now how many pages are needed to hold it.
            Op::I32Const(0xffff),
            Op::I32Add,
            Op::I32Const(16),
            Op::I32ShrU,
            Op::LocalTee(size),
            Op::MemorySize(0),
            Op::I32GtU,
            Op::If(BlockType::Empty),
            Op::LocalGet(size),
            Op::MemorySize(0),
            Op::I32Sub,
            Op::MemoryGrow(0),
            Op::I32Const(-1),
            Op::I32Eq,
        ]);
        self.stop_if(Stop::OutOfMemory);
        self.emit_all([
            Op::End,
            Op::LocalGet(end),
            Op::GlobalSet(BLOCKS_END_GLOBAL),
            Op::End,
            Op::LocalGet(block),
            Op::LocalGet(power),
            Op::I32Store(memarg(IntWidth::Bits32, 0)),
            Op::LocalGet(block),
            Op::I32Const(HEADER),
            Op::I32Add,
        ]);
    }

    fn define_allocate_zeroed(&mut self) {
        let bytes = 0;
        let address = self.temporary(ValType::I32);
        self.emit(Op::LocalGet(bytes));
        self.call(Callee::Allocate);
        self.emit_all([
            Op::LocalTee(address),
            Op::I32Const(0),
            Op::LocalGet(bytes),
            Op::I32WrapI64,
            Op::MemoryFill(0),
            Op::LocalGet(address),
        ]);
    }

    /// Keeps the block if it's big enough, or moves to a new one.
    fn define_reallocate(&mut self) {
        let (old, bytes) = (0, 1);
        let new = self.temporary(ValType::I32);
        let room = self.temporary(ValType::I32);
        self.emit_all([
            // `room` is how many bytes the block holds after its header.
            Op::I32Const(1),
            Op::LocalGet(old),
            Op::I32Const(HEADER),
            Op::I32Sub,
            Op::I32Load(memarg(IntWidth::Bits32, 0)),
            Op::I32Shl,
            Op::I32Const(HEADER),
            Op::I32Sub,
            Op::LocalTee(room),
            Op::I64ExtendI32U,
            Op::LocalGet(bytes),
            Op::I64GeU,
            Op::If(BlockType::Empty),
            Op::LocalGet(old),
            Op::Return,
            Op::End,
            Op::LocalGet(bytes),
        ]);
        self.call(Callee::Allocate);
        self.emit_all([
            Op::LocalTee(new),
            Op::LocalGet(old),
            Op::LocalGet(room),
            Op::MemoryCopy {
                src_mem: 0,
                dst_mem: 0,
            },
            Op::LocalGet(old),
        ]);
        self.call(Callee::Deallocate);
        self.emit(Op::LocalGet(new));
    }

    /// Puts the block at the start of the free blocks of its size.
    fn define_deallocate(&mut self) {
        let address = 0;
        let list = self.temporary(ValType::I32);
        self.emit_all([
            Op::LocalGet(address),
            Op::I32Const(HEADER),
            Op::I32Sub,
            Op::I32Load(memarg(IntWidth::Bits32, 0)),
            Op::I32Const(4),
            Op::I32Mul,
            Op::LocalSet(list),
            Op::LocalGet(address),
            Op::LocalGet(list),
            Op::I32Load(memarg(IntWidth::Bits32, 0)),
            Op::I32Store(memarg(IntWidth::Bits32, 0)),
            Op::LocalGet(list),
            Op::LocalGet(address),
            Op::I32Const(HEADER),
            Op::I32Sub,
            Op::I32Store(memarg(IntWidth::Bits32, 0)),
        ]);
    }
}

/// The type of WebAssembly value that holds a scalar that's `width` wide.
fn value_type(width: IntWidth) -> ValType {
    match width {
        IntWidth::Bits64 => ValType::I64,
        IntWidth::Bits8 | IntWidth::Bits16 | IntWidth::Bits32 => ValType::I32,
    }
}

/// The bits of the smallest signed integer that's `width` wide, which is just
/// its top bit.
fn smallest(width: IntWidth) -> u64 {
    1 << (width.bits() - 1)
}

/// `offset` bytes after an address, for an integer that's `width` wide, which
/// everything in memory is aligned for.
fn memarg(width: IntWidth, offset: u32) -> MemArg {
    MemArg {
        offset: offset.into(),
        align: (width.bits() / 8).ilog2(),
        target: MemArgTarget::Memory(0),
        ordering: None,
    }
}

/// See `Codegen::width`.
fn width(types: &[TypeDef], ty: usize) -> Option<IntWidth> {
    match types[ty] {
        TypeDef::Primitive(Primitive::Int { width, .. }) => Some(width),
        TypeDef::Primitive(Primitive::Bool) => Some(IntWidth::Bits8),
        // Tags can be made from types that aren't choices, though they then
        // have no values.
        TypeDef::Primitive(Primitive::Tag { choice }) => match &types[choice] {
            TypeDef::Choice { options, .. } => tag_width(options.len()),
            TypeDef::Primitive(_) | TypeDef::Group { .. } | TypeDef::Array { .. } => None,
        },
        TypeDef::Group { .. } | TypeDef::Choice { .. } | TypeDef::Array { .. } => None,
    }
}

/// How each of `types` is represented.
fn layouts(types: &[TypeDef]) -> Vec<Layout> {
    let mut layouts = vec![None; types.len()];
    for ty in 0..types.len() {
        lay_out(types, ty, &mut layouts);
    }
    layouts
        .into_iter()
        .map(|layout| layout.expect("every type has been laid out"))
        .collect()
}

/// Adds the layout of the type at `ty` to `layouts`, once those of the types
/// it holds are there. Types can't hold themselves, so this always finishes.
fn lay_out(types: &[TypeDef], ty: usize, layouts: &mut [Option<Layout>]) {
    if layouts[ty].is_some() {
        return;
    }
    let held: &[usize] = match &types[ty] {
        TypeDef::Primitive(_) => &[],
        TypeDef::Group { fields, .. } => fields,
        TypeDef::Choice { options, .. } => options,
        TypeDef::Array { element, .. } => std::slice::from_ref(element),
    };
    for &ty in held {
        lay_out(types, ty, layouts);
    }
    let held: Vec<_> = held
        .iter()
        .map(|&ty| layouts[ty].as_ref().expect("it's just been laid out"))
        .collect();

    let layout = match &types[ty] {
        TypeDef::Primitive(_) => scalar_layout(width(types, ty)),
        TypeDef::Group { .. } => group_layout(&held),
        &TypeDef::Array { count, .. } => array_layout(held[0], count),
        TypeDef::Choice { options, .. } => {
            choice_layout(&scalar_layout(tag_width(options.len())), &held)
        }
    };
    layouts[ty] = Some(layout);
}

/// How an integer that's `width` wide is represented, or nothing at all if it
/// has no width.
fn scalar_layout(width: Option<IntWidth>) -> Layout {
    let bytes = width.map_or(0, |width| width.bits() / 8);
    Layout {
        scalars: width.map(value_type).into_iter().collect(),
        stride: bytes,
        size: bytes,
        alignment: bytes.max(1),
        parts: vec![],
    }
}

/// How a group with `fields` is represented. In memory, they're ordered from
/// most to least aligned, so there's no padding between them.
fn group_layout(fields: &[&Layout]) -> Layout {
    let mut parts = vec![];
    let mut scalars = vec![];
    for field in fields {
        parts.push(Part {
            offset: 0,
            first: scalars.len(),
        });
        scalars.extend(&field.scalars);
    }

    let mut order: Vec<_> = (0..fields.len()).collect();
    order.sort_by_key(|&index| Reverse(fields[index].alignment));
    let mut end = 0;
    let mut size = 0;
    for index in order {
        parts[index].offset = end;
        size = size.max(end + fields[index].size);
        end += fields[index].stride;
    }
    let alignment = fields.iter().map(|field| field.alignment).max();
    let alignment = alignment.unwrap_or(1);
    Layout {
        scalars,
        stride: end.next_multiple_of(alignment),
        size,
        alignment,
        parts,
    }
}

/// How an array of `count` values represented as `element` is. In memory,
/// they're next to each other.
fn array_layout(element: &Layout, count: u64) -> Layout {
    let bytes = |count: u64| element.stride * count as u32;
    Layout {
        scalars: element.scalars.repeat(count as usize),
        stride: bytes(count),
        size: match count.checked_sub(1) {
            Some(last) => bytes(last) + element.size,
            None => 0,
        },
        alignment: element.alignment,
        parts: vec![],
    }
}

/// How a choice with `options`, whose tag is `tag`, is represented. In
/// memory, its tag comes first, then its option's value.
fn choice_layout(tag: &Layout, options: &[&Layout]) -> Layout {
    let mut scalars = tag.scalars.clone();
    let first = scalars.len();
    for option in options {
        for (index, &scalar) in option.scalars.iter().enumerate() {
            match scalars.get_mut(first + index) {
                Some(slot) if scalar == ValType::I64 => *slot = scalar,
                Some(_) => {}
                None => scalars.push(scalar),
            }
        }
    }

    let most = |measure: fn(&Layout) -> u32| {
        let measures = options.iter().map(|option| measure(option));
        measures.max().unwrap_or(0)
    };
    let value_alignment = most(|option| option.alignment).max(1);
    let offset = tag.size.next_multiple_of(value_alignment);
    let alignment = tag.alignment.max(value_alignment);
    let size = match options {
        [] => tag.size,
        _ => tag.size.max(offset + most(|option| option.size)),
    };
    Layout {
        scalars,
        stride: (offset + most(|option| option.stride)).next_multiple_of(alignment),
        size,
        alignment,
        parts: vec![Part { offset, first }],
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use wasmi::{Engine, Linker, Store, Val};

    use super::*;
    use crate::{SourceFile, check};

    /// Compiles the files, with paths like `/dir/other`, for pointers that are
    /// `pointer_width` wide, then runs them, giving the result of `main`, or
    /// why it stopped instead.
    pub(crate) fn run_files(
        files: &[(&str, &str)],
        pointer_width: IntWidth,
    ) -> Result<i64, Option<Stop>> {
        let files: Vec<_> = files
            .iter()
            .map(|(path, src)| SourceFile {
                path: path[1..].split('/').map(str::to_string).collect(),
                src: src.to_string(),
            })
            .collect();
        let program = check(&files, pointer_width).expect("source should check");
        run_program(&program, pointer_width)
    }

    /// Like `run_files`, for a program that's already been checked.
    fn run_program(program: &Program, pointer_width: IntWidth) -> Result<i64, Option<Stop>> {
        let wasm = compile(program, pointer_width);

        let engine = Engine::default();
        let module = wasmi::Module::new(&engine, wasm).expect("the module should be valid");
        let mut store = Store::new(&engine, ());
        let instance = Linker::new(&engine)
            .instantiate_and_start(&mut store, &module)
            .expect("the module shouldn't need anything");
        let main = instance.get_func(&store, MAIN).expect("`main` is exported");
        let mut result = [Val::I64(0)];
        let returned = main.call(&mut store, &[], &mut result);
        let stop = instance
            .get_global(&store, STOP)
            .and_then(|stop| stop.get(&store).i32())
            .expect("`stop` is exported");
        match (returned, &result[0]) {
            (Err(_), _) => Err(Stop::from_code(stop)),
            (Ok(()), &Val::I32(result)) => Ok(result.into()),
            (Ok(()), &Val::I64(result)) => Ok(result),
            (Ok(()), result) => panic!("`main` should return an integer, not {result:?}"),
        }
    }

    /// Runs `src` as the only file, `/main`, with pointers of both widths,
    /// which should do the same thing.
    fn run(src: &str) -> Result<i64, Option<Stop>> {
        let files = [("/main", src)];
        let result = run_files(&files, IntWidth::Bits64);
        assert_eq!(run_files(&files, IntWidth::Bits32), result);
        result
    }

    /// Runs a program whose `main` returns `value`.
    fn run_value(value: &str) -> Result<i64, Option<Stop>> {
        run(&format!("fn main() -> Int {{ return {value} }}"))
    }

    #[test]
    fn main_gives_the_result() {
        assert_eq!(run_value("42"), Ok(42));
        assert_eq!(run_value("(-7).idiv(2)"), Ok(-3));
    }

    #[test]
    fn integers_are_as_wide_as_pointers() {
        let files = [("/main", "fn main() -> Int { return 2147483647 + 1 }")];
        assert_eq!(run_files(&files, IntWidth::Bits64), Ok(1 << 31));
        assert_eq!(
            run_files(&files, IntWidth::Bits32),
            Err(Some(Stop::Overflow))
        );
    }

    #[test]
    fn stopping_early_says_why() {
        let shift = |by: &str| {
            format!(
                "
                fn main() -> Int {{
                    let bits: IntU8 = 129
                    let shifted = bits .< {by}
                    return 0
                }}
                "
            )
        };
        let allocate = "
            fn main() -> Int {
                let huge = MutableRawPointer.allocate(bytes: 2000000000)
                return 0
            }
            ";
        assert_eq!(run("fn main() -> Int { exit() }"), Err(Some(Stop::Exit)));
        assert_eq!(run_value("1.idiv(0)"), Err(Some(Stop::DivisionByZero)));
        assert_eq!(run(&shift("0")), Ok(0));
        assert_eq!(run(&shift("1")), Err(Some(Stop::Overflow)));
        assert_eq!(run(&shift("8")), Err(Some(Stop::ShiftTooFar)));
        assert_eq!(run(&shift("-1")), Err(Some(Stop::ShiftTooFar)));
        assert_eq!(run(allocate), Err(Some(Stop::OutOfMemory)));
    }

    #[test]
    fn running_out_of_stack_has_no_reason() {
        let src = "
            fn forever(_ value: Int) -> Int {
                return forever(value) + 1
            }
            fn main() -> Int {
                return forever(0)
            }
            ";
        assert_eq!(run(src), Err(None));
    }

    /// Every width of integer, with the smallest and largest values that
    /// signed and unsigned ones hold.
    fn limits() -> Vec<(String, i128, i128)> {
        IntWidth::ALL
            .into_iter()
            .flat_map(|width| {
                let bits = width.bits();
                let half = 1i128 << (bits - 1);
                [
                    (format!("IntS{bits}"), -half, half - 1),
                    (format!("IntU{bits}"), 0, half * 2 - 1),
                ]
            })
            .collect()
    }

    /// Whether `operation`, on integers `a` and `b` of the type `ty`, gives
    /// the last of each of `cases`, which start with `a` and `b`, or why it
    /// stops instead. They're all in one program, since checking the standard
    /// library for each would be slow, and `main` runs the one at the index
    /// it's compiled with.
    fn results(ty: &str, operation: &str, cases: &[(i128, i128, i128)]) -> Vec<Result<bool, Stop>> {
        let calls: String = cases
            .iter()
            .enumerate()
            .map(|(index, (a, b, expected))| {
                format!("if index == {index} {{ return check({a}, {b}, {expected}) }}\n")
            })
            .collect();
        let src = format!(
            "
            fn check(_ a: {ty}, _ b: {ty}, _ expected: {ty}) -> Int {{
                if {operation} == expected {{
                    return 1
                }}
                return 0
            }}
            fn run(_ index: Int) -> Int {{
                {calls}
                exit()
            }}
            fn main() -> Int {{
                return run(0)
            }}
            "
        );
        let files = [SourceFile {
            path: vec!["main".to_string()],
            src,
        }];
        let mut program = check(&files, IntWidth::Bits64).expect("source should check");
        let run = program
            .functions
            .iter()
            .position(|function| function.name == "/main::run")
            .expect("`run` is compiled");
        let ty = program.functions[run].returns;
        (0..cases.len())
            .map(|index| {
                let value = index as u64;
                program.main = Some(Expr::Call {
                    function: run,
                    args: vec![Expr::Int { value, ty }],
                });
                run_program(&program, IntWidth::Bits64)
                    .map(|result| result == 1)
                    .map_err(|stop| stop.expect("there's a reason"))
            })
            .collect()
    }

    #[test]
    fn arithmetic_overflows_outside_each_types_range() {
        for (ty, min, max) in limits() {
            let mut operands = vec![min, min + 1, min / 2, max / 2 + 1, max, 0, 1, 2, 3];
            if min < 0 {
                operands.extend([-1, -2]);
            }
            for op in ["a + b", "a - b", "a * b", "a.idiv(b)", "a % b"] {
                let mut cases = vec![];
                let mut expected = vec![];
                for &a in &operands {
                    for &b in &operands {
                        let result = match op {
                            "a + b" => Some(a + b),
                            "a - b" => Some(a - b),
                            // Only 128 bits are too few, which is too many for
                            // any of the types anyway.
                            "a * b" => Some(a.saturating_mul(b)),
                            "a.idiv(b)" => a.checked_div(b),
                            _ => a.checked_rem(b),
                        };
                        let (result, outcome) = match result {
                            None => (0, Err(Stop::DivisionByZero)),
                            Some(result) if (min..=max).contains(&result) => (result, Ok(true)),
                            Some(_) => (0, Err(Stop::Overflow)),
                        };
                        cases.push((a, b, result));
                        expected.push(outcome);
                    }
                }
                let results = results(&ty, op, &cases);
                for ((case, result), expected) in cases.iter().zip(results).zip(expected) {
                    let (a, b, _) = case;
                    assert_eq!(result, expected, "{ty}: `{op}` of {a} and {b}");
                }
            }
        }
    }

    #[test]
    fn choices_whose_options_share_slots_keep_their_values_in_memory() {
        // `small` and `pair` put 32-bit scalars where `big` puts a 64-bit one.
        let src = "
            choice Value {
                nothing
                small: IntU8
                big: IntS64
                pair: (left: Bool, right: Option<IntS64>)
            }

            fn score(_ value: Value) -> Int {
                match value {
                    .nothing.new(_) => {
                        return 1
                    }
                    .small.new(let small) => {
                        return Int.new(small)
                    }
                    .big.new(let big) => {
                        if big == -5000000000 {
                            return 1000
                        }
                        return 0
                    }
                    .pair.new((left: true, right: .some.new(let right))) => {
                        if right == -6000000000 {
                            return 10000
                        }
                        return 0
                    }
                    .pair.new(_) => {
                        return 0
                    }
                }
            }

            fn main() -> Int {
                let right = Option<IntS64>.some.new(-6000000000)
                let start = List<Value>.new().append(Value.nothing.new()).append(Value.small.new(200))
                let values = start.append(Value.big.new(-5000000000)).append(Value.pair.new((left: true, right: right)))
                var total = 0
                var index: IntU = 0
                loop {
                    if index == values.count {
                        break
                    }
                    total = total + score(values.element(at: index)!!)
                    index = index + 1
                }
                return total
            }
            ";
        assert_eq!(run(src), Ok(11201));
    }

    #[test]
    fn generic_functions_are_made_for_their_arguments() {
        let src = "
            fn pick<T>(_ a: T, _ b: T, first: Bool) -> T {
                if first {
                    return a
                }
                return b
            }

            fn length<T, let count: IntU>(of values: consuming Array<T, count>) -> IntU {
                return count + List.new(values).count
            }

            fn main() -> Int {
                let a = List.new([1, 2])
                let b = List.new([(byte: 3, wide: 4), (byte: 5, wide: 6)])
                let empty: List<Int> = List.new([])
                let function: Fn<(_: Int, _: Int, first: Bool), Int> = pick
                let picked = pick(a, empty.append(9), first: false).first()!!
                let lengths = Int.new(length(of: [true, false, true]))!!
                let total = picked * 10 + b.last()!!.wide + lengths * 100
                return total + function(1, 2, first: false) * 1000
            }
            ";
        assert_eq!(run(src), Ok(2696));
    }

    #[test]
    fn freed_memory_is_used_again() {
        // There isn't enough memory for all of these at once.
        let src = "
            fn main() -> Int {
                var count = 0
                loop {
                    if count == 1000 {
                        return count
                    }
                    let memory = MutableRawPointer.allocate(bytes: 100000000)
                    count = count + 1
                }
            }
            ";
        assert_eq!(run(src), Ok(1000));
    }
}
