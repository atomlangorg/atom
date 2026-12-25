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

//! Making a function for each set of arguments that each generic type's functions are used with, and the checked program.

use super::*;

/// What a program that has been checked is made of, once `Checker::instantiate`
/// has made a function for each set of arguments that each function of a
/// generic type is used with.
pub(super) struct Instantiated {
    pub(super) functions: Vec<ir::Function>,
    /// What each top-level value's initialiser compiles to.
    pub(super) globals: Vec<ir::Expr>,
    /// Calls `fn main() -> Int` from `/main`, if the project declares one.
    pub(super) main: Option<ir::Expr>,
}

/// The functions `Checker::instantiate` has made and is still to make.
#[derive(Default)]
pub(super) struct Instantiating {
    /// The index of each function it has made or will make.
    pub(super) made: HashMap<FnRef, usize>,
    /// The functions it's still to make, with their indexes, and the file and
    /// place of the code that first used them.
    pub(super) queue: Vec<(FnRef, usize, (usize, Span))>,
    /// The file and place of the code that first used the function being made,
    /// where a generic type nested too deeply because of it is reported.
    pub(super) site: (usize, Span),
    /// How many functions it has made or will make, which is the index of
    /// the next.
    count: usize,
    /// The function that drops a value of each type, by its `id`, once it's
    /// been needed.
    drops: HashMap<usize, usize>,
    /// The functions that aren't made from checked code, with their indexes:
    /// those that drop values of types without an `impl` of `Drop`, and
    /// `untagged`.
    made_extra: Vec<(usize, ir::Function)>,
    /// The function that calls each function that returns a tag, by its index,
    /// and leaves the tag out, once it's been needed.
    untagged: HashMap<usize, usize>,
    /// Whether dropping a value of each type does anything, by its `id`,
    /// once it's been worked out.
    needs_drop: HashMap<usize, bool>,
}

impl Instantiating {
    /// The index of `function`, which is made if it hasn't been yet, for the
    /// code at `site`.
    fn index(&mut self, function: FnRef, site: (usize, Span)) -> usize {
        match self.made.entry(function) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                self.queue.push((entry.key().clone(), self.count, site));
                self.count += 1;
                *entry.insert(self.count - 1)
            }
        }
    }
    /// The index of a function that isn't made from checked code.
    fn add(&mut self) -> usize {
        self.count += 1;
        self.count - 1
    }
}

/// Whether evaluating `expr` does nothing but read values, so it needn't be
/// evaluated if what it gives isn't used.
fn is_read(expr: &ir::Expr) -> bool {
    match expr {
        ir::Expr::Local(_) | ir::Expr::Global(_) => true,
        ir::Expr::Field { receiver, .. } => is_read(receiver),
        _ => false,
    }
}

