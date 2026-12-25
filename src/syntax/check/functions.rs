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

//! Functions' signatures and bodies, and functions used as values.

use super::{overloads::same_signature, *};

impl<'a> Checker<'a> {
    /// Declares a function, returning its index into `functions`.
    pub(super) fn declare_fn(
        &mut self,
        name: &'a str,
        span: Span,
        params: &'a [TupleElement],
        ret: &TypeName,
    ) -> usize {
        let index = self.signature(params, ret, self.full_name(name), (false, None, None));
        self.declare(name, span, Binding::Function(index));
        index
    }
    /// Declares `function`, a method or static function of `owner`, the type
    /// whose `impl` declares it, which is `None` if it's unknown, as
    /// `full_name`, returning its index into `functions`.
    pub(super) fn declare_method(
        &mut self,
        owner: Option<&Type>,
        function: &'a Function,
        full_name: String,
    ) -> usize {
        let Function {
            is_static,
            is_consuming,
            name,
            params,
            ret,
            span,
            ..
        } = function;
        let (is_static, span) = (*is_static, *span);
        let ownership = (*is_consuming, function.borrows(), function.keeps());
        let index = self.signature(params, ret, full_name, ownership);
        let Some(owner) = owner else {
            return index;
        };
        // Methods can share a name if they're told apart by their labels,
        // parameter types or return type, or by one being in an `impl` with
        // constraints, which is more specialised. Otherwise, they must be
        // unique across every file, since a call can't say which file's
        // method it means.
        let signature = &self.functions[index];
        let clashes = self
            .declared_methods(owner, name, is_static)
            .iter()
            .map(|declared| &self.functions[declared.index])
            .any(|declared| {
                declared.constraints.is_none()
                    && signature.constraints.is_none()
                    && same_signature(declared, signature)
            });
        let existing = if clashes {
            Some(if is_static {
                MemberKind::StaticFunction
            } else {
                MemberKind::Method
            })
        } else if is_static {
            self.option(owner, name).map(|_| MemberKind::Option)
        } else {
            match self.member(owner, name) {
                Some(Member::Field(_) | Member::Value(_)) => Some(MemberKind::Field),
                _ => None,
            }
        };
        if let Some(existing) = existing {
            self.error(
                span,
                CheckError::MemberRedeclared {
                    ty: owner.clone(),
                    member: name.clone(),
                    existing,
                },
            );
            return index;
        }
        let info = &mut self.types[owner.id];
        let table = if is_static {
            &mut info.statics
        } else {
            &mut info.methods
        };
        table.entry(name).or_default().push(index);
        index
    }
    /// Resolves the parameter and return types of the function called
    /// `full_name`, which is a `consuming fn` if `consuming`, returns
    /// `borrowing` as `borrows` says, and keeps what it consumes as `keeps`
    /// says, returning its index into `functions`.
    pub(super) fn signature(
        &mut self,
        params: &'a [TupleElement],
        ret: &TypeName,
        full_name: String,
        (consuming, borrows, keeps): (bool, Option<Borrows>, Option<Keeps>),
    ) -> usize {
        let params = params
            .iter()
            .map(|param| ParamSignature::declared(param, self.resolve_type(&param.ty)))
            .collect();
        let returns = self.resolve_type(ret);

        let template = self.generic_context();
        self.functions.push(Signature {
            name: full_name,
            params,
            returns,
            template,
            constraints: self.cx.constraints,
            consuming,
            borrows,
            keeps,
        });
        self.lowered_functions.push(None);
        self.functions.len() - 1
    }
    /// Checks the body of the function at `index` in `functions`, returning
    /// what it lends its callers, as `infer_lends` says.
    /// `aliases` and `constraints` are those of the `impl` a method or static
    /// function is in, as indexes into `impl_aliases` and `constraints`.
    /// Other functions keep those of the code they're nested in.
    pub(super) fn fn_body(
        &mut self,
        index: usize,
        name: &'a str,
        span: Span,
        body: &'a [Stmt],
        kind: FnKind,
        (aliases, constraints): (Option<usize>, Option<usize>),
    ) -> Lends {
        let Signature {
            name: full_name,
            params,
            returns,
            consuming,
            borrows,
            ..
        } = self.functions[index].clone();

        let sources = self.lends_of(index);
        let returns_tagged = returns
            .clone()
            .filter(|_| sources.is_tagged())
            .map(|returns| self.tagged_type(returns));

        // The body starts a new function scope holding the parameters. It can
        // see the functions and types declared outside it, but not values.
        let outer_scope_start =
            std::mem::replace(&mut self.cx.fn_scope_start, self.cx.scopes.len());
        let outer_fn = self.cx.current_fn.replace(FnContext {
            name,
            full_name: full_name.clone(),
            returns: returns.clone(),
            is_static: matches!(kind, FnKind::Static(_)),
            // Parsing only lets a method that borrows `self` return
            // `borrowing`, whose `self` is what it returns part of.
            borrows: borrows.filter(|_| matches!(kind, FnKind::Method(_)) && !consuming),
            can_lend: self.can_lend(index),
            returns_tagged: returns_tagged.clone(),
            sources,
            matching: None,
            locals: vec![],
            loops: vec![],
            borrowed: HashMap::new(),
            copying_out: None,
            lent: vec![],
            path_base: None,
            lends: Lends::default(),
            flow: Flow::default(),
            drops: vec![],
            statement_scope: 0,
            temps: vec![],
            stashed: HashMap::new(),
            mixed: HashMap::new(),
            drops_self: self.drop_fns.contains(&index),
        });
        self.enter_scope();
        let outer_impl_type = match &kind {
            FnKind::Method(ty) | FnKind::Static(ty) => self.cx.impl_type.replace(ty.clone()),
            FnKind::Function => self.cx.impl_type.clone(),
        };
        let (outer_impl_aliases, outer_constraints) = match &kind {
            FnKind::Method(_) | FnKind::Static(_) => (
                std::mem::replace(&mut self.cx.impl_aliases, aliases),
                std::mem::replace(&mut self.cx.constraints, constraints),
            ),
            FnKind::Function => (self.cx.impl_aliases, self.cx.constraints),
        };

        // `self` is a keyword, so it can't clash with a parameter. Like any
        // other value, functions nested in the method can't use it. It's
        // borrowed from the caller, along with the parameters, unless they're
        // consumed.
        let mut borrowed = HashMap::new();
        if let FnKind::Method(ty) = kind {
            let local = self.declare_local("self", span, Mutability::Let, ty);
            if !consuming {
                borrowed.insert(local, Borrowed::SelfValue);
            }
        }
        // A parameter without a name still takes its place, but can't be
        // used.
        for param in params {
            let local = match param.name {
                Some(name) => self.declare_local(name, param.span, Mutability::Let, param.ty),
                None => self.add_local(param.ty),
            };
            if !param.consuming {
                borrowed.insert(local, Borrowed::Parameter);
            }
        }
        self.cx.current_fn.as_mut().expect("set above").borrowed = borrowed;
        let param_count = self.cx.current_fn.as_ref().expect("set above").locals.len();
        let (mut lowered, returns_always) = self.stmts(body);
        // Its parameters, and the values declared at its top level, are
        // dropped before it finishes without a `return`, which drops them
        // itself.
        lowered.extend(self.exit_scope(returns_always));

        let FnContext { locals, lends, .. } =
            std::mem::replace(&mut self.cx.current_fn, outer_fn).expect("set above");
        self.cx.fn_scope_start = outer_scope_start;
        self.cx.impl_type = outer_impl_type;
        self.cx.impl_aliases = outer_impl_aliases;
        self.cx.constraints = outer_constraints;

        // A `Unit` function can finish without an explicit `return`.
        if !returns_always {
            match &returns {
                Some(expected) if *expected != self.std_type("Unit") => {
                    self.error(
                        span,
                        CheckError::MissingReturn {
                            function: name.to_string(),
                            expected: expected.clone(),
                        },
                    );
                }
                _ => lowered.push(ir::Stmt::Return(self.unit())),
            }
        }

        self.lowered_functions[index] = locals
            .into_iter()
            .map(|ty| ty.map(|ty| ty.id))
            .collect::<Option<_>>()
            .zip(returns_tagged.or(returns))
            .map(|(locals, returns)| ir::Function {
                name: full_name,
                locals,
                params: param_count,
                returns: returns.id,
                body: ir::Body::Stmts(lowered),
            });
        lends
    }
    /// Records the primitive function called `name` at `index` in
    /// `functions`, such as `exit`, or `and` from an `impl` of the type
    /// called `owner`, such as `Bool`. It must be declared in the standard
    /// library.
    pub(super) fn define_primitive_fn(
        &mut self,
        index: usize,
        owner: Option<&str>,
        name: &str,
        span: Span,
        kind: FnKind,
    ) {
        let shown = match owner {
            Some(owner) => format!("{owner}.{name}"),
            None => name.to_string(),
        };
        if self.files[self.cx.file].package != Some(STDLIB_PACKAGE) {
            self.error(span, CheckError::PrimitiveOutsideStdlib(shown));
            return;
        }
        // Operators work on integers, which may be signed, `Bool`s and
        // `ChoiceTag`s, and are named after the functions they call.
        // Integers divide with `idiv` rather than `/`, so nothing's `divide`
        // is primitive.
        let int = match &kind {
            FnKind::Method(Some(ty)) => self.int_type(ty),
            _ => None,
        };
        let signed = int.is_some_and(|(_, signed)| signed);
        let is_binary = |op: &BinOp| *op != BinOp::Div && op.trait_function().1 == name;
        let is_unary = |op: &UnOp| op.trait_function().1 == name;
        let Signature {
            name: full_name,
            params,
            returns,
            ..
        } = self.functions[index].clone();
        let primitive = match (owner, name) {
            (None, "exit") => ir::PrimitiveFn::Exit,
            (Some(_), _) if let Some(op) = BinOp::ALL.into_iter().find(is_binary) => {
                ir::PrimitiveFn::Binary { op, signed }
            }
            (Some(_), _) if let Some(op) = UnOp::ALL.into_iter().find(is_unary) => {
                ir::PrimitiveFn::Unary(op)
            }
            (Some(_), "idiv") if int.is_some() => ir::PrimitiveFn::IntDivide { signed },
            (Some("Fn"), "call") => ir::PrimitiveFn::CallFn,
            (Some("ChoiceTag"), "new") => ir::PrimitiveFn::ChoiceTag,
            (Some("ChoiceOption"), "new") => ir::PrimitiveFn::NewChoice,
            (Some("ChoiceOption"), "tag") => ir::PrimitiveFn::OptionTag,
            // An integer type's `new` converts from another integer type,
            // giving an `Option` if it can't hold all of its values.
            (Some(_), "new")
                if let FnKind::Static(Some(to)) = &kind
                    && let Some((_, to_signed)) = self.int_type(to) =>
            {
                let from = params.first().and_then(|param| param.ty.as_ref());
                let Some((_, from_signed)) = from.and_then(|from| self.int_type(from)) else {
                    panic!("`{shown}` should convert from an integer");
                };
                if returns.as_ref() == Some(to) {
                    ir::PrimitiveFn::ConvertInt { from_signed }
                } else {
                    ir::PrimitiveFn::TryConvertInt {
                        from_signed,
                        to_signed,
                    }
                }
            }
            // The type it measures is `MemoryLayout`'s argument, which is a
            // stand-in until the function is made for each argument it's used
            // with.
            (Some("MemoryLayout"), "size" | "stride" | "alignment")
                if let FnKind::Static(Some(layout)) = &kind
                    && let Some((_, args)) = self.found_args(layout) =>
            {
                let measure = match name {
                    "size" => ir::Measure::Size,
                    "stride" => ir::Measure::Stride,
                    "alignment" => ir::Measure::Alignment,
                    _ => unreachable!("the arm only matches what `MemoryLayout` measures"),
                };
                ir::PrimitiveFn::Layout {
                    measure,
                    ty: args[0].id,
                }
            }
            (Some("MutableRawPointer"), "allocate") => ir::PrimitiveFn::Allocate,
            (Some("MutableRawPointer"), "allocateZeroed") => ir::PrimitiveFn::AllocateZeroed,
            (Some("MutableRawPointer"), "reallocate") => ir::PrimitiveFn::Reallocate,
            (Some("MutableRawPointer"), "deallocate") => ir::PrimitiveFn::Deallocate,
            // Both raw pointers only hold their address, so either can be
            // copied from.
            (Some("RawPointer" | "MutableRawPointer"), "copy") => ir::PrimitiveFn::Copy,
            // Both pointers only hold their raw pointer.
            (Some("Pointer" | "MutablePointer"), "read") => ir::PrimitiveFn::Read,
            (Some("MutablePointer"), "write") => ir::PrimitiveFn::Write,
            (Some("Array"), "element")
                if let Some((some, _)) =
                    returns.as_ref().and_then(|ty| self.option(ty, "some")) =>
            {
                ir::PrimitiveFn::Element { some }
            }
            (Some("Array"), "swap") => ir::PrimitiveFn::Swap,
            _ => panic!("the compiler doesn't know how to implement `{shown}`"),
        };
        // Like any method, `self` is its first local.
        let receiver = match kind {
            FnKind::Method(ty) => Some(ty),
            FnKind::Function | FnKind::Static(_) => None,
        };
        let locals: Option<Vec<_>> = receiver
            .into_iter()
            .chain(params.into_iter().map(|param| param.ty))
            .map(|ty| Some(ty?.id))
            .collect();
        self.lowered_functions[index] = locals.zip(returns).map(|(locals, returns)| ir::Function {
            name: full_name,
            params: locals.len(),
            locals,
            returns: returns.id,
            body: ir::Body::Primitive(primitive),
        });
    }
    /// The function at `index` in `functions`, referred to where it's
    /// declared, so its generic type's parameters stand for themselves.
    pub(super) fn own_fn(&self, index: usize) -> FnRef {
        let args = match self.functions[index].template {
            Some(template) => self.templates[template].stand_ins.clone(),
            None => vec![],
        };
        FnRef { index, args }
    }
    /// The signature of `function`, with what its generic type's parameters
    /// stand for in place of them, for the code at `span`.
    pub(super) fn signature_of(&mut self, function: &FnRef, span: Span) -> Signature<'a> {
        let signature = self.functions[function.index].clone();
        let Some(template) = signature.template else {
            return signature;
        };
        let params = self.params(template, &function.args);
        let mut substitute =
            |ty: Option<Type>| ty.and_then(|ty| self.substitute(&ty, &params, span));
        Signature {
            params: signature
                .params
                .into_iter()
                .map(|param| ParamSignature {
                    ty: substitute(param.ty),
                    ..param
                })
                .collect(),
            returns: substitute(signature.returns),
            ..signature
        }
    }
    /// The index in `callees` of `function`, which the code at `span` calls
    /// or uses as a value.
    pub(super) fn callee(&mut self, function: FnRef, span: Span) -> usize {
        if let Some(&index) = self.callee_ids.get(&function) {
            return index;
        }
        self.callees.push((function.clone(), self.cx.file, span));
        self.callee_ids.insert(function, self.callees.len() - 1);
        self.callees.len() - 1
    }
    /// The generic type whose `impl` the code being checked is in, as an
    /// index into `templates`, if it's in one, including inside one of its
    /// functions.
    ///
    /// The type of an `impl` whose constraints say what some of its generic
    /// type's parameters are, such as `ChoiceOption<Base, Unit>` for `impl
    /// ChoiceOption where Self.Value == Unit`, is made from its generic type
    /// with those types, and its other parameters stand for themselves.
    pub(super) fn generic_context(&self) -> Option<usize> {
        let Some(Some(ty)) = &self.cx.impl_type else {
            return None;
        };
        let (template, _) = self.types[ty.id].instance.as_ref()?;
        let is_generic = self.templates[*template].generic.as_ref() == Some(ty);
        let is_constrained = self
            .cx
            .constraints
            .is_some_and(|constraints| self.constraints[constraints].template == *template);
        (is_generic || is_constrained).then_some(*template)
    }
    /// The type `Fn<Input, Output>` of `function`, or `None` if it's unknown.
    /// Its `Input` is the tuple its arguments build, which is read by its
    /// labels, since its parameters' names are private to the function. It's
    /// used by the code at `span`.
    pub(super) fn function_type(&mut self, function: &FnRef, span: Span) -> Option<Type> {
        let Signature {
            params, returns, ..
        } = self.signature_of(function, span);
        let input = self.params_tuple(&params)?;
        let template = self.std_template("Fn");
        self.instance(template, vec![input, returns?], span)
    }
    /// `function` as a value, which is an `Fn` whose `RawPointer` holds its
    /// address. Calling it unpacks its `Input` into its parameters. It's used
    /// by the code at `span`.
    pub(super) fn function_value(&mut self, function: FnRef, span: Span) -> Typed {
        let Some(ty) = self.function_type(&function, span) else {
            return Typed::UNKNOWN;
        };
        // Its `Fn`'s `call` borrows the tuple of its arguments, which it
        // would give to the function, which could consume them.
        if let Some((_, args)) = self.found_args(&ty)
            && !self.is_copy(&args[0])
        {
            self.error(span, CheckError::NotCopyFnInput(args[0].clone()));
            return Typed::UNKNOWN;
        }
        let pointer = ir::Expr::Construct {
            group: self.std_type("RawPointer").id,
            fields: vec![ir::Expr::FunctionAddress(self.callee(function, span))],
        };
        Typed {
            expr: ir::Expr::Construct {
                group: ty.id,
                fields: vec![pointer],
            },
            ty: Some(ty),
        }
    }
}
