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

//! Back end of the compiler: turns a checked program into LLVM IR, then into
//! a native executable.
//!
//! The primitive integer types are LLVM integers of their width, such as `i8`
//! for `IntU8` and `IntS8`, since LLVM leaves signedness to the operations
//! used on them. `Bool` is `i1`. Every group is an
//! LLVM struct of its fields, so `Unit` is `{}`. Its fields are ordered from
//! most to least aligned, rather than as they're declared, so there's no
//! padding between them. A function's parameters are ordered the same way,
//! so they're in the same order as a tuple of them. A choice is a struct of its
//! tag, the index of its option, then space for the largest of its options'
//! values, which they share. The tag is the narrowest integer that can number
//! every option, as `ir::tag_width` says, and a choice with at most one
//! option has none. `ChoiceTag`s and `ChoiceOption`s are as wide as their
//! choice's tag, or `{}` when it has none. An `Array` is an LLVM array of its
//! elements. Every Atom function becomes an
//! internal LLVM function, so only the C `main` is
//! visible to the linker. It sets every top-level value, then calls Atom's
//! `main`, whose result is the exit code.
//!
//! The executable is optimised with LLVM's standard `-O2` pipeline, which
//! inlines functions and splits groups into their fields. So a copy of a
//! group with one field changed, such as `user = user.revokeAdmin()`, only
//! writes the field that changed.
//!
//! Arithmetic that overflows, division by zero, and shifts that lose bits or
//! go too far trap by calling C's `abort`. `llvm.trap` would avoid needing C, but on macOS it can leave the
//! process hanging instead of stopping it, depending on what launched it.
//!
//! The executable is linked with C's standard library, libc, which `cc`
//! links by default. Besides `exit` and `abort`, it provides `malloc`,
//! `calloc`, `realloc` and `free`, which `MutableRawPointer`'s functions call
//! to allocate memory while the program runs, and `memmove`, which LLVM's
//! `llvm.memmove` calls for the raw pointers' `copy` when it doesn't copy the
//! bytes itself. `read` and `MutablePointer.write` load and store values at
//! an address, which is turned back into an LLVM pointer, since the raw
//! pointers hold it as an integer.

use std::{fmt, io, num::NonZeroU32, path::Path, process::Command};

use inkwell::{
    AddressSpace,
    IntPredicate::{EQ, NE, SGE, SGT, SLE, SLT, UGE, UGT, ULE, ULT},
    OptimizationLevel,
    basic_block::BasicBlock,
    builder::{Builder, BuilderError},
    context::Context,
    intrinsics::Intrinsic,
    module::{Linkage, Module},
    passes::PassBuilderOptions,
    targets::{
        CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetData, TargetMachine,
    },
    types::{BasicType, BasicTypeEnum, FunctionType, IntType},
    values::{
        AggregateValue, AggregateValueEnum, BasicMetadataValueEnum, BasicValueEnum, FunctionValue,
        GlobalValue, IntValue, PointerValue,
    },
};

use crate::{
    ir::{
        Body, Expr, IntWidth, MatchArm, Measure, Pattern, Primitive, PrimitiveFn, Program, Stmt,
        TypeDef, tag_width,
    },
    syntax::{
        MIN_POINTER_WIDTH,
        ast::{BinOp, UnOp},
    },
};

/// The target machine for the computer the compiler is running on, which
/// decides how values are laid out in memory, and which instructions are used.
/// Its pointers must be one of the widths integers can be, and at least
/// `MIN_POINTER_WIDTH`.
pub fn host_machine() -> Result<TargetMachine, EmitError> {
    Target::initialize_native(&InitializationConfig::default()).map_err(EmitError::Target)?;
    let triple = TargetMachine::get_default_triple();
    let target = Target::from_triple(&triple).map_err(|err| EmitError::Target(err.to_string()))?;
    let machine = target
        .create_target_machine(
            &triple,
            &TargetMachine::get_host_cpu_name().to_string(),
            &TargetMachine::get_host_cpu_features().to_string(),
            OptimizationLevel::Default,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .ok_or_else(|| EmitError::Target(format!("no target machine for {triple}")))?;
    check_pointer_bits(pointer_bits(&machine))?;
    Ok(machine)
}

/// The width of pointers that are `bits` wide. Fails if that's narrower than
/// the standard library allows, or isn't one of the widths integers can be.
fn check_pointer_bits(bits: u32) -> Result<IntWidth, EmitError> {
    if bits < MIN_POINTER_WIDTH.bits() {
        return Err(EmitError::PointersTooNarrow(bits));
    }
    IntWidth::from_bits(bits).ok_or(EmitError::PointersUnsupported(bits))
}

/// How many bits wide pointers are on `machine`.
fn pointer_bits(machine: &TargetMachine) -> u32 {
    machine.get_target_data().get_pointer_byte_size(None) * 8
}

/// How wide pointers are on `machine`, which is how wide `IntS` and `IntU`
/// are. `machine` must come from `host_machine`, which checks that they're
/// a width integers can be.
pub fn pointer_width(machine: &TargetMachine) -> IntWidth {
    check_pointer_bits(pointer_bits(machine)).expect("`host_machine` checks pointers' width")
}

/// Compiles `program` into an LLVM module for `machine`. The module only has
/// a C `main`, so it can only be linked into an executable, if
/// `program.main` is set.
///
/// Panics if it builds invalid LLVM IR, which would be a bug in the compiler.
pub fn compile<'ctx>(
    context: &'ctx Context,
    program: &Program,
    machine: &TargetMachine,
) -> Module<'ctx> {
    let mut codegen = Codegen::new(context, program, machine);
    codegen
        .build()
        .expect("instructions are only built inside a block");
    if let Err(err) = codegen.module.verify() {
        panic!(
            "built invalid LLVM IR: {}\n{}",
            err.to_string(),
            codegen.module.print_to_string().to_string()
        );
    }
    codegen.module
}

/// Optimises `module`, which was compiled for `machine`, with LLVM's
/// standard `-O2` pipeline.
pub fn optimize(module: &Module, machine: &TargetMachine) -> Result<(), EmitError> {
    module
        .run_passes("default<O2>", machine, PassBuilderOptions::create())
        .map_err(|err| EmitError::Optimize(err.to_string()))
}

/// Compiles `module`, which was compiled for `machine`, into an object file,
/// then links it into an executable at `path` with the system's C compiler,
/// `cc`, which links in libc, where the C functions the module calls come
/// from.
pub fn write_executable(
    module: &Module,
    machine: &TargetMachine,
    path: &Path,
) -> Result<(), EmitError> {
    let object = path.with_extension("o");
    machine
        .write_to_file(module, FileType::Object, &object)
        .map_err(|err| EmitError::Object(err.to_string()))?;
    let linked = Command::new("cc").arg(&object).arg("-o").arg(path).status();
    // The object file is only needed for linking, so failing to remove it
    // doesn't stop the executable from working.
    let _ = std::fs::remove_file(&object);

    let status = linked.map_err(EmitError::Link)?;
    if !status.success() {
        return Err(EmitError::LinkFailed(status.to_string()));
    }
    Ok(())
}

#[derive(Debug)]
pub enum EmitError {
    /// LLVM couldn't compile for this computer.
    Target(String),
    /// This computer's pointers are this many bits, which is fewer than
    /// `MIN_POINTER_WIDTH`.
    PointersTooNarrow(u32),
    /// This computer's pointers are this many bits, which is wide enough,
    /// but isn't one of the widths integers can be.
    PointersUnsupported(u32),
    /// LLVM couldn't optimise the module.
    Optimize(String),
    /// LLVM couldn't write the object file.
    Object(String),
    /// `cc` couldn't be run.
    Link(io::Error),
    /// `cc` ran but failed, with the status it exited with.
    LinkFailed(String),
}

impl fmt::Display for EmitError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Target(err) => write!(f, "couldn't compile for this computer: {err}"),
            Self::PointersTooNarrow(bits) => write!(
                f,
                "this computer's pointers are {bits} bits, but `IntS` and `IntU` need \
                 at least {}",
                MIN_POINTER_WIDTH.bits()
            ),
            Self::PointersUnsupported(bits) => {
                let widths: Vec<_> = IntWidth::ALL
                    .into_iter()
                    .filter(|&width| width >= MIN_POINTER_WIDTH)
                    .map(|width| width.bits().to_string())
                    .collect();
                let (last, rest) = widths.split_last().expect("some widths are supported");
                write!(
                    f,
                    "this computer's pointers are {bits} bits, but `IntS` and `IntU` can \
                     only be {} or {last}",
                    rest.join(", ")
                )
            }
            Self::Optimize(err) => write!(f, "couldn't optimise: {err}"),
            Self::Object(err) => write!(f, "couldn't write the object file: {err}"),
            Self::Link(err) => write!(f, "couldn't run `cc` to link: {err}"),
            Self::LinkFailed(status) => write!(f, "`cc` failed to link, with {status}"),
        }
    }
}

struct Codegen<'a, 'ctx> {
    context: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    program: &'a Program,
    /// How the target lays out values in memory.
    target_data: TargetData,
    /// For each type in `program`, the LLVM type it's represented by.
    types: Vec<BasicTypeEnum<'ctx>>,
    /// For each type in `program`, where each of its fields is among its
    /// struct's fields, in the order they're declared, which is empty for
    /// types other than groups.
    slots: Vec<Vec<u32>>,
    /// For each function in `program`, the LLVM function it compiles to.
    functions: Vec<FunctionValue<'ctx>>,
    /// For each function in `program`, the indexes of its parameters, in the
    /// order they're declared, in the order its LLVM function takes them.
    param_orders: Vec<Vec<usize>>,
    /// For each top-level value in `program`, the LLVM global holding it.
    globals: Vec<GlobalValue<'ctx>>,
    /// Where each local of the function being built is stored, along with its
    /// type.
    locals: Vec<(PointerValue<'ctx>, BasicTypeEnum<'ctx>)>,
    /// The block in the function being built that traps, once something
    /// needs it.
    trap: Option<BasicBlock<'ctx>>,
    /// For each loop that the statement being built is inside, from the
    /// outermost, the block that starts it again and the block after it.
    loops: Vec<(BasicBlock<'ctx>, BasicBlock<'ctx>)>,
}

impl<'a, 'ctx> Codegen<'a, 'ctx> {
    fn new(context: &'ctx Context, program: &'a Program, machine: &TargetMachine) -> Self {
        let module = context.create_module("atom");
        let target_data = machine.get_target_data();
        module.set_triple(&machine.get_triple());
        module.set_data_layout(&target_data.get_data_layout());
        Self {
            context,
            module,
            builder: context.create_builder(),
            program,
            target_data,
            types: vec![],
            slots: vec![],
            functions: vec![],
            param_orders: vec![],
            globals: vec![],
            locals: vec![],
            trap: None,
            loops: vec![],
        }
    }

    /// Builds every type, function and top-level value, then the C `main`.
    /// Everything is declared before anything uses it, so it can be used in
    /// any order.
    fn build(&mut self) -> Result<(), BuilderError> {
        self.declare_types();

        for function in &self.program.functions {
            let declared = &function.locals[..function.params];
            let order = self.packed_order(declared);
            let params: Vec<_> = order
                .iter()
                .map(|&index| self.types[declared[index]].into())
                .collect();
            let fn_type = self.types[function.returns].fn_type(&params, false);
            let value = self
                .module
                .add_function(&function.name, fn_type, Some(Linkage::Internal));
            self.functions.push(value);
            self.param_orders.push(order);
        }

        for global in &self.program.globals {
            let ty = self.types[global.ty];
            let value = self.module.add_global(ty, None, &global.name);
            value.set_linkage(Linkage::Internal);
            value.set_initializer(&ty.const_zero());
            self.globals.push(value);
        }

        for index in 0..self.program.functions.len() {
            self.define_function(index)?;
        }
        if let Some(main) = &self.program.main {
            self.define_main(main)?;
        }
        Ok(())
    }

    /// Creates the LLVM type for each type. Every type is named before any
    /// are given fields, since they can hold each other in any order.
    fn declare_types(&mut self) {
        for ty in &self.program.types {
            let ty = match ty {
                &TypeDef::Primitive(Primitive::Int { width, .. }) => self.int_type(width).into(),
                TypeDef::Primitive(Primitive::Bool) => self.context.bool_type().into(),
                // A choice without a tag is always the same option, so its
                // tags hold nothing.
                &TypeDef::Primitive(Primitive::Tag { choice }) => match self.tag_type(choice) {
                    Some(tag) => tag.into(),
                    None => self.context.struct_type(&[], false).into(),
                },
                TypeDef::Group { name, .. } | TypeDef::Choice { name, .. } => {
                    self.context.opaque_struct_type(name).into()
                }
                // LLVM's arrays can't be named before their elements' types
                // are, so `define_type` replaces this.
                TypeDef::Array { .. } => self.context.struct_type(&[], false).into(),
            };
            self.types.push(ty);
        }
        self.slots = vec![vec![]; self.types.len()];
        let mut defined = vec![false; self.types.len()];
        for id in 0..self.types.len() {
            self.define_type(id, &mut defined);
        }
    }

    /// Gives the type with `id` its fields, once the types it holds have
    /// theirs, since a choice's size depends on the sizes of its options'
    /// values, and a group's order depends on their alignments. `defined`
    /// records which types have been done. Types can't hold themselves, so
    /// this always finishes.
    fn define_type(&mut self, id: usize, defined: &mut [bool]) {
        if std::mem::replace(&mut defined[id], true) {
            return;
        }
        let program = self.program;
        let held = match &program.types[id] {
            TypeDef::Primitive(_) => return,
            TypeDef::Group { fields, .. } => fields,
            TypeDef::Choice { options, .. } => options,
            &TypeDef::Array { element, count } => {
                self.define_type(element, defined);
                let count = u32::try_from(count).expect("it's at most `ir::MAX_ELEMENTS`");
                self.types[id] = self.types[element].array_type(count).into();
                return;
            }
        };
        for &ty in held {
            self.define_type(ty, defined);
        }

        let body = match &program.types[id] {
            TypeDef::Choice { .. } => {
                // LLVM has no unions, so the options' values share an array
                // of integers that's big enough, and aligned enough, for
                // any of them.
                let (size, align) = held.iter().fold((0, 1), |(size, align), &ty| {
                    let ty = &self.types[ty];
                    let ty_size = self.target_data.get_abi_size(ty);
                    let ty_align = self.target_data.get_abi_alignment(ty);
                    (size.max(ty_size), align.max(ty_align))
                });
                let unit = NonZeroU32::new(align * 8)
                    .and_then(|bits| self.context.custom_width_int_type(bits).ok())
                    .expect("alignments are valid integer widths");
                let units = size.div_ceil(u64::from(align));
                let payload = unit.array_type(units as u32);
                let tag = self.tag_type(id).map(BasicTypeEnum::from);
                tag.into_iter().chain([payload.into()]).collect::<Vec<_>>()
            }
            TypeDef::Group { .. } => {
                let order = self.packed_order(held);
                let mut slots = vec![0; held.len()];
                for (slot, &index) in order.iter().enumerate() {
                    slots[index] = slot as u32;
                }
                self.slots[id] = slots;
                order.iter().map(|&index| self.types[held[index]]).collect()
            }
            TypeDef::Primitive(_) | TypeDef::Array { .. } => {
                unreachable!("primitives have no fields, and arrays are done above")
            }
        };
        self.types[id].into_struct_type().set_body(&body, false);
    }

    /// The indexes of `types`, which are indexes into `program.types`, in the
    /// order that packs them most tightly, which is from most to least
    /// aligned. Every type's ABI size is a multiple of its alignment, which
    /// is a power of 2, so each one after a more aligned one starts aligned.
    /// Types that are as aligned as each other stay in the order they're in.
    /// Groups' fields and functions' parameters are both ordered by this, so
    /// a tuple of a function's parameters holds them in the order it takes
    /// them.
    fn packed_order(&self, types: &[usize]) -> Vec<usize> {
        let mut order: Vec<_> = (0..types.len()).collect();
        let alignment = |index: &usize| {
            let ty = &self.types[types[*index]];
            std::cmp::Reverse(self.target_data.get_abi_alignment(ty))
        };
        order.sort_by_key(alignment);
        order
    }