impl<'a> Checker<'a> {
    /// The program made of everything that's been checked, which must not have
    /// any errors.
    pub(super) fn program(self, instantiated: Instantiated) -> ir::Program {
        let Instantiated {
            functions,
            globals,
            main,
        } = instantiated;
        let type_id = |ty: &Option<Type>| ty.as_ref().expect(NO_ERRORS).id;
        let types = self
            .types
            .iter()
            .enumerate()
            .map(|(id, info)| {
                let name = info.name.clone();
                match &info.kind {
                    TypeKind::Primitive(primitive) => ir::TypeDef::Primitive(*primitive),
                    // A tuple is laid out like a group of its elements.
                    TypeKind::Tuple(elements) => ir::TypeDef::Group {
                        name,
                        fields: elements.iter().map(|element| element.ty.id).collect(),
                    },
                    TypeKind::Choice(options) => ir::TypeDef::Choice {
                        name,
                        options: options.iter().map(|option| type_id(&option.ty)).collect(),
                    },
                    TypeKind::Group(fields) => ir::TypeDef::Group {
                        name,
                        fields: fields.iter().map(|field| type_id(&field.ty)).collect(),
                    },
                    // One whose length isn't known is only in a generic type,
                    // so it never has values.
                    TypeKind::Array { element, .. } => ir::TypeDef::Array {
                        element: type_id(element),
                        count: self.array_count(id).unwrap_or_default(),
                    },
                    // It isn't a type, so nothing is one.
                    TypeKind::Value(_) => ir::TypeDef::Group {
                        name,
                        fields: vec![],
                    },
                }
            })
            .collect();
        let globals = self
            .globals
            .into_iter()
            .zip(globals)
            .map(|(global, value)| ir::Global {
                name: format!("{}::{}", self.files[global.file].display, global.name),
                ty: match global.state {
                    LazyType::Checked(Some(ty)) => ty.id,
                    _ => panic!("{NO_ERRORS}"),
                },
                value,
            })
            .collect();

        ir::Program {
            types,
            main,
            functions,
            globals,
            global_order: self.global_order,
        }
    }
    /// The function `fn main() -> Int` from `/main`, as an index into
    /// `functions`, or `None` if there isn't one.
    pub(super) fn main(&self) -> Option<usize> {
        let file = self
            .files
            .iter()
            .find(|file| file.package.is_none() && file.path == ["main"])?;
        let Some(&Binding::Function(index)) = file.scope.get("main") else {
            return None;
        };
        let signature = &self.functions[index];
        if !signature.generics.params.is_empty()
            || !signature.params.is_empty()
            || signature.returns != Some(self.std_type("Int"))
        {
            return None;
        }
        Some(index)
    }
    /// Makes the functions the program uses, which are those that can't use
    /// any generic parameters, then the ones they use, each once for every set
    /// of arguments they're used with. Returns them, along with what
    /// top-level values and the call to `main` compile to, which use them.
    /// Returns `None` if that makes a generic type nested too deeply, which
    /// has been reported.
    pub(super) fn instantiate(&mut self) -> Option<Instantiated> {
        let mut state = Instantiating::default();
        let root = (0, Span::default());
        for index in 0..self.functions.len() {
            // One that was only declared by a `trial` can have mistakes.
            let is_checked = self.lowered_functions[index].is_some();
            if is_checked && self.generics_of(index).is_empty() {
                state.index(
                    FnRef {
                        index,
                        args: vec![],
                    },
                    root,
                );
            }
        }
        let none = HashMap::new();
        let mut globals = vec![];
        for index in 0..self.globals.len() {
            let mut value = self.globals[index].lowered.clone().expect(NO_ERRORS);
            self.instantiate_expr(&mut value, &none, &mut state)?;
            globals.push(value);
        }
        let main = self.main().map(|index| ir::Expr::Call {
            function: state.index(
                FnRef {
                    index,
                    args: vec![],
                },
                root,
            ),
            args: vec![],
        });

        let mut functions = vec![];
        while let Some((function, index, site)) = state.queue.pop() {
            let mut lowered = self.lowered_functions[function.index]
                .clone()
                .expect(NO_ERRORS);
            let mut own_args = &function.args[..];
            if let Some(template) = self.functions[function.index].template {
                // Named after the type made from the generic type, rather than
                // the generic type itself.
                let Template {
                    ref generic,
                    ref stand_ins,
                    ..
                } = self.templates[template];
                let generic = &generic.as_ref().expect(NO_ERRORS).name;
                let (args, own) = function.args.split_at(stand_ins.len());
                let instance = self.instance_name(template, args);
                lowered.name =
                    lowered
                        .name
                        .replacen(&format!("::{generic}."), &format!("::{instance}."), 1);
                own_args = own;
            }
            if !own_args.is_empty() {
                let shown: Vec<_> = own_args.iter().map(|arg| arg.name.as_str()).collect();
                lowered.name += &format!("<{}>", shown.join(", "));
            }
            let mut params = self.fn_params(&function);
            state.site = site;
            // The aliases its constraints, and its generic type's, don't give
            // are its arguments'.
            let signature = &self.functions[function.index];
            let own = signature
                .template
                .and_then(|template| self.templates[template].constraints);
            for constraints in signature.constraints.into_iter().chain(own) {
                let (file, span) = site;
                self.cx.file = file;
                self.add_alias_params(constraints, &mut params, span)?;
            }
            for local in &mut lowered.locals {
                *local = self.concrete(*local, &params, &state)?;
            }
            lowered.returns = self.concrete(lowered.returns, &params, &state)?;
            match &mut lowered.body {
                ir::Body::Stmts(stmts) => self.instantiate_block(stmts, &params, &mut state)?,
                ir::Body::Primitive(ir::PrimitiveFn::Layout { ty, .. }) => {
                    *ty = self.concrete(*ty, &params, &state)?;
                }
                // The rest only use the types of their locals and return
                // value, which are already concrete.
                ir::Body::Primitive(
                    ir::PrimitiveFn::Exit
                    | ir::PrimitiveFn::Binary { .. }
                    | ir::PrimitiveFn::IntDivide { .. }
                    | ir::PrimitiveFn::Unary(_)
                    | ir::PrimitiveFn::CallFn
                    | ir::PrimitiveFn::ChoiceTag
                    | ir::PrimitiveFn::NewChoice
                    | ir::PrimitiveFn::OptionTag
                    | ir::PrimitiveFn::ConvertInt { .. }
                    | ir::PrimitiveFn::TryConvertInt { .. }
                    | ir::PrimitiveFn::Allocate
                    | ir::PrimitiveFn::AllocateZeroed
                    | ir::PrimitiveFn::Reallocate
                    | ir::PrimitiveFn::Deallocate
                    | ir::PrimitiveFn::Copy
                    | ir::PrimitiveFn::Read
                    | ir::PrimitiveFn::Write
                    | ir::PrimitiveFn::Element { .. }
                    | ir::PrimitiveFn::Swap,
                ) => {}
            }
            if functions.len() <= index {
                functions.resize_with(index + 1, || None);
            }
            functions[index] = Some(lowered);
        }
        for (index, function) in std::mem::take(&mut state.made_extra) {
            if functions.len() <= index {
                functions.resize_with(index + 1, || None);
            }
            functions[index] = Some(function);
        }
        let functions = functions
            .into_iter()
            .map(|function| function.expect(NO_ERRORS));
        Some(Instantiated {
            functions: functions.collect(),
            globals,
            main,
        })
    }
    /// The `id` of the type with `id`, with what `params` says stand-ins stand
    /// for in place of them, for the use of a function that `state` is making.
    pub(super) fn concrete(
        &mut self,
        id: usize,
        params: &HashMap<usize, Type>,
        state: &Instantiating,
    ) -> Option<usize> {
        if params.is_empty() {
            return Some(id);
        }
        let ty = Type {
            id,
            name: self.types[id].name.clone(),
            parts: None,
        };
        let (file, span) = state.site;
        self.cx.file = file;
        Some(self.substitute(&ty, params, span)?.id)
    }
    /// Makes `stmts` use the functions and types that `state` makes, with
    /// what `params` says stand-ins stand for in place of them. Dropping a
    /// value of a type that doesn't need it, such as a generic type's
    /// parameter that's `Copy`, only evaluates the value, if that does
    /// anything.
    pub(super) fn instantiate_block(
        &mut self,
        stmts: &mut Vec<ir::Stmt>,
        params: &HashMap<usize, Type>,
        state: &mut Instantiating,
    ) -> Option<()> {
        let mut kept = Vec::with_capacity(stmts.len());
        for mut stmt in std::mem::take(stmts) {
            if let ir::Stmt::Expr(ir::Expr::Drop { value, ty }) = &mut stmt {
                let ty = self.concrete(*ty, params, state)?;
                if !self.needs_drop(ty, state) {
                    if is_read(value) {
                        continue;
                    }
                    let value = std::mem::replace(&mut **value, ir::Expr::Error);
                    stmt = ir::Stmt::Expr(value);
                }
            }
            self.instantiate_stmt(&mut stmt, params, state)?;
            kept.push(stmt);
        }
        *stmts = kept;
        Some(())
    }
    /// Makes `stmt` use the functions and types that `state` makes, like
    /// `instantiate_block`.
    pub(super) fn instantiate_stmt(
        &mut self,
        stmt: &mut ir::Stmt,
        params: &HashMap<usize, Type>,
        state: &mut Instantiating,
    ) -> Option<()> {
        match stmt {
            ir::Stmt::Assign { value, .. } | ir::Stmt::Return(value) | ir::Stmt::Expr(value) => {
                self.instantiate_expr(value, params, state)?;
            }
            ir::Stmt::If {
                cond,
                then_block,
                else_block,
            } => {
                self.instantiate_expr(cond, params, state)?;
                self.instantiate_block(then_block, params, state)?;
                self.instantiate_block(else_block, params, state)?;
            }
            ir::Stmt::Match { value, ty, arms } => {
                self.instantiate_expr(value, params, state)?;
                *ty = self.concrete(*ty, params, state)?;
                for arm in arms {
                    self.instantiate_block(&mut arm.body, params, state)?;
                }
            }
            ir::Stmt::Loop(body) => self.instantiate_block(body, params, state)?,
            ir::Stmt::Break(_) | ir::Stmt::Continue(_) => {}
        }
        Some(())
    }
    /// Makes `expr` use the functions and types that `state` makes, like
    /// `instantiate_stmt`.
    pub(super) fn instantiate_expr(
        &mut self,
        expr: &mut ir::Expr,
        params: &HashMap<usize, Type>,
        state: &mut Instantiating,
    ) -> Option<()> {
        match expr {
            ir::Expr::Bool(_) | ir::Expr::Local(_) | ir::Expr::Global(_) | ir::Expr::Error => {}
            ir::Expr::Int { ty, .. } | ir::Expr::Tag { ty, .. } => {
                *ty = self.concrete(*ty, params, state)?;
            }
            ir::Expr::Call { function, args } => {
                *function = self.instantiate_callee(*function, params, state)?;
                for arg in args {
                    self.instantiate_expr(arg, params, state)?;
                }
            }
            ir::Expr::FunctionAddress(function) => {
                let callee = *function;
                *function = self.instantiate_callee(callee, params, state)?;
                let (called, ..) = &self.callees[callee];
                if self.lends_of(called.index).is_tagged() {
                    *function = self.untagged(callee, *function, params, state)?;
                }
            }
            ir::Expr::Construct { group, fields } => {
                *group = self.concrete(*group, params, state)?;
                for field in fields {
                    self.instantiate_expr(field, params, state)?;
                }
            }
            ir::Expr::Field {
                receiver, group, ..
            } => {
                *group = self.concrete(*group, params, state)?;
                self.instantiate_expr(receiver, params, state)?;
            }
            ir::Expr::Stash { value, .. } => self.instantiate_expr(value, params, state)?,
            ir::Expr::Block { stmts, value } => {
                self.instantiate_block(stmts, params, state)?;
                self.instantiate_expr(value, params, state)?;
            }
            ir::Expr::Unreachable(ty) => *ty = self.concrete(*ty, params, state)?,
            ir::Expr::GenericValue {
                receiver,
                ty,
                value,
            } => {
                self.instantiate_expr(receiver, params, state)?;
                let ty = self.concrete(*ty, params, state)?;
                let value = self.concrete(*value, params, state)?;
                let TypeKind::Value(Some(value)) = self.types[value].kind else {
                    unreachable!("`let` parameters stand for integers");
                };
                let int = self.std_type("IntU");
                let value = ir::Expr::Int { value, ty: int.id };
                let receiver = std::mem::replace(&mut **receiver, ir::Expr::Error);
                *expr = match is_read(&receiver) {
                    true => value,
                    // Whatever else evaluating it does still has to happen,
                    // so it's put in a tuple with the integer, which is then
                    // read from that.
                    false => {
                        let receiver_ty = Type {
                            id: ty,
                            name: self.types[ty].name.clone(),
                            parts: None,
                        };
                        let element = |ty| TupleElementType { label: None, ty };
                        let pair = self.tuple_type(vec![element(receiver_ty), element(int)], None);
                        ir::Expr::Field {
                            receiver: Box::new(ir::Expr::Construct {
                                group: pair.id,
                                fields: vec![receiver, value],
                            }),
                            group: pair.id,
                            index: 1,
                        }
                    }
                };
            }
            ir::Expr::Drop { value, ty } => {
                self.instantiate_expr(value, params, state)?;
                let ty = self.concrete(*ty, params, state)?;
                let function = self.drop_function(ty, state);
                let value = std::mem::replace(&mut **value, ir::Expr::Error);
                *expr = ir::Expr::Call {
                    function,
                    args: vec![value],
                };
            }
        }
        Some(())
    }
    /// The function in an `impl` of `Drop` for the type with `id`, if it has
    /// one, along with what its generic type's parameters stand for.
    pub(super) fn custom_drop(&self, id: usize) -> Option<FnRef> {
        let ty = Type {
            id,
            name: String::new(),
            parts: None,
        };
        let (owner, args) = self.owner(&ty);
        let implementation = self.implementations.get(&(owner, self.std_trait("Drop")))?;
        let index = *implementation.functions.get("drop")?;
        Some(FnRef { index, args })
    }
    /// Whether dropping a value of the type with `id`, which is concrete,
    /// does anything, which it only does if it has an `impl` of `Drop`, or
    /// holds a value that does.
    fn needs_drop(&mut self, id: usize, state: &mut Instantiating) -> bool {
        if let Some(&needs) = state.needs_drop.get(&id) {
            return needs;
        }
        let needs = self.custom_drop(id).is_some()
            || self
                .contained_types(id)
                .into_iter()
                .any(|held| self.needs_drop(held, state));
        state.needs_drop.insert(id, needs);
        needs
    }
    /// The index of the function that drops a value of the type with `id`,
    /// which is concrete, made if it hasn't been yet. For a type with an
    /// `impl` of `Drop`, that's its `drop`, which drops its fields itself.
    /// Otherwise, it drops what the value holds: a group's fields, the value
    /// of a choice's option, or a tuple's or array's elements.
    fn drop_function(&mut self, id: usize, state: &mut Instantiating) -> usize {
        if let Some(&index) = state.drops.get(&id) {
            return index;
        }
        if let Some(custom) = self.custom_drop(id) {
            let index = state.index(custom, state.site);
            state.drops.insert(id, index);
            return index;
        }
        let index = state.add();
        state.drops.insert(id, index);
        let mut locals = vec![id];
        let mut body = vec![];
        let held = |value: ir::Expr, function: usize| {
            ir::Stmt::Expr(ir::Expr::Call {
                function,
                args: vec![value],
            })
        };
        match &self.types[id].kind {
            TypeKind::Group(_) | TypeKind::Tuple(_) | TypeKind::Array { .. } => {
                let mut fields = self.contained_types(id);
                if let Some(count) = self.array_count(id) {
                    let count = usize::try_from(count).expect("it's at most `MAX_ELEMENTS`");
                    fields = fields.repeat(count);
                }
                for (field, field_ty) in fields.into_iter().enumerate() {
                    if self.needs_drop(field_ty, state) {
                        let receiver = Box::new(ir::Expr::Local(0));
                        let value = ir::Expr::Field {
                            receiver,
                            group: id,
                            index: field,
                        };
                        body.push(held(value, self.drop_function(field_ty, state)));
                    }
                }
            }
            TypeKind::Choice(_) => {
                let mut arms = vec![];
                for (option, value_ty) in self.contained_types(id).into_iter().enumerate() {
                    let (pattern, arm) = if self.needs_drop(value_ty, state) {
                        let local = locals.len();
                        locals.push(value_ty);
                        let function = self.drop_function(value_ty, state);
                        let arm = vec![held(ir::Expr::Local(local), function)];
                        (ir::Pattern::Binding(local), arm)
                    } else {
                        (ir::Pattern::Any, vec![])
                    };
                    let pattern = ir::Pattern::Option {
                        index: option,
                        value: Box::new(pattern),
                    };
                    arms.push(ir::MatchArm { pattern, body: arm });
                }
                if arms.iter().any(|arm| !arm.body.is_empty()) {
                    body.push(ir::Stmt::Match {
                        value: ir::Expr::Local(0),
                        ty: id,
                        arms,
                    });
                }
            }
            TypeKind::Primitive(_) | TypeKind::Value(_) => {}
        }
        body.push(ir::Stmt::Return(self.unit()));
        let function = ir::Function {
            name: format!("{}.drop", self.types[id].name),
            locals,
            params: 1,
            returns: self.std_type("Unit").id,
            body: ir::Body::Stmts(body),
        };
        state.made_extra.push((index, function));
        index
    }
    /// The index of a function that calls the one at `function`, made from the
    /// one at `callee` in `callees`, which returns a tag along with its value,
    /// as `Checker::tagged_type` says, and only returns the value. An `Fn` can
    /// only be of a function whose parameters are `Copy`, where the tag makes no
    /// difference, and whoever calls it doesn't know about the tag.
    fn untagged(
        &mut self,
        callee: usize,
        function: usize,
        params: &HashMap<usize, Type>,
        state: &mut Instantiating,
    ) -> Option<usize> {
        if let Some(&index) = state.untagged.get(&function) {
            return Some(index);
        }
        let (called, _, span) = self.callees[callee].clone();
        let Signature {
            params: declared,
            returns,
            ..
        } = self.signature_of(&called, span);
        let locals = declared
            .iter()
            .map(|param| self.concrete(param.ty.as_ref().expect(NO_ERRORS).id, params, state))
            .collect::<Option<Vec<_>>>()?;
        let returns = self.concrete(returns.expect(NO_ERRORS).id, params, state)?;
        let tagged = self.tagged_type(Type {
            id: returns,
            name: self.types[returns].name.clone(),
            parts: None,
        });
        let args = (0..locals.len()).map(ir::Expr::Local).collect();
        let value = ir::Expr::Field {
            receiver: Box::new(ir::Expr::Call { function, args }),
            group: tagged.id,
            index: 0,
        };
        let index = state.add();
        state.untagged.insert(function, index);
        let wrapper = ir::Function {
            name: format!("{}.untagged", self.functions[called.index].name),
            params: locals.len(),
            locals,
            returns,
            body: ir::Body::Stmts(vec![ir::Stmt::Return(value)]),
        };
        state.made_extra.push((index, wrapper));
        Some(index)
    }
    /// The index among the functions that `state` makes of the function at
    /// `callee` in `callees`, with what `params` says stand-ins stand for in
    /// place of them in its arguments. A function standing for one of a
    /// constraint's trait's methods is the method its arguments have.
    pub(super) fn instantiate_callee(
        &mut self,
        callee: usize,
        params: &HashMap<usize, Type>,
        state: &mut Instantiating,
    ) -> Option<usize> {
        let (function, file, span) = self.callees[callee].clone();
        self.cx.file = file;
        let args = function
            .args
            .iter()
            .map(|arg| self.substitute(arg, params, span))
            .collect::<Option<Vec<_>>>()?;
        for arg in &args {
            self.check_nesting(self.nesting(arg), &arg.name, span)?;
        }
        let function = self.constrained_callee(
            FnRef {
                index: function.index,
                args,
            },
            span,
        )?;
        Some(state.index(function, (file, span)))
    }
}