    /// The LLVM integer that's `width` wide.
    fn int_type(&self, width: IntWidth) -> IntType<'ctx> {
        match width {
            IntWidth::Bits8 => self.context.i8_type(),
            IntWidth::Bits16 => self.context.i16_type(),
            IntWidth::Bits32 => self.context.i32_type(),
            IntWidth::Bits64 => self.context.i64_type(),
        }
    }

    /// The type of the tag of the choice at `choice` in `program.types`,
    /// which is the index of its option, or `None` if it has no tag. That's
    /// when it has at most one option, or isn't a choice, which a
    /// `ChoiceTag` or `ChoiceOption` can be made from, though it then has no
    /// values.
    fn tag_type(&self, choice: usize) -> Option<IntType<'ctx>> {
        let options = match &self.program.types[choice] {
            TypeDef::Choice { options, .. } => options.len(),
            TypeDef::Primitive(_) | TypeDef::Group { .. } | TypeDef::Array { .. } => 0,
        };
        tag_width(options).map(|width| self.int_type(width))
    }

    /// The index of the payload of the choice at `choice` in
    /// `program.types` among its struct's fields, which is after its tag if
    /// it has one.
    fn payload_index(&self, choice: usize) -> u32 {
        u32::from(self.tag_type(choice).is_some())
    }

    /// Where the field at `index`, in the order they're declared, of the
    /// group at `group` in `program.types` is among its struct's fields. An
    /// array's elements are always in order.
    fn slot(&self, group: usize, index: usize) -> u32 {
        match &self.program.types[group] {
            TypeDef::Array { .. } => index as u32,
            _ => self.slots[group][index],
        }
    }

    /// The tag of the option at `index` of the choice at `choice` in
    /// `program.types`, which is `{}` if it has no tag.
    fn tag(&self, choice: usize, index: usize) -> BasicValueEnum<'ctx> {
        match self.tag_type(choice) {
            Some(tag) => tag.const_int(index as u64, false).into(),
            None => self.context.struct_type(&[], false).const_zero().into(),
        }
    }

    /// The choice that the `ChoiceTag` or `ChoiceOption` at `ty` in
    /// `program.types` is a tag of.
    fn tagged_choice(&self, ty: usize) -> usize {
        match self.program.types[ty] {
            TypeDef::Primitive(Primitive::Tag { choice }) => choice,
            TypeDef::Primitive(Primitive::Int { .. } | Primitive::Bool)
            | TypeDef::Group { .. }
            | TypeDef::Choice { .. }
            | TypeDef::Array { .. } => unreachable!("only tags are of a choice"),
        }
    }

    /// Builds the body of the function at `index` in `program.functions`.
    fn define_function(&mut self, index: usize) -> Result<(), BuilderError> {
        let function = &self.program.functions[index];
        let value = self.functions[index];
        self.start(value)?;

        // Every local gets its own slot up front, so they can be set from
        // anywhere in the body.
        self.locals = function
            .locals
            .iter()
            .map(|&ty| {
                let ty = self.types[ty];
                Ok((self.builder.build_alloca(ty, "")?, ty))
            })
            .collect::<Result<_, BuilderError>>()?;
        // The parameters, in the order they're declared.
        let mut args = value.get_params();
        for (param, &declared) in value.get_param_iter().zip(&self.param_orders[index]) {
            args[declared] = param;
        }
        for (&(slot, _), &arg) in self.locals.iter().zip(&args) {
            self.builder.build_store(slot, arg)?;
        }

        match &function.body {
            Body::Stmts(body) => {
                self.block(body)?;
                // Every path returns, so the end can't be reached, such as
                // after an `if` whose branches both return, or a call to a
                // function that never returns.
                if !self.is_terminated() {
                    self.builder.build_unreachable()?;
                }
            }
            Body::Primitive(PrimitiveFn::Exit) => {
                // C's `exit` never returns.
                let code = self.context.i32_type();
                let fn_type = self.context.void_type().fn_type(&[code.into()], false);
                let exit = self.libc_function("exit", fn_type);
                let code = code.const_int(1, false);
                self.builder.build_call(exit, &[code.into()], "")?;
                self.builder.build_unreachable()?;
            }
            // Calls are built as the instructions themselves, but the
            // function is still defined like any other.
            &Body::Primitive(primitive) => {
                let returns = function.returns;
                let result = self
                    .primitive_instruction(primitive, &args, returns)?
                    .expect("only `exit` isn't built in place");
                self.builder.build_return(Some(&result))?;
            }
        }
        Ok(())
    }

    /// Builds the instructions that `primitive` is, on `args`, where a
    /// method's `self` comes first, returning a value of the type at
    /// `returns` in `program.types`, or `None` for `exit`, which isn't built
    /// in place.
    fn primitive_instruction(
        &mut self,
        primitive: PrimitiveFn,
        args: &[BasicValueEnum<'ctx>],
        returns: usize,
    ) -> Result<Option<BasicValueEnum<'ctx>>, BuilderError> {
        let int = |index: usize| args[index].into_int_value();
        Ok(Some(match primitive {
            PrimitiveFn::Exit => return Ok(None),
            // Tags of a choice without a tag are `{}`, since they're always
            // the same option.
            PrimitiveFn::Binary { op, .. } if args[0].is_struct_value() => {
                let same = match op {
                    BinOp::Eq => true,
                    BinOp::Ne => false,
                    _ => unreachable!("tags are only compared with `==` and `!=`"),
                };
                self.context
                    .bool_type()
                    .const_int(u64::from(same), false)
                    .into()
            }
            PrimitiveFn::Binary { op, signed } => self.binary(op, signed, int(0), int(1))?.into(),
            PrimitiveFn::IntDivide { signed } => self.divide(int(0), int(1), signed)?.into(),
            // Negating the smallest integer overflows.
            PrimitiveFn::Unary(UnOp::Neg) => {
                let zero = int(0).get_type().const_zero();
                self.checked("llvm.ssub.with.overflow", zero, int(0))?
                    .into()
            }
            PrimitiveFn::Unary(UnOp::Not | UnOp::BitNot) => {
                self.builder.build_not(int(0), "")?.into()
            }
            PrimitiveFn::ChoiceTag => {
                let choice = self.tagged_choice(returns);
                match self.tag_type(choice) {
                    Some(_) => {
                        self.builder
                            .build_extract_value(args[0].into_struct_value(), 0, "")?
                    }
                    None => self.tag(choice, 0),
                }
            }
            PrimitiveFn::NewChoice => self.choose(returns, args[0], args[1])?,
            // A `ChoiceOption` is already the tag of its option.
            PrimitiveFn::OptionTag => args[0],
            PrimitiveFn::CallFn => self.call_function_value(args[0], args[1], returns)?,
            PrimitiveFn::ConvertInt { from_signed } => {
                let to = self.types[returns].into_int_type();
                self.builder
                    .build_int_cast_sign_flag(int(0), to, from_signed, "")?
                    .into()
            }
            PrimitiveFn::TryConvertInt {
                from_signed,
                to_signed,
            } => self.try_convert_int(int(0), from_signed, to_signed, returns)?,
            PrimitiveFn::Layout { measure, ty } => {
                let llvm = &self.types[ty];
                let bytes = match measure {
                    Measure::Size => self.size(ty),
                    Measure::Stride => self.target_data.get_abi_size(llvm),
                    Measure::Alignment => self.target_data.get_abi_alignment(llvm).into(),
                };
                self.types[returns]
                    .into_int_type()
                    .const_int(bytes, false)
                    .into()
            }
            PrimitiveFn::Allocate => {
                let size = int(0).get_type();
                let bytes = self.at_least_one_byte(int(0))?;
                let ptr_type = self.context.ptr_type(AddressSpace::default());
                let fn_type = ptr_type.fn_type(&[size.into()], false);
                self.allocated("malloc", fn_type, &[bytes.into()], returns)?
            }
            PrimitiveFn::AllocateZeroed => {
                let size = int(0).get_type();
                let bytes = self.at_least_one_byte(int(0))?;
                let ptr_type = self.context.ptr_type(AddressSpace::default());
                // `calloc` allocates a number of values of a size, which here
                // is one value of `bytes` bytes.
                let fn_type = ptr_type.fn_type(&[size.into(), size.into()], false);
                let args = [size.const_int(1, false).into(), bytes.into()];
                self.allocated("calloc", fn_type, &args, returns)?
            }
            PrimitiveFn::Reallocate => {
                let old = self.raw_address(args[0])?;
                let size = int(1).get_type();
                let bytes = self.at_least_one_byte(int(1))?;
                let ptr_type = self.context.ptr_type(AddressSpace::default());
                let fn_type = ptr_type.fn_type(&[ptr_type.into(), size.into()], false);
                self.allocated("realloc", fn_type, &[old.into(), bytes.into()], returns)?
            }
            PrimitiveFn::Deallocate => {
                let pointer = self.raw_address(args[0])?;
                let ptr_type = self.context.ptr_type(AddressSpace::default());
                let fn_type = self.context.void_type().fn_type(&[ptr_type.into()], false);
                let free = self.libc_function("free", fn_type);
                self.builder.build_call(free, &[pointer.into()], "")?;
                self.types[returns].const_zero()
            }
            PrimitiveFn::Copy => {
                let source = self.raw_address(args[0])?;
                let destination = self.raw_address(args[2])?;
                // Nothing is known about how they're aligned.
                self.builder
                    .build_memmove(destination, 1, source, 1, int(1))?;
                self.types[returns].const_zero()
            }
            // A `Pointer` or `MutablePointer` only holds its raw pointer, which
            // only holds its address.
            PrimitiveFn::Read => {
                let raw = self
                    .builder
                    .build_extract_value(args[0].into_struct_value(), 0, "")?;
                let pointer = self.raw_address(raw)?;
                self.builder.build_load(self.types[returns], pointer, "")?
            }
            PrimitiveFn::Write => {
                let raw = self
                    .builder
                    .build_extract_value(args[0].into_struct_value(), 0, "")?;
                let pointer = self.raw_address(raw)?;
                self.builder.build_store(pointer, args[1])?;
                self.types[returns].const_zero()
            }
            PrimitiveFn::Element { some } => {
                let array = self.spill(args[0])?;
                self.element(array, args[0].get_type(), int(1), some, returns)?
            }
            PrimitiveFn::Swap => {
                let (array_type, element_type) = (args[0].get_type(), args[1].get_type());
                let array = self.spill(args[0])?;
                let replaced = self.spill(args[1])?;
                let after = self.if_before_end(array_type, int(2))?;
                let slot = self.element_address(array, array_type, int(2))?;
                let old = self.builder.build_load(element_type, slot, "")?;
                self.builder.build_store(slot, args[1])?;
                self.builder.build_store(replaced, old)?;
                self.builder.build_unconditional_branch(after)?;
                self.builder.position_at_end(after);

                let mut tuple = self.types[returns].into_struct_type().get_poison();
                let array = self.builder.build_load(array_type, array, "")?;
                let replaced = self.builder.build_load(element_type, replaced, "")?;
                for (index, value) in [array, replaced].into_iter().enumerate() {
                    tuple = self
                        .builder
                        .build_insert_value(tuple, value, self.slot(returns, index), "")?
                        .into_struct_value();
                }
                tuple.into()
            }
        }))
    }

    /// Stores `value` in memory of its own, returning where.
    fn spill(&self, value: BasicValueEnum<'ctx>) -> Result<PointerValue<'ctx>, BuilderError> {
        let slot = self.entry_alloca(value.get_type())?;
        self.builder.build_store(slot, value)?;
        Ok(slot)
    }

    /// Where the element at `index`, an `IntU` that's before its end, of the
    /// array of type `array_type` at `array` is.
    fn element_address(
        &self,
        array: PointerValue<'ctx>,
        array_type: BasicTypeEnum<'ctx>,
        index: IntValue<'ctx>,
    ) -> Result<PointerValue<'ctx>, BuilderError> {
        let first = index.get_type().const_zero();
        // Safe because `index` is before the end, so it's inside the array.
        unsafe {
            self.builder
                .build_in_bounds_gep(array_type, array, &[first, index], "")
        }
    }

    /// Carries on building where `index`, an `IntU`, is before the end of an
    /// array of type `array_type`, returning the block that's skipped to if
    /// it isn't.
    fn if_before_end(
        &self,
        array_type: BasicTypeEnum<'ctx>,
        index: IntValue<'ctx>,
    ) -> Result<BasicBlock<'ctx>, BuilderError> {
        let count = u64::from(array_type.into_array_type().len());
        let count = index.get_type().const_int(count, false);
        let is_before = self.builder.build_int_compare(ULT, index, count, "")?;
        let function = self.current_function();
        let found = self.context.append_basic_block(function, "found");
        let after = self.context.append_basic_block(function, "after");
        self.builder
            .build_conditional_branch(is_before, found, after)?;
        self.builder.position_at_end(found);
        Ok(after)
    }

    /// The `Option` at `returns` in `program.types`, whose option at `some`
    /// holds the element at `index`, an `IntU`, of the array of type
    /// `array_type` at `array`, or the other option if that's past its end.
    fn element(
        &self,
        array: PointerValue<'ctx>,
        array_type: BasicTypeEnum<'ctx>,
        index: IntValue<'ctx>,
        some: usize,
        returns: usize,
    ) -> Result<BasicValueEnum<'ctx>, BuilderError> {
        let option = self.types[returns];
        let slot = self.entry_alloca(option)?;
        // `none` only holds a `Unit`, which is nothing.
        let none = self.tag(returns, 1 - some);
        self.builder.build_store(slot, none)?;
        let after = self.if_before_end(array_type, index)?;
        let element = self.element_address(array, array_type, index)?;
        let element_type = array_type.into_array_type().get_element_type();
        let element = self.builder.build_load(element_type, element, "")?;
        let element = self.choose(returns, self.tag(returns, some), element)?;
        self.builder.build_store(slot, element)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        self.builder.build_load(option, slot, "")
    }

    /// Where the value of `expr` is in memory, if it's a local or top-level
    /// value, or part of one, so part of it can be read without the rest.
    fn address(&self, expr: &Expr) -> Result<Option<PointerValue<'ctx>>, BuilderError> {
        Ok(match expr {
            Expr::Local(local) => Some(self.locals[*local].0),
            Expr::Global(index) => Some(self.globals[*index].as_pointer_value()),
            &Expr::Field {
                ref receiver,
                group,
                index,
            } => {
                let Some(receiver) = self.address(receiver)? else {
                    return Ok(None);
                };
                Some(match self.types[group] {
                    BasicTypeEnum::StructType(group_type) => {
                        let slot = self.slot(group, index);
                        self.builder
                            .build_struct_gep(group_type, receiver, slot, "")?
                    }
                    array_type => {
                        let index = self.context.i32_type().const_int(index as u64, false);
                        self.element_address(receiver, array_type, index)?
                    }
                })
            }
            _ => None,
        })
    }

    /// `bytes`, an `IntU`, or 1 if it's 0. C's allocators can give null for
    /// 0 bytes, which would look like they failed, and `realloc` can free the
    /// memory it's given, so they're always asked for at least one byte.
    fn at_least_one_byte(&self, bytes: IntValue<'ctx>) -> Result<IntValue<'ctx>, BuilderError> {
        let size = bytes.get_type();
        let none = self
            .builder
            .build_int_compare(EQ, bytes, size.const_zero(), "")?;
        Ok(self
            .builder
            .build_select(none, size.const_int(1, false), bytes, "")?
            .into_int_value())
    }

    /// Calls the C allocator called `name`, such as `malloc`, declared as
    /// `fn_type`, with `args`, giving a `RawPointer`, which is the type at
    /// `returns` in `program.types`, to the memory it allocates. Traps if it
    /// gives null, which is how it fails.
    fn allocated(
        &mut self,
        name: &str,
        fn_type: FunctionType<'ctx>,
        args: &[BasicMetadataValueEnum<'ctx>],
        returns: usize,
    ) -> Result<BasicValueEnum<'ctx>, BuilderError> {
        let allocator = self.libc_function(name, fn_type);
        let pointer = self
            .builder
            .build_call(allocator, args, "")?
            .try_as_basic_value()
            .basic()
            .unwrap_or_else(|| panic!("`{name}` returns a pointer"))
            .into_pointer_value();
        let failed = self.builder.build_is_null(pointer, "")?;
        self.trap_if(failed)?;

        let raw = self.types[returns].into_struct_type();
        let address_type = raw
            .get_field_type_at_index(0)
            .expect("a `RawPointer` holds its address")
            .into_int_type();
        let address = self.builder.build_ptr_to_int(pointer, address_type, "")?;
        // A `RawPointer` only holds its address.
        Ok(self
            .builder
            .build_insert_value(raw.get_poison(), address, 0, "")?
            .into_struct_value()
            .into())
    }

    /// The address that `raw`, a `RawPointer`, holds, as an LLVM pointer.
    fn raw_address(&self, raw: BasicValueEnum<'ctx>) -> Result<PointerValue<'ctx>, BuilderError> {
        // A `RawPointer` only holds its address.
        let address = self
            .builder
            .build_extract_value(raw.into_struct_value(), 0, "")?;
        self.builder.build_int_to_ptr(
            address.into_int_value(),
            self.context.ptr_type(AddressSpace::default()),
            "",
        )
    }

    /// How many bytes a value of the type at `ty` in `program.types` takes
    /// up, without the padding LLVM puts after it to keep the next one
    /// aligned, which its ABI size includes. That's up to the end of its last
    /// field in memory, or of the largest of a choice's options' values.
    fn size(&self, ty: usize) -> u64 {
        let llvm = self.types[ty];
        let end_of = |index: u32, held: usize| {
            let offset = self
                .target_data
                .offset_of_element(&llvm.into_struct_type(), index)
                .expect("the field is in the struct");
            offset + self.size(held)
        };
        match &self.program.types[ty] {
            TypeDef::Primitive(Primitive::Int { .. } | Primitive::Bool | Primitive::Tag { .. }) => {
                self.target_data.get_store_size(&llvm)
            }
            TypeDef::Group { fields, .. } => fields
                .iter()
                .enumerate()
                .map(|(index, &field)| end_of(self.slot(ty, index), field))
                .max()
                .unwrap_or(0),
            // The tag comes first, if it has one, then the payload the
            // options share.
            TypeDef::Choice { options, .. } => {
                let tag = self
                    .tag_type(ty)
                    .map_or(0, |tag| self.target_data.get_store_size(&tag));
                let payload = self.payload_index(ty);
                options
                    .iter()
                    .map(|&option| end_of(payload, option))
                    .fold(tag, u64::max)
            }
            // The padding after each element is part of the array, except for
            // the last's.
            &TypeDef::Array { element, count } => match count.checked_sub(1) {
                Some(last) => {
                    let stride = self.target_data.get_abi_size(&self.types[element]);
                    last * stride + self.size(element)
                }
                None => 0,
            },
        }
    }

    /// Converts `value` to the integer type held by the `Option` at
    /// `returns` in `program.types`, giving `none` if it's outside that
    /// type's range. Whether each type is signed decides how `value` is read
    /// and how it's widened.
    fn try_convert_int(
        &mut self,
        value: IntValue<'ctx>,
        from_signed: bool,
        to_signed: bool,
        returns: usize,
    ) -> Result<BasicValueEnum<'ctx>, BuilderError> {
        let TypeDef::Choice { options, .. } = &self.program.types[returns] else {
            unreachable!("lossy conversions give an `Option`");
        };
        // The option holding the integer is `some`, and the other, holding
        // `Unit`, is `none`.
        let is_int = |&ty: &usize| matches!(self.program.types[ty], TypeDef::Primitive(_));
        let some = options
            .iter()
            .position(is_int)
            .expect("`Option` has an option holding the integer");
        let none = 1 - some;
        let to = self.types[options[some]].into_int_type();

        // `value` fits if converting it back gives it again, and it keeps its
        // sign, which only changes between signed and unsigned integers.
        let converted = self
            .builder
            .build_int_cast_sign_flag(value, to, from_signed, "")?;
        let back =
            self.builder
                .build_int_cast_sign_flag(converted, value.get_type(), to_signed, "")?;
        let mut fits = self.builder.build_int_compare(EQ, back, value, "")?;
        let negative = match (from_signed, to_signed) {
            (true, false) => Some(value),
            (false, true) => Some(converted),
            _ => None,
        };
        if let Some(int) = negative {
            let zero = int.get_type().const_zero();
            let positive = self.builder.build_int_compare(SGE, int, zero, "")?;
            fits = self.builder.build_and(fits, positive, "")?;
        }

        let unit = self.types[options[none]].const_zero();
        let some = self.choose(returns, self.tag(returns, some), converted.into())?;
        let none = self.choose(returns, self.tag(returns, none), unit)?;
        self.builder.build_select(fits, some, none, "")
    }

    /// Calls the function that `function`, an `Fn`, holds the address of in
    /// its `RawPointer`. Its parameters are the elements of the tuple
    /// `input`, in the order they're stored, which is the order the function
    /// takes them, and it returns a value of the type at `returns` in
    /// `program.types`.
    fn call_function_value(
        &mut self,
        function: BasicValueEnum<'ctx>,
        input: BasicValueEnum<'ctx>,
        returns: usize,
    ) -> Result<BasicValueEnum<'ctx>, BuilderError> {
        // An `Fn` only holds its `RawPointer`.
        let raw = self
            .builder
            .build_extract_value(function.into_struct_value(), 0, "")?;
        let pointer = self.raw_address(raw)?;
        // A function's `Input` is always a tuple, but an `Fn` with any other
        // `Input` can still be called, though it never has a value.
        let args = match input {
            BasicValueEnum::StructValue(input) => (0..input.get_type().count_fields())
                .map(|index| self.builder.build_extract_value(input, index, ""))
                .collect::<Result<Vec<_>, _>>()?,
            input => vec![input],
        };
        let params: Vec<_> = args.iter().map(|arg| arg.get_type().into()).collect();
        let fn_type = self.types[returns].fn_type(&params, false);
        let args: Vec<_> = args.into_iter().map(Into::into).collect();
        Ok(self
            .builder
            .build_indirect_call(fn_type, pointer, &args, "")?
            .try_as_basic_value()
            .basic()
            .expect("every function returns a value, even if it's `Unit`"))
    }

    /// Builds `op` on `lhs` and `rhs`, which are signed integers if `signed`
    /// is set.
    fn binary(
        &mut self,
        op: BinOp,
        signed: bool,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let sign = if signed { "s" } else { "u" };
        let ordered = |signed_predicate, unsigned_predicate| {
            if signed {
                signed_predicate
            } else {
                unsigned_predicate
            }
        };
        Ok(match op {
            BinOp::Add => self.checked(&format!("llvm.{sign}add.with.overflow"), lhs, rhs)?,
            BinOp::Sub => self.checked(&format!("llvm.{sign}sub.with.overflow"), lhs, rhs)?,
            BinOp::Mul => self.checked(&format!("llvm.{sign}mul.with.overflow"), lhs, rhs)?,
            BinOp::Div => unreachable!("integers divide with `idiv`, which isn't an operator"),
            BinOp::Rem => self.remainder(lhs, rhs, signed)?,
            BinOp::Eq => self.builder.build_int_compare(EQ, lhs, rhs, "")?,
            BinOp::Ne => self.builder.build_int_compare(NE, lhs, rhs, "")?,
            BinOp::Lt => self
                .builder
                .build_int_compare(ordered(SLT, ULT), lhs, rhs, "")?,
            BinOp::Le => self
                .builder
                .build_int_compare(ordered(SLE, ULE), lhs, rhs, "")?,
            BinOp::Gt => self
                .builder
                .build_int_compare(ordered(SGT, UGT), lhs, rhs, "")?,
            BinOp::Ge => self
                .builder
                .build_int_compare(ordered(SGE, UGE), lhs, rhs, "")?,
            BinOp::BitAnd | BinOp::And => self.builder.build_and(lhs, rhs, "")?,
            BinOp::BitOr | BinOp::Or => self.builder.build_or(lhs, rhs, "")?,
            BinOp::BitXor => self.builder.build_xor(lhs, rhs, "")?,
            BinOp::ShiftLeft => self.shift_left(lhs, rhs)?,
            BinOp::ShiftRight => {
                let amount = self.shift_amount(lhs, rhs)?;
                self.builder.build_right_shift(lhs, amount, false, "")?
            }
        })
    }

    /// Builds the C `main`, which sets every top-level value, then returns
    /// the result of `main`, an `Int`, as the exit code.
    fn define_main(&mut self, main: &Expr) -> Result<(), BuilderError> {
        let exit_code = self.context.i32_type();
        let value = self
            .module
            .add_function("main", exit_code.fn_type(&[], false), None);
        self.start(value)?;
        self.locals = vec![];

        for &index in &self.program.global_order {
            let value = self.expr(&self.program.globals[index].value)?;
            let global = self.globals[index].as_pointer_value();
            self.builder.build_store(global, value)?;
        }

        let result = self.expr(main)?.into_int_value();
        let code = self
            .builder
            .build_int_truncate_or_bit_cast(result, exit_code, "")?;
        self.builder.build_return(Some(&code))?;
        Ok(())
    }

    /// Starts building the body of `function`.
    fn start(&mut self, function: FunctionValue<'ctx>) -> Result<(), BuilderError> {
        let entry = self.context.append_basic_block(function, "entry");
        self.builder.position_at_end(entry);
        self.trap = None;
        Ok(())
    }

    /// The function being built.
    fn current_function(&self) -> FunctionValue<'ctx> {
        self.builder
            .get_insert_block()
            .and_then(|block| block.get_parent())
            .expect("the builder is inside a function")
    }

    /// Whether the block being built already ends, such as with a `return`.
    fn is_terminated(&self) -> bool {
        self.builder
            .get_insert_block()
            .is_some_and(|block| block.get_terminator().is_some())
    }

    /// Starts building a block that nothing reaches, for code after something
    /// that never finishes.
    fn start_unreachable(&self) {
        let block = self
            .context
            .append_basic_block(self.current_function(), "unreachable");
        self.builder.position_at_end(block);
    }

    fn block(&mut self, stmts: &[Stmt]) -> Result<(), BuilderError> {
        for stmt in stmts {
            // Statements after a `return` can't be reached, so they're left
            // out.
            if self.is_terminated() {
                break;
            }
            self.stmt(stmt)?;
        }
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), BuilderError> {
        match stmt {
            Stmt::Assign { local, value } => {
                let value = self.expr(value)?;
                self.builder.build_store(self.locals[*local].0, value)?;
            }
            Stmt::If {
                cond,
                then_block,
                else_block,
            } => {
                let cond = self.expr(cond)?.into_int_value();
                let function = self.current_function();
                let then_start = self.context.append_basic_block(function, "then");
                let else_start = self.context.append_basic_block(function, "else");
                let after = self.context.append_basic_block(function, "after");
                self.builder
                    .build_conditional_branch(cond, then_start, else_start)?;

                for (start, block) in [(then_start, then_block), (else_start, else_block)] {
                    self.builder.position_at_end(start);
                    self.block(block)?;
                    if !self.is_terminated() {
                        self.builder.build_unconditional_branch(after)?;
                    }
                }
                self.builder.position_at_end(after);
            }
            Stmt::Match { value, ty, arms } => {
                let value = self.expr(value)?;
                self.match_(*ty, value, arms)?;
            }
            Stmt::Return(value) => {
                let value = self.expr(value)?;
                self.builder.build_return(Some(&value))?;
            }
            Stmt::Expr(expr) => {
                self.expr(expr)?;
            }
            // Nothing reaches the block after a loop that no `break` leaves,
            // so the code after it is never run.
            Stmt::Loop(body) => {
                let function = self.current_function();
                let start = self.context.append_basic_block(function, "loop");
                let after = self.context.append_basic_block(function, "after");
                self.builder.build_unconditional_branch(start)?;
                self.builder.position_at_end(start);
                self.loops.push((start, after));
                self.block(body)?;
                self.loops.pop();
                if !self.is_terminated() {
                    self.builder.build_unconditional_branch(start)?;
                }
                self.builder.position_at_end(after);
            }
            &Stmt::Break(index) => {
                let (_, after) = self.loops[index];
                self.builder.build_unconditional_branch(after)?;
            }
            &Stmt::Continue(index) => {
                let (start, _) = self.loops[index];
                self.builder.build_unconditional_branch(start)?;
            }
        }
        Ok(())
    }

    fn expr(&mut self, expr: &Expr) -> Result<BasicValueEnum<'ctx>, BuilderError> {
        Ok(match expr {
            Expr::Int { value, ty } => self.types[*ty]
                .into_int_type()
                .const_int(*value, false)
                .into(),
            Expr::Bool(value) => self
                .context
                .bool_type()
                .const_int(*value as u64, false)
                .into(),
            Expr::Local(local) => {
                let (slot, ty) = self.locals[*local];
                self.builder.build_load(ty, slot, "")?
            }
            Expr::Global(index) => {
                let ty = self.types[self.program.globals[*index].ty];
                let global = self.globals[*index].as_pointer_value();
                self.builder.build_load(ty, global, "")?
            }
            Expr::Call { function, args } => {
                let callee = &self.program.functions[*function];
                // Reading an element of an array that's in memory only reads
                // that, rather than all of the array.
                if let Body::Primitive(PrimitiveFn::Element { some }) = callee.body
                    && let Some(array) = self.address(&args[0])?
                {
                    let index = self.expr(&args[1])?.into_int_value();
                    let array_type = self.types[callee.locals[0]];
                    return self.element(array, array_type, index, some, callee.returns);
                }
                let args = args
                    .iter()
                    .map(|arg| self.expr(arg))
                    .collect::<Result<Vec<_>, BuilderError>>()?;
                // A primitive, such as `==` on integers, is built in place
                // rather than called.
                if let Body::Primitive(primitive) = callee.body
                    && let Some(result) =
                        self.primitive_instruction(primitive, &args, callee.returns)?
                {
                    return Ok(result);
                }
                let args: Vec<_> = self.param_orders[*function]
                    .iter()
                    .map(|&declared| args[declared].into())
                    .collect();
                self.builder
                    .build_call(self.functions[*function], &args, "")?
                    .try_as_basic_value()
                    .basic()
                    .expect("every function returns a value, even if it's `Unit`")
            }
            Expr::FunctionAddress(index) => self
                .builder
                .build_ptr_to_int(
                    self.functions[*index].as_global_value().as_pointer_value(),
                    self.context.ptr_sized_int_type(&self.target_data, None),
                    "",
                )?
                .into(),
            Expr::Construct { group, fields } => {
                let mut value = match self.types[*group] {
                    BasicTypeEnum::ArrayType(array) => array.get_poison().as_aggregate_value_enum(),
                    group => group
                        .into_struct_type()
                        .get_poison()
                        .as_aggregate_value_enum(),
                };
                for (index, field) in fields.iter().enumerate() {
                    let field = self.expr(field)?;
                    value = self.builder.build_insert_value(
                        value,
                        field,
                        self.slot(*group, index),
                        "",
                    )?;
                }
                match value {
                    AggregateValueEnum::ArrayValue(array) => array.into(),
                    AggregateValueEnum::StructValue(group) => group.into(),
                }
            }
            &Expr::Tag { index, ty } => self.tag(self.tagged_choice(ty), index),
            &Expr::Field {
                ref receiver,
                group,
                index,
            } => {
                let slot = self.slot(group, index);
                match self.program.types[group] {
                    // It can be long, so only the element is read if it's
                    // in memory.
                    TypeDef::Array { element, .. } => match self.address(expr)? {
                        Some(address) => {
                            self.builder.build_load(self.types[element], address, "")?
                        }
                        None => {
                            let array = self.expr(receiver)?.into_array_value();
                            self.builder.build_extract_value(array, slot, "")?
                        }
                    },
                    _ => {
                        let receiver = self.expr(receiver)?.into_struct_value();
                        self.builder.build_extract_value(receiver, slot, "")?
                    }
                }
            }
            Expr::Stash { local, value } => {
                let value = self.expr(value)?;
                self.builder.build_store(self.locals[*local].0, value)?;
                value
            }
            Expr::Block { stmts, value } => {
                self.block(stmts)?;
                // They might have left it, such as with a `return`, but
                // what's around it still has to be built.
                if self.is_terminated() {
                    self.start_unreachable();
                }
                self.expr(value)?
            }
            &Expr::Unreachable(ty) => {
                self.builder.build_unreachable()?;
                self.start_unreachable();
                self.types[ty].const_zero()
            }
            Expr::GenericValue { .. } => {
                unreachable!("generic values are integers by the time they're compiled")
            }
            Expr::Drop { .. } => unreachable!("drops are calls by the time they're compiled"),
            Expr::Error => unreachable!("programs with mistakes aren't compiled"),
        })
    }

    /// Creates the choice at `choice` in `program.types`, as the option whose
    /// tag is `option`, holding `value`. LLVM has no unions, so the value is
    /// written over the choice's payload in memory.
    fn choose(
        &self,
        choice: usize,
        option: BasicValueEnum<'ctx>,
        value: BasicValueEnum<'ctx>,
    ) -> Result<BasicValueEnum<'ctx>, BuilderError> {
        let ty = self.types[choice].into_struct_type();
        let slot = self.entry_alloca(ty)?;
        // Without a tag, it's always the same option.
        if self.tag_type(choice).is_some() {
            let tag = self.builder.build_struct_gep(ty, slot, 0, "")?;
            self.builder.build_store(tag, option)?;
        }
        let payload = self
            .builder
            .build_struct_gep(ty, slot, self.payload_index(choice), "")?;
        self.builder.build_store(payload, value)?;
        self.builder.build_load(ty, slot, "")
    }

    /// Runs the block of the first arm in `arms` whose pattern matches
    /// `value`, of the type at `ty` in `program.types`, checking each arm in
    /// turn. Some arm always matches, so the end of the last can't be reached.
    fn match_(
        &mut self,
        ty: usize,
        value: BasicValueEnum<'ctx>,
        arms: &[MatchArm],
    ) -> Result<(), BuilderError> {
        let slot = self.entry_alloca(self.types[ty])?;
        self.builder.build_store(slot, value)?;
        let function = self.current_function();
        let after = self.context.append_basic_block(function, "after");
        for arm in arms {
            let unmatched = self.context.append_basic_block(function, "unmatched");
            self.test(&arm.pattern, slot, ty, unmatched)?;
            self.block(&arm.body)?;
            if !self.is_terminated() {
                self.builder.build_unconditional_branch(after)?;
            }
            self.builder.position_at_end(unmatched);
        }
        self.builder.build_unreachable()?;
        self.builder.position_at_end(after);
        Ok(())
    }

    /// Checks that the value at `ptr`, of the type at `ty` in
    /// `program.types`, matches `pattern`, carrying on building if it does,
    /// and branching to `unmatched` as soon as it doesn't. The values it
    /// binds are stored as it goes. A choice's value is only read once its
    /// tag shows which option it is, since it can only be read as that
    /// option's value through memory, like it's written.
    fn test(
        &mut self,
        pattern: &Pattern,
        ptr: PointerValue<'ctx>,
        ty: usize,
        unmatched: BasicBlock<'ctx>,
    ) -> Result<(), BuilderError> {
        let program = self.program;
        let (found, expected) = match pattern {
            Pattern::Any => return Ok(()),
            Pattern::Binding(local) => {
                let (slot, local_ty) = self.locals[*local];
                let value = self.builder.build_load(local_ty, ptr, "")?;
                self.builder.build_store(slot, value)?;
                return Ok(());
            }
            Pattern::Int(bits) => {
                let int = self.types[ty].into_int_type();
                let found = self.builder.build_load(int, ptr, "")?.into_int_value();
                (found, int.const_int(*bits, false))
            }
            Pattern::Bool(value) => {
                let bool = self.context.bool_type();
                let found = self.builder.build_load(bool, ptr, "")?.into_int_value();
                (found, bool.const_int(u64::from(*value), false))
            }
            Pattern::Tuple(elements) => {
                let TypeDef::Group { fields, .. } = &program.types[ty] else {
                    unreachable!("only tuples are matched with tuple patterns");
                };
                let tuple = self.types[ty].into_struct_type();
                for (index, (element, &field)) in elements.iter().zip(fields).enumerate() {
                    let slot = self.slot(ty, index);
                    let ptr = self.builder.build_struct_gep(tuple, ptr, slot, "")?;
                    self.test(element, ptr, field, unmatched)?;
                }
                return Ok(());
            }
            Pattern::Option { index, value } => {
                let TypeDef::Choice { options, .. } = &program.types[ty] else {
                    unreachable!("only choices are matched with option patterns");
                };
                let choice = self.types[ty].into_struct_type();
                // Without a tag, it's always the same option.
                if let Some(tag_type) = self.tag_type(ty) {
                    let tag_ptr = self.builder.build_struct_gep(choice, ptr, 0, "")?;
                    let tag = self.builder.build_load(tag_type, tag_ptr, "")?;
                    let expected = tag_type.const_int(*index as u64, false);
                    self.check(tag.into_int_value(), expected, unmatched)?;
                }
                let payload =
                    self.builder
                        .build_struct_gep(choice, ptr, self.payload_index(ty), "")?;
                return self.test(value, payload, options[*index], unmatched);
            }
        };
        self.check(found, expected, unmatched)
    }

    /// Carries on building if `found` is `expected`, and branches to
    /// `unmatched` otherwise.
    fn check(
        &mut self,
        found: IntValue<'ctx>,
        expected: IntValue<'ctx>,
        unmatched: BasicBlock<'ctx>,
    ) -> Result<(), BuilderError> {
        let is_expected = self.builder.build_int_compare(EQ, found, expected, "")?;
        let matched = self
            .context
            .append_basic_block(self.current_function(), "matched");
        self.builder
            .build_conditional_branch(is_expected, matched, unmatched)?;
        self.builder.position_at_end(matched);
        Ok(())
    }

    /// Allocates space for a `ty` at the start of the function being built,
    /// so it's only allocated once, however often the code using it runs.
    fn entry_alloca(&self, ty: impl BasicType<'ctx>) -> Result<PointerValue<'ctx>, BuilderError> {
        let entry = self
            .current_function()
            .get_first_basic_block()
            .expect("functions start with an entry block");
        let builder = self.context.create_builder();
        match entry.get_first_instruction() {
            Some(first) => builder.position_before(&first),
            None => builder.position_at_end(entry),
        }
        builder.build_alloca(ty, "")
    }

    /// Calls `intrinsic`, an LLVM arithmetic intrinsic that reports overflow,
    /// on integers of the same type, trapping if it overflows.
    fn checked(
        &mut self,
        intrinsic: &str,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let int = lhs.get_type();
        let function = Intrinsic::find(intrinsic)
            .and_then(|intrinsic| intrinsic.get_declaration(&self.module, &[int.into()]))
            .unwrap_or_else(|| panic!("LLVM should have `{intrinsic}`"));
        let result = self
            .builder
            .build_call(function, &[lhs.into(), rhs.into()], "")?
            .try_as_basic_value()
            .basic()
            .expect("arithmetic intrinsics return a value")
            .into_struct_value();
        let value = self.builder.build_extract_value(result, 0, "")?;
        let overflowed = self.builder.build_extract_value(result, 1, "")?;
        self.trap_if(overflowed.into_int_value())?;
        Ok(value.into_int_value())
    }

    /// Divides integers of the same type, rounding towards zero. Dividing by
    /// zero traps, and so does dividing the smallest signed integer by -1,
    /// which overflows.
    fn divide(
        &mut self,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
        signed: bool,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let int = lhs.get_type();
        let by_zero = self
            .builder
            .build_int_compare(EQ, rhs, int.const_zero(), "")?;
        if !signed {
            self.trap_if(by_zero)?;
            return self.builder.build_int_unsigned_div(lhs, rhs, "");
        }

        // The smallest signed integer is just its top bit.
        let min = int.const_int(1 << (int.get_bit_width() - 1), false);
        let is_min = self.builder.build_int_compare(EQ, lhs, min, "")?;
        let by_minus_one = self
            .builder
            .build_int_compare(EQ, rhs, int.const_all_ones(), "")?;
        let overflows = self.builder.build_and(is_min, by_minus_one, "")?;
        let invalid = self.builder.build_or(by_zero, overflows, "")?;
        self.trap_if(invalid)?;
        self.builder.build_int_signed_div(lhs, rhs, "")
    }

    /// What's left over from dividing integers of the same type, rounding
    /// towards zero, so it has the sign of `lhs`. Dividing by zero traps.
    fn remainder(
        &mut self,
        lhs: IntValue<'ctx>,
        rhs: IntValue<'ctx>,
        signed: bool,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let int = lhs.get_type();
        let by_zero = self
            .builder
            .build_int_compare(EQ, rhs, int.const_zero(), "")?;
        self.trap_if(by_zero)?;
        if !signed {
            return self.builder.build_int_unsigned_rem(lhs, rhs, "");
        }

        // Dividing by -1 never leaves anything over, but LLVM doesn't define
        // that for the smallest signed integer, since the division overflows.
        // Nothing's left over from dividing by 1 either, which it does define.
        let by_minus_one = self
            .builder
            .build_int_compare(EQ, rhs, int.const_all_ones(), "")?;
        let rhs = self
            .builder
            .build_select(by_minus_one, int.const_int(1, false), rhs, "")?
            .into_int_value();
        self.builder.build_int_signed_rem(lhs, rhs, "")
    }

    /// Shifts the unsigned integer `value` left by `amount`, filling with
    /// zeros. Traps if any `1`s are shifted off the end.
    fn shift_left(
        &mut self,
        value: IntValue<'ctx>,
        amount: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let amount = self.shift_amount(value, amount)?;
        let shifted = self.builder.build_left_shift(value, amount, "")?;
        let unshifted = self.builder.build_right_shift(shifted, amount, false, "")?;
        let lost = self.builder.build_int_compare(NE, unshifted, value, "")?;
        self.trap_if(lost)?;
        Ok(shifted)
    }

    /// Converts `amount`, an integer of any type, to the type of `value` to
    /// shift it by. Traps unless it's from 0 to one less than the width of
    /// `value`. A negative `amount` is too large when taken as unsigned.
    fn shift_amount(
        &mut self,
        value: IntValue<'ctx>,
        amount: IntValue<'ctx>,
    ) -> Result<IntValue<'ctx>, BuilderError> {
        let ty = value.get_type();
        // Every integer type can hold the width of the widest, which is 64.
        let width = amount
            .get_type()
            .const_int(u64::from(ty.get_bit_width()), false);
        let too_far = self.builder.build_int_compare(UGE, amount, width, "")?;
        self.trap_if(too_far)?;
        self.builder.build_int_cast_sign_flag(amount, ty, false, "")
    }

    /// Traps if the `Bool` `cond` is true, then carries on building
    /// in a new block.
    fn trap_if(&mut self, cond: IntValue<'ctx>) -> Result<(), BuilderError> {
        let function = self.current_function();
        let trap = self.trap_block()?;
        let after = self.context.append_basic_block(function, "");
        self.builder.build_conditional_branch(cond, trap, after)?;
        self.builder.position_at_end(after);
        Ok(())
    }

    /// The block in the function being built that traps, which is shared by
    /// everything in the function that can trap. It calls `abort`, which
    /// never returns.
    fn trap_block(&mut self) -> Result<BasicBlock<'ctx>, BuilderError> {
        if let Some(trap) = self.trap {
            return Ok(trap);
        }
        let current = self
            .builder
            .get_insert_block()
            .expect("the builder is inside a function");
        let trap = self
            .context
            .append_basic_block(self.current_function(), "trap");
        self.builder.position_at_end(trap);
        let abort = self.libc_function("abort", self.context.void_type().fn_type(&[], false));
        self.builder.build_call(abort, &[], "")?;
        self.builder.build_unreachable()?;
        self.builder.position_at_end(current);

        self.trap = Some(trap);
        Ok(trap)
    }

    /// The C function called `name`, which comes from libc when the module is
    /// linked, declared as `fn_type` the first time it's used.
    fn libc_function(&self, name: &str, fn_type: FunctionType<'ctx>) -> FunctionValue<'ctx> {
        self.module
            .get_function(name)
            .unwrap_or_else(|| self.module.add_function(name, fn_type, None))
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell, collections::HashSet, env, ffi::c_void, fs,
        os::unix::process::ExitStatusExt, process::ExitStatus,
    };

    use inkwell::{execution_engine::ExecutionEngine, values::AnyValue};

    use super::*;
    use crate::{
        syntax::{self, File as AtomFile, parser::parse},
        wasm::{self, Stop},
    };

    fn machine() -> TargetMachine {
        host_machine().expect("LLVM should support this computer")
    }

    /// Checks and compiles each `(path, src)` pair as a file, with paths
    /// like `/dir/other`.
    fn compile_files<'ctx>(
        context: &'ctx Context,
        machine: &TargetMachine,
        files: &[(&str, &str)],
    ) -> Module<'ctx> {
        let parsed: Vec<_> = files
            .iter()
            .map(|(path, src)| AtomFile {
                path: path[1..].split('/').map(str::to_string).collect(),
                program: parse(src).expect("source should parse"),
            })
            .collect();
        let program = syntax::check(&parsed, pointer_width(machine)).expect("source should check");
        assert!(program.main.is_some(), "`/main` should declare `main`");
        compile(context, &program, machine)
    }

    /// The memory that the program being run on this thread has allocated
    /// and not freed, by its address, and how many times it's freed memory
    /// it hadn't allocated, or had already freed.
    #[derive(Default)]
    struct Heap {
        allocated: HashSet<usize>,
        bad_frees: usize,
    }

    thread_local! {
        static HEAP: RefCell<Heap> = RefCell::default();
    }

    unsafe extern "C" {
        fn malloc(bytes: usize) -> *mut c_void;
        fn calloc(count: usize, bytes: usize) -> *mut c_void;
        fn realloc(pointer: *mut c_void, bytes: usize) -> *mut c_void;
        fn free(pointer: *mut c_void);
    }

    /// Records that `pointer` has been allocated, giving it.
    fn allocated(pointer: *mut c_void) -> *mut c_void {
        HEAP.with(|heap| heap.borrow_mut().allocated.insert(pointer as usize));
        pointer
    }

    /// Whether `pointer` was allocated and not freed, which it no longer is.
    fn freed(pointer: *mut c_void) -> bool {
        HEAP.with(|heap| {
            let mut heap = heap.borrow_mut();
            let freed = heap.allocated.remove(&(pointer as usize));
            if !freed {
                heap.bad_frees += 1;
            }
            freed
        })
    }

    extern "C" fn tracked_malloc(bytes: usize) -> *mut c_void {
        allocated(unsafe { malloc(bytes) })
    }

    extern "C" fn tracked_calloc(count: usize, bytes: usize) -> *mut c_void {
        allocated(unsafe { calloc(count, bytes) })
    }

    // Memory that wasn't allocated can't be reallocated, so new memory is
    // allocated instead, which leaves the program running to be checked.
    extern "C" fn tracked_realloc(pointer: *mut c_void, bytes: usize) -> *mut c_void {
        match freed(pointer) {
            true => allocated(unsafe { realloc(pointer, bytes) }),
            false => tracked_malloc(bytes),
        }
    }

    extern "C" fn tracked_free(pointer: *mut c_void) {
        if freed(pointer) {
            unsafe { free(pointer) }
        }
    }

    /// Compiles the files, then runs them with LLVM's JIT, returning the
    /// exit code. A program that traps would stop the tests, so those use
    /// `traps` instead. The program must free all the memory it allocates,
    /// exactly once, and give the same exit code as a WebAssembly module.
    fn run_files(files: &[(&str, &str)]) -> i32 {
        let context = Context::create();
        let module = compile_files(&context, &machine(), files);
        let engine = module
            .create_jit_execution_engine(OptimizationLevel::None)
            .expect("the JIT should start");
        let tracked: [(&str, usize); 4] = [
            ("malloc", tracked_malloc as *const () as usize),
            ("calloc", tracked_calloc as *const () as usize),
            ("realloc", tracked_realloc as *const () as usize),
            ("free", tracked_free as *const () as usize),
        ];
        for (name, tracker) in tracked {
            if let Some(function) = module.get_function(name) {
                engine.add_global_mapping(&function, tracker);
            }
        }
        HEAP.with(|heap| *heap.borrow_mut() = Heap::default());
        let code = unsafe { call(&engine, "main") };
        let heap = HEAP.with(|heap| std::mem::take(&mut *heap.borrow_mut()));
        assert_eq!(heap.bad_frees, 0, "memory should only be freed once");
        assert_eq!(heap.allocated.len(), 0, "every allocation should be freed");
        let result = wasm::tests::run_files(files, pointer_width(&machine()));
        assert_eq!(result.map(|result| result as i32), Ok(code));
        code
    }

    /// Calls the function called `name`, which takes no arguments, from code
    /// compiled by `engine`.
    unsafe fn call<T>(engine: &ExecutionEngine, name: &str) -> T {
        unsafe {
            engine
                .get_function::<unsafe extern "C" fn() -> T>(name)
                .unwrap_or_else(|_| panic!("the module should have `{name}`"))
                .call()
        }
    }

    /// Runs `src` as the only module, `/main`.
    fn run(src: &str) -> i32 {
        run_files(&[("/main", src)])
    }

    /// Builds `src` as the only module, `/main`, into an executable called
    /// `name`, then runs it. A WebAssembly module must stop the same way.
    fn run_executable(name: &str, src: &str) -> ExitStatus {
        let dir = env::temp_dir().join(format!("atom-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("should create the temporary directory");
        let path = dir.join(name);

        let context = Context::create();
        let machine = machine();
        let module = compile_files(&context, &machine, &[("/main", src)]);
        write_executable(&module, &machine, &path).expect("should build an executable");
        let status = Command::new(&path).status().expect("should run");
        fs::remove_file(&path).expect("should remove the executable");
        let code = match wasm::tests::run_files(&[("/main", src)], pointer_width(&machine)) {
            Ok(result) => Some(i32::from(result as u8)),
            Err(Some(Stop::Exit)) => Some(1),
            Err(_) => None,
        };
        assert_eq!(status.code(), code);
        status
    }

    /// Whether `src`, as the only module, traps when run, which aborts it.
    fn traps(name: &str, src: &str) -> bool {
        const SIGABRT: i32 = 6;
        run_executable(name, src).signal() == Some(SIGABRT)
    }

    #[test]
    fn pointers_must_be_a_width_integers_can_be_of_at_least_16_bits() {
        assert_eq!(check_pointer_bits(16).ok(), Some(IntWidth::Bits16));
        assert_eq!(check_pointer_bits(32).ok(), Some(IntWidth::Bits32));
        assert_eq!(check_pointer_bits(64).ok(), Some(IntWidth::Bits64));
        let error = check_pointer_bits(8).expect_err("8 bits is too few");
        assert_eq!(
            error.to_string(),
            "this computer's pointers are 8 bits, but `IntS` and `IntU` need at least 16"
        );
        for bits in [24, 128] {
            let error = check_pointer_bits(bits).expect_err("integers can't be that wide");
            assert_eq!(
                error.to_string(),
                format!(
                    "this computer's pointers are {bits} bits, but `IntS` and `IntU` can only \
                     be 16, 32 or 64"
                )
            );
        }
        assert!(pointer_width(&machine()) >= MIN_POINTER_WIDTH);
    }

    #[test]
    fn main_gives_the_exit_code() {
        assert_eq!(run("fn main() -> Int { return 42 }"), 42);
    }

    #[test]
    fn executables_exit_with_the_result_of_main() {
        let status = run_executable("exit_code", "fn main() -> Int { return 7 }");
        assert_eq!(status.code(), Some(7));
    }

    #[test]
    fn exit_codes_are_truncated() {
        assert_eq!(run("fn main() -> Int { return 0 - 1 }"), -1);
        let status = run_executable("truncated", "fn main() -> Int { return 257 }");
        assert_eq!(status.code(), Some(1));
    }

    #[test]
    fn evaluates_arithmetic() {
        assert_eq!(
            run("fn main() -> Int { return -1 + 2 * 3 - 10.idiv(4) }"),
            3
        );
        assert_eq!(run("fn main() -> Int { return (1 + 2) * -(3 - 5) }"), 6);
    }

    #[test]
    fn division_rounds_towards_zero() {
        assert_eq!(run("fn main() -> Int { return (-7).idiv(2) }"), -3);
        assert_eq!(run("fn main() -> Int { return 7.idiv(-2) }"), -3);
        assert_eq!(run("fn main() -> Int { return (-7).idiv(-2) }"), 3);
        assert_eq!(run("fn main() -> Int { return 7.idiv(2) }"), 3);
    }

    #[test]
    fn remainder_has_the_sign_of_what_is_divided() {
        assert_eq!(run("fn main() -> Int { return 7 % 2 }"), 1);
        assert_eq!(run("fn main() -> Int { return -7 % 2 }"), -1);
        assert_eq!(run("fn main() -> Int { return 7 % -2 }"), 1);
        assert_eq!(run("fn main() -> Int { return -7 % -2 }"), -1);
        assert_eq!(run("fn main() -> Int { return 6 % 3 }"), 0);
        assert_eq!(run("fn main() -> Int { return 1 + 17 % 10 * 2 }"), 15);
    }

    #[test]
    fn locals_can_be_reassigned() {
        let src = "
            fn main() -> Int {
                let a = 4
                var b: Int = a * 2
                b = b + a
                return b
            }
            ";
        assert_eq!(run(src), 12);
    }

    #[test]
    fn if_takes_the_branch_matching_its_condition() {
        let src = "
            fn pick(when cond: Bool) -> Int {
                var result = 0
                if cond {
                    result = 1
                } else {
                    result = 2
                }
                return result
            }

            fn main() -> Int {
                return pick(when: true) * 10 + pick(when: false)
            }
            ";
        assert_eq!(run(src), 12);
    }

    #[test]
    fn if_without_else_can_be_skipped() {
        let src = "
            fn main() -> Int {
                var result = 1
                if false {
                    result = 2
                }
                return result
            }
            ";
        assert_eq!(run(src), 1);
    }

    #[test]
    fn else_if_takes_the_first_matching_branch() {
        let src = "
            fn grade(first: Bool, second: Bool) -> Int {
                if first {
                    return 1
                } else if second {
                    return 2
                } else {
                    return 3
                }
            }

            fn main() -> Int {
                let a = grade(first: true, second: true)
                let b = grade(first: false, second: true)
                let c = grade(first: false, second: false)
                return a * 100 + b * 10 + c
            }
            ";
        assert_eq!(run(src), 123);
    }

    #[test]
    fn statements_after_return_are_skipped() {
        let src = "
            fn main() -> Int {
                return 1
                return 1.idiv(0)
            }
            ";
        assert_eq!(run(src), 1);
    }

    #[test]
    fn loops_run_until_a_break_leaves_them() {
        let src = "
            fn main() -> Int {
                var total = 0
                var n = 0
                loop {
                    n = n + 1
                    require n <= 10 else {
                        break
                    }
                    total = total + n
                }
                return total
            }
            ";
        assert_eq!(run(src), 55);
    }

    #[test]
    fn continue_skips_the_rest_of_the_loop() {
        let src = "
            fn main() -> Int {
                var total = 0
                var n = 0
                loop {
                    n = n + 1
                    if n > 10 {
                        break
                    }
                    if n.idiv(2) * 2 == n {
                        continue
                    }
                    total = total + n
                }
                return total
            }
            ";
        assert_eq!(run(src), 25);
    }

    #[test]
    fn break_and_continue_without_labels_use_the_loop_they_are_inside() {
        // The loop in `doubled` isn't nested in the one around it.
        let src = "
            fn main() -> Int {
                var total = 0
                var n = 0
                loop {
                    if n == 3 {
                        break
                    }
                    n = n + 1
                }
                loop {
                    fn doubled(_ value: Int) -> Int {
                        var steps = 0
                        var result = 0
                        loop {
                            if steps == value {
                                break
                            }
                            steps = steps + 1
                            result = result + 2
                        }
                        return result
                    }
                    total = total + doubled(n)
                    n = n - 1
                    if n > 0 {
                        continue
                    }
                    break
                }
                return total
            }
            ";
        assert_eq!(run(src), 12);
    }

    #[test]
    fn break_and_continue_without_labels_use_the_outer_loop_around_an_inner_one() {
        // Adds 1 and 3, skipping 2, by counting up to each in the inner loop.
        let src = "
            fn main() -> Int {
                var total = 0
                var n = 0
                loop {
                    n = n + 1
                    if n == 2 {
                        continue
                    }
                    var steps = 0
                    count: loop {
                        if steps == n {
                            break count
                        }
                        steps = steps + 1
                        total = total + 1
                    }
                    if n == 3 {
                        break
                    }
                }
                return total
            }
            ";
        assert_eq!(run(src), 4);
    }

    #[test]
    fn break_and_continue_can_leave_outer_loops() {
        // Finds the first row and column whose product is 12, with columns
        // up to the row.
        let src = "
            fn main() -> Int {
                var found = 0
                var row = 0
                rows: loop {
                    row = row + 1
                    var column = 0
                    loop {
                        column = column + 1
                        if column > row {
                            continue rows
                        }
                        if row * column == 12 {
                            found = row * 10 + column
                            break rows
                        }
                    }
                }
                return found
            }
            ";
        assert_eq!(run(src), 43);
    }

    #[test]
    fn functions_can_return_from_inside_loops() {
        let src = "
            fn firstPower(of base: Int, above limit: Int) -> Int {
                var power = 1
                loop {
                    if power > limit {
                        return power
                    }
                    power = power * base
                }
            }

            fn main() -> Int {
                return firstPower(of: 3, above: 100)
            }
            ";
        assert_eq!(run(src), 243);
    }

    #[test]
    fn generic_types_can_loop() {
        let src = "
            group Repeater<Value> where Value == some Copy {
                value: Value
            }

            impl Repeater {
                static fn of(_ value: Self.Value) -> Self {
                    return Self { value: value }
                }

                fn repeated(times count: IntU) -> List<Self.Value> {
                    var values = List<Self.Value>.new()
                    fill: loop {
                        if values.count == count {
                            break fill
                        }
                        values = values.append(self.value)
                    }
                    return values
                }
            }

            fn main() -> Int {
                let sevens = Repeater<Int>.of(7).repeated(times: 3)
                let total = IntS.new(sevens.count)!! * 100 + sevens.last()!!
                return total
            }
            ";
        assert_eq!(run(src), 307);
    }

    #[test]
    fn loops_do_not_use_more_memory_each_time_they_run() {
        // Recursing this deeply would run out of stack.
        let src = "
            fn main() -> Int {
                var n = 0
                count: loop {
                    if n == 10000000 {
                        break count
                    }
                    n = n + 1
                }
                return n.idiv(100000)
            }
            ";
        assert_eq!(run(src), 100);
    }

    #[test]
    fn loops_that_never_finish_compile() {
        // Nothing calls these, since they'd never finish, but the code after
        // their loops still compiles, even though it can't run.
        let src = "
            fn spin() -> Never {
                loop {}
            }

            fn spinThenReturn() -> Int {
                loop {}
                return 1
            }

            fn main() -> Int {
                return 2
            }
            ";
        assert_eq!(run(src), 2);
    }

    #[test]
    fn evaluates_boolean_operators() {
        let src = "
            fn bit(of value: Bool) -> Int {
                if value {
                    return 1
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(of: true & false)
                let b = bit(of: true | false)
                let c = bit(of: !false & !(false | false))
                return a * 100 + b * 10 + c
            }
            ";
        assert_eq!(run(src), 11);
    }

    #[test]
    fn functions_can_recurse() {
        let src = "
            fn factorial(of n: Int) -> Int {
                if n == 0 {
                    return 1
                }
                return n * factorial(of: n - 1)
            }

            fn main() -> Int {
                return factorial(of: 5)
            }
            ";
        assert_eq!(run(src), 120);
    }

    #[test]
    fn compares_integers() {
        let src = "
            fn bit(of value: Bool) -> Int {
                if value {
                    return 1
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(of: 2 + 2 == 4)
                let b = bit(of: 2 + 2 == 5)
                let c = bit(of: 0 - 9223372036854775807 - 1 != 9223372036854775807)
                let d = bit(of: 7 != 7)
                return a * 1000 + b * 100 + c * 10 + d
            }
            ";
        assert_eq!(run(src), 1010);
    }

    #[test]
    fn orders_integers() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(1 < 2, at: 1)
                let b = bit(2 < 2, at: 2)
                let c = bit(2 <= 2, at: 4)
                let d = bit(3 <= 2, at: 8)
                let e = bit(3 > 2, at: 16)
                let f = bit(2 > 2, at: 32)
                let g = bit(2 >= 2, at: 64)
                let h = bit(2 >= 3, at: 128)
                return a + b + c + d + e + f + g + h
            }
            ";
        assert_eq!(run(src), 85);
    }

    #[test]
    fn compares_comparisons_for_equality() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(Comparison.less.new(()) == Comparison.less.new(()), at: 1)
                let b = bit(Comparison.less.new(()) == Comparison.equal.new(()), at: 2)
                let c = bit(Comparison.equal.new(()) == Comparison.equal.new(()), at: 4)
                let d = bit(Comparison.greater.new(()) == Comparison.less.new(()), at: 8)
                let e = bit(Comparison.greater.new(()) != Comparison.equal.new(()), at: 16)
                let f = bit(Comparison.greater.new(()) != Comparison.greater.new(()), at: 32)
                return a + b + c + d + e + f
            }
            ";
        assert_eq!(run(src), 21);
    }

    #[test]
    fn options_from_the_stdlib_hold_a_value_or_none() {
        let src = "
            fn unwrap(_ value: Option<Int>, or fallback: Int) -> Int {
                match value {
                    Option.some.new(let found) => {
                        return found
                    }
                    Option.none.new(_) => {
                        return fallback
                    }
                }
            }

            fn main() -> Int {
                let a = unwrap(Option.some.new(5), or: 0)
                let b = unwrap(Option<Int>.none.new(()), or: 7)
                return a * 10 + b
            }
            ";
        assert_eq!(run(src), 57);
    }

    #[test]
    fn assuming_an_option_gives_the_value_of_some() {
        let src = "
            fn main() -> Int {
                let nested = Option.some.new(Option.some.new(4))
                return Option.some.new(5)!! * 10 + nested!!.assumeOk()
            }
            ";
        assert_eq!(run(src), 54);
    }

    #[test]
    fn assuming_an_option_exits_on_none() {
        let src = "
            fn main() -> Int {
                let nothing: Option<Int> = Option.none.new(())
                return nothing!!
            }
            ";
        assert_eq!(run_executable("assume_none", src).code(), Some(1));
    }

    #[test]
    fn memory_layouts_of_primitives_are_their_widths() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(MemoryLayout<IntU8>.size() == 1, at: 1)
                let b = bit(MemoryLayout<IntS16>.stride() == 2, at: 2)
                let c = bit(MemoryLayout<IntU32>.alignment() == 4, at: 4)
                let d = bit(MemoryLayout<IntS64>.size() == 8, at: 8)
                let e = bit(MemoryLayout<Bool>.size() == 1, at: 16)
                let f = bit(MemoryLayout<Bool>.alignment() == 1, at: 32)
                // `Int` and `IntU` are as wide as a pointer.
                let pointer = MemoryLayout<RawPointer>.size()
                let g = bit(MemoryLayout<Int>.size() == pointer, at: 64)
                let h = bit(MemoryLayout<IntU>.stride() == pointer, at: 128)
                // `Unit` takes up no space.
                let i = bit(MemoryLayout<Unit>.size() == 0, at: 256)
                let j = bit(MemoryLayout<Unit>.alignment() == 1, at: 512)
                return a + b + c + d + e + f + g + h + i + j
            }
            ";
        assert_eq!(run(src), 1023);
    }

    #[test]
    fn memory_layout_sizes_leave_out_padding_after_the_value() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            group Padded {
                wide: IntS64
                narrow: IntU8
            }

            alias Pair = (wide: IntS64, narrow: IntU8)

            fn main() -> Int {
                let a = bit(MemoryLayout<Padded>.size() == 9, at: 1)
                let b = bit(MemoryLayout<Padded>.stride() == 16, at: 2)
                let c = bit(MemoryLayout<Padded>.alignment() == 8, at: 4)
                // Tuples are laid out like groups.
                let d = bit(MemoryLayout<Pair>.size() == 9, at: 8)
                let e = bit(MemoryLayout<Pair>.stride() == 16, at: 16)
                return a + b + c + d + e
            }
            ";
        assert_eq!(run(src), 31);
    }

    #[test]
    fn memory_layouts_put_more_aligned_fields_first() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            group Spaced {
                narrow: IntU8
                wide: IntU16
            }

            group Scattered {
                first: IntU8
                wide: IntS64
                last: IntU8
            }

            alias Mixed = (a: IntU8, b: IntS32, c: IntU16)

            fn main() -> Int {
                // `wide` comes first, so there's no padding before it.
                let a = bit(MemoryLayout<Spaced>.size() == 3, at: 1)
                let b = bit(MemoryLayout<Spaced>.stride() == 4, at: 2)
                let c = bit(MemoryLayout<Spaced>.alignment() == 2, at: 4)
                // In the order they're declared, these would be 17 and 24.
                let d = bit(MemoryLayout<Scattered>.size() == 10, at: 8)
                let e = bit(MemoryLayout<Scattered>.stride() == 16, at: 16)
                // Tuples are ordered like groups.
                let f = bit(MemoryLayout<Mixed>.size() == 7, at: 32)
                let g = bit(MemoryLayout<Mixed>.stride() == 8, at: 64)
                return a + b + c + d + e + f + g
            }
            ";
        assert_eq!(run(src), 127);
    }

    #[test]
    fn reordered_fields_keep_their_values() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            group Scattered {
                first: IntU8
                wide: IntS64
                last: IntU8
            }

            impl Scattered {
                static fn new(first: IntU8, wide: IntS64, last: IntU8) -> Scattered {
                    return Self { first: first, wide: wide, last: last }
                }
            }

            fn combined(first: IntU8, wide: IntS64, last: IntU8) -> Int {
                let digits = IntS64.new(first) * 100 + wide * 10 + IntS64.new(last)
                return Int.new(digits)!!
            }

            alias Elements = (first: IntU8, wide: IntS64, last: IntU8)

            fn matched(_ elements: Elements) -> Int {
                match elements {
                    (first: let first, wide: let wide, last: let last) => {
                        return combined(first: first, wide: wide, last: last)
                    }
                }
            }

            fn main() -> Int {
                let s = Scattered.new(first: 1, wide: 2, last: 3)
                let a = bit(combined(first: s.first, wide: s.wide, last: s.last) == 123, at: 1)

                let t: Elements = (first: 4, wide: 5, last: 6)
                let b = bit(combined(first: t.first, wide: t.wide, last: t.last) == 456, at: 2)

                // Patterns and functions as values take elements in the order
                // they're declared.
                let c = bit(matched((first: 7, wide: 8, last: 9)) == 789, at: 4)
                let function: Fn<Elements, Int> = combined
                let d = bit(function(first: 1, wide: 2, last: 4) == 124, at: 8)
                return a + b + c + d
            }
            ";
        assert_eq!(run(src), 15);
    }

    #[test]
    fn parameters_are_ordered_like_a_tuple_of_them() {
        let src = "
            fn combined(first: IntU8, wide: IntS64, last: IntU8) -> Int {
                return 0
            }

            impl IntU8 {
                fn widened(by amount: IntS32) -> Int {
                    return 0
                }
            }

            fn main() -> Int {
                let byte: IntU8 = 4
                return combined(first: 1, wide: 2, last: 3) + byte.widened(by: 5)
            }
            ";
        let context = Context::create();
        let module = compile_files(&context, &machine(), &[("/main", src)]);
        let params = |name: &str| -> Vec<String> {
            let function = module
                .get_function(name)
                .unwrap_or_else(|| panic!("should compile `{name}`"));
            function
                .get_type()
                .get_param_types()
                .iter()
                .map(|ty| ty.print_to_string().to_string())
                .collect()
        };
        assert_eq!(params("/main::combined"), ["i64", "i8", "i8"]);
        // A method's `self` is ordered with the rest of its parameters.
        assert_eq!(params("/main::IntU8.widened"), ["i32", "i8"]);
    }

    #[test]
    fn memory_layouts_of_choices_include_a_tag_if_they_need_one() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            group Padded {
                wide: IntS64
                narrow: IntU8
            }

            choice Wrapper {
                value: IntS64
            }

            fn main() -> Int {
                // The tag of a choice with 2 options is 1 byte, then the
                // payload is after it.
                let a = bit(MemoryLayout<Option<IntU8>>.size() == 2, at: 1)
                let b = bit(MemoryLayout<Option<IntU8>>.stride() == 2, at: 2)
                let c = bit(MemoryLayout<Option<IntU8>>.alignment() == 1, at: 4)
                // The payload is aligned for its largest value.
                let d = bit(MemoryLayout<Option<IntS64>>.size() == 16, at: 8)
                let e = bit(MemoryLayout<Option<IntS64>>.alignment() == 8, at: 16)
                let f = bit(MemoryLayout<Option<Padded>>.size() == 17, at: 32)
                let g = bit(MemoryLayout<Option<Padded>>.stride() == 24, at: 64)
                // Choices with at most one option have no tag.
                let h = bit(MemoryLayout<Never>.size() == 0, at: 128)
                let i = bit(MemoryLayout<Wrapper>.size() == 8, at: 256)
                let j = bit(MemoryLayout<Wrapper>.alignment() == 8, at: 512)
                // Tags are as wide as their choice's.
                let k = bit(MemoryLayout<ChoiceTag<Option<IntU8>>>.size() == 1, at: 1024)
                let l = bit(MemoryLayout<ChoiceTag<Wrapper>>.size() == 0, at: 2048)
                return a + b + c + d + e + f + g + h + i + j + k + l
            }
            ";
        assert_eq!(run(src), 4095);
    }

    #[test]
    fn memory_layouts_measure_what_generic_types_are_given() {
        let src = "
            group Box<Value> {
                value: Value
            }

            impl Box {
                static fn valueSize() -> IntU {
                    return MemoryLayout<Self.Value>.size()
                }
            }

            fn main() -> Int {
                let sizes = Box<IntU8>.valueSize() + 10 * Box<IntS32>.valueSize()
                return Int.new(sizes)!!
            }
            ";
        assert_eq!(run(src), 41);
    }

    #[test]
    fn lossless_integer_conversions_keep_the_value() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }
            fn main() -> Int {
                let small: IntS8 = -5
                let byte: IntU8 = 200
                let big: IntU32 = 4000000000
                let a = bit(IntS16.new(small) == -5, at: 1)
                let b = bit(IntS64.new(small) == -5, at: 2)
                let c = bit(IntU16.new(byte) == 200, at: 4)
                // Unsigned integers are widened with zeros, even when signed.
                let d = bit(IntS16.new(byte) == 200, at: 8)
                let e = bit(IntS64.new(big) == 4000000000, at: 16)
                let f = bit(Int.new(small) == -5, at: 32)
                let g = bit(IntU.new(byte) == 200, at: 64)
                let h = bit(Int.new(IntS16.new(small)) == -5, at: 128)
                let i = bit(IntU.new(IntU16.new(byte)) == 200, at: 256)
                return a + b + c + d + e + f + g + h + i
            }
            ";
        assert_eq!(run(src), 511);
    }

    #[test]
    fn lossy_integer_conversions_give_none_outside_the_range() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }
            fn main() -> Int {
                let lowest: IntS16 = -128
                let tooLow: IntS16 = -129
                let highest: IntS16 = 127
                let tooHigh: IntS16 = 128
                let a = bit(IntS8.new(lowest)!! == -128, at: 1)
                let b = bit(IntS8.new(tooLow) == Option<IntS8>.none.new(()), at: 2)
                let c = bit(IntS8.new(highest)!! == 127, at: 4)
                let d = bit(IntS8.new(tooHigh) == Option<IntS8>.none.new(()), at: 8)

                let max: IntU64 = 18446744073709551615
                let byte: IntU64 = 255
                let overByte: IntU64 = 256
                let e = bit(IntU8.new(byte)!! == 255, at: 16)
                let f = bit(IntU8.new(overByte) == Option<IntU8>.none.new(()), at: 32)
                let g = bit(IntU32.new(max) == Option<IntU32>.none.new(()), at: 64)
                let h = bit(IntS64.new(IntU64.new(Int.new(byte)!!)!!)!! == 255, at: 128)
                // `IntS` and `IntU` could be wider than 64 bits.
                let i = bit(IntS64.new(Int.new(lowest))!! == -128, at: 256)
                let j = bit(IntU64.new(IntU.new(byte)!!)!! == 255, at: 512)
                return a + b + c + d + e + f + g + h + i + j
            }
            ";
        assert_eq!(run(src), 1023);
    }

    #[test]
    fn lossy_integer_conversions_give_none_when_the_sign_changes() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }
            fn main() -> Int {
                let minusOne: IntS8 = -1
                let five: IntS8 = 5
                let a = bit(IntU8.new(minusOne) == Option<IntU8>.none.new(()), at: 1)
                let b = bit(IntU64.new(minusOne) == Option<IntU64>.none.new(()), at: 2)
                let c = bit(IntU8.new(five)!! == 5, at: 4)
                let d = bit(IntU64.new(five)!! == 5, at: 8)

                let high: IntU8 = 200
                let half: IntU8 = 127
                let e = bit(IntS8.new(high) == Option<IntS8>.none.new(()), at: 16)
                let f = bit(IntS8.new(half)!! == 127, at: 32)

                // Out of range for `IntS64` and `IntS8`, though it truncates
                // to a value in range.
                let max: IntU64 = 18446744073709551615
                let g = bit(IntS64.new(max) == Option<IntS64>.none.new(()), at: 64)
                let h = bit(IntS8.new(max) == Option<IntS8>.none.new(()), at: 128)
                let lowest: IntS64 = -9223372036854775808
                let i = bit(IntU64.new(lowest) == Option<IntU64>.none.new(()), at: 256)
                let j = bit(IntU8.new(lowest) == Option<IntU8>.none.new(()), at: 512)
                return a + b + c + d + e + f + g + h + i + j
            }
            ";
        assert_eq!(run(src), 1023);
    }

    #[test]
    fn options_are_equal_when_their_values_are() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let one = Option.some.new(1)
                let nothing: Option<Int> = Option.none.new(())
                let yes = Option.some.new(Option.some.new(true))
                let maybe: Option<Option<Bool>> = Option.some.new(Option.none.new(()))
                let a = bit(one == Option.some.new(1), at: 1)
                let b = bit(one == Option.some.new(2), at: 2)
                let c = bit(nothing == Option.none.new(()), at: 4)
                let d = bit(one != nothing, at: 8)
                let e = bit(yes == Option.some.new(Option.some.new(true)), at: 16)
                let f = bit(yes == maybe, at: 32)
                let g = bit(one.isEqual(to: nothing), at: 64)
                return a + b + c + d + e + f + g
            }
            ";
        assert_eq!(run(src), 29);
    }

    #[test]
    fn constrained_impls_call_their_arguments_functions() {
        // `sum` has whatever type `T`'s `add` returns, which is only known
        // once `total` is made for a `T`.
        let src = "
            group Box<T> {
                value: T
            }

            impl Box {
                static fn of(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }
            }

            // Building `Option`s copies the values.
            impl Box with Equate where Self.T == some Equate<Rhs = Self.T>, Self.T == some Copy {
                fn isEqual(to rhs: Self) -> Bool {
                    return Option.some.new(self.value) == Option.some.new(rhs.value)
                }
            }

            impl Box where Self.T == some Add<Rhs = Self.T>, Self.T == some Equate<Rhs = Self.T> {
                fn total(with rhs: Self) -> Int {
                    let sum = self.value + rhs.value
                    let boxed = Box.of(sum)
                    if rhs.value == self.value {
                        return 1
                    }
                    return 2
                }
            }

            fn main() -> Int {
                let a = Box.of(3) == Box.of(3)
                let b = Box.of(Box.of(true)) == Box.of(Box.of(false))
                let c = Box.of(4).total(with: Box.of(5))
                if a & !b {
                    return c * 10
                }
                return 0
            }
            ";
        assert_eq!(run(src), 20);
    }

    #[test]
    fn generic_types_divide_integers_with_integer_divide() {
        let src = "
            group Pair<T> {
                first: T
                second: T
            }

            impl Pair {
                static fn of(_ first: consuming Self.T, over second: consuming Self.T) -> Self {
                    return Self { first: first, second: second }
                }
            }

            impl Pair where Self.T == some IntegerDivide<Rhs = Self.T, Output = Self.T> {
                fn ratio() -> Self.T {
                    return self.first.idiv(self.second)
                }
            }

            fn main() -> Int {
                let byte: IntU8 = 200
                let bytes = Pair.of(byte, over: 3)
                let ints = Pair.of(-7, over: 2)
                if bytes.ratio() == 66 {
                    return ints.ratio()
                }
                return 0
            }
            ";
        assert_eq!(run(src), -3);
    }

    #[test]
    fn generic_types_call_their_constrained_arguments_functions() {
        // `made` is whatever `T`'s `Output` is, which is only known once
        // `total` is made for a `T`.
        let src = "
            trait Maker {
                alias Output

                fn make() -> Output
                fn count(of output: Output) -> Int
            }

            group Factory<T> where T == some Maker {
                maker: T
            }

            impl Factory {
                static fn of(_ maker: consuming Self.T) -> Self {
                    return Self { maker: maker }
                }

                fn total() -> Int {
                    let made = self.maker.make()
                    return self.maker.count(of: made)
                }
            }

            group Pair {
                value: Int
            }

            impl Pair {
                static fn of(_ value: Int) -> Self {
                    return Self { value: value }
                }
            }

            impl Pair with Maker {
                fn make() -> (first: Int, second: Int) {
                    return (first: self.value, second: self.value + 1)
                }

                fn count(of output: (first: Int, second: Int)) -> Int {
                    return output.first * 10 + output.second
                }
            }

            impl Bool with Maker {
                fn make() -> Int {
                    if self {
                        return 1
                    }
                    return 0
                }

                fn count(of output: Int) -> Int {
                    return output * 100
                }
            }

            fn main() -> Int {
                return Factory.of(Pair.of(4)).total() + Factory.of(true).total()
            }
            ";
        assert_eq!(run(src), 145);
    }

    #[test]
    fn implied_constraints_call_their_aliases_functions() {
        // `T.Inner` implements `Maker`, and so `T.Inner.Made` implements
        // `Named`, since `T` implements `Outer`. What they are is only known
        // once `code` is made for a `T`.
        let src = "
            trait Named {
                fn code() -> Int
            }

            trait Maker where Made == some Named {
                alias Made

                fn make() -> Made
            }

            trait Outer where Inner == some Maker {
                alias Inner

                fn inner() -> Inner
            }

            group Factory<T> where T == some Outer {
                outer: T
            }

            impl Factory {
                static fn of(_ outer: consuming Self.T) -> Self {
                    return Self { outer: outer }
                }

                fn code() -> Int {
                    return self.outer.inner().make().code()
                }
            }

            impl Int with Named {
                fn code() -> Int {
                    return self * 10
                }
            }

            impl Bool with Maker {
                fn make() -> Int {
                    if self {
                        return 7
                    }
                    return 3
                }
            }

            impl Int with Outer {
                fn inner() -> Bool {
                    return self > 0
                }
            }

            fn main() -> Int {
                return Factory.of(1).code() + Factory.of(-1).code()
            }
            ";
        assert_eq!(run(src), 100);
    }

    #[test]
    fn generic_types_can_hold_tags_of_any_choice() {
        let src = "
            choice Shape {
                circle: Int
                empty
            }

            group Holder<T> where T == some Choice {
                tag: ChoiceTag<T>
            }

            impl Holder {
                static fn of(_ value: Self.T) -> Self {
                    return Self { tag: ChoiceTag.new(value) }
                }

                fn isSame(as value: Self.T) -> Bool {
                    return self.tag == ChoiceTag.new(value)
                }
            }

            fn main() -> Int {
                let circle = Holder.of(Shape.circle.new(3))
                let a = circle.isSame(as: Shape.circle.new(4))
                let b = circle.isSame(as: Shape.empty.new())
                let c = Holder.of(Comparison.less.new()).isSame(as: .less.new())
                if a & !b & c {
                    return 1
                }
                return 0
            }
            ";
        assert_eq!(run(src), 1);
    }

    #[test]
    fn compare_on_integers_gives_their_comparison() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let small: IntS8 = -1
                let byte: IntU8 = 200
                let a = bit(1.compare(to: 2) == Comparison.less.new(()), at: 1)
                let b = bit(2.compare(to: 2) == Comparison.equal.new(()), at: 2)
                let c = bit(3.compare(to: 2) == Comparison.greater.new(()), at: 4)
                let d = bit(small.compare(to: 0) == Comparison.less.new(()), at: 8)
                let e = bit(byte.compare(to: 100) == Comparison.greater.new(()), at: 16)
                return a + b + c + d + e
            }
            ";
        assert_eq!(run(src), 31);
    }

    #[test]
    fn ordering_operators_default_to_compare() {
        // Each check is one bit of the result.
        let src = "
            group Score {
                points: Int
            }

            impl Score {
                static fn of(points: Int) -> Self {
                    return Self { points: points }
                }
            }

            impl Score with Compare {
                fn compare(to rhs: Self) -> Comparison {
                    return self.points.compare(to: rhs.points)
                }
            }

            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let one = Score.of(points: 1)
                let two = Score.of(points: 2)
                let a = bit(one < two, at: 1)
                let b = bit(two < two, at: 2)
                let c = bit(two <= two, at: 4)
                let d = bit(two <= one, at: 8)
                let e = bit(two > one, at: 16)
                let f = bit(two > two, at: 32)
                let g = bit(two >= two, at: 64)
                let h = bit(one >= two, at: 128)
                return a + b + c + d + e + f + g + h
            }
            ";
        assert_eq!(run(src), 85);
    }

    #[test]
    fn orders_integers_by_their_sign() {
        // As a signed `i8`, 200 would be -56, and as an unsigned `u8`, -1
        // would be 255.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let byte: IntU8 = 200
                let small: IntS8 = -1
                let huge: IntU64 = 18446744073709551615
                let a = bit(byte > 100, at: 1)
                let b = bit(small < 0, at: 2)
                let c = bit(huge >= 9223372036854775807, at: 4)
                let d = bit(0 - 9223372036854775807 - 1 <= 9223372036854775807, at: 8)
                return a + b + c + d
            }
            ";
        assert_eq!(run(src), 15);
    }

    #[test]
    fn compares_booleans() {
        let src = "
            fn bit(of value: Bool) -> Int {
                if value {
                    return 1
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(of: true == true)
                let b = bit(of: true == false)
                let c = bit(of: false != true)
                let d = bit(of: (1 == 2) == false)
                return a * 1000 + b * 100 + c * 10 + d
            }
            ";
        assert_eq!(run(src), 1011);
    }

    #[test]
    fn nested_functions_are_compiled() {
        let src = "
            fn main() -> Int {
                fn triple(_ n: Int) -> Int {
                    return n * 3
                }
                return triple(4)
            }
            ";
        assert_eq!(run(src), 12);
    }

    #[test]
    fn unit_functions_can_finish_without_return() {
        let src = "
            fn nothing() {}

            fn early(stop: Bool) {
                if stop {
                    return
                }
                let unused = ()
            }

            fn main() -> Int {
                nothing()
                early(stop: true)
                early(stop: false)
                let unit: Unit = nothing()
                return 5
            }
            ";
        assert_eq!(run(src), 5);
    }

    #[test]
    fn groups_have_fields_and_methods() {
        let src = "
            group Point {
                x: Int
                y: Int
            }

            group Line {
                start: Point
                end: Point
            }

            impl Point {
                static fn at(x: Int, y: Int) -> Point {
                    return Self { x: x, y: y }
                }

                fn sum() -> Int {
                    return self.x + self.y
                }
            }

            impl Line {
                static fn from(_ start: Point, to end: Point) -> Line {
                    return Self { start: start, end: end }
                }

                fn width() -> Int {
                    return self.end.x - self.start.x
                }
            }

            fn main() -> Int {
                let line = Line.from(Point.at(x: 1, y: 2), to: Point.at(x: 5, y: 3))
                return line.width() * 10 + line.end.sum()
            }
            ";
        assert_eq!(run(src), 48);
    }

    #[test]
    fn standard_types_can_have_methods() {
        let src = "
            impl Int {
                fn doubled() -> Int {
                    return self * 2
                }

                static fn ten() -> Int {
                    return 10
                }
            }

            fn main() -> Int {
                return Int.ten().doubled() + 3.doubled()
            }
            ";
        assert_eq!(run(src), 26);
    }

    #[test]
    fn nested_groups_are_compiled() {
        let src = "
            fn main() -> Int {
                group Pair {
                    first: Int
                    second: Int
                }
                fn first(of pair: Pair) -> Int {
                    return pair.first
                }
                return 1
            }
            ";
        assert_eq!(run(src), 1);
    }

    #[test]
    fn top_level_values_are_set_before_main() {
        // Functions can't read top-level values, so this only shows that
        // they're evaluated, in an order that works.
        let src = "
            let a = b * 2
            let b = 1.idiv(0)
            fn main() -> Int {
                return 0
            }
            ";
        assert!(traps("global_trap", src));
        let src = "
            let a = b * 2
            let b = 3
            fn main() -> Int {
                return 0
            }
            ";
        assert_eq!(run(src), 0);
    }

    #[test]
    fn compiles_across_files() {
        let files = [
            (
                "/main",
                "
                use ./shapes/

                fn main() -> Int {
                    let box = Square.new(side: 3)
                    return box.area() + square::describe(square: box)
                }
                ",
            ),
            (
                "/shapes/square",
                "
                group Square {
                    side: Int
                }

                impl Square {
                    static fn new(side: Int) -> Square {
                        return Self { side: side }
                    }

                    fn area() -> Int {
                        return self.side * self.side
                    }
                }

                fn describe(square: Square) -> Int {
                    return 100
                }
                ",
            ),
        ];
        assert_eq!(run_files(&files), 109);
    }

    #[test]
    fn default_trait_functions_call_names_from_their_own_file() {
        let files = [
            (
                "/main",
                "
                use /greet

                group User {}

                impl User {
                    static fn new() -> User {
                        return Self {}
                    }
                }

                impl User with Greet {}

                fn helper() -> Int {
                    return 1
                }

                fn main() -> Int {
                    return User.new().greet() + helper()
                }
                ",
            ),
            (
                "/greet",
                "
                use /helpers

                trait Greet {
                    fn greet() -> Int {
                        return helper()
                    }
                }
                ",
            ),
            (
                "/helpers",
                "
                fn helper() -> Int {
                    return 20
                }
                ",
            ),
        ];
        assert_eq!(run_files(&files), 21);
    }

    #[test]
    fn default_trait_functions_are_separate_for_each_impl() {
        let thing = |value: i32| {
            format!(
                "
                use /greet

                group Thing {{}}

                impl Thing {{
                    static fn new() -> Thing {{
                        return Self {{}}
                    }}
                }}

                impl Thing with Greet {{
                    fn value() -> Int {{
                        return {value}
                    }}
                }}
                "
            )
        };
        let (a, b) = (thing(1), thing(2));
        let files = [
            (
                "/main",
                "
                use /a
                use /b

                fn main() -> Int {
                    return a::Thing.new().greet() * 10 + b::Thing.new().greet()
                }
                ",
            ),
            (
                "/greet",
                "
                trait Greet {
                    fn value() -> Int

                    fn greet() -> Int {
                        return self.value()
                    }
                }
                ",
            ),
            ("/a", a.as_str()),
            ("/b", b.as_str()),
        ];
        assert_eq!(run_files(&files), 12);
    }

    #[test]
    fn files_with_the_same_name_can_be_imported_without_qualifiers() {
        let files = [
            (
                "/main",
                "
                use /a/

                fn main() -> Int {
                    return p() * 10 + q()
                }
                ",
            ),
            ("/a/b/x", "fn p() -> Int { return 1 }"),
            ("/a/x", "fn q() -> Int { return 2 }"),
        ];
        assert_eq!(run_files(&files), 12);
    }

    #[test]
    fn compiles_parent_paths() {
        let files = [
            (
                "/main",
                "
                use ./a/b/caller

                fn main() -> Int {
                    return call()
                }
                ",
            ),
            (
                "/a/b/caller",
                "
                use ../sibling
                use ../../root as top

                fn call() -> Int {
                    return sibling::value() * 10 + top::value()
                }
                ",
            ),
            ("/a/sibling", "fn value() -> Int { return 1 }"),
            ("/root", "fn value() -> Int { return 2 }"),
        ];
        assert_eq!(run_files(&files), 12);
    }

    #[test]
    fn qualifies_names_by_file_name_and_alias() {
        let names = [
            (
                "/main",
                "
                use ./filea
                use ./fileb

                fn main() -> Int {
                    return filea::temp() * 10 + fileb::temp()
                }
                ",
            ),
            ("/filea", "fn temp() -> Int { return 1 }"),
            ("/fileb", "fn temp() -> Int { return 2 }"),
        ];
        assert_eq!(run_files(&names), 12);

        let aliases = [
            (
                "/main",
                "
                use ./filea as aliasa
                use ./dir/filea as aliasb

                fn main() -> Int {
                    return aliasa::temp() * 10 + aliasb::temp()
                }
                ",
            ),
            ("/filea", "fn temp() -> Int { return 1 }"),
            ("/dir/filea", "fn temp() -> Int { return 2 }"),
        ];
        assert_eq!(run_files(&aliases), 12);
    }

    /// The largest integer.
    const MAX: &str = "9223372036854775807";
    /// The smallest integer, which can't be written as a literal.
    const MIN: &str = "(0 - 9223372036854775807 - 1)";

    /// A `main` that returns `value`.
    fn main_returning(value: &str) -> String {
        format!("fn main() -> Int {{ return {value} }}")
    }

    #[test]
    fn overflow_traps() {
        assert!(traps("add", &main_returning(&format!("{MAX} + 1"))));
        assert!(traps("sub", &main_returning(&format!("{MIN} - 1"))));
        assert!(traps("mul", &main_returning(&format!("{MAX} * 2"))));
        assert!(traps("neg", &main_returning(&format!("-{MIN}"))));
        assert!(!traps("min_value", &main_returning(MIN)));
    }

    #[test]
    fn invalid_division_traps() {
        assert!(traps("by_zero", &main_returning("1.idiv(0)")));
        assert!(traps(
            "min_by_minus_one",
            &main_returning(&format!("{MIN}.idiv(-1)"))
        ));
        assert!(!traps(
            "min_by_one",
            &main_returning(&format!("{MIN}.idiv(1)"))
        ));
        assert!(traps("remainder_by_zero", &main_returning("1 % 0")));
        // Dividing it overflows, but there's still nothing left over.
        assert_eq!(run(&main_returning(&format!("{MIN} % -1"))), 0);
    }

    /// Compiles `src` as the only module, `/main`, and runs it, then reads
    /// its top-level value called `name`, a choice of type `ty`. Returns the
    /// choice's tag, and the start of its payload as an integer `bits` wide.
    ///
    /// Nothing in Atom can look inside a choice yet, so this adds functions
    /// to the module that read it.
    fn read_choice(src: &str, name: &str, ty: &str, bits: u32) -> (u32, u64) {
        let context = Context::create();
        let module = compile_files(&context, &machine(), &[("/main", src)]);
        let choice = module
            .get_struct_type(&format!("/main::{ty}"))
            .expect("should declare the choice");
        let global = module
            .get_global(&format!("/main::{name}"))
            .expect("should declare the value")
            .as_pointer_value();

        let builder = context.create_builder();
        let int = context.i64_type();
        let reader = |reader: &str, index: u32, ty: IntType| -> Result<(), BuilderError> {
            let function = module.add_function(reader, int.fn_type(&[], false), None);
            builder.position_at_end(context.append_basic_block(function, "entry"));
            let field = builder.build_struct_gep(choice, global, index, "")?;
            let value = builder.build_load(ty, field, "")?.into_int_value();
            let value = builder.build_int_z_extend(value, int, "")?;
            builder.build_return(Some(&value))?;
            Ok(())
        };
        let tag = choice
            .get_field_type_at_index(0)
            .expect("the choice should have a tag")
            .into_int_type();
        reader("read_tag", 0, tag).expect("should build the reader");
        let payload = NonZeroU32::new(bits)
            .and_then(|bits| context.custom_width_int_type(bits).ok())
            .expect("should be a valid width");
        reader("read_payload", 1, payload).expect("should build the reader");

        let engine = module
            .create_jit_execution_engine(OptimizationLevel::None)
            .expect("the JIT should start");
        unsafe {
            call::<i32>(&engine, "main");
            let tag: u64 = call(&engine, "read_tag");
            (tag as u32, call(&engine, "read_payload"))
        }
    }

    /// A choice for tests, with options holding values of different types.
    const SHAPE: &str = "
        choice Shape {
            circle: Int
            empty: Unit
            flag: Bool
        }
        ";

    #[test]
    fn choices_hold_their_option_and_its_value() {
        let src = format!(
            "
            {SHAPE}
            let circle = Shape.circle.new(3)
            let flag = Shape.flag.new(true)
            let empty = Shape.empty.new(())
            fn main() -> Int {{
                return 0
            }}
            "
        );
        assert_eq!(read_choice(&src, "circle", "Shape", 64), (0, 3));
        assert_eq!(read_choice(&src, "flag", "Shape", 8), (2, 1));
        assert_eq!(read_choice(&src, "empty", "Shape", 8).0, 1);
    }

    /// Returns which of `SHAPE`'s options `shape` is, and its value, for
    /// tests.
    const DESCRIBE_SHAPE: &str = "
        fn describe(shape: Shape) -> Int {
            match shape {
                Shape.circle.new(let radius) => {
                    return radius
                }
                Shape.empty.new(_) => {
                    return 100
                }
                Shape.flag.new(let flag) => {
                    if flag {
                        return 200
                    }
                    return 300
                }
            }
        }
        ";

    #[test]
    fn options_create_their_choice_with_new() {
        let src = format!(
            "
            {SHAPE}
            {DESCRIBE_SHAPE}
            group Maker {{
                make: ChoiceOption<Shape, Int>
            }}

            impl Maker {{
                static fn new() -> Maker {{
                    return Self {{ make: Shape.circle }}
                }}
            }}

            fn make(from option: ChoiceOption<Shape, Int>) -> Shape {{
                return option.new(4)
            }}

            fn main() -> Int {{
                let circle = Shape.circle
                let empty = Shape.empty
                let a = describe(shape: circle.new(1))
                let b = describe(shape: Shape.circle.new(2))
                let c = describe(shape: make(from: Shape.circle))
                let d = describe(shape: Maker.new().make.new(8))
                let e = describe(shape: empty.new(()))
                let f = describe(shape: Shape.empty.new(()))
                let stored = Shape.flag
                let g = describe(shape: stored.new(true))
                return a + b + c + d + e + f + g
            }}
            "
        );
        assert_eq!(run(&src), 415);
    }

    #[test]
    fn options_holding_unit_create_their_choice_without_a_value() {
        let src = format!(
            "
            {SHAPE}
            {DESCRIBE_SHAPE}
            fn orNothing(_ value: Option<Int>) -> Int {{
                match value {{
                    .some.new(let found) => {{
                        return found
                    }}
                    .none.new(_) => {{
                        return 5
                    }}
                }}
            }}

            fn main() -> Int {{
                let empty = Shape.empty
                let a = describe(shape: empty.new())
                let b = describe(shape: Shape.empty.new())
                let shape: Shape = .empty.new()
                let c = describe(shape: shape)
                let d = orNothing(Option.none.new())
                let e = orNothing(.none.new())
                return a + b + c + d + e
            }}
            "
        );
        assert_eq!(run(&src), 310);
    }

    #[test]
    fn calls_choose_between_methods_sharing_a_name() {
        // Each method is one digit of the result. `Box<Int>` uses its
        // specialised `get`, which has the same signature as the other.
        let src = "
            group Box<T> {
                value: T
            }

            impl Box {
                static fn of(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }

                consuming fn get() -> Self.T {
                    return self.value
                }

                fn show(_ value: Int) -> Int {
                    return 1
                }

                fn show(_ value: Bool) -> Int {
                    return 20
                }

                fn show(times value: Int) -> Int {
                    return 300 * value
                }

                fn make() -> Int {
                    return 4000
                }

                fn make() -> Bool {
                    return true
                }
            }

            impl Box where Self.T == Int {
                fn get() -> Int {
                    return self.value + 50000
                }
            }

            fn main() -> Int {
                let box = Box.of(true)
                let a = box.show(1) + box.show(true) + box.show(times: 1)
                let b: Int = box.make()
                let c: Bool = box.make()
                if c & box.get() {
                    return a + b + Box.of(0).get()
                }
                return 0
            }
            ";
        assert_eq!(run(src), 54321);
    }

    #[test]
    fn stored_options_can_be_chosen_while_running() {
        let src = "
            choice Number {
                small: Int
                large: Int
            }

            fn read(number: Number) -> Int {
                match number {
                    Number.small.new(let value) => {
                        return value
                    }
                    Number.large.new(let value) => {
                        return value * 100
                    }
                }
            }

            fn pick(large: Bool) -> ChoiceOption<Number, Int> {
                if large {
                    return Number.large
                }
                return Number.small
            }

            fn main() -> Int {
                let large = pick(large: true)
                let small = pick(large: false)
                return read(number: large.new(2)) + read(number: small.new(3))
            }
            ";
        assert_eq!(run(src), 203);
    }

    #[test]
    fn options_can_be_top_level_values() {
        let src = format!(
            "
            {SHAPE}
            let option = Shape.flag
            let flag = option.new(true)
            fn main() -> Int {{
                return 0
            }}
            "
        );
        assert_eq!(read_choice(&src, "flag", "Shape", 8), (2, 1));
    }

    #[test]
    fn options_can_hold_tuples_when_stored() {
        let src = "
            choice Shape {
                empty: Unit
                pair: (a: Int, b: Int)
            }

            fn main() -> Int {
                let direct = Shape.pair.new((a: 1, b: 2))
                let pair = Shape.pair
                let stored = pair.new((a: 3, b: 4))
                var total = 0
                match direct {
                    Shape.pair.new((a: let a, b: let b)) => {
                        total = total + a * 10 + b
                    }
                    Shape.empty.new(_) => {}
                }
                match stored {
                    Shape.pair.new((a: let a, b: let b)) => {
                        total = total + a * 1000 + b * 100
                    }
                    Shape.empty.new(_) => {}
                }
                return total
            }
            ";
        assert_eq!(run(src), 3412);
    }

    #[test]
    fn options_can_hold_a_value_a_tuple_or_nothing() {
        let src = "
            choice Thing {
                first: Int
                second: (a: Int, b: Int)
                third: Unit
            }

            fn value(of thing: Thing) -> Int {
                match thing {
                    Thing.first.new(let a) => {
                        return a
                    }
                    Thing.second.new((a: let a, b: let b)) => {
                        return a * 10 + b
                    }
                    Thing.third.new(()) => {
                        return 5
                    }
                }
            }

            fn main() -> Int {
                let first = value(of: Thing.first.new(1))
                let second = value(of: Thing.second.new((a: 2, b: 3)))
                let third = value(of: Thing.third.new(()))
                return first * 1000 + second * 10 + third
            }
            ";
        assert_eq!(run(src), 1235);
    }

    #[test]
    fn tags_tell_options_apart() {
        let src = format!(
            "
            {SHAPE}
            fn score(matched: Bool, worth: Int) -> Int {{
                if matched {{
                    return worth
                }}
                return 0
            }}

            fn main() -> Int {{
                let shape = Shape.flag.new(true)
                let tag: ChoiceTag<Shape> = ChoiceTag.new(shape)
                let option = Shape.flag
                let a = score(matched: tag == Shape.flag.tag(), worth: 1)
                let b = score(matched: tag == Shape.circle.tag(), worth: 2)
                let c = score(matched: tag != Shape.circle.tag(), worth: 4)
                let d = score(matched: tag != option.tag(), worth: 8)
                let e = score(matched: tag == ChoiceTag.new(option.new(false)), worth: 16)
                let f = score(matched: ChoiceTag<Shape>.new(Shape.empty.new(())) == Shape.empty.tag(), worth: 32)
                let read = ChoiceTag<Shape>.new
                let g = score(matched: read(shape) == tag, worth: 64)
                return a + b + c + d + e + f + g
            }}
            "
        );
        assert_eq!(run(&src), 117);
    }

    /// A choice called `Many` with `count` options, from `o0` up, which hold
    /// nothing.
    fn many_options(count: usize) -> String {
        let options: String = (0..count).map(|index| format!("o{index}\n")).collect();
        format!("choice Many {{\n{options}}}\n")
    }

    #[test]
    fn tags_are_as_wide_as_their_options_need() {
        for (count, bytes) in [(256, 1), (257, 2), (65536, 2), (65537, 4)] {
            let last = count - 1;
            let src = format!(
                "
                {}
                fn main() -> Int {{
                    if MemoryLayout<Many>.size() != {bytes} {{
                        return 1
                    }}
                    // The last option's tag would be the first's if it
                    // didn't fit.
                    let first: ChoiceTag<Many> = ChoiceTag.new(Many.o0.new())
                    if ChoiceTag.new(Many.o{last}.new()) == first {{
                        return 2
                    }}
                    match Many.o{last}.new() {{
                        .o{last}.new(_) => {{
                            return 0
                        }}
                        _ => {{
                            return 3
                        }}
                    }}
                }}
                ",
                many_options(count)
            );
            assert_eq!(run(&src), 0, "{count} options");
        }
    }

    #[test]
    fn choices_with_one_option_work_without_a_tag() {
        let src = "
            choice Wrapper {
                value: Int
            }

            fn unwrapped(_ wrapper: Wrapper) -> Int {
                match wrapper {
                    .value.new(let value) => {
                        return value
                    }
                }
            }

            fn main() -> Int {
                let a = Wrapper.value.new(3)
                let b = Wrapper.value.new(4)
                let tag: ChoiceTag<Wrapper> = ChoiceTag.new(a)
                if tag != ChoiceTag.new(b) {
                    return 100
                }
                if tag != Wrapper.value.tag() {
                    return 200
                }
                return unwrapped(a) * 10 + unwrapped(b)
            }
            ";
        assert_eq!(run(src), 34);
    }

    #[test]
    fn options_are_equal_if_they_are_the_same_option() {
        let src = "
            choice Size {
                small: Int
                large: Int
            }

            fn score(matched: Bool, worth: Int) -> Int {
                if matched {
                    return worth
                }
                return 0
            }

            fn main() -> Int {
                let option: ChoiceOption<Size, Int> = Size.small
                let a = score(matched: option == Size.small, worth: 1)
                let b = score(matched: option == Size.large, worth: 2)
                let c = score(matched: option != Size.large, worth: 4)
                let d = score(matched: option != Size.small, worth: 8)
                return a + b + c + d
            }
            ";
        assert_eq!(run(src), 5);
    }

    #[test]
    fn generic_arguments_inferred_from_calls_compile() {
        let src = "
            choice Optional<T> {
                none: Unit
                some: T
            }

            group Box<T> {
                value: T
            }

            impl Box {
                static fn of(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }

                static fn holding(
                    _ value: consuming Self.T,
                    fallback: consuming Optional<Self.T>,
                ) -> Self {
                    match fallback {
                        Optional.some.new(let found) => {
                            return Self { value: found }
                        }
                        Optional.none.new(_) => {
                            return Self { value: value }
                        }
                    }
                }
            }

            fn read(optional: Optional<Int>) -> Int {
                match optional {
                    Optional.some.new(let found) => {
                        return found
                    }
                    Optional.none.new(_) => {
                        return 0
                    }
                }
            }

            fn main() -> Int {
                let a = Box.of(1).value
                let b = Box.of(Box.of(20)).value.value
                let c = read(optional: Optional.some.new(300))
                let d = Box.holding(0, fallback: Optional.some.new(4000)).value
                let shape = Optional.some.new(true)
                if ChoiceTag.new(shape) == Optional<Bool>.some.tag() {
                    return a + b + c + d
                }
                return 0
            }
            ";
        assert_eq!(run(src), 4321);
    }

    #[test]
    fn generic_choices_have_options_and_tags() {
        let src = "
            choice Optional<T> {
                none: Unit
                some: T
            }

            fn unwrap(_ value: Optional<Int>, or fallback: Int) -> Int {
                match value {
                    Optional.some.new(let found) => {
                        return found
                    }
                    Optional.none.new(_) => {
                        return fallback
                    }
                }
            }

            fn main() -> Int {
                let some: ChoiceOption<Optional<Int>, Int> = Optional.some
                let none: ChoiceOption<Optional<Int>, Unit> = Optional.none
                let a = unwrap(some.new(5), or: 0)
                let b = unwrap(none.new(()), or: 7)
                if ChoiceTag<Optional<Int>>.new(some.new(1)) == Optional<Int>.some.tag() {
                    return a * 10 + b
                }
                return 0
            }
            ";
        assert_eq!(run(src), 57);
    }

    #[test]
    fn options_and_tags_work_as_top_level_values() {
        let src = "
            choice Shape {
                square: Int
                circle: Bool
                other: Unit
            }

            let a: ChoiceOption<Shape, Int> = Shape.square
            let b: ChoiceTag<Shape> = Shape.square.tag()
            let c: Shape = Shape.square.new(5)
            let d: ChoiceTag<Shape> = ChoiceTag.new(Shape.square.new(5))

            let n: ChoiceOption<Shape, Unit> = Shape.other
            let o: ChoiceTag<Shape> = Shape.other.tag()
            let p: Shape = Shape.other.new(())
            let q: ChoiceTag<Shape> = ChoiceTag.new(Shape.other.new(()))

            fn main() -> Int {
                return 0
            }
            ";
        assert_eq!(read_choice(src, "c", "Shape", 64), (0, 5));
        assert_eq!(read_choice(src, "p", "Shape", 8).0, 2);
    }

    #[test]
    fn choices_can_hold_groups_and_choices() {
        let src = format!(
            "
            {SHAPE}
            group Point {{
                x: Int
                y: Int
            }}

            impl Point {{
                static fn at(x: Int, y: Int) -> Point {{
                    return Self {{ x: x, y: y }}
                }}
            }}

            choice Drawing {{
                shape: Shape
                point: Point
            }}

            let shape = Drawing.shape.new(Shape.flag.new(false))
            let point = Drawing.point.new(Point.at(x: 7, y: 8))
            fn main() -> Int {{
                return 0
            }}
            "
        );
        // The shape's payload starts with its own tag.
        assert_eq!(read_choice(&src, "shape", "Drawing", 8), (0, 2));
        assert_eq!(read_choice(&src, "point", "Drawing", 64), (1, 7));
    }

    #[test]
    fn choices_can_be_passed_around() {
        let src = format!(
            "
            {SHAPE}
            impl Shape {{
                static fn unit() -> Shape {{
                    return Shape.circle.new(1)
                }}

                fn sides() -> Int {{
                    return 4
                }}
            }}

            group Canvas {{
                shape: Shape
            }}

            impl Canvas {{
                static fn of(_ shape: Shape) -> Canvas {{
                    return Self {{ shape: shape }}
                }}
            }}

            fn keep(_ shape: Shape) -> Shape {{
                return shape
            }}

            fn absurd(_ never: Never) -> Int {{
                return 0
            }}

            fn main() -> Int {{
                choice Local {{
                    only: Unit
                }}
                let local = Local.only.new(())
                let canvas = Canvas.of(keep(Shape.unit()))
                return canvas.shape.sides() * 10 + Shape.empty.new(()).sides()
            }}
            "
        );
        assert_eq!(run(&src), 44);
    }

    #[test]
    fn match_runs_the_block_for_the_option() {
        let src = format!(
            "
            {SHAPE}
            fn describe(_ shape: Shape) -> Int {{
                var result = 0
                match shape {{
                    Shape.circle.new(let radius) => {{
                        result = radius * 10
                    }}
                    Shape.empty.new(_) => {{
                        result = 1
                    }}
                    Shape.flag.new(let flag) => {{
                        if flag {{
                            result = 2
                        }} else {{
                            result = 3
                        }}
                    }}
                }}
                return result
            }}

            fn main() -> Int {{
                let a = describe(Shape.circle.new(5))
                let b = describe(Shape.empty.new(()))
                let c = describe(Shape.flag.new(true))
                let d = describe(Shape.flag.new(false))
                return a * 1000 + b * 100 + c * 10 + d
            }}
            "
        );
        assert_eq!(run(&src), 50123);
    }

    #[test]
    fn match_options_can_return() {
        let src = format!(
            "
            {SHAPE}
            impl Shape {{
                fn size() -> Int {{
                    match self {{
                        Shape.circle.new(let radius) => {{
                            return radius
                        }}
                        Shape.empty.new(_) => {{
                            return 0
                        }}
                        Shape.flag.new(_) => {{
                            return 1
                        }}
                    }}
                }}
            }}

            fn absurd(_ never: Never) -> Int {{
                match never {{}}
            }}

            fn main() -> Int {{
                return Shape.circle.new(7).size() * 10 + Shape.flag.new(true).size()
            }}
            "
        );
        assert_eq!(run(&src), 71);
    }

    #[test]
    fn match_reads_values_of_any_type() {
        let src = format!(
            "
            {SHAPE}
            group Point {{
                x: Int
                y: Int
            }}

            impl Point {{
                static fn at(x: Int, y: Int) -> Point {{
                    return Self {{ x: x, y: y }}
                }}
            }}

            choice Drawing {{
                shape: Shape
                point: Point
            }}

            fn total(of drawing: Drawing) -> Int {{
                match drawing {{
                    Drawing.shape.new(let shape) => {{
                        match shape {{
                            Shape.circle.new(let radius) => {{
                                return radius
                            }}
                            Shape.empty.new(_) => {{
                                return 0
                            }}
                            Shape.flag.new(_) => {{
                                return 0
                            }}
                        }}
                    }}
                    Drawing.point.new(let point) => {{
                        return point.x + point.y
                    }}
                }}
            }}

            fn main() -> Int {{
                let circle = total(of: Drawing.shape.new(Shape.circle.new(4)))
                let point = total(of: Drawing.point.new(Point.at(x: 20, y: 30)))
                return circle + point
            }}
            "
        );
        assert_eq!(run(&src), 54);
    }

    #[test]
    fn aliases_compile_as_their_types() {
        let src = format!(
            "
            {SHAPE}
            alias Figure = Shape
            alias Size = Int

            fn size(of figure: Figure) -> Size {{
                match figure {{
                    Figure.circle.new(let radius) => {{
                        return radius
                    }}
                    Shape.empty.new(_) => {{
                        return 0
                    }}
                    Figure.flag.new(_) => {{
                        return 1
                    }}
                }}
            }}

            fn main() -> Int {{
                alias Total = Size
                let total: Total = size(of: Figure.circle.new(40)) + size(of: Shape.flag.new(true))
                return total
            }}
            "
        );
        assert_eq!(run(&src), 41);
    }

    #[test]
    fn integer_types_have_their_own_ranges_and_signs() {
        // Each check is one bit of the result. As a signed `i8`, 200 would
        // be -56, so dividing it shows the division is unsigned.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let byte: IntU8 = 200
                let small: IntS8 = -128
                let huge: IntU64 = 18446744073709551615
                let a = bit(byte.idiv(3) == 66, at: 1)
                let b = bit(byte + 55 == 255, at: 2)
                let c = bit(small.idiv(2) == -64, at: 4)
                let d = bit(-(small + 1) == 127, at: 8)
                let e = bit(huge.idiv(2) == 9223372036854775807, at: 16)
                let f = bit(huge != 0, at: 32)
                let g = bit(byte % 7 == 4 & huge % 10 == 5, at: 64)
                let h = bit(small % 7 == -2 & small % -1 == 0, at: 128)
                return a + b + c + d + e + f + g + h
            }
            ";
        assert_eq!(run(src), 255);
    }

    #[test]
    fn evaluates_bitwise_operators() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let byte: IntU8 = 202
                let small: IntS8 = -128
                let a = bit(12 .& 10 == 8, at: 1)
                let b = bit(12 .| 10 == 14, at: 2)
                let c = bit(12 .^ 10 == 6, at: 4)
                let d = bit(.!0 == -1, at: 8)
                let e = bit(.!byte == 53, at: 16)
                let f = bit(small .| 1 == -127, at: 32)
                let g = bit(byte .^ .!byte == 255, at: 64)
                return a + b + c + d + e + f + g
            }
            ";
        assert_eq!(run(src), 127);
    }

    #[test]
    fn shifts_unsigned_integers() {
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let byte: IntU8 = 1
                let huge: IntU64 = 18446744073709551615
                let by = 7
                let a = bit(byte .< 7 == 128, at: 1)
                let b = bit(byte .< by .> by == 1, at: 2)
                let c = bit(huge .> 63 == 1, at: 4)
                let d = bit(huge .> 0 == huge, at: 8)
                let e = bit((huge .> 4) .< 4 == huge - 15, at: 16)
                let f = bit(byte .> 1 == 0, at: 32)
                return a + b + c + d + e + f
            }
            ";
        assert_eq!(run(src), 63);
    }

    #[test]
    fn shifts_trap_when_they_lose_bits_or_go_too_far() {
        let cases = [
            ("shl_loses", "let x: IntU8 = 129\nlet y = x .< 1"),
            ("shl_loses_far", "let x: IntU64 = 2\nlet y = x .< 63"),
            ("shl_width", "let x: IntU8 = 0\nlet y = x .< 8"),
            ("shr_width", "let x: IntU64 = 0\nlet y = x .> 64"),
            ("shl_negative", "let x: IntU8 = 0\nlet y = x .< -1"),
            (
                "shr_negative",
                "let x: IntU8 = 0\nlet by = -128\nlet y = x .> by",
            ),
            (
                "shr_wide",
                "let x: IntU8 = 0\nlet by = 4294967296\nlet y = x .> by",
            ),
        ];
        for (name, body) in cases {
            let src = format!("fn main() -> Int {{\n{body}\nreturn 0\n}}");
            assert!(traps(name, &src), "{name} should trap");
        }
        let src = "fn main() -> Int {\nlet x: IntU8 = 127\nlet y = x .< 1 .> 7\nreturn 0\n}";
        assert!(!traps("shl_keeps", src));
    }

    #[test]
    fn exit_stops_the_program_with_exit_code_1() {
        let src = "
            fn check(_ n: Int) -> Int {
                if n > 5 {
                    exit()
                }
                return n
            }

            fn stop() {
                exit()
            }

            fn main() -> Int {
                let a = check(3)
                if a == 3 {
                    stop()
                }
                return 7
            }
            ";
        assert_eq!(run_executable("exit_in_unit", src).code(), Some(1));

        let src = "
            fn check(_ n: Int) -> Int {
                if n > 5 {
                    exit()
                }
                return n
            }

            fn main() -> Int {
                return check(3) + check(9)
            }
            ";
        assert_eq!(run_executable("exit_in_int", src).code(), Some(1));

        let src = "fn main() -> Int { exit() }";
        assert_eq!(run_executable("exit_in_main", src).code(), Some(1));
    }

    #[test]
    fn require_runs_its_else_only_when_its_condition_is_false() {
        let src = "
            fn halve(_ n: Int) -> Int {
                require n > 0 else {
                    return 0
                }
                return n.idiv(2)
            }

            fn main() -> Int {
                return halve(8) * 10 + halve(-3)
            }
            ";
        assert_eq!(run(src), 40);

        let src = "
            fn main() -> Int {
                let flag = false
                require flag else {
                    exit()
                }
                return 7
            }
            ";
        assert_eq!(run_executable("require_exits", src).code(), Some(1));
    }

    #[test]
    fn if_with_a_pattern_runs_its_first_block_when_it_matches() {
        let src = "
            fn describe(_ value: Option<Int>, and other: Int) -> Int {
                if value => .some.new(let n) {
                    return n
                } else if other => 0 {
                    return 1
                }
                return 2
            }

            fn main() -> Int {
                let a = describe(Option.some.new(5), and: 0)
                let b = describe(Option.none.new(()), and: 0)
                let c = describe(Option.none.new(()), and: 9)
                return a * 100 + b * 10 + c
            }
            ";
        assert_eq!(run(src), 512);
    }

    #[test]
    fn require_with_a_pattern_binds_its_values_after_it() {
        let src = "
            fn sum(_ first: Option<Int>, _ second: Option<Int>) -> Int {
                require (first, second) => (.some.new(let a), .some.new(let b)) else {
                    return 0
                }
                return a + b
            }

            fn main() -> Int {
                let a = sum(Option.some.new(3), Option.some.new(4))
                let b = sum(Option.some.new(3), Option.none.new(()))
                return a * 10 + b
            }
            ";
        assert_eq!(run(src), 70);

        let src = "
            fn main() -> Int {
                let user: Option<Int> = Option.none.new(())
                require user => .some.new(let u) else {
                    exit()
                }
                return u
            }
            ";
        assert_eq!(run_executable("require_pattern_exits", src).code(), Some(1));
    }

    #[test]
    fn exit_stops_the_program_from_inside_a_statement() {
        let src = "
            fn describe(_ never: Never) -> Int {
                match never {}
            }

            fn stop() -> Never {
                return exit()
            }

            fn total(stopping: Bool) -> Int {
                var total = 2
                if stopping {
                    total = total + describe(stop())
                }
                return total
            }

            fn main() -> Int {
                let a = total(stopping: false)
                let b = total(stopping: true)
                return a + b
            }
            ";
        assert_eq!(run_executable("exit_in_assign", src).code(), Some(1));

        let src = "
            fn stop() {
                let stopped = exit()
            }

            fn main() -> Int {
                stop()
                let stopped = exit()
            }
            ";
        assert_eq!(run_executable("exit_in_decl", src).code(), Some(1));
    }

    #[test]
    fn self_type_is_the_type_of_its_impl() {
        let src = "
            group Counter {
                count: Int
            }

            impl Counter {
                static fn new() -> Self {
                    return Self { count: 0 }
                }

                fn plus(_ amount: Int) -> Self {
                    return Self { count: self.count + amount }
                }
            }

            fn main() -> Int {
                return Counter.new().plus(5).plus(2).count
            }
            ";
        assert_eq!(run(src), 7);
    }

    #[test]
    fn boolean_operators_call_and_and_or() {
        // Each check is one bit of the result. `Flags` uses `&` and `|` by
        // implementing `And` and `Or`.
        let src = "
            group Flags {
                bits: Int
            }

            impl Flags with And {
                alias Rhs = Self
                alias Output = Bool

                fn and(_ rhs: Self) -> Bool {
                    return self.bits .& rhs.bits != 0
                }
            }

            impl Flags with Or {
                alias Rhs = Self
                alias Output = Bool

                fn or(_ rhs: Self) -> Bool {
                    return self.bits .| rhs.bits != 0
                }
            }

            impl Flags {
                static fn of(_ bits: Int) -> Self {
                    return Self { bits: bits }
                }
            }

            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(true & true, at: 1)
                let b = bit(true & false, at: 2)
                let c = bit(false | true, at: 4)
                let d = bit(false | false, at: 8)
                let e = bit(true.and(true) & false.or(true), at: 16)
                let f = bit(Flags.of(6) & Flags.of(3), at: 32)
                let g = bit(Flags.of(4) & Flags.of(3), at: 64)
                let h = bit(Flags.of(0) | Flags.of(0), at: 128)
                return a + c + e + f + b + d + g + h
            }
            ";
        assert_eq!(run(src), 53);
    }

    #[test]
    fn not_calls_not() {
        let src = "
            group Flags {
                bits: Int
            }

            impl Flags with Not {
                alias Output = Self

                fn not() -> Self {
                    return Self { bits: .!self.bits }
                }
            }

            impl Flags {
                static fn of(_ bits: Int) -> Self {
                    return Self { bits: bits }
                }
            }

            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let flags = Flags.of(5)
                let a = bit(!false, at: 1)
                let b = bit(!true, at: 2)
                let c = bit(!!true & false.not(), at: 4)
                let d = bit((!flags).bits == -6, at: 8)
                let e = bit((!!flags).bits == 5, at: 16)
                return a + b + c + d + e
            }
            ";
        assert_eq!(run(src), 29);
    }

    #[test]
    fn operators_use_their_implementations_aliases() {
        // `Int & Bool` keeps the `Int` if the `Bool` is `true`, and `!` on an
        // `Int` is whether it's zero.
        let src = "
            impl Int with And {
                alias Rhs = Bool
                alias Output = Int

                fn and(_ keep: Rhs) -> Output {
                    if keep {
                        return self
                    }
                    return 0
                }
            }

            impl Int with Not {
                alias Output = Bool

                fn not() -> Output {
                    return self == 0
                }
            }

            fn main() -> Int {
                let a = 40 & true
                let b = 7 & false
                let c = (2 & !0) & !b
                return a + b + c
            }
            ";
        assert_eq!(run(src), 42);
    }

    #[test]
    fn operators_work_with_inferred_aliases() {
        // `Rhs` and `Output` are inferred from `and`, so `Int & Bool` is an
        // `Int`.
        let src = "
            impl Int with And {
                fn and(_ keep: Bool) -> Int {
                    if keep {
                        return self
                    }
                    return 0
                }
            }

            fn main() -> Int {
                return (40 & true) + (7 & false) + (2 & !false)
            }
            ";
        assert_eq!(run(src), 42);
    }

    #[test]
    fn equality_operators_call_equal() {
        // `Point` uses the default `isNotEqual`, and `Loose` implements its
        // own, which is only `true` if they're far apart.
        let src = "
            group Point {
                x: Int
            }

            impl Point with Equate {
                fn isEqual(to rhs: Self) -> Bool {
                    return self.x == rhs.x
                }
            }

            impl Point {
                static fn at(_ x: Int) -> Self {
                    return Self { x: x }
                }
            }

            group Loose {
                x: Int
            }

            impl Loose with Equate {
                fn isEqual(to rhs: Self) -> Bool {
                    return self.x == rhs.x
                }

                fn isNotEqual(to rhs: Self) -> Bool {
                    return self.x - rhs.x > 10 | rhs.x - self.x > 10
                }
            }

            impl Loose {
                static fn at(_ x: Int) -> Self {
                    return Self { x: x }
                }
            }

            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let a = bit(Point.at(1) == Point.at(1), at: 1)
                let b = bit(Point.at(1) != Point.at(2), at: 2)
                let c = bit(Point.at(1) != Point.at(1), at: 4)
                let d = bit(Loose.at(1) != Loose.at(2), at: 8)
                let e = bit(Loose.at(1) != Loose.at(20), at: 16)
                let byte: IntU8 = 200
                let f = bit(200 == byte & byte != 0, at: 32)
                return a + b + c + d + e + f
            }
            ";
        assert_eq!(run(src), 51);
    }

    #[test]
    fn arithmetic_and_ordering_operators_call_their_traits() {
        let src = "
            group Money {
                cents: Int
            }

            impl Money {
                static fn of(cents: Int) -> Self {
                    return Self { cents: cents }
                }
            }

            impl Money with Add {
                fn add(_ rhs: Self) -> Self {
                    return Money.of(cents: self.cents + rhs.cents)
                }
            }

            impl Money with Divide {
                fn divide(by rhs: Int) -> Self {
                    return Money.of(cents: self.cents.idiv(rhs))
                }
            }

            impl Money with Remainder {
                fn remainder(by rhs: Int) -> Self {
                    return Money.of(cents: self.cents % rhs)
                }
            }

            impl Money with Compare {
                fn compare(to rhs: Self) -> Comparison {
                    return self.cents.compare(to: rhs.cents)
                }
            }

            fn main() -> Int {
                let total = (Money.of(cents: 30) + Money.of(cents: 254)) / 2 % 100
                if total > Money.of(cents: 41) {
                    return total.cents
                }
                return 0
            }
            ";
        assert_eq!(run(src), 42);
    }

    #[test]
    fn primitive_operators_are_single_instructions() {
        // Each operator is built in place as one instruction, rather than as
        // a call to the primitive that implements it.
        let src = "
            fn equal(_ a: IntU8, _ b: IntU8) -> Bool {
                return a == b
            }
            fn notEqual(_ a: Int, _ b: Int) -> Bool {
                return a != b
            }
            fn bools(_ a: Bool, _ b: Bool) -> Bool {
                return !(a & b) | a == b | a != b
            }
            fn main() -> Int {
                return 0
            }
            ";
        let context = Context::create();
        let module = compile_files(&context, &machine(), &[("/main", src)]);
        let body = |name: &str| {
            module
                .get_function(&format!("/main::{name}"))
                .expect("the function should be compiled")
                .print_to_string()
                .to_string()
        };
        let equal = body("equal");
        assert!(equal.contains("icmp eq i8"), "{equal}");
        let not_equal = body("notEqual");
        assert!(not_equal.contains("icmp ne i64"), "{not_equal}");
        let bools = body("bools");
        for instruction in ["and i1", "xor i1", "or i1", "icmp eq i1", "icmp ne i1"] {
            assert!(bools.contains(instruction), "{instruction}: {bools}");
        }
        for body in [equal, not_equal, bools] {
            assert!(!body.contains("call"), "{body}");
        }
    }

    #[test]
    fn changed_copies_of_groups_only_write_what_changed() {
        let src = "
            group User {
                age: Int
                isAdmin: Bool
            }

            impl User {
                fn revokeAdmin() -> User {
                    return Self { age: self.age, isAdmin: false }
                }
            }

            fn main() -> Int {
                return 0
            }
            ";
        let context = Context::create();
        let machine = machine();
        let module = compile_files(&context, &machine, &[("/main", src)]);

        // Optimising would fold away any `User` that Atom keeps, so this adds
        // a function that does `user = user.revokeAdmin()` to a `User` that it
        // only has a pointer to.
        let user = module
            .get_struct_type("/main::User")
            .expect("should declare the group");
        let revoke_admin = module
            .get_function("/main::User.revokeAdmin")
            .expect("should compile the method");
        let pointer = context.ptr_type(AddressSpace::default());
        let fn_type = context.void_type().fn_type(&[pointer.into()], false);
        let revoke = module.add_function("revoke", fn_type, None);
        let build = || -> Result<(), BuilderError> {
            let builder = context.create_builder();
            builder.position_at_end(context.append_basic_block(revoke, "entry"));
            let slot = revoke
                .get_nth_param(0)
                .expect("should take a pointer")
                .into_pointer_value();
            let value = builder.build_load(user, slot, "")?;
            let value = builder
                .build_call(revoke_admin, &[value.into()], "")?
                .try_as_basic_value()
                .basic()
                .expect("should return a `User`");
            builder.build_store(slot, value)?;
            builder.build_return(None)?;
            Ok(())
        };
        build().expect("should build the function");
        optimize(&module, &machine).expect("should optimise");

        // The method is inlined, and the `User` that's stored is the one that
        // was loaded with only `isAdmin` changed, so `age` is never read.
        let body = revoke.print_to_string().to_string();
        assert!(!body.contains("call"), "{body}");
        assert!(!body.contains("extractvalue"), "{body}");
        assert_eq!(body.matches("insertvalue").count(), 1, "{body}");
        assert!(body.contains(", i1 false, 1"), "{body}");

        // So the machine code only stores `false` into `isAdmin`'s byte.
        let assembly = machine
            .write_to_memory_buffer(&module, FileType::Assembly)
            .expect("should write assembly");
        let assembly = String::from_utf8_lossy(assembly.as_slice());
        let instructions: Vec<_> = assembly
            .lines()
            .skip_while(|line| !matches!(*line, "revoke:" | "_revoke:"))
            .skip(1)
            .take_while(|line| !line.contains(".cfi_endproc") && !line.contains("End function"))
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with(['.', ';', '#']))
            .collect();
        #[cfg(target_arch = "aarch64")]
        assert_eq!(instructions, ["strb\twzr, [x0, #8]", "ret"], "{assembly}");
        #[cfg(target_arch = "x86_64")]
        assert_eq!(instructions, ["movb\t$0, 8(%rdi)", "retq"], "{assembly}");
        #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
        assert!(!instructions.is_empty(), "{assembly}");
    }

    #[test]
    fn tuples_are_built_and_read() {
        let src = "
            group Line {
                start: (x: Int, y: Int)
                end: (x: Int, y: Int)
            }

            impl Line {
                static fn from(_ start: (x: Int, y: Int), to end: (x: Int, y: Int)) -> Self {
                    return Self { start: start, end: end }
                }
            }

            fn swapped(_ point: (at x: Int, y: Int)) -> (at x: Int, y: Int) {
                return (at: point.y, y: point.x)
            }

            fn main() -> Int {
                let point = swapped((at: 3, y: 40))
                let line = Line.from((x: 1, y: 2), to: (x: 10, y: 20))
                let single: (_ only: Int) = (100)
                let unit = ()
                return point.x + point.y + line.end.y - line.start.x + single.only
            }
            ";
        assert_eq!(run(src), 162);
    }

    #[test]
    fn matches_run_the_first_matching_arm() {
        // Each `describe` returns which arm matched, and the values it bound.
        let src = "
            choice Inner {
                circle: Int
                empty: Unit
            }

            choice Shape {
                circle: Int
                pair: (left: Inner, right: Int)
                empty: Unit
            }

            fn describe(_ point: (x: Int, y: Bool)) -> Int {
                match point {
                    (x: 0, y: true) => {
                        return 1
                    }
                    (x: let x, y: true) => {
                        return x
                    }
                    (x: -1, y: _) => {
                        return 3
                    }
                    _ => {
                        return 4
                    }
                }
            }

            fn size(of shape: Shape) -> Int {
                match shape {
                    Shape.circle.new(0) => {
                        return 100
                    }
                    Shape.circle.new(let radius) => {
                        return radius
                    }
                    Shape.pair.new((left: Inner.circle.new(let r), right: let n)) => {
                        return r * n
                    }
                    Shape.pair.new((left: _, right: _)) => {
                        return 7
                    }
                    Shape.empty.new(()) => {
                        return 0
                    }
                }
            }

            fn count(_ n: IntU8) -> Int {
                match n {
                    255 => {
                        return 1
                    }
                    let other => {
                        match other == 0 {
                            true => {
                                return 2
                            }
                            false => {
                                return 3
                            }
                        }
                    }
                }
            }

            fn main() -> Int {
                // 1 + 20 + 3 + 4 = 28
                let a = describe((x: 0, y: true)) + describe((x: 20, y: true))
                let b = describe((x: -1, y: false)) + describe((x: 5, y: false))
                // 100 + 9 + 30 + 7 + 0 = 146
                let c = size(of: Shape.circle.new(0)) + size(of: Shape.circle.new(9))
                let d = size(of: Shape.pair.new((left: Inner.circle.new(6), right: 5)))
                let e = size(of: Shape.pair.new((left: Inner.empty.new(()), right: 5))) + size(of: Shape.empty.new(()))
                // 1 + 2 + 3 = 6
                let f = count(255) + count(0) + count(9)
                return a + b + c + d + e + f
            }
            ";
        assert_eq!(run(src), 180);
    }

    #[test]
    fn destructuring_declares_constants() {
        let src = "
            fn split(_ n: Int) -> (tens: Int, ones: Int) {
                return (tens: n.idiv(10), ones: n - n.idiv(10) * 10)
            }

            fn main() -> Int {
                let x = 3
                let y = 5
                (let a, let b) = (y, x)
                (tens: let tens, ones: _) = split(47)
                (_, (inner: let c)) = (x, (inner: 100))
                // 5 * 1000 + 3 * 100 + 4 * 10 + 100
                return a * 1000 + b * 100 + tens * 10 + c
            }
            ";
        assert_eq!(run(src), 5440);
    }

    #[test]
    fn generic_types_are_compiled_for_each_use() {
        let src = "
            choice Optional<T> {
                none: Unit
                some: T
            }

            group Box<T> {
                value: T
            }

            impl Box {
                static fn of(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }

                consuming fn get() -> Self.T {
                    return self.value
                }

                consuming fn maybe() -> Optional<Self.T> {
                    return Optional.some.new(self.value)
                }
            }

            group Pair<A, B> {
                first: A
                second: B
            }

            impl Pair {
                static fn of(_ first: consuming Self.A, _ second: consuming Self.B) -> Self {
                    return Self { first: first, second: second }
                }
            }

            fn unwrap(_ value: Optional<Int>, or fallback: Int) -> Int {
                match value {
                    Optional.some.new(let found) => {
                        return found
                    }
                    Optional.none.new(_) => {
                        return fallback
                    }
                }
            }

            fn main() -> Int {
                let a: Optional<Int> = Optional.some.new(40)
                let b = Optional<Int>.none.new(())
                let boxed: Box<Bool> = Box.of(true)
                let count = Box<Int>.of(1).get()
                let pair = Pair<Int, Box<Bool>>.of(100, boxed)
                let flag = pair.second.get()
                var total = unwrap(a, or: 0) + unwrap(b, or: 1) + count
                if flag {
                    total = total + pair.first
                }
                return total + unwrap(Box<Int>.of(1000).maybe(), or: 0)
            }
            ";
        assert_eq!(run(src), 1142);
    }

    #[test]
    fn values_implementing_call_can_be_called() {
        let src = "
            group Adder {
                base: Int
            }

            impl Adder with Call {
                fn call(input: (a: Int, b: Int)) -> Int {
                    return self.base + input.a + input.b
                }
            }

            impl Adder {
                static fn from(_ base: Int) -> Self {
                    return Self { base: base }
                }
            }

            group Scale {
                by: Int
            }

            impl Scale with Call {
                fn call(input: (_ value: Int)) -> Int {
                    return input.value * self.by
                }
            }

            group Tools {
                adder: Adder
                scale: Scale
            }

            impl Tools {
                static fn new() -> Self {
                    return Self { adder: Adder.from(100), scale: Scale.by(10) }
                }
            }

            impl Scale {
                static fn by(_ by: Int) -> Self {
                    return Self { by: by }
                }
            }

            fn main() -> Int {
                let adder = Adder.from(1000)
                let tools = Tools.new()
                // 1000 + 3 + 5, then 100 + 1 + 2, then 4 * 10
                let a = adder(a: 3, b: 5)
                let b = tools.adder(a: 1, b: 2)
                let c = tools.scale(4)
                return a + b + c + adder.call(input: (a: 0, b: 0))
            }
            ";
        assert_eq!(run(src), 2151);
    }

    #[test]
    fn functions_can_be_used_as_values() {
        let src = "
            fn add(a: Int, b: Int) -> Int {
                return a + b
            }

            fn negate(_ value: Int) -> Int {
                return -value
            }

            fn scale(_ value: Int, by factor: Int) -> Int {
                return value * factor
            }

            fn same(to value: Int) -> Int {
                return value
            }

            fn sum(_ pair: (a: Int, b: Int)) -> Int {
                return pair.a + pair.b
            }

            fn ten() -> Int {
                return 10
            }

            fn main() -> Int {
                let a = add
                let b = negate
                let c = scale
                let d = same
                let e = sum
                let f = ten
                return a(a: 1, b: 2) + b(3) + c(4, by: 5) + d(to: 6) + e((a: 7, b: 8)) + f()
            }
            ";
        // 3 - 3 + 20 + 6 + 15 + 10
        assert_eq!(run(src), 51);
    }

    #[test]
    fn calling_a_function_is_the_same_as_using_call() {
        let src = "
            fn add(a: Int, b: Int) -> Int {
                return a + b
            }

            fn negate(_ value: Int) -> Int {
                return -value
            }

            fn main() -> Int {
                let pair = (a: 30, b: 12)
                let sums = add(a: 100, b: 1) + add.call(input: (a: 200, b: 2)) + add.call(input: pair)
                return sums + negate(1) + negate.call(input: (2))
            }
            ";
        // 101 + 202 + 42 - 1 - 2
        assert_eq!(run(src), 342);
    }

    #[test]
    fn raw_pointers_offset_by_bytes() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn inc(_ value: Int) -> Int {
                return value + 1
            }

            fn main() -> Int {
                let start = inc.pointer
                let ahead = start.offset(by: 8)
                let behind = start.offset(by: -8)
                let a = bit(ahead.address - start.address == 8, at: 1)
                let b = bit(start.address - behind.address == 8, at: 2)
                let c = bit(start.offset(by: 0).address == start.address, at: 4)
                let d = bit(ahead.offset(by: -8).address == start.address, at: 8)
                let e = bit(start.offset(by: -1).address + 1 == start.address, at: 16)
                return a + b + c + d + e
            }
            ";
        assert_eq!(run(src), 31);
    }

    #[test]
    fn raw_pointers_offset_past_either_end_of_memory_trap() {
        let src = "
            fn inc(_ value: Int) -> Int {
                return value + 1
            }

            fn main() -> Int {
                let start = inc.pointer
                let toZero = IntS.new(start.address)!!
                let zero = start.offset(by: -toZero)
                let below = zero.offset(by: -1)
                return 0
            }
            ";
        assert!(traps("offset_below_zero", src));

        // Twice the largest `IntS` on a 64-bit computer is past the end of
        // memory from any address but 0 and 1.
        let src = "
            fn inc(_ value: Int) -> Int {
                return value + 1
            }

            fn main() -> Int {
                let largest: IntS = 9223372036854775807
                let start = inc.pointer
                let past = start.offset(by: largest).offset(by: largest)
                return 0
            }
            ";
        assert!(traps("offset_past_the_end", src));

        // Going to 0 itself is fine.
        let src = "
            fn inc(_ value: Int) -> Int {
                return value + 1
            }

            fn main() -> Int {
                let start = inc.pointer
                let toZero = IntS.new(start.address)!!
                if start.offset(by: -toZero).address == 0 {
                    return 3
                }
                return 0
            }
            ";
        assert_eq!(run(src), 3);
    }

    #[test]
    fn pointers_read_what_was_last_written_to_allocated_memory() {
        let src = "
            fn main() -> Int {
                let numbers = MutablePointer<Int>.allocate(count: 3)
                numbers.write(1)
                numbers.offset(by: 1).write(7)
                numbers.offset(by: 2).write(11)
                numbers.write(5)
                let last = numbers.offset(by: 2)
                let total = numbers.read() * 100 + last.offset(by: -1).read() * 10 + last.read()
                numbers.deallocate()
                return total
            }
            ";
        assert_eq!(run(src), 581);
    }

    #[test]
    fn pointers_keep_values_of_every_type_apart_from_their_neighbours() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            group Scattered {
                first: IntU8
                wide: IntS64
                last: IntU8
            }

            impl Scattered {
                static fn new(first: IntU8, wide: IntS64, last: IntU8) -> Scattered {
                    return Self { first: first, wide: wide, last: last }
                }
            }

            fn main() -> Int {
                let bytes = MutablePointer<IntU8>.allocate(count: 2)
                bytes.write(200)
                bytes.offset(by: 1).write(7)

                let flags = MutablePointer<Bool>.allocate(count: 2)
                flags.write(true)
                flags.offset(by: 1).write(false)

                let groups = MutablePointer<Scattered>.allocate(count: 2)
                groups.write(Scattered.new(first: 1, wide: -2, last: 3))
                groups.offset(by: 1).write(Scattered.new(first: 4, wide: 5, last: 6))
                let first = groups.read()
                let second = groups.offset(by: 1).read()

                let options = MutablePointer<Option<IntS32>>.allocate(count: 2)
                options.write(Option<IntS32>.some.new(9))
                options.offset(by: 1).write(Option<IntS32>.none.new())

                let a = bit(bytes.read() == 200, at: 1)
                let b = bit(bytes.offset(by: 1).read() == 7, at: 2)
                let c = bit(flags.read() & !flags.offset(by: 1).read(), at: 4)
                let d = bit(first.first == 1 & first.wide == -2 & first.last == 3, at: 8)
                let e = bit(second.first == 4 & second.wide == 5 & second.last == 6, at: 16)
                let f = bit(options.read() == Option<IntS32>.some.new(9), at: 32)
                let g = bit(options.offset(by: 1).read() == Option<IntS32>.none.new(), at: 64)
                bytes.deallocate()
                flags.deallocate()
                groups.deallocate()
                options.deallocate()
                return a + b + c + d + e + f + g
            }
            ";
        assert_eq!(run(src), 127);
    }

    #[test]
    fn memory_can_be_allocated_for_values_that_take_up_no_space() {
        let src = "
            fn main() -> Int {
                let units = MutablePointer<Unit>.allocate(count: 3)
                units.offset(by: 2).write(())
                let unit: Unit = units.offset(by: 2).read()
                let empty = MutableRawPointer.allocate(bytes: 0)
                let allocated = empty.address != 0
                units.deallocate()
                empty.deallocate()
                if allocated {
                    return 1
                }
                return 0
            }
            ";
        assert_eq!(run(src), 1);
    }

    #[test]
    fn allocated_memory_is_aligned_for_any_type() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn isAligned(_ pointer: RawPointer) -> Bool {
                let alignment = MemoryLayout<IntS64>.alignment()
                return pointer.address .& (alignment - 1) == 0
            }

            fn main() -> Int {
                let one = MutableRawPointer.allocate(bytes: 1)
                let three = MutableRawPointer.allocate(bytes: 3)
                let many = MutableRawPointer.allocate(bytes: 100)
                let a = bit(isAligned(RawPointer.new(one)), at: 1)
                let b = bit(isAligned(RawPointer.new(three)), at: 2)
                let c = bit(isAligned(RawPointer.new(many)), at: 4)
                one.deallocate()
                three.deallocate()
                many.deallocate()
                return a + b + c
            }
            ";
        assert_eq!(run(src), 7);
    }

    #[test]
    fn generic_types_can_hold_their_values_in_allocated_memory() {
        let src = "
            group Pair<Element> {
                items: MutablePointer<Element>
            }

            impl Pair {
                static fn of(
                    _ first: consuming Self.Element,
                    and second: consuming Self.Element,
                ) -> Self {
                    let items = MutablePointer<Self.Element>.allocate(count: 2)
                    items.write(first)
                    items.offset(by: 1).write(second)
                    return Self { items: items }
                }

                fn second() -> Self.Element {
                    return self.items.offset(by: 1).read()
                }

                consuming fn deallocate() {
                    self.items.deallocate()
                }
            }

            fn main() -> Int {
                let ints = Pair<Int>.of(3, and: 4)
                let bytes = Pair<IntU8>.of(5, and: 6)
                let total = ints.second() * 10 + Int.new(bytes.second())
                ints.deallocate()
                bytes.deallocate()
                return total
            }
            ";
        assert_eq!(run(src), 46);
    }

    #[test]
    fn executables_allocate_memory_with_libc() {
        let src = "
            fn main() -> Int {
                let numbers = MutablePointer<Int>.allocate(count: 2)
                numbers.write(20)
                numbers.offset(by: 1).write(22)
                let total = numbers.read() + numbers.offset(by: 1).read()
                numbers.deallocate()
                return total
            }
            ";
        let status = run_executable("allocates", src);
        assert_eq!(status.code(), Some(42));
    }

    #[test]
    fn reallocated_memory_keeps_what_it_held() {
        let src = "
            fn main() -> Int {
                let small = MutablePointer<Int>.allocate(count: 2)
                small.write(3)
                small.offset(by: 1).write(4)
                // Growing this much is likely to move it.
                let large = small.reallocate(count: 1000)
                large.offset(by: 999).write(5)
                let grown = large.read() * 100 + large.offset(by: 1).read() * 10 + large.offset(by: 999).read()
                let shrunk = large.reallocate(count: 1)
                let kept = shrunk.read()
                let empty = shrunk.reallocate(count: 0)
                empty.deallocate()
                return kept * 1000 + grown
            }
            ";
        assert_eq!(run(src), 3345);
    }

    #[test]
    fn zeroed_memory_reads_as_zero() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                // Memory that's just been deallocated is likely to be
                // allocated again for the same size, so zeroed memory can't
                // just happen to be 0. It's 8 KiB, since some allocators, such
                // as macOS's, clear smaller memory when it's deallocated.
                let used = MutablePointer<Int>.allocate(count: 1024)
                used.offset(by: 512).write(-1)
                used.offset(by: 1023).write(-1)
                used.deallocate()

                let numbers = MutablePointer<Int>.allocateZeroed(count: 1024)
                let flags = MutablePointer<Bool>.allocateZeroed(count: 2)
                let tuples = MutablePointer<(count: IntU16, ready: Bool)>.allocateZeroed(count: 3)
                let tuple = tuples.offset(by: 2).read()
                let empty = MutableRawPointer.allocateZeroed(bytes: 0)

                let a = bit(numbers.offset(by: 512).read() == 0 & numbers.offset(by: 1023).read() == 0, at: 1)
                let b = bit(!flags.read() & !flags.offset(by: 1).read(), at: 2)
                let c = bit(tuple.count == 0 & !tuple.ready, at: 4)
                let d = bit(empty.address != 0, at: 8)
                numbers.deallocate()
                flags.deallocate()
                tuples.deallocate()
                empty.deallocate()
                return a + b + c + d
            }
            ";
        assert_eq!(run(src), 15);
    }

    #[test]
    fn allocating_more_memory_than_there_is_traps() {
        // 2^62 bytes is far more than any 64-bit computer has, and 2^62
        // `Int`s take up more bytes than an `IntU` can hold.
        let huge = "4611686018427387904";
        let allocations = [
            (
                "allocate_too_much",
                format!("MutableRawPointer.allocate(bytes: {huge})"),
            ),
            (
                "allocate_too_many",
                format!("MutablePointer<Int>.allocate(count: {huge})"),
            ),
            (
                "allocate_zeroed_too_much",
                format!("MutableRawPointer.allocateZeroed(bytes: {huge})"),
            ),
            (
                "allocate_zeroed_too_many",
                format!("MutablePointer<Int>.allocateZeroed(count: {huge})"),
            ),
            (
                "reallocate_too_much",
                format!("MutableRawPointer.allocate(bytes: 8).reallocate(bytes: {huge})"),
            ),
            (
                "reallocate_too_many",
                format!("MutablePointer<Int>.allocate(count: 1).reallocate(count: {huge})"),
            ),
        ];
        for (name, allocation) in allocations {
            let src = format!(
                "
                fn main() -> Int {{
                    let huge = {allocation}
                    return 0
                }}
                "
            );
            assert!(traps(name, &src), "`{allocation}` should trap");
        }
    }

    #[test]
    fn pointers_copy_values_to_memory_that_overlaps() {
        let src = "
            fn digit(of digits: Pointer<IntU8>, at index: Int) -> Int {
                return Int.new(digits.offset(by: index).read())
            }

            fn main() -> Int {
                let digits = MutablePointer<IntU8>.allocate(count: 5)
                digits.write(1)
                digits.offset(by: 1).write(2)
                digits.offset(by: 2).write(3)
                digits.offset(by: 3).write(4)
                digits.offset(by: 4).write(5)
                // Forwards onto the values being copied, then backwards.
                digits.copy(count: 3, to: digits.offset(by: 1))
                digits.offset(by: 2).copy(count: 3, to: digits)
                // Only reading them needs a pointer that can't change them.
                let read = Pointer.new(digits)
                let high = digit(of: read, at: 0) * 10000 + digit(of: read, at: 1) * 1000
                let low = digit(of: read, at: 2) * 100 + digit(of: read, at: 3) * 10
                let total = high + low + digit(of: read, at: 4)
                digits.deallocate()
                return total
            }
            ";
        assert_eq!(run(src), 23535);
    }

    #[test]
    fn pointers_that_only_read_copy_to_ones_that_write() {
        let src = "
            fn main() -> Int {
                let source = MutablePointer<Int>.allocate(count: 2)
                source.write(4)
                source.offset(by: 1).write(2)
                let destination = MutablePointer<Int>.allocate(count: 2)
                Pointer.new(source).copy(count: 2, to: destination)
                let read = Pointer.new(destination)
                let total = read.read() * 10 + read.offset(by: 1).read()
                source.deallocate()
                destination.deallocate()
                return total
            }
            ";
        assert_eq!(run(src), 42);
    }

    #[test]
    fn lists_grow_as_elements_are_appended() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            // Appends ten times each number from `start` up to `end`.
            fn fill(_ numbers: consuming List<IntU>, from start: IntU, to end: IntU) -> List<IntU> {
                if start < end {
                    return fill(numbers.append(start * 10), from: start + 1, to: end)
                }
                return numbers
            }

            // Whether each element from `index` on is ten times its index.
            fn holdsTens(_ numbers: List<IntU>, from index: IntU) -> Bool {
                if index == numbers.count {
                    return true
                }
                if numbers.element(at: index)!! != index * 10 {
                    return false
                }
                return holdsTens(numbers, from: index + 1)
            }

            fn main() -> Int {
                let empty = List<IntU>.new()
                let a = bit(empty.isEmpty() & empty.count == 0, at: 1)
                // Enough to run out of room several times.
                let numbers = fill(empty, from: 0, to: 50)
                let b = bit(numbers.count == 50 & !numbers.isEmpty(), at: 2)
                let c = bit(holdsTens(numbers, from: 0), at: 4)
                let d = bit(numbers.first()!! == 0 & numbers.last()!! == 490, at: 8)
                let e = bit(numbers.element(at: 50) == Option<IntU>.none.new(), at: 16)
                return a + b + c + d + e
            }
            ";
        assert_eq!(run(src), 31);
    }

    /// Atom source for `fn number(from digits: List<Int>) -> Int`, which
    /// gives a list's elements as the digits of a number.
    const LIST_NUMBER: &str = "
        fn number(from digits: List<Int>) -> Int {
            return leading(digits.count, of: digits)
        }

        // The first `count` elements of `digits`, as the digits of a number.
        fn leading(_ count: IntU, of digits: List<Int>) -> Int {
            if count == 0 {
                return 0
            }
            let last = digits.element(at: count - 1)!!
            return leading(count - 1, of: digits) * 10 + last
        }
        ";

    #[test]
    fn lists_insert_elements_at_any_index_up_to_their_count() {
        let src = "
            fn main() -> Int {
                let digits = List<Int>.new()
                require digits.insert(2, at: 0) => .changed.new(let one) else {
                    return 0
                }
                require one.insert(5, at: 1) => .changed.new(let two) else {
                    return 0
                }
                require two.insert(1, at: 0) => .changed.new(let three) else {
                    return 0
                }
                require three.insert(4, at: 2) => .changed.new(let four) else {
                    return 0
                }
                // It's full, so this needs more room.
                require four.insert(3, at: 2) => .changed.new(let five) else {
                    return 0
                }
                require five.insert(6, at: 5) => .changed.new(let six) else {
                    return 0
                }
                // Past the end, so the list stays the same, and gives back
                // the element.
                require six.insert(9, at: 7) => .same.new((list: let all, inserting: let nine)) else {
                    return 0
                }
                let total = number(from: all)
                if nine == 9 {
                    return total
                }
                return 0
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 123456);
    }

    #[test]
    fn lists_remove_elements_at_any_index_before_their_count() {
        let src = "
            fn main() -> Int {
                let digits = List<Int>.new().append(1).append(2).append(3).append(4).append(5)
                require digits.append(6).remove(at: 0) => .changed.new((list: let first, removed: let one)) else {
                    return 0
                }
                require first.remove(at: 2) => .changed.new((list: let second, removed: let four)) else {
                    return 0
                }
                require second.remove(at: 3) => .changed.new((list: let third, removed: let six)) else {
                    return 0
                }
                // There's nothing at 3 any more, so the list stays the same.
                require third.remove(at: 3) => .same.new(let fourth) else {
                    return 0
                }
                require fourth.removeLast() => .changed.new((list: let rest, removed: let five)) else {
                    return 0
                }
                require List<Int>.new().removeLast() => .same.new(let empty) else {
                    return 0
                }
                let none = Option<Int>.none.new()
                let removed = one == 1 & four == 4 & six == 6 & five == 5
                let nothing = empty.first() == none & empty.last() == none
                let total = number(from: rest)
                if removed & nothing {
                    return total
                }
                return 0
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 23);
    }

    #[test]
    fn lists_replace_elements_and_remove_them_all() {
        let src = "
            fn main() -> Int {
                let digits = List<Int>.new().append(1).append(2).append(3)
                let none = Option<Int>.none.new()
                require digits.replace(at: 1, with: 7) => .changed.new((list: let changed, replaced: let two)) else {
                    return 0
                }
                // Past the end, so the list stays the same, and gives back
                // the element.
                require changed.replace(at: 3, with: 9) => .same.new((list: let unchanged, replacing: let nine)) else {
                    return 0
                }
                let a = two == 2
                let b = nine == 9
                let before = number(from: unchanged)
                let emptied = unchanged.removeAll()
                let c = emptied.isEmpty() & emptied.first() == none
                let refilled = emptied.append(4).append(5)
                let after = number(from: refilled)
                if a & b & c {
                    return before * 100 + after
                }
                return 0
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 17345);
    }

    #[test]
    fn list_changes_assumed_to_happen_chain() {
        let src = "
            fn main() -> Int {
                let digits = List<Int>.new().append(1).append(3).insert(2, at: 1)!!
                let changed = digits.replace(at: 0, with: 4)!!.remove(at: 2)!!
                let chained = changed.append(3).insert(5, at: 0)!!.remove(at: 3)!!
                let total = number(from: chained)
                return total
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 542);
    }

    #[test]
    fn list_changes_chain_over_several_lines() {
        let src = "
            fn main() -> Int {
                var list = List.new([1, 2, 3])
                  .append(4)
                  .remove(at: 2)!!
                  .append(5)
                return number(from: list)
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 1245);
    }

    #[test]
    fn list_changes_assumed_to_happen_drop_what_is_left() {
        // Elements replaced and removed are dropped, whether the list is
        // bound, assigned, returned or passed on, and what was part of the
        // list is still there when it's kept.
        let src = "
            impl List {
                consuming fn prepend(_ element: consuming Self.Element) -> Self {
                    return self.insert(element, at: 0)!!
                }
            }

            fn swapped(_ lists: consuming List<List<Int>>) -> List<List<Int>> {
                return lists.replace(at: 0, with: List<Int>.new().append(5))!!
            }

            fn main() -> Int {
                var all = lists()
                let inner = all.last()!!
                var index = 0
                loop {
                    if index == 6 {
                        break
                    }
                    all = all.insert(List<Int>.new().append(index), at: 0)!!.prepend(List<Int>.new())
                    index = index + 1
                }
                let inserted = all.insert(List<Int>.new(), at: 14)
                all = inserted!!
                let kept = inner.first()!!
                let count = all.insert(List<Int>.new(), at: 14)!!.count
                let still = inner.first()!!
                let removed = lists().remove(at: 0)!!
                let first = removed.first()!!.first()!!
                let taken = take(removed.append(List<Int>.new()))
                let other = swapped(lists())
                let five = other.first()!!.first()!!
                let left = take(other.remove(at: 1)!!)
                return IntS.new(count)!! * 100000 + kept * 10000 + still * 1000 + first * 100 + taken * 10 + five + left
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 1_622_226);
    }

    #[test]
    fn assuming_as_a_statement_drops_the_value() {
        let src = "
            fn made(_ ok: Bool) -> Option<List<Int>> {
                if ok {
                    return .some.new(List<Int>.new().append(1))
                }
                return .none.new()
            }

            fn main() -> Int {
                made(true)!!
                let option = made(true)
                option!!
                let count = IntS.new(option!!.count)!!
                CHECK
                return count + 2
            }
            ";
        assert_eq!(run(&src.replace("CHECK", "")), 3);
        let failing = src.replace("CHECK", "made(false)!!");
        assert_eq!(run_executable("assume_statement", &failing).code(), Some(1));
    }

    #[test]
    fn types_can_implement_assume() {
        let src = "
            choice Parsed<Value> {
                failed: Int
                parsed: Value
            }

            impl Parsed with Assume {
                fn assumeOk() -> borrowing Self.Value {
                    match self {
                        .failed.new(_) => {
                            exit()
                        }
                        .parsed.new(let value) => {
                            return value
                        }
                    }
                }
            }

            group Holder<T> {
                value: T
            }

            impl Holder {
                static fn new(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }
            }

            impl Holder where Self.T == some Assume<Ok = Int> {
                fn doubled() -> Int {
                    return self.value!! * 2
                }
            }

            fn main() -> Int {
                let one = Parsed<Int>.parsed.new(1)!!
                let lists = Parsed<List<Int>>.parsed.new(List<Int>.new().append(7))
                let seven = lists!!.first()!!
                let four = Holder.new(Parsed<Int>.parsed.new(2)).doubled()
                let six = Holder.new(Option.some.new(3)).doubled()
                return one * 1000 + seven * 100 + four * 10 + six
            }
            ";
        assert_eq!(run(src), 1746);
    }

    #[test]
    fn list_changes_assumed_to_happen_exit_when_they_do_not() {
        // Each index is past the end, so the list stays the same.
        for (name, change) in [
            ("assume_inserted", "insert(2, at: 2)!!"),
            ("assume_replaced", "replace(at: 1, with: 2)!!"),
            ("assume_removed", "remove(at: 1)!!"),
        ] {
            let src = format!(
                "
                fn main() -> Int {{
                    let list = List<Int>.new().append(1).{change}
                    let count = list.count
                    return IntS.new(count)!!
                }}
                "
            );
            assert_eq!(
                run_executable(name, &src).code(),
                Some(1),
                "{name} should exit"
            );
        }
    }

    #[test]
    fn cloned_lists_have_elements_of_their_own() {
        let src = "
            fn main() -> Int {
                let digits = List<Int>.new().append(1).append(2)
                let copy = digits.clone()
                // Enough to need more room, which only the original gets.
                let longer = digits.append(3).append(4).append(5)
                require copy.replace(at: 0, with: 9) => .changed.new((list: let changed, replaced: _)) else {
                    return 0
                }
                let total = number(from: longer) * 100 + number(from: changed)
                return total
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 1234592);
    }

    #[test]
    fn lists_hold_elements_of_any_type() {
        // Each check is one bit of the result.
        let src = "
            fn bit(_ value: Bool, at place: Int) -> Int {
                if value {
                    return place
                }
                return 0
            }

            fn main() -> Int {
                let digits = List<IntU8>.new().append(1).append(2).append(3)
                require digits.insert(9, at: 1) => .changed.new(let bytes) else {
                    return 0
                }
                require bytes.remove(at: 0) => .changed.new((list: let fewerBytes, removed: let removed)) else {
                    return 0
                }

                let pairs = List<(small: IntU8, wide: IntS64)>.new().append((small: 1, wide: -1))
                let two = pairs.append((small: 3, wide: -3))
                require two.insert((small: 2, wide: -2), at: 1) => .changed.new(let three) else {
                    return 0
                }
                require three.remove(at: 1) => .changed.new((list: let fewerPairs, removed: let middle)) else {
                    return 0
                }
                let last = fewerPairs.last()!!

                let units = List<Unit>.new().append(()).append(())
                require units.removeLast() => .changed.new((list: let unit, removed: _)) else {
                    return 0
                }

                let a = bit(removed == 1 & fewerBytes.count == 3, at: 1)
                let b = bit(fewerBytes.first()!! == 9 & fewerBytes.last()!! == 3, at: 2)
                let c = bit(middle.small == 2 & middle.wide == -2, at: 4)
                let d = bit(last.small == 3 & last.wide == -3 & fewerPairs.count == 2, at: 8)
                let e = bit(unit.count == 1, at: 16)
                return a + b + c + d + e
            }
            ";
        assert_eq!(run(src), 31);
    }

    #[test]
    fn lists_can_hold_lists() {
        // Reading an element, or naming it with `let`, only borrows the list,
        // which can still be changed afterwards, keeping what the named
        // element holds itself. Taking out a list that isn't the last one
        // keeps the others, and taking the last one consumes them.
        let src = "
            fn main() -> Int {
                var lists = List<List<Int>>.new()
                lists = lists.append(List<Int>.new().append(1).append(2))
                let two = lists.element(at: 0)!!.element(at: 1)!!
                let inner = lists.first()!!
                lists = lists.append(List<Int>.new().append(3).append(two + 2))
                let counted = inner.count + lists.last()!!.count == 4
                require lists.remove(at: 0) => .changed.new((list: let rest, removed: let first)) else {
                    return 0
                }
                let last = rest.last()!!
                let total = number(from: first) * 100 + number(from: last)
                let none = Option<List<Int>>.none.tag()
                let empty = ChoiceTag.new(List<List<Int>>.new().first()) == none
                let afterEnd = ChoiceTag.new(List<List<Int>>.new().element(at: 1)) == none
                if counted & empty & afterEnd {
                    return total
                }
                return 0
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 1234);
    }

    #[test]
    fn lists_keep_their_elements_when_removing_nothing() {
        let src = "
            fn main() -> Int {
                let lists = List<List<Int>>.new().append(List<Int>.new().append(4).append(2))
                let inner = lists.first()!!
                require lists.remove(at: 1) => .same.new(let same) else {
                    return 0
                }
                let total = inner.first()!! * 10 + inner.last()!!
                require same.removeLast() => .changed.new((list: let empty, removed: let removed)) else {
                    return 0
                }
                return total
            }
            ";
        assert_eq!(run(src), 42);
    }

    #[test]
    fn lists_keep_their_elements_when_they_grow() {
        // An element taken from a list is still there once the list grows,
        // even after it moves its elements to more memory, which happens on
        // adding the fifth.
        let src = "
            fn main() -> Int {
                var lists = List<List<Int>>.new().append(List<Int>.new().append(1).append(2))
                let inner = lists.first()!!
                lists = lists.append(List<Int>.new())
                lists = lists.insert(List<Int>.new(), at: 0)!!
                lists = lists.append(List<Int>.new()).append(List<Int>.new())
                if lists.count == 5 {
                    return inner.first()!! * 100 + number(from: inner)
                }
                return 0
            }
            ";
        assert_eq!(run(&format!("{src}{LIST_NUMBER}")), 112);
    }

    /// Lists of lists for testing dropping, along with functions that take
    /// them, each of which `run` checks is freed exactly once.
    const LISTS: &str = "
        fn lists() -> List<List<Int>> {
            return List<List<Int>>.new().append(List<Int>.new().append(1)).append(List<Int>.new().append(2))
        }

        fn take(_ lists: consuming List<List<Int>>) -> Int {
            return IntS.new(lists.count)!!
        }

        fn look(at lists: List<List<Int>>) -> Int {
            return IntS.new(lists.count)!!
        }
        ";

    #[test]
    fn arrays_give_their_elements() {
        let src = "
            fn sum(of array: Array<Int, 4>) -> Int {
                var total = 0
                var index: IntU = 0
                loop {
                    if array.element(at: index) => .some.new(let element) {
                        total = total * 10 + element
                    } else {
                        return total
                    }
                    index = index + 1
                }
            }

            fn main() -> Int {
                let array: Array<Int, 4> = [1, 2, 3, 4]
                if array.element(at: 4) => .some.new(_) {
                    return 1
                }
                if array.element(at: 18446744073709551615) => .some.new(_) {
                    return 2
                }
                let ends = array.first()!! * 10 + array.last()!!
                return sum(of: array) * 100 + ends + Int.new(array.count)!!
            }
            ";
        assert_eq!(run(src), 123418);
    }

    #[test]
    fn array_elements_can_take_their_type_from_later_ones() {
        let src = "
            fn next(_ list: consuming List<Int>) -> Option<List<Int>> {
                return .some.new(list.append(9))
            }

            fn main() -> Int {
                let byte: IntU8 = 3
                let bytes = [200, byte]
                let lists = List.new([.none.new(), .some.new(List.new([4])), next(List.new([5]))])
                require lists.first()!! => .none.new(_) else {
                    return 0
                }
                let middle = lists.element(at: 1)!!!!.first()!!
                let last = lists.last()!!!!.last()!!
                return Int.new(bytes.first()!!) * 100 + middle * 10 + last
            }
            ";
        assert_eq!(run(src), 20049);
    }

    #[test]
    fn arrays_can_have_no_elements() {
        let src = "
            fn main() -> Int {
                let array: Array<List<Int>, 0> = []
                require array.first() => .none.new(_) else {
                    return 1
                }
                require array.last() => .none.new(_) else {
                    return 2
                }
                match array.replace(at: 0, with: List<Int>.new().append(5)) {
                    .same.new((array: let same, replacing: let list)) => {
                        return list.first()!! * 10 + Int.new(same.count)!!
                    }
                    .changed.new(_) => {
                        return 3
                    }
                }
            }
            ";
        assert_eq!(run(src), 50);
    }

    #[test]
    fn replacing_in_an_array_gives_a_new_one() {
        let src = "
            fn digits(of array: Array<Int, 3>) -> Int {
                let first = array.element(at: 0)!!
                let second = array.element(at: 1)!!
                return first * 100 + second * 10 + array.element(at: 2)!!
            }

            fn main() -> Int {
                let array = [1, 2, 3]
                let changed = array.replace(at: 0, with: 4)!!.replace(at: 2, with: 6)!!
                var replaced = 0
                match array.replace(at: 1, with: 9) {
                    .same.new(_) => {
                        return 1
                    }
                    .changed.new((array: _, replaced: let old)) => {
                        replaced = old
                    }
                }
                match array.replace(at: 3, with: 9) {
                    .same.new((array: let same, replacing: let element)) => {
                        let both = digits(of: array) * 1000 + digits(of: changed)
                        return both + digits(of: same) + replaced + element
                    }
                    .changed.new(_) => {
                        return 2
                    }
                }
            }
            ";
        // 123426 + 123 + 2 + 9
        assert_eq!(run(src), 123560);
    }

    #[test]
    fn replacing_past_the_end_of_an_array_exits_when_assumed() {
        let src = "
            fn main() -> Int {
                let array = [1, 2, 3].replace(at: 3, with: 4)!!
                return array.first()!!
            }
            ";
        let status = run_executable("array-replace-past-end", src);
        assert_eq!(status.code(), Some(1));
    }

    #[test]
    fn array_variables_can_be_changed_in_a_loop() {
        let src = "
            fn main() -> Int {
                var squares = [0, 0, 0, 0, 0]
                var lists = [List<Int>.new(), List<Int>.new()]
                var index: IntU = 0
                loop {
                    if index == squares.count {
                        break
                    }
                    let value = Int.new(index)!!
                    squares = squares.replace(at: index, with: value * value)!!
                    let list = List<Int>.new().append(value)
                    lists = lists.replace(at: index % 2, with: list)!!
                    index = index + 1
                }
                let list = lists.first()!!.first()!! * 10 + lists.last()!!.first()!!
                return squares.last()!! * 100 + list
            }
            ";
        assert_eq!(run(src), 1643);
    }

    #[test]
    fn arrays_drop_their_elements() {
        // `run` checks that everything allocated is freed once.
        let src = "
            fn list(of value: Int) -> List<Int> {
                return List<Int>.new().append(value)
            }

            fn first(of lists: consuming Array<List<Int>, 2>) -> Int {
                return lists.first()!!.first()!!
            }

            group Team {
                members: Array<List<Int>, 2>
                scores: List<Int>
            }

            impl Team {
                static fn new() -> Self {
                    return Self {
                        members: [list(of: 1), list(of: 2)],
                        scores: list(of: 3),
                    }
                }
            }

            fn takeScores(of team: consuming Team) -> List<Int> {
                return team.scores
            }

            fn main() -> Int {
                let unused = [list(of: 1), list(of: 2), list(of: 3)]
                let nested = [[list(of: 4)], [list(of: 5)]]
                let options: Array<Option<List<Int>>, 2> = [.none.new(), .some.new(list(of: 6))]
                [list(of: 7), list(of: 8)].drop()
                let total = first(of: [list(of: 10), list(of: 20)])
                let scores = takeScores(of: Team.new())
                let changed = [list(of: 1), list(of: 2)].replace(at: 1, with: list(of: 30))
                match changed {
                    .same.new(_) => {
                        return 1
                    }
                    .changed.new((array: _, replaced: let replaced)) => {
                        let inner = nested.last()!!.first()!!.first()!!
                        return total + scores.first()!! + replaced.first()!! + inner
                    }
                }
            }
            ";
        assert_eq!(run(src), 20);
    }

    #[test]
    fn arrays_can_borrow_their_elements() {
        // Neither list can be consumed where the array is built, so the array
        // is part of them, along with one that's its own.
        let src = "
            fn all(a: List<Int>, b: List<Int>) -> Array<List<Int>, 3> {
                return [a, List<Int>.new().append(7), b]
            }

            fn main() -> Int {
                let a = List<Int>.new().append(1)
                let b = List<Int>.new().append(2)
                let lists = all(a: a, b: b)
                let first = lists.first()!!.first()!!
                let middle = lists.element(at: 1)!!.first()!!
                let last = lists.last()!!.first()!!
                let own = [a, b]
                let total = first * 100 + middle * 10 + last
                return total + own.last()!!.first()!!
            }
            ";
        assert_eq!(run(src), 174);
    }

    #[test]
    fn arrays_hold_elements_of_any_type() {
        let src = "
            choice Shape {
                circle: Int
                empty
                pair: (left: IntU8, right: Int)
            }

            fn area(of shape: Shape) -> Int {
                match shape {
                    .circle.new(let radius) => {
                        return radius
                    }
                    .empty.new(_) => {
                        return 0
                    }
                    .pair.new((left: let left, right: let right)) => {
                        return Int.new(left) + right
                    }
                }
            }

            fn main() -> Int {
                let shapes: Array<Shape, 3> = [
                    .circle.new(3),
                    .empty.new(),
                    .pair.new((left: 200, right: -100)),
                ]
                let bytes: Array<IntU8, 3> = [250, 251, 252]
                let units = [(), ()]
                let flags = [false, true]
                let grid = [[1, 2, 3], [4, 5, 6]]
                let row: IntU = 1
                var total = area(of: shapes.element(at: 0)!!) + area(of: shapes.element(at: 1)!!)
                total = total + area(of: shapes.element(at: 2)!!)
                total = total + Int.new(bytes.element(at: 1)!!)
                if units.last() => .some.new(_) {
                    total = total + 1000
                }
                if flags.element(at: row)!! {
                    total = total + 2000
                }
                return total + grid.element(at: row)!!.element(at: 2)!! * 10000
            }
            ";
        assert_eq!(run(src), 63354);
    }

    #[test]
    fn arrays_are_kept_in_memory_and_in_other_types() {
        let src = "
            fn main() -> Int {
                let rows = List<Array<IntU16, 3>>.new().append([1, 2, 3]).append([4, 5, 6])
                let option: Option<(id: IntU8, digits: Array<Int, 2>)> = .some.new((
                    id: 9,
                    digits: [8, 9],
                ))
                let second = rows.last()!!
                let middle = second.element(at: 1)!!.digit()
                let digits = option!!.digits
                return middle * 100 + digits.last()!! * 10 + second.first()!!.digit()
            }

            impl IntU16 {
                fn digit() -> Int {
                    return Int.new(self)!!
                }
            }
            ";
        assert_eq!(run(src), 594);
    }

    #[test]
    fn array_layouts_leave_out_padding_after_the_last_element() {
        // Each element is 9 bytes, followed by 7 of padding.
        let src = "
            alias Padded = Array<(wide: IntS64, narrow: IntU8), 3>

            fn main() -> Int {
                let size = MemoryLayout<Padded>.size() * 10000
                let empty = MemoryLayout<Array<Int, 0>>.size()
                let stride = MemoryLayout<Padded>.stride() * 10
                return Int.new(size + stride + empty + MemoryLayout<Padded>.alignment())!!
            }
            ";
        assert_eq!(run(src), 410488);
    }

    #[test]
    fn generic_types_can_have_integer_parameters() {
        let src = "
            group Grid<let width: IntU, Cell> {
                cells: Array<Cell, width>
            }

            impl Grid {
                static fn new(cells: consuming Array<Self.Cell, Self.width>) -> Self {
                    return Self { cells: cells }
                }

                fn doubledWidth() -> IntU {
                    return self.width * 2
                }

                consuming fn takeCells() -> Array<Self.Cell, Self.width> {
                    return self.cells
                }
            }

            fn counted(_ list: List<Int>) -> Array<Int, 5> {
                return [list.first()!!, 0, 0, 0, 0]
            }

            fn main() -> Int {
                let grid = Grid.new(cells: [true, false, true])
                let lists: Grid<1, List<Int>> = Grid.new(cells: [List<Int>.new().append(4)])
                let width = grid.width + grid.doubledWidth() * 10
                // What its value is evaluated from is still evaluated, and
                // dropped.
                let count = counted(List<Int>.new().append(1)).count
                let made = Grid.new(cells: [List<Int>.new()]).width
                let cells = lists.takeCells()
                let total = Int.new(width + count * 100 + made * 1000)!!
                return total + cells.first()!!.first()!! * 10000
            }
            ";
        assert_eq!(run(src), 41563);
    }

    #[test]
    fn functions_used_as_values_can_take_and_give_arrays() {
        let src = "
            fn reversed(_ array: Array<Int, 2>, plus extra: IntU8) -> Array<Int, 2> {
                let more = Int.new(extra)
                return [array.last()!! + more, array.first()!! + more]
            }

            fn main() -> Int {
                let function = reversed
                let array = function([1, 2], plus: 3)
                return array.first()!! * 10 + array.last()!!
            }
            ";
        assert_eq!(run(src), 54);
    }

    #[test]
    fn lists_can_be_made_from_arrays() {
        // `run` checks that everything allocated is freed once.
        let src = "
            fn sum(of list: List<Int>) -> Int {
                var total = 0
                var index: IntU = 0
                loop {
                    if list.element(at: index) => .some.new(let element) {
                        total = total * 10 + element
                    } else {
                        return total
                    }
                    index = index + 1
                }
            }

            fn main() -> Int {
                let list = List.new([1, 2, 3])
                if list.capacity != 3 {
                    return 1
                }
                let bytes = List<IntU8>.new([1, 255, 3])
                if bytes.element(at: 1)!! != 255 {
                    return 2
                }
                let empty: List<Int> = List.new([])
                if !empty.isEmpty() {
                    return 3
                }
                let nested = List.new([List.new([4, 5]), List.new([6])]).append(empty.append(7))
                let array = [8, 9]
                let copied = List.new(array)
                let longer = list.append(4)
                let inner = sum(of: nested.element(at: 0)!!) * 100 + sum(of: nested.last()!!)
                return sum(of: longer) * 100000 + inner * 10 + sum(of: copied) - array.first()!!
            }
            ";
        // 123400000 + 45070 + 89 - 8
        assert_eq!(run(src), 123445151);
    }

    #[test]
    fn generic_functions_are_made_for_their_arguments() {
        let src = "
            fn swap<A, B>(_ pair: consuming (_: A, _: B)) -> (first: B, second: A) {
                (let a, let b) = pair
                return (first: b, second: a)
            }

            fn pick<T>(_ a: T, _ b: T, first: Bool) -> T {
                if first {
                    return a
                }
                return b
            }

            fn discard<T, let count: IntU>(_ values: consuming Array<T, count>) -> IntU {
                fn doubled<U>(_ value: consuming U) -> IntU {
                    return count * 2
                }
                return doubled(values.count) + doubled(values)
            }

            fn countdown<T>(_ value: consuming T, from count: Int) -> Int {
                if count == 0 {
                    return 0
                }
                return countdown(List.new([count]), from: count - 1) + 1
            }

            fn main() -> Int {
                let swapped = swap((List.new([1, 2]), 7))
                let a = List.new([3])
                let b = List.new([4, 5])
                let picked = pick(a, b, first: false)
                let number = pick(1, 2, first: true)
                let discarded = discard([List.new([1]), List.new([2]), List.new([3])])
                let total = swapped.first + swapped.second.last()!! * 10 + picked.first()!! * 100
                let counts = Int.new(discarded)!! * 10000 + countdown(true, from: 5) * 1000000
                return total + number * 1000 + counts
            }
            ";
        assert_eq!(run(src), 5121427);
    }

    #[test]
    fn members_without_a_type_are_made_for_generic_parameters() {
        let src = "
            fn or<T>(_ value: Option<T>, _ other: consuming T) -> Option<T> {
                if value => .some.new(_) {
                    return value
                }
                return .some.new(other)
            }

            fn map<T, U>(_ value: Option<T>, by function: Fn<(_: T), U>) -> Option<U> {
                match value {
                    .none.new(_) => {
                        return .none.new()
                    }
                    .some.new(let held) => {
                        return .some.new(function(held))
                    }
                }
            }

            fn double(_ value: Int) -> Int {
                return value * 2
            }

            fn main() -> Int {
                let first = or(.none.new(), List.new([1, 2]))!!.last()!!
                let second = or(.some.new(List.new([3])), List.new([4]))!!.last()!!
                require map(.none.new(), by: double) => .none.new(_) else {
                    return 0
                }
                return first * 100 + second * 10 + map(.some.new(4), by: double)!!
            }
            ";
        assert_eq!(run(src), 238);
    }

    #[test]
    fn trait_functions_can_be_generic() {
        let src = "
            trait Visit {
                fn visit<T, let count: IntU>(_ values: consuming Array<T, count>) -> List<T>

                fn both<T>(_ a: consuming T, _ b: consuming T) -> List<T> {
                    return self.visit([a, b])
                }
            }

            impl Int with Visit {
                fn visit<U, let size: IntU>(_ values: consuming Array<U, size>) -> List<U> {
                    return List.new(values)
                }
            }

            group Holder<V> where V == some Visit {
                visitor: V
            }

            impl Holder {
                static fn new(_ visitor: consuming Self.V) -> Self {
                    return Self { visitor: visitor }
                }

                fn go<T>(_ value: consuming T) -> List<T> {
                    return self.visitor.visit([value])
                }

                fn pair() -> List<List<Int>> {
                    return self.visitor.both(List.new([1]), List.new([2, 3]))
                }
            }

            fn main() -> Int {
                let holder = Holder.new(1)
                let lists = holder.go(List.new([4]))
                let last = holder.pair().last()!!.last()!!
                return lists.first()!!.first()!! * 10 + last + holder.go(100).first()!!
            }
            ";
        assert_eq!(run(src), 143);
    }

    #[test]
    fn functions_that_return_either_argument_can_be_values() {
        // It says which argument it returned when it's called directly, but
        // not when it's called as a value.
        let src = "
            alias Row = (a: Int, b: Int, c: Int)

            fn pick<T>(_ a: T, _ b: T, first: Bool) -> T {
                if first {
                    return a
                }
                return b
            }

            fn main() -> Int {
                let ints: Fn<(_: Int, _: Int, first: Bool), Int> = pick
                let rows: Fn<(_: Row, _: Row, first: Bool), Row> = pick
                let row = rows((a: 1, b: 2, c: 3), (a: 4, b: 5, c: 6), first: false)
                return ints(10, 20, first: true) * 100 + row.a * 10 + row.c
            }
            ";
        assert_eq!(run(src), 1046);
    }

    #[test]
    fn executables_use_arrays() {
        let src = "
            fn main() -> Int {
                var array = [3, 1, 4, 1, 5, 9, 2, 6]
                var end = array.count - 1
                outer: loop {
                    if end == 0 {
                        break outer
                    }
                    var index: IntU = 0
                    inner: loop {
                        if index == end {
                            break inner
                        }
                        let left = array.element(at: index)!!
                        let right = array.element(at: index + 1)!!
                        if left > right {
                            array = array.replace(at: index, with: right)!!
                            array = array.replace(at: index + 1, with: left)!!
                        }
                        index = index + 1
                    }
                    end = end - 1
                }
                return array.first()!! * 100 + array.element(at: 4)!! * 10 + array.last()!!
            }
            ";
        assert_eq!(run_executable("arrays", src).code(), Some(149));
    }

    #[test]
    fn values_are_dropped_when_their_scope_ends() {
        let src = "
            fn early(_ ready: Bool) -> Int {
                let first = lists()
                let second = lists()
                if ready {
                    return look(at: first)
                }
                let third = lists()
                return take(second) + look(at: third)
            }

            fn main() -> Int {
                let outer = lists()
                var total = 0
                if outer.isEmpty() {
                    let unused = lists()
                } else {
                    let inner = lists()
                    total = total + look(at: inner)
                }
                var runs = 0
                loop {
                    let each = lists()
                    runs = runs + 1
                    if runs == 3 {
                        break
                    }
                    if runs == 1 {
                        continue
                    }
                    total = total + look(at: each)
                }
                return total * 100 + early(true) * 10 + early(false)
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 424);
    }

    #[test]
    fn values_consumed_on_some_paths_are_dropped_on_the_others() {
        let src = "
            fn either(_ which: Int) -> Int {
                let first = lists()
                let second = lists()
                if which == 0 {
                    take(first)
                } else {
                    take(second)
                }
                match which {
                    0 => {
                        return 1
                    }
                    _ => {}
                }
                var runs = 0
                let third = lists()
                loop {
                    runs = runs + 1
                    if runs == which {
                        take(third)
                        break
                    }
                    if runs > 3 {
                        break
                    }
                }
                return runs
            }

            fn main() -> Int {
                return either(0) * 100 + either(2) * 10 + either(9)
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 124);
    }

    #[test]
    fn vars_drop_their_values_when_they_are_given_new_ones() {
        let src = "
            fn main() -> Int {
                var held = lists()
                held = lists()
                let first = held.first()!!
                let count = first.count
                held = held.append(List<Int>.new())
                held = lists()
                return IntS.new(held.count + count)!!
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 3);
    }

    #[test]
    fn new_values_that_are_only_borrowed_are_dropped() {
        // Each is dropped once the statement it's in has run, unless
        // something is still part of it, which holds it until the end of its
        // scope.
        let src = "
            group Pair {
                left: List<Int>
                right: List<Int>
            }

            impl Pair {
                static fn new() -> Self {
                    return Self {
                        left: List<Int>.new().append(3),
                        right: List<Int>.new().append(4),
                    }
                }
            }

            fn main() -> Int {
                let a = IntS.new(lists().count)!!
                let b = look(at: lists())
                let c = lists().first()!!.first()!!
                let inner = lists().last()!!
                let d = inner.first()!!
                let e = Pair.new().right.first()!!
                var total = 0
                if lists().isEmpty() {
                    total = 100
                }
                lists().append(List<Int>.new())
                match lists().first() {
                    .some.new(let first) => {
                        total = total + first.first()!!
                    }
                    .none.new(_) => {}
                }
                return total * 100000 + a * 10000 + b * 1000 + c * 100 + d * 10 + e
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 122124);
    }

    #[test]
    fn what_patterns_match_without_binding_is_dropped() {
        let src = "
            fn removedCount(_ lists: consuming List<List<Int>>) -> Int {
                match lists.remove(at: 0) {
                    .same.new(_) => {
                        return 0
                    }
                    .changed.new((list: let rest, removed: _)) => {
                        return IntS.new(rest.count)!!
                    }
                }
            }

            fn changed(_ lists: consuming List<List<Int>>) -> (list: List<List<Int>>, removed: List<Int>) {
                match lists.remove(at: 1) {
                    .same.new(_) => {
                        exit()
                    }
                    .changed.new(let changed) => {
                        return changed
                    }
                }
            }

            fn main() -> Int {
                let a = removedCount(lists())
                let b = removedCount(List<List<Int>>.new())
                var c = 0
                if lists().remove(at: 0) => .changed.new((list: _, removed: let removed)) {
                    c = removed.first()!!
                }
                require lists().remove(at: 5) => .changed.new(_) else {
                    let d = IntS.new(lists().remove(at: 0)!!.count)!!
                    (list: let rest, removed: _) = changed(lists())
                    return a * 1000 + b * 100 + c * 10 + d + IntS.new(rest.count)!!
                }
                return 0
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 1012);
    }

    #[test]
    fn values_matched_by_parts_drop_what_is_left_of_them() {
        // Taking one of what a pattern binds from a local leaves the rest of
        // it to the others it binds, including those it matches with `_`.
        let src = "
            fn kept(_ lists: consuming List<List<Int>>, first: Bool) -> Int {
                let after = lists.remove(at: 0)
                match after {
                    .same.new(_) => {
                        return 0
                    }
                    .changed.new((list: let rest, removed: let removed)) => {
                        if first {
                            return take(rest)
                        }
                        return removed.first()!!
                    }
                }
            }

            fn main() -> Int {
                let assumed = lists().remove(at: 0)!!
                return kept(lists(), first: true) * 10 + kept(lists(), first: false) + look(at: assumed) * 100
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 111);
    }

    #[test]
    fn functions_return_part_of_what_they_borrow() {
        // The same value is used by both names, and dropped once. Which one
        // it is can depend on what runs, including a function that calls
        // itself, or another that calls it back.
        let src = "
            fn main() -> Int {
                let a = lists()
                let b = a.first()!!
                let same = whole(a)
                let longer = lists().append(List<Int>.new())
                let picked = pick(a, longer, first: false)
                let deep = nested(a, longer, which: 2)
                var total = look(at: same) + look(at: picked) * 10 + look(at: deep) * 100
                total = total + look(at: whole(lists())) * 1000
                total = total + look(at: countdown(a, longer, from: 5)) * 10000
                total = total + look(at: a) * 100000 + b.first()!! * 1000000
                // Taking what's always all of it takes all of it.
                total = total + take(whole(longer)) * 10000000
                var changing = lists()
                changing = whole(changing).append(List<Int>.new())
                changing = whole(changing)
                return total + take(changing) * 100000000
            }

            fn whole(_ lists: List<List<Int>>) -> List<List<Int>> {
                let same = lists
                return same
            }

            fn pick(
                _ a: List<List<Int>>,
                _ b: List<List<Int>>,
                first: Bool,
            ) -> List<List<Int>> {
                if first {
                    return a
                }
                return whole(b)
            }

            fn nested(
                _ a: List<List<Int>>,
                _ b: List<List<Int>>,
                which: Int,
            ) -> List<List<Int>> {
                let unused = lists()
                fn inner(_ value: List<List<Int>>) -> List<List<Int>> {
                    return value
                }
                loop {
                    if which == 1 {
                        return inner(a)
                    }
                    match which {
                        2 => {
                            let found = pick(inner(a), b, first: true)
                            return found
                        }
                        _ => {
                            return b
                        }
                    }
                }
            }

            fn countdown(
                _ a: List<List<Int>>,
                _ b: List<List<Int>>,
                from count: Int,
            ) -> List<List<Int>> {
                if count == 0 {
                    return a
                }
                return swapped(a, b, from: count - 1)
            }

            fn swapped(
                _ a: List<List<Int>>,
                _ b: List<List<Int>>,
                from count: Int,
            ) -> List<List<Int>> {
                return countdown(b, a, from: count)
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 331_232_232);
    }

    #[test]
    fn functions_return_either_part_of_what_they_borrow_or_their_own() {
        // Whether the caller has to drop it is only known when it runs.
        let src = "
            fn orNew(_ given: List<List<Int>>, new: Bool) -> List<List<Int>> {
                if new {
                    return lists().append(List<Int>.new())
                }
                return given
            }

            // Passing on what might be its own passes on dropping it.
            fn again(_ given: List<List<Int>>, new: Bool) -> List<List<Int>> {
                let unused = orNew(given, new: new)
                let found = orNew(given, new: new)
                if look(at: found) == 9 {
                    return given
                }
                return found
            }

            fn orGiven(
                _ borrowed: List<List<Int>>,
                _ owned: consuming List<List<Int>>,
                own: Bool,
            ) -> List<List<Int>> {
                if own {
                    return owned
                }
                return borrowed
            }

            fn counted(new: Bool) -> Int {
                let a = lists()
                let found = again(a, new: new)
                orNew(a, new: new)
                var total = look(at: found) + look(at: orNew(lists(), new: new)) * 10
                var runs = 0
                loop {
                    let each = orNew(a, new: new)
                    runs = runs + 1
                    if orNew(each, new: new).count == 2 {
                        total = total + 100
                        break
                    }
                    if runs == 3 {
                        break
                    }
                }
                match orGiven(orNew(a, new: new), lists(), own: new).first() {
                    .some.new(let inner) => {
                        total = total + inner.first()!! * 1000
                    }
                    .none.new(_) => {}
                }
                return total + look(at: a) * 10000
            }

            fn main() -> Int {
                return counted(new: true) + counted(new: false) * 1000
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 21_122_000 + 21_033);
    }

    #[test]
    fn methods_return_part_of_what_they_borrow() {
        let src = "
            group Pair<T> {
                left: T
                right: T
            }

            impl Pair {
                static fn of(left: consuming Self.T, right: consuming Self.T) -> Self {
                    return Self { left: left, right: right }
                }

                static fn either(_ a: Self.T, _ b: Self.T, first: Bool) -> Self.T {
                    if first {
                        return a
                    }
                    return b
                }

                fn first() -> Self.T {
                    return self.left
                }

                fn side(left: Bool) -> Self.T {
                    if left {
                        return self.first()
                    }
                    return self.right
                }

                fn or(_ other: Self.T, _ last: consuming Self.T, which: Int) -> Self.T {
                    if which == 0 {
                        return self.side(left: false)
                    }
                    if which == 1 {
                        return other
                    }
                    return last
                }
            }

            choice Kept {
                nothing
                something: List<List<Int>>
            }

            impl Kept {
                fn held() -> Option<List<List<Int>>> {
                    return .none.new()
                }
            }

            fn found(in pairs: Pair<Option<List<List<Int>>>>, any: Bool) -> Option<List<List<Int>>> {
                if any {
                    return pairs.left
                }
                return .none.new()
            }

            fn main() -> Int {
                let pair = Pair.of(left: lists(), right: lists().append(List<Int>.new()))
                var total = look(at: pair.side(left: true)) + look(at: pair.side(left: false)) * 10
                let other = lists()
                var which = 0
                loop {
                    if which == 3 {
                        break
                    }
                    total = total + look(at: pair.or(other, lists(), which: which)) * 100
                    which = which + 1
                }
                let either = Pair<List<List<Int>>>.either(pair.left, other, first: false)
                total = total + look(at: either) * 1000
                // Every type it's used with shares its code, even those that
                // are copied.
                let numbers = Pair.of(left: 4, right: 5)
                let last = numbers.or(6, 7, which: 0) + numbers.or(6, 7, which: 1) + numbers.or(6, 7, which: 2)
                total = total + last * 10000 + Pair<Int>.either(1, 2, first: true) * 1000000
                // Only the field that's always returned is taken.
                total = total + take(pair.first()) * 10000000 + look(at: pair.right)
                let options = Pair.of(left: Option.some.new(lists()), right: Option.some.new(lists()))
                if found(in: options, any: false) => .some.new(_) {
                    total = 0
                }
                if found(in: options, any: true) => .some.new(let inner) {
                    total = total + look(at: inner) * 100000000
                }
                let kept = Kept.something.new(lists())
                let held = kept.held()
                return total
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 221_182_735);
    }

    /// Functions that return part of what they borrow, for using after
    /// `LISTS`, along with `sized`, which gives a number of lists.
    const LENDING: &str = "
        fn sized(_ count: Int) -> List<List<Int>> {
            var found = List<List<Int>>.new()
            var at = 0
            loop {
                if at == count {
                    return found
                }
                found = found.append(List<Int>.new().append(at))
                at = at + 1
            }
        }

        fn pick(_ a: List<List<Int>>, _ b: List<List<Int>>, first: Bool) -> List<List<Int>> {
            if first {
                return a
            }
            return b
        }

        fn orNew(_ given: List<List<Int>>, new: Bool) -> List<List<Int>> {
            if new {
                return sized(9)
            }
            return given
        }
        ";

    #[test]
    fn taking_what_might_be_part_of_several_values_takes_the_one_it_is() {
        // The others are still dropped, wherever that is, and whether or not
        // it was only taken on some paths.
        let src = "
            group Pair {
                left: List<List<Int>>
                right: List<List<Int>>
            }

            impl Pair {
                static fn new() -> Self {
                    return Self { left: sized(1), right: sized(2) }
                }

                fn side(left: Bool) -> List<List<Int>> {
                    if left {
                        return self.left
                    }
                    return self.right
                }
            }

            fn taken(first: Bool, ready: Bool) -> Int {
                let a = sized(1)
                let b = sized(2)
                let picked = pick(a, b, first: first)
                if ready {
                    return take(picked) * 100
                }
                let c = sized(3)
                let deep = pick(orNew(c, new: first), pick(a, b, first: first), first: ready)
                var total = 0
                if first {
                    total = take(deep)
                } else {
                    total = look(at: c) * 10
                }
                var changing = sized(4)
                changing = orNew(changing, new: first)
                changing = pick(changing, sized(5), first: first)
                return total + take(changing) * 1000
            }

            fn sides(left: Bool) -> Int {
                let pair = Pair.new()
                var total = take(pair.side(left: left))
                var runs = 0
                loop {
                    runs = runs + 1
                    let other = Pair.new()
                    let own = sized(3)
                    let side = pick(other.side(left: left), own, first: runs == 1)
                    if runs == 3 {
                        break
                    }
                    if runs == 1 {
                        total = total + take(side) * 10
                        continue
                    }
                    total = total + look(at: side) * 100
                }
                return total
            }

            fn main() -> Int {
                var total = taken(first: true, ready: true) + taken(first: false, ready: true)
                total = total + taken(first: true, ready: false) + taken(first: false, ready: false)
                return total + (sides(left: true) + sides(left: false)) * 100000
            }
            ";
        assert_eq!(
            run(&format!("{src}{LISTS}{LENDING}")),
            100 + 200 + 9001 + 5030 + (311 + 322) * 100_000
        );
    }

    #[test]
    fn functions_can_return_part_of_several_values_or_their_own() {
        // Which it is goes through every function that returns it, and
        // whatever it isn't is dropped if it was their own.
        let src = "
            fn deep(_ a: List<List<Int>>, _ b: consuming List<List<Int>>, which: Int) -> List<List<Int>> {
                let own = sized(3)
                let left = pick(orNew(a, new: which == 1), own, first: which < 3)
                let right = pick(b, orNew(orNew(a, new: which == 5), new: which == 6), first: which == 4)
                return pick(left, right, first: which < 4)
            }

            fn total(of which: Int) -> Int {
                let a = sized(1)
                let found = deep(a, sized(2), which: which)
                let again = deep(found, sized(2), which: 0)
                return look(at: again) + look(at: a) * 10
            }

            fn main() -> Int {
                var which = 0
                var all = 0
                loop {
                    if which == 8 {
                        break
                    }
                    all = all * 10 + total(of: which) - 10
                    which = which + 1
                }
                let taken = sized(1)
                return all + take(deep(taken, sized(2), which: 0))
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}{LENDING}")), 19_132_991 + 1);
    }

    #[test]
    fn values_built_around_what_is_borrowed_do_not_drop_it() {
        let src = "
            group Holder {
                lists: List<List<Int>>
            }

            impl Holder {
                static fn around(_ lists: List<List<Int>>) -> Self {
                    return Self { lists: lists }
                }
            }

            group Adder {
                lists: List<List<Int>>
            }

            impl Adder with Call {
                alias Input = (to: List<List<Int>>, more: List<List<Int>>)

                fn call(input: Input) -> Int {
                    return look(at: self.lists) + look(at: input.to) + look(at: input.more)
                }
            }

            impl Adder {
                static fn new() -> Self {
                    return Self { lists: sized(1) }
                }
            }

            fn wrap(_ lists: List<List<Int>>, some: Bool) -> Option<List<List<Int>>> {
                if some {
                    return .some.new(lists)
                }
                return .none.new()
            }

            fn wrapNew(_ lists: List<List<Int>>, new: Bool) -> Option<List<List<Int>>> {
                if new {
                    return .some.new(sized(6))
                }
                return Option.some.new(lists)
            }

            fn both(
                _ a: List<List<Int>>,
                _ b: List<List<Int>>,
            ) -> (a: List<List<Int>>, holder: Holder) {
                return (a: a, holder: Holder.around(b))
            }

            fn held(_ lists: List<List<Int>>, new: Bool) -> Int {
                let own = sized(4)
                let tuple = (first: lists, second: own, third: sized(5))
                var total = look(at: tuple.first) + look(at: tuple.second) * 10 + look(at: tuple.third) * 100
                (a: let a, holder: let holder) = both(lists, sized(7))
                total = total + (look(at: a) + look(at: holder.lists)) * 1000
                match wrapNew(lists, new: new) {
                    .some.new(let inner) => {
                        total = total + look(at: inner) * 10000
                    }
                    .none.new(_) => {}
                }
                if wrap(lists, some: new) => .some.new(_) {
                    total = total + 100000
                }
                return total
            }

            fn main() -> Int {
                let lists = sized(2)
                let adder = Adder.new()
                let added = adder(to: lists, more: sized(5)) + adder(to: lists, more: lists)
                return held(lists, new: true) + held(lists, new: false) + added * 1000000
            }
            ";
        assert_eq!(
            run(&format!("{src}{LISTS}{LENDING}")),
            169_542 + 29_542 + 13_000_000
        );
    }

    #[test]
    fn what_is_returned_can_be_partly_borrowed_and_partly_new() {
        // Callers drop the new parts, unless they give them away, and nothing
        // else, whichever parts those are.
        let src = "
            group Pair {
                left: List<List<Int>>
                right: List<List<Int>>
            }

            impl Pair {
                static fn half(_ lists: List<List<Int>>) -> Self {
                    return Self { left: lists, right: sized(2) }
                }

                // Swaps them, or replaces the first.
                fn changed(swap: Bool) -> Self {
                    if swap {
                        return Self { left: self.right, right: self.left }
                    }
                    return Self { left: sized(7), right: self.right }
                }
            }

            fn either(
                _ lists: List<List<Int>>,
                first: Bool,
            ) -> (a: List<List<Int>>, b: List<List<Int>>) {
                if first {
                    return (a: lists, b: sized(4))
                }
                return (a: sized(5), b: lists)
            }

            fn nested(
                _ lists: List<List<Int>>,
                first: Bool,
            ) -> Option<(both: (a: List<List<Int>>, b: List<List<Int>>), pair: Pair)> {
                if look(at: lists) == 9 {
                    return .none.new()
                }
                let both = either(lists, first: first)
                return .some.new((both: both, pair: Pair.half(lists).changed(swap: first)))
            }

            fn takeBoth(_ both: consuming (a: List<List<Int>>, b: List<List<Int>>)) -> Int {
                return look(at: both.a) * 10 + look(at: both.b)
            }

            fn counted(first: Bool) -> Int {
                let lists = sized(1)
                let both = either(lists, first: first)
                var total = look(at: both.a) + look(at: both.b) * 10
                let half = Pair.half(lists)
                if first {
                    // Only the new one, which is dropped on the other path.
                    total = total + take(half.right) * 100
                }
                match nested(lists, first: first) {
                    .some.new((both: let inner, pair: let pair)) => {
                        total = total + look(at: inner.a) * 1000 + look(at: pair.left) * 10000
                        let right = pair.right
                        total = total + look(at: right) * 100000
                    }
                    .none.new(_) => {}
                }
                // Taking all of it takes what it borrows too.
                return total + takeBoth(either(lists, first: first)) * 1000000
            }

            fn looped() -> Int {
                var lists = sized(1)
                var total = 0
                var runs = 0
                loop {
                    if runs == 4 {
                        break
                    }
                    let both = either(lists, first: runs == 1)
                    runs = runs + 1
                    if runs == 3 {
                        continue
                    }
                    total = total * 10 + look(at: both.a)
                    lists = both.a
                }
                return total * 10 + look(at: lists)
            }

            fn main() -> Int {
                return counted(first: true) + counted(first: false) - looped()
            }
            ";
        let first = 1 + 40 + 200 + 1_000 + 20_000 + 100_000 + 14_000_000;
        let second = 5 + 10 + 5_000 + 70_000 + 200_000 + 51_000_000;
        assert_eq!(
            run(&format!("{src}{LISTS}{LENDING}")),
            first + second - 5_555
        );
    }

    #[test]
    fn elements_can_be_borrowing_through_a_trait() {
        // Code that only knows of the trait drops what it says is new, like
        // code that calls the function itself.
        let src = "
            trait Split {
                fn split() -> (first: borrowing List<Int>, rest: List<List<Int>>)
            }

            group Shelf {
                lists: List<List<Int>>
            }

            impl Shelf with Split {
                fn split() -> (first: borrowing List<Int>, rest: List<List<Int>>) {
                    return (first: self.lists.first()!!, rest: sized(3))
                }
            }

            impl Shelf {
                static fn new() -> Self {
                    return Self { lists: sized(2) }
                }
            }

            group Holder<T> where T == some Split {
                value: T
            }

            impl Holder {
                static fn of(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }

                fn rest() -> List<List<Int>> {
                    return self.value.split().rest
                }

                fn size() -> IntU {
                    let split = self.value.split()
                    return split.first.count + split.rest.count * 10
                }
            }

            fn main() -> Int {
                let shelf = Shelf.new()
                let split = shelf.split()
                let taken = take(split.rest)
                let first = split.first.count
                let holder = Holder.of(shelf)
                return take(holder.rest()) * 100 + IntS.new(holder.size() + first)!! + taken * 1000
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}{LENDING}")), 3_000 + 300 + 32);
    }

    #[test]
    fn vars_can_borrow_different_values() {
        let src = "
            fn longest(in lists: List<List<Int>>, or other: List<Int>) -> List<Int> {
                var found = other
                var at: IntU = 0
                loop {
                    if at == lists.count {
                        return found
                    }
                    let each = lists.element(at: at)!!
                    if each.count > found.count {
                        found = each
                    }
                    at = at + 1
                }
            }

            fn main() -> Int {
                let other = List<Int>.new().append(5)
                let lists = lists().append(List<Int>.new().append(6).append(7)).append(List<Int>.new())
                let found = longest(in: lists, or: other)
                let same = longest(in: sized(1), or: other)
                return found.last()!! * 10 + same.first()!!
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}{LENDING}")), 75);
    }

    #[test]
    fn loops_start_each_run_with_the_same_values() {
        // What one run takes was dropped before the loop, or by the runs that
        // don't take it, so it's never dropped twice, or not at all.
        let src = "
            fn replaced(_ limit: Int) -> Int {
                var lists = sized(5)
                var total = 0
                var runs = 0
                loop {
                    if runs == limit {
                        break
                    }
                    runs = runs + 1
                    lists = sized(runs)
                    if runs == 2 {
                        continue
                    }
                    total = total + take(lists)
                }
                return total
            }

            fn given(_ limit: Int) -> Int {
                var lists = sized(5)
                let count = take(lists)
                var runs = 0
                loop {
                    runs = runs + 1
                    lists = sized(runs)
                    if runs == limit {
                        break
                    }
                }
                return count + look(at: lists)
            }

            fn parts(_ limit: Int) -> Int {
                var pair = (left: sized(1), right: sized(2))
                var total = 0
                var runs = 0
                outer: loop {
                    loop {
                        runs = runs + 1
                        if runs > limit {
                            break outer
                        }
                        pair = (left: sized(3), right: sized(4))
                        if runs == 2 {
                            continue outer
                        }
                        total = total + take(pick(pair.left, pair.right, first: runs == 1))
                    }
                }
                return total
            }

            fn main() -> Int {
                let first = replaced(0) + replaced(1) + replaced(4)
                return first + given(3) * 100 + (parts(0) + parts(1) + parts(3)) * 10000
            }
            ";
        assert_eq!(
            run(&format!("{src}{LISTS}{LENDING}")),
            (1 + 8) + 800 + (3 + 7) * 10_000
        );
    }

    #[test]
    fn var_patterns_own_what_they_bind() {
        // A `var` takes what it binds out of what it matches, so a local
        // drops only what's left of it, and the `var` drops its value when
        // it's given a new one, and when its scope ends.
        let src = "
            fn counted(_ which: Int) -> Int {
                let pair = (left: lists(), right: lists())
                (left: var left, right: let right) = pair
                left = left.append(List<Int>.new())
                if which == 0 {
                    left = lists()
                }
                return look(at: left) * 10 + look(at: right)
            }

            fn removed() -> Int {
                match lists().remove(at: 0) {
                    .same.new(_) => {
                        return 0
                    }
                    .changed.new((list: var rest, removed: var removed)) => {
                        removed = removed.append(5)
                        rest = rest.append(List<Int>.new()).append(List<Int>.new())
                        return look(at: rest) * 10 + IntS.new(removed.count)!!
                    }
                }
            }

            fn main() -> Int {
                var total = counted(0) * 1000 + counted(1) * 10
                let held = Option.some.new(lists())
                if held => .some.new(var inner) {
                    inner = lists().append(List<Int>.new())
                    total = total + look(at: inner) * 100000
                }
                return total + removed() * 1000000
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 32322320);
    }

    #[test]
    fn values_with_parts_taken_out_drop_the_rest() {
        let src = "
            group Pair {
                left: List<List<Int>>
                right: List<List<Int>>
            }

            impl Pair {
                static fn new() -> Self {
                    return Self { left: lists(), right: lists() }
                }

                fn held() -> borrowing List<List<Int>> {
                    return self.right
                }
            }

            group Pairs {
                first: Pair
                second: Pair
            }

            impl Pairs {
                static fn new() -> Self {
                    return Self { first: Pair.new(), second: Pair.new() }
                }
            }

            group Holder {
                lists: List<List<Int>>
                spare: List<List<Int>>
            }

            impl Holder {
                static fn new() -> Self {
                    return Self { lists: lists(), spare: lists() }
                }
            }

            group Spare {
                lists: List<List<Int>>
                spare: Option<List<List<Int>>>
            }

            impl Spare {
                static fn new() -> Self {
                    return Self { lists: lists(), spare: .some.new(lists()) }
                }
            }

            impl Holder with Drop {
                // Only what it doesn't take out of `self` is dropped after it.
                consuming fn drop() {
                    let count = take(self.lists)
                }
            }

            // Fields, fields of fields, parts bound with `let`, and what a
            // method that returns `borrowing` says is a field.
            fn fields(_ ready: Bool) -> Int {
                let pair = Pair.new()
                let taken = take(pair.left)
                let nested = Pairs.new()
                let deep = take(nested.first.right) + look(at: nested.first.left)
                let second = nested.second
                let left = second.left
                let maybe = Pair.new()
                if ready {
                    let more = take(maybe.held())
                    return taken + deep + take(left) + more
                }
                return taken + deep + look(at: left)
            }

            // Taken on some paths, so dropped on the others where they meet.
            fn joined(_ ready: Bool) -> Int {
                let pair = Pair.new()
                var total = 0
                if ready {
                    total = take(pair.left)
                }
                let maybe = Option<List<List<Int>>>.some.new(lists())
                match maybe {
                    .some.new(let inner) => {
                        if ready {
                            total = total + take(inner)
                        }
                    }
                    .none.new(_) => {}
                }
                var runs = 0
                let looped = Pair.new()
                loop {
                    runs = runs + 1
                    if runs == 3 {
                        total = total + take(looped.right)
                        break
                    }
                    if ready {
                        break
                    }
                }
                return total + look(at: pair.right)
            }

            // What's left of a new value is dropped once its statement has
            // run.
            fn temporaries() -> Int {
                let first = take(Pair.new().left)
                let second = take(Pairs.new().second.right)
                let unwrapped = take(Option<List<List<Int>>>.some.new(lists())!!)
                let pair = (left: lists(), right: lists())
                return first + second + unwrapped + take(pair.right)
            }

            // What's left of a `var`'s old value is dropped when it's given
            // a new one.
            fn replaced() -> Int {
                var pair = Pair.new()
                let total = take(pair.left)
                pair = Pair.new()
                return total + take(pair.right)
            }

            // What an option holds, which is only there if it's that option.
            fn options() -> Int {
                let spare = Spare.new()
                let more = Spare.new()
                let rest = more.spare
                return take(spare.spare!!) + take(rest!!)
            }

            // What a pattern binds, and what it matches with `_`, is left
            // in what it matched.
            fn matched(_ ready: Bool) -> Int {
                let both = (first: Pair.new(), second: lists())
                match both {
                    (first: let first, second: _) => {
                        if ready {
                            return take(first.left)
                        }
                        return look(at: first.right)
                    }
                }
            }

            fn main() -> Int {
                let holder = Holder.new()
                let total = fields(true) + fields(false) * 100 + joined(true) * 1000
                let more = joined(false) * 10000 + temporaries() * 100000 + replaced() * 1000000
                let last = (matched(true) + matched(false)) * 10000000 + options() * 100000000
                return total + more + last
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 444_846_810);
    }

    #[test]
    fn types_can_drop_what_they_hold_themselves() {
        // A choice holding memory, a group freeing its own, and a group that
        // only says how it's dropped, whose fields are dropped afterwards.
        let src = "
            choice Slot {
                empty
                full: MutableRawPointer
            }

            group Owner {
                memory: MutableRawPointer
                size: IntU
            }

            impl Owner {
                static fn of(size: IntU) -> Self {
                    return Self {
                        memory: MutableRawPointer.allocate(bytes: size),
                        size: size,
                    }
                }
            }

            impl Owner with Drop {
                consuming fn drop() {
                    self.memory.deallocate()
                }
            }

            group Noted {
                memory: MutableRawPointer
                slots: List<Slot>
            }

            impl Noted {
                static fn new() -> Self {
                    let full = Slot.full.new(MutableRawPointer.allocate(bytes: 1))
                    return Self {
                        memory: MutableRawPointer.allocate(bytes: 4),
                        slots: List<Slot>.new().append(full).append(Slot.empty.new()),
                    }
                }
            }

            impl Noted with Drop {
                consuming fn drop() {
                    let count = self.slots.count
                }
            }

            fn main() -> Int {
                let empty = Slot.empty.new()
                let full = Slot.full.new(MutableRawPointer.allocate(bytes: 8))
                let owner = Owner.of(size: 16)
                let noted = Noted.new()
                let early = Owner.of(size: 2)
                early.drop()
                return IntS.new(owner.size + noted.slots.count)!!
            }
            ";
        assert_eq!(run(src), 18);
    }

    #[test]
    fn generic_types_drop_what_they_are_given() {
        let src = "
            group Box<Value> {
                value: Value
            }

            impl Box {
                static fn of(_ value: consuming Self.Value) -> Self {
                    return Self { value: value }
                }

                consuming fn emptied() {
                    self.value.drop()
                }
            }

            fn main() -> Int {
                let numbers = Box<Int>.of(3)
                let boxed = Box<List<List<Int>>>.of(lists())
                Box<List<Int>>.of(List<Int>.new().append(1)).emptied()
                Box<Int>.of(1).emptied()
                let dropped: Unit = List<Int>.new().append(2).drop()
                let copied: Unit = numbers.value.drop()
                return numbers.value + look(at: boxed.value)
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 5);
    }

    #[test]
    fn values_are_dropped_on_every_path_out_of_their_code() {
        let src = "
            fn leave(after limit: Int) -> Int {
                let outer = lists()
                var runs = 0
                rows: loop {
                    let row = lists()
                    loop {
                        runs = runs + 1
                        let cell = lists()
                        if runs == limit {
                            take(outer)
                            break rows
                        }
                        if runs > 5 {
                            break rows
                        }
                        if runs.idiv(2) * 2 == runs {
                            continue rows
                        }
                    }
                }
                return runs
            }

            fn split(_ lists: consuming List<List<Int>>, taking: Bool) -> Int {
                match lists.remove(at: 0) {
                    .same.new(_) => {
                        return 0
                    }
                    .changed.new((list: let rest, removed: let removed)) => {
                        if taking {
                            take(rest)
                        }
                        return removed.first()!!
                    }
                }
            }

            fn partly(_ lists: consuming List<List<Int>>, taking: Bool) -> Int {
                let after = lists.remove(at: 0)
                match after {
                    .same.new(_) => {
                        return 0
                    }
                    .changed.new((list: let rest, removed: _)) => {
                        if taking {
                            take(rest)
                        }
                        return 1
                    }
                }
            }

            fn main() -> Int {
                var total = leave(after: 3) * 10 + leave(after: 100)
                total = total + partly(lists(), taking: true) + partly(lists(), taking: false) - 2
                let held = lists()
                match (lists(), held) {
                    (let fresh, _) => {
                        total = total * 10 + look(at: fresh)
                    }
                }
                match (lists().first(), lists()) {
                    (.none.new(_), _) => {}
                    (.some.new(let first), _) => {
                        total = total * 10 + IntS.new(first.count)!!
                    }
                }
                require lists().remove(at: 0) => .changed.new((list: let rest, removed: let first)) else {
                    return 0
                }
                fn nested() -> Int {
                    let inside = lists()
                    return look(at: inside)
                }
                var replaced = lists()
                var runs = 0
                loop {
                    replaced = lists()
                    runs = runs + 1
                    if runs == 3 {
                        break
                    }
                }
                let options = Option<List<Int>>.some.new(List<Int>.new().append(7))
                let seven = options!!.first()!!
                return total * 10000 + split(lists(), taking: true) * 1000 + split(lists(), taking: false) * 100 + nested() * 10 + seven - look(at: rest) - IntS.new(first.count)!!
            }
            ";
        assert_eq!(run(&format!("{src}{LISTS}")), 36_211_125);
    }

    #[test]
    fn executables_use_lists() {
        let src = "
            fn main() -> Int {
                let numbers = List<Int>.new().append(40).insert(2, at: 0)!!
                let total = numbers.first()!! + numbers.last()!!
                return total
            }
            ";
        let status = run_executable("lists", src);
        assert_eq!(status.code(), Some(42));
    }

    #[test]
    fn fn_values_hold_the_address_of_their_function() {
        let src = "
            fn inc(_ value: Int) -> Int {
                return value + 1
            }

            fn dec(_ value: Int) -> Int {
                return value - 1
            }

            let incAddress = inc.pointer.address

            fn main() -> Int {
                let same = inc.pointer.address == inc.pointer.address
                let different = inc.pointer.address != dec.pointer.address
                if same & different {
                    return 1
                }
                return 0
            }
            ";
        let context = Context::create();
        let machine = machine();
        let module = compile_files(&context, &machine, &[("/main", src)]);

        // Nothing in Atom can turn an `IntU` into an `Int` yet, so this adds a
        // function that reads `incAddress`.
        let global = module
            .get_global("/main::incAddress")
            .expect("should declare the value")
            .as_pointer_value();
        let int = context.ptr_sized_int_type(&machine.get_target_data(), None);
        let reader = module.add_function("read_address", int.fn_type(&[], false), None);
        let build = || -> Result<(), BuilderError> {
            let builder = context.create_builder();
            builder.position_at_end(context.append_basic_block(reader, "entry"));
            let address = builder.build_load(int, global, "")?;
            builder.build_return(Some(&address))?;
            Ok(())
        };
        build().expect("should build the reader");

        let engine = module
            .create_jit_execution_engine(OptimizationLevel::None)
            .expect("the JIT should start");
        unsafe {
            assert_eq!(call::<i32>(&engine, "main"), 1);
            let inc = engine
                .get_function_address("/main::inc")
                .expect("should compile `inc`");
            assert_eq!(call::<usize>(&engine, "read_address"), inc);
        }
    }

    #[test]
    fn fn_values_can_be_passed_stored_and_returned() {
        let src = "
            choice Maybe {
                one: Fn<(_: Int), Int>
                none: Unit
            }

            group Tools {
                double: Fn<(_: Int), Int>
            }

            impl Tools {
                static fn new() -> Self {
                    fn double(_ value: Int) -> Int {
                        return value * 2
                    }

                    return Self { double: double }
                }
            }

            fn inc(_ value: Int) -> Int {
                return value + 1
            }

            fn applying(_ function: Fn<(_: Int), Int>, to value: Int) -> Int {
                return function(value)
            }

            fn chosen() -> Fn<(_: Int), Int> {
                return inc
            }

            fn main() -> Int {
                var function = chosen()
                let a = function(1)
                function = Tools.new().double
                let b = function(10)
                let c = applying(Tools.new().double, to: 100)
                let d = Tools.new().double(1000)
                match Maybe.one.new(inc) {
                    Maybe.one.new(let found) => {
                        return a + b + c + d + found(10000)
                    }
                    Maybe.none.new(_) => {
                        return 0
                    }
                }
            }
            ";
        // 2 + 20 + 200 + 2000 + 10001
        assert_eq!(run(src), 12223);
    }

    #[test]
    fn unnamed_parameters_and_values_keep_their_places() {
        let src = "
            choice Shape {
                circle: Int
                rectangle: (width _: Int, height: Int)
            }

            fn last(_: Int, to _: Int, _ value: Int) -> Int {
                return value
            }

            fn size(of shape: Shape) -> Int {
                match shape {
                    Shape.circle.new(let radius) => {
                        return radius
                    }
                    Shape.rectangle.new((width: let width, height: let height)) => {
                        return width * height
                    }
                }
            }

            fn main() -> Int {
                let point: (at x: Int, _ y: Int) = (at: 1, 2)
                let same: (at: Int, _: Int) = point
                let read: (at x: Int, _ y: Int) = same
                let circle = Shape.circle
                let shapes = size(of: circle.new(3)) + size(of: Shape.rectangle.new((width: 4, height: 5)))
                return last(100, to: 200, 7) * 1000 + shapes * 10 + read.x + read.y
            }
            ";
        assert_eq!(run(src), 7233);
    }

    #[test]
    fn generic_types_are_read_by_the_names_they_were_found_with() {
        let src = "
            group Box<T> {
                value: T
            }

            impl Box {
                static fn new(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }

                consuming fn get() -> Self.T {
                    return self.value
                }
            }

            fn main() -> Int {
                let plain: Box<(at: Int)> = Box.new((at: 1))
                let a: Box<(at x: Int)> = Box.new((at: 3))
                let b = a
                let c: Box<(at: Int)> = a
                return plain.get().at * 100 + b.get().x * 10 + c.value.at
            }
            ";
        assert_eq!(run(src), 133);
    }

    #[test]
    fn function_values_are_called_with_their_input_unpacked() {
        let src = "
            fn subtract(_ a: Int, from b: Int) -> Int {
                return b - a
            }

            fn none() -> Int {
                return 4
            }

            fn main() -> Int {
                let minus = subtract
                let four = none
                return minus(2, from: 10) * 10 + minus.call(input: (1, from: 3)) + four()
            }
            ";
        assert_eq!(run(src), 86);
    }

    #[test]
    fn functions_can_take_a_tuple_as_a_value() {
        let src = "
            fn sum(_ pair: (a: Int, b: Int)) -> Int {
                return pair.a + pair.b
            }

            fn main() -> Int {
                let pair = (a: 1, b: 2)
                let value = sum
                // 3 + 7 + 3 + 3
                return sum(pair) + sum((a: 3, b: 4)) + value(pair) + value.call(input: (pair))
            }
            ";
        assert_eq!(run(src), 16);
    }

    #[test]
    fn static_functions_can_be_used_as_values() {
        let src = "
            group Point {
                x: Int
                y: Int
            }

            impl Point {
                static fn at(x: Int, y: Int) -> Self {
                    return Self { x: x, y: y }
                }

                static fn origin() -> Self {
                    return Self.at(x: 0, y: 0)
                }
            }

            group Box<T> {
                value: T
            }

            impl Box {
                static fn of(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }
            }

            fn built(by make: Fn<(_: Int), Box<Int>>, from value: Int) -> Int {
                return make(value).value
            }

            fn main() -> Int {
                let at = Point.at
                let origin = Point.origin
                let pair = (x: 10, y: 20)
                let a = at(x: 1, y: 2)
                let b = origin()
                let c = Point.at.call(input: pair)
                // 1 + 2 + 0 + 0 + 10 + 20 + 100
                return a.x + a.y + b.x + b.y + c.x + c.y + built(by: Box<Int>.of, from: 100)
            }
            ";
        assert_eq!(run(src), 133);
    }

    #[test]
    fn functions_can_recurse_through_fn_values() {
        let src = "
            fn sum(to value: Int) -> Int {
                if value < 1 {
                    return 0
                }
                let again = sum
                return value + again(to: value - 1)
            }

            fn main() -> Int {
                return sum(to: 10)
            }
            ";
        assert_eq!(run(src), 55);
    }

    #[test]
    fn fn_can_use_generic_parameters() {
        let src = "
            group Box<T> {
                value: T
            }

            impl Box {
                static fn of(_ value: consuming Self.T) -> Self {
                    return Self { value: value }
                }

                consuming fn mapped(with function: Fn<(_: Self.T), Self.T>) -> Self {
                    return Self { value: function(self.value) }
                }
            }

            fn doubled(_ value: Int) -> Int {
                return value * 2
            }

            fn inverted(_ value: Bool) -> Bool {
                return !value
            }

            fn main() -> Int {
                let flag = Box<Bool>.of(false).mapped(with: inverted)
                if !flag.value {
                    return 0
                }
                return Box<Int>.of(21).mapped(with: doubled).value
            }
            ";
        assert_eq!(run(src), 42);
    }

    #[test]
    fn top_level_values_can_hold_functions() {
        let src = "
            let divider = divide
            let result = divider(10, by: 2)

            fn divide(_ value: Int, by divisor: Int) -> Int {
                return value.idiv(divisor)
            }

            fn main() -> Int {
                return 0
            }
            ";
        assert_eq!(run(src), 0);
        // The call is really made, since dividing by zero stops the program.
        assert!(traps("fn_global_trap", &src.replace("by: 2", "by: 0")));
    }

    #[test]
    fn exit_stops_the_program_as_a_value() {
        let src = "
            fn main() -> Int {
                let stop = exit
                stop()
            }
            ";
        assert_eq!(run_executable("exit_as_value", src).code(), Some(1));
    }

    #[test]
    fn trait_functions_are_called_like_any_other() {
        let src = "
            group Counter {
                count: Int
            }

            trait Start {
                static fn start() -> Self
                fn next() -> Self
            }

            impl Counter with Start {
                static fn start() -> Self {
                    return Self { count: 1 }
                }

                fn next() -> Self {
                    return Self { count: self.count * 3 }
                }
            }

            impl Int with Start {
                static fn start() -> Int {
                    return 2
                }

                fn next() -> Int {
                    return self + 1
                }
            }

            fn main() -> Int {
                return Counter.start().next().next().count + Int.start().next()
            }
            ";
        assert_eq!(run(src), 12);
    }

    #[test]
    fn pointer_sized_integers_are_as_wide_as_pointers() {
        let bits = pointer_width(&machine()).bits();
        let src = "
            fn f(_ a: IntU, _ b: IntS) -> Int {
                return b
            }

            fn main() -> Int {
                return 0
            }
            ";
        let context = Context::create();
        let module = compile_files(&context, &machine(), &[("/main", src)]);
        let f = module
            .get_function("/main::f")
            .expect("the function should be compiled")
            .print_to_string()
            .to_string();
        let int = format!("i{bits}");
        assert!(
            f.contains(&format!("{int} @\"/main::f\"({int} %0, {int} %1)")),
            "{f}"
        );

        // So they overflow at that width.
        let max = u64::MAX >> (64 - bits);
        let adding = |value: u64| {
            format!("fn main() -> Int {{\nlet x: IntU = {value}\nlet y = x + 1\nreturn 0\n}}")
        };
        assert!(traps("intu_max", &adding(max)));
        assert!(!traps("intu_below_max", &adding(max - 1)));
    }

    #[test]
    fn sized_integers_trap_when_they_overflow() {
        let cases = [
            ("u8_add", "let x: IntU8 = 255\nlet y = x + 1"),
            ("u8_sub", "let x: IntU8 = 0\nlet y = x - 1"),
            ("u8_mul", "let x: IntU8 = 16\nlet y = x * 16"),
            ("u8_div", "let x: IntU8 = 1\nlet y = x.idiv(0)"),
            ("u8_rem", "let x: IntU8 = 1\nlet y = x % 0"),
            ("s8_rem", "let x: IntS8 = 1\nlet y = x % 0"),
            ("s8_add", "let x: IntS8 = 127\nlet y = x + 1"),
            ("s8_neg", "let x: IntS8 = -128\nlet y = -x"),
            ("s8_div", "let x: IntS8 = -128\nlet y = x.idiv(-1)"),
            (
                "u64_add",
                "let x: IntU64 = 18446744073709551615\nlet y = x + 1",
            ),
        ];
        for (name, body) in cases {
            let src = format!("fn main() -> Int {{\n{body}\nreturn 0\n}}");
            assert!(traps(name, &src), "{name} should trap");
        }
        let src = "fn main() -> Int {\nlet x: IntU8 = 254\nlet y = x + 1\nreturn 0\n}";
        assert!(!traps("u8_max", src));
    }

    #[test]
    fn control_flow_can_be_used_as_values() {
        let src = "
            fn pick(_ c: Bool) -> Int { if c { 10 } else { 20 } }
            fn classify(_ n: Int) -> Int {
                match n {
                    0 => { 1 }
                    1 => { 2 }
                    _ => {
                        let double = n * 2
                        double + 1
                    }
                }
            }
            fn main() -> Int {
                let x = if true { 1 } else { 2 }
                let y = match x {
            1 => { 7 }
            _ => { 0 }
            } * 2
                x + y + pick(true) + pick(false) + classify(2) + classify(0) * 0 + (if false { 1 } else { 5 })
            }
            ";
        assert_eq!(run(src), 55);
    }

    #[test]
    fn blocks_can_give_parts_of_what_is_outside_them() {
        let src = "
            group Team {
                members: List<Int>
                others: List<Int>
            }
            impl Team {
                static fn make() -> Self { Self { members: List.new([1, 2]), others: List.new([3]) } }
                consuming fn takeMembers() -> List<Int> { self.members }
            }
            fn f(_ c: Bool) -> IntU {
                let t = Team.make()
                let l = if c { t.members } else { t.takeMembers().append(4) }
                l.count
            }
            fn g(_ c: Bool) -> IntU {
                let t = Team.make()
                let l = if c { t.members } else { t.others }
                let n = l.count + t.members.count
                let k = l.append(7)
                n + k.count
            }
            fn h(_ c: Bool) -> IntU {
                let t = Team.make()
                let l = if c { t.members } else { List.new([1, 2, 3, 4]) }
                l.count + t.members.count
            }
            fn main() -> Int {
                let a = f(true) + f(false)
                let b = g(true) + g(false)
                let c = h(true) + h(false)
                if a == 5 & b == 12 & c == 10 { 6 } else { 0 }
            }
            ";
        assert_eq!(run(src), 6);
    }

    #[test]
    fn nested_blocks_give_values_of_their_own_or_locals() {
        let src = "
            fn f(_ n: Int) -> List<Int> {
                let a = List.new([1, 2])
                let b = List.new([3])
                let x = if n == 0 {
                    a
                } else if n == 1 {
                    let c = b.clone()
                    if n > 5 { c } else { b }
                } else {
                    match n {
                        2 => {
                            a.append(1)
                        }
                        3 => {
                            let y = if a.count == 2 { a } else { b }
                            y
                        }
                        _ => {
                            return b
                        }
                    }
                }
                x
            }
            fn main() -> Int {
                if f(0).count + f(1).count + f(2).count + f(3).count + f(4).count == 9 { 11 } else { 0 }
            }
            ";
        assert_eq!(run(src), 11);
    }

    #[test]
    fn vars_can_be_given_the_values_of_blocks_in_loops() {
        let src = "
            fn main() -> Int {
                var list = List.new([1])
                let spare = List.new([5, 5])
                var i = 0
                var seen: IntU = 0
                loop {
                    i = i + 1
                    let x = if i == 2 { spare.clone() } else { list.clone() }
                    seen = seen + x.count
                    list = if i == 3 { list.append(i) } else { list }
                    if i == 4 { break }
                }
                loop {
                    i = i + 1
                    let y = if i == 6 { list } else { List.new([1]) }
                    list = if y.count > 5 { List.new([2]) } else { y }
                    if i > 7 { break }
                }
                if seen == 6 & list.count == 1 { 4 } else { 0 }
            }
            ";
        assert_eq!(run(src), 4);
    }

    #[test]
    fn functions_lend_what_their_blocks_give() {
        let src = "
            group Pair {
                a: List<Int>
                b: List<Int>
            }
            impl Pair {
                static fn make() -> Self { Self { a: List.new([1]), b: List.new([1, 2]) } }
                fn pick(_ c: Bool) -> List<Int> { if c { self.a } else { self.b } }
                fn pick2(_ c: Bool) -> List<Int> {
                    let r = if c { self.a } else { self.b }
                    r
                }
                consuming fn grow(_ c: Bool) -> Self {
                    if c { return self }
                    self
                }
            }
            fn main() -> Int {
                let p = Pair.make()
                let x = p.pick(true)
                let y = p.pick2(false)
                let q = p.grow(true)
                let z = x.count + y.count + q.a.count
                let taken = q.pick(false)
                let more = taken.append(1)
                if z + more.count == 7 { 5 } else { 0 }
            }
            ";
        assert_eq!(run(src), 5);
    }

    #[test]
    fn values_matched_in_blocks_can_be_given() {
        let src = "
            fn f(_ o: consuming Option<List<Int>>) -> IntU {
                let l = match o {
            .some.new(let l) => { l }
            .none.new(_) => { return 0 }
            }
                l.count
            }
            fn g(_ o: consuming Option<List<Int>>) -> List<Int> {
                match o {
            .some.new(let l) => { l }
            .none.new(_) => { List.new([9]) }
            }
            }
            fn h(_ o: consuming Option<List<Int>>) -> List<Int> {
                let l = match o {
            .some.new(let l) => { l }
            .none.new(_) => { List.new([9]) }
            }
                l.append(1)
            }
            fn main() -> Int {
                let s = f(.none.new()) + f(.some.new(List.new([1, 2])))
                let t = g(.none.new()).count + g(.some.new(List.new([1, 2]))).count
                let u = h(.none.new()).count + h(.some.new(List.new([1, 2]))).count
                if s + t + u == 10 { 5 } else { 0 }
            }
            ";
        assert_eq!(run(src), 5);
    }

    #[test]
    fn leaving_from_an_operand_drops_the_others() {
        let src = "
            fn two(_ a: consuming List<Int>, _ n: IntU) -> IntU { a.count + n }
            fn main() -> Int {
                var i: IntU = 0
                var total: IntU = 0
                outer: loop {
                    i = i + 1
                    let base = List.new([1])
                    loop {
                        total = total + two(base.clone(), if i == 2 { continue outer } else if i > 3 { break outer } else { 1 })
                        total = total + two(base, if total > 100 { continue outer } else { break outer })
                    }
                }
                if total == 2 { 5 } else { 0 }
            }
            ";
        assert_eq!(run(src), 5);
    }

    #[test]
    fn functions_can_be_declared_in_blocks_of_operands() {
        let src = "
            fn main() -> Int {
                let x = if true {
                    fn double(_ n: Int) -> Int { n * 2 }
                    double(4)
                } else { 0 }
                let l = List<Int>.new().append(match x {
                    8 => {
                        fn one() -> Int { 1 }
                        one()
                    }
                    _ => { return 0 }
                })
                x * l.element(at: 0)!!
            }
            ";
        assert_eq!(run(src), 8);
    }

    #[test]
    fn top_level_values_run_their_control_flow() {
        // Only other top-level values can use them, so one stops the program
        // if they're wrong.
        let src = "
            let limit = if start > 3 { start + 1 } else { 1 }
            let start = 4
            let total = match limit {
                0 => { 0 }
                let last => {
                    var i = 0
                    var total = 0
                    loop {
                        i = i + 1
                        total = total + i
                        if i == last {
                            break
                        }
                    }
                    total
                }
            }
            let checked = if total == 15 { total } else { exit() }

            fn main() -> Int { 3 }
            ";
        assert_eq!(run(src), 3);
    }

    #[test]
    fn returning_from_an_operand_drops_the_others() {
        let src = "
            fn both(_ list: consuming List<Int>, _ n: IntU) -> IntU { list.count + n }

            fn borrow(_ list: List<Int>, _ n: IntU) -> IntU { list.count + n }

            fn given(_ c: Bool) -> IntU {
                both(List.new([1, 2]), if c { return 1 } else { 3 })
            }

            fn moved(_ c: Bool) -> IntU {
                let list = List.new([1])
                both(list, if c { return 1 } else { 0 })
            }

            fn receiver(_ c: Bool) -> IntU {
                let list = List.new([1])
                let longer = List.new([1]).append(if c { return 1 } else { 5 })
                list.append(if c { return 1 } else { 5 }).count + longer.count
            }

            fn borrowed(_ c: Bool) -> IntU {
                borrow(List.new([1]), if c { return 1 } else { 5 })
            }

            fn tuple(_ c: Bool) -> IntU {
                let pair = (
                    a: List.new([1]),
                    b: if c { return 1 } else { List.new([2]) },
                )
                pair.a.count + [pair.b, if c { return 1 } else { List.new([1]) }].count
            }

            fn main() -> Int {
                let a = given(true) + given(false) * 10
                let b = moved(true) + moved(false) * 10
                let c = receiver(true) + receiver(false) * 10
                let d = borrowed(true) + borrowed(false) * 10
                let e = tuple(true) + tuple(false) * 10
                IntS.new(a + b + c + d + e)!!
            }
            ";
        assert_eq!(run(src), 5 + 10 * (5 + 1 + 4 + 6 + 3));
    }

    #[test]
    fn operands_keep_their_values_while_later_ones_change_them() {
        let src = "
            fn join(_ a: Int, _ b: Int, _ c: Int) -> Int { a * 100 + b * 10 + c }

            fn main() -> Int {
                var x = 3
                let joined = join(
                    x,
                    if true {
                        x = 2
                        x
                    } else { 0 },
                    x,
                )
                let sum = x * 10 + if true {
                    x = 1
                    x
                } else { 0 }
                var array = [1, 2, 3]
                let element = array.element(at: if true {
                    array = [7, 8, 9]
                    0
                } else { 1 })!!
                joined * 1000 + sum * 10 + element
            }
            ";
        assert_eq!(run(src), 322_211);
    }
}
