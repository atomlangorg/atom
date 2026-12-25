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
    /// Declares `function`, which isn't in an `impl`, returning its index into
    /// `functions`.
    pub(super) fn declare_fn(&mut self, function: &'a Function) -> usize {
        let full_name = self.full_name(&function.name);
        let index = self.signature(function, full_name);
        self.declare(&function.name, function.span, Binding::Function(index));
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
            name,
            span,
            ..
        } = function;
        let (is_static, span) = (*is_static, *span);
        let index = self.signature(function, full_name);
        let Some(owner) = owner else {
            return index;
        };
        // Methods can share a name if they're told apart by their labels,
        // parameter types or return type, or by one being in an `impl` with
        // constraints, which is more specialised. Otherwise, they must be
        // unique across every file, since a call can't say which file's
        // method it means.
        let clashes = self
            .declared_methods(owner, name, is_static)
            .iter()
            .any(|declared| self.clashes(declared.index, index, span));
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
    /// Whether the functions at `declared` and `index` in `functions`, which
    /// share a name, can't be told apart, where the one at `index` is declared
    /// at `span`. What their generic parameters are called makes no difference.
    fn clashes(&mut self, declared: usize, index: usize, span: Span) -> bool {
        let (first, second) = (&self.functions[declared], &self.functions[index]);
        let is_value = |param: &GenericParam| param.value.is_some();
        let same_generics = first.generics.params.iter().map(is_value).eq(second
            .generics
            .params
            .iter()
            .map(is_value));
        if first.constraints.is_some() || second.constraints.is_some() || !same_generics {
            return false;
        }
        let second = second.clone();
        let args = self.own_fn(index).args;
        let declared = FnRef {
            index: declared,
            args,
        };
        same_signature(&self.signature_of(&declared, span), &second)
    }
    /// Resolves the parameter and return types of `function`, called
    /// `full_name`, returning its index into `functions`.
    pub(super) fn signature(&mut self, function: &'a Function, full_name: String) -> usize {
        let (generics, (params, returns)) = self.generic_fn(function, |checker| {
            let params = function.params.iter();
            let params = params
                .map(|param| ParamSignature::declared(param, checker.resolve_type(&param.ty)))
                .collect();
            (params, checker.resolve_type(&function.ret))
        });
        let template = self.generic_context();
        self.functions.push(Signature {
            name: full_name,
            params,
            returns,
            template,
            generics,
            constraints: self.cx.constraints,
            consuming: function.is_consuming,
            borrows: function.borrows(),
            keeps: function.keeps(),
        });
        self.lowered_functions.push(None);
        self.functions.len() - 1
    }
    /// Declares the generic parameters of `function` while `resolve` resolves
    /// its signature, returning them along with what it returns.
    pub(super) fn generic_fn<T>(
        &mut self,
        function: &'a Function,
        resolve: impl FnOnce(&mut Self) -> T,
    ) -> (Generics<'a>, T) {
        let params = &function.generics;
        let mut seen = HashSet::new();
        for param in params {
            if !seen.insert(&param.name) {
                self.error(param.span, CheckError::Redeclared(param.name.clone()));
            }
        }
        let generics = Generics {
            params,
            stand_ins: self.stand_ins(params),
            outer: self.cx.generics.clone(),
        };
        self.cx.scopes.push(generics.scope());
        let resolved = resolve(self);
        self.cx.scopes.pop();
        (generics, resolved)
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
            generics,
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
            is_static: matches!(kind, FnKind::Static(_)),
            // Parsing only lets a method that borrows `self` return
            // `borrowing`, whose `self` is what it returns part of.
            borrows: borrows.filter(|_| matches!(kind, FnKind::Method(_)) && !consuming),
            can_lend: self.can_lend(index),
            returns_tagged: returns_tagged.clone(),
            sources,
            drops_self: self.drop_fns.contains(&index),
            ..FnContext::new(name, full_name.clone(), returns.clone())
        });
        self.enter_scope();
        let scope = self.cx.scopes.last_mut().expect("entered above");
        scope.extend(generics.scope());
        let Generics {
            stand_ins, outer, ..
        } = generics;
        let own_generics = outer.into_iter().chain(stand_ins).collect();
        let outer_generics = std::mem::replace(&mut self.cx.generics, own_generics);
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
        // If it's a single expression, it returns its value, unless it returns
        // `Unit`, when that isn't used, so it can be any type.
        let used = match &returns {
            Some(returns) if *returns == self.std_type("Unit") => Used::Unused,
            _ => Used::Returned,
        };
        let (mut lowered, returns_always) = self.body(body, used);
        // Its parameters, and the values declared at its top level, are
        // dropped before it finishes without a `return`, which drops them
        // itself.
        lowered.extend(self.exit_scope(returns_always));

        let FnContext { locals, lends, .. } =
            std::mem::replace(&mut self.cx.current_fn, outer_fn).expect("set above");
        self.cx.fn_scope_start = outer_scope_start;
        self.cx.generics = outer_generics;
        self.cx.impl_type = outer_impl_type;
        self.cx.impl_aliases = outer_impl_aliases;
        self.cx.constraints = outer_constraints;

        // A `Unit` function can finish without returning anything.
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
    /// Checks a top-level value called `name`, declared at `span` with `value`
    /// and the type `type_name`, if it has one, as `decl_type` does, where
    /// `value` has control flow in it, which needs a function to run in. So it's
    /// the result of a function of its own, which is called when the program
    /// starts.
    pub(super) fn global_fn(
        &mut self,
        name: &'a str,
        type_name: Option<&TypeName>,
        value: &'a Expr,
        span: Span,
    ) -> Typed {
        let full_name = self.full_name(name);
        self.cx.current_fn = Some(FnContext {
            is_global: true,
            ..FnContext::new(name, full_name.clone(), None)
        });
        self.enter_scope();
        let ((Typed { ty, expr }, _), dropped, never) = self.in_statement(|checker| {
            checker
                .evaluating(|checker| checker.decl_type((Mutability::Let, name), type_name, value))
        });
        let result = self.push_local(ty.clone());
        let mut lowered = vec![ir::Stmt::Assign {
            local: result,
            value: expr,
        }];
        lowered.extend(dropped);
        lowered.extend(self.exit_scope(never));
        if !never {
            lowered.push(ir::Stmt::Return(ir::Expr::Local(result)));
        }
        let function = self.cx.current_fn.take().expect("set above");
        let locals: Option<_> = function
            .locals
            .into_iter()
            .map(|ty| ty.map(|ty| ty.id))
            .collect();
        let made = locals
            .zip(ty.as_ref())
            .map(|(locals, returns)| ir::Function {
                name: full_name.clone(),
                locals,
                params: 0,
                returns: returns.id,
                body: ir::Body::Stmts(lowered),
            });
        self.functions.push(Signature {
            name: full_name,
            params: vec![],
            returns: ty.clone(),
            template: None,
            generics: Generics::default(),
            constraints: None,
            consuming: false,
            borrows: None,
            keeps: None,
        });
        self.lowered_functions.push(made);
        let index = self.functions.len() - 1;
        let function = self.callee(self.own_fn(index), span);
        Typed {
            ty,
            expr: ir::Expr::Call {
                function,
                args: vec![],
            },
        }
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
    /// The stand-ins for the generic parameters that the function at `index` in
    /// `functions` can use: those of the type whose `impl` it's in, then of
    /// the functions it's nested in, then its own.
    pub(super) fn generics_of(&self, index: usize) -> Vec<Type> {
        let Signature {
            template,
            ref generics,
            ..
        } = self.functions[index];
        let of_type = template.map(|template| &self.templates[template].stand_ins);
        of_type
            .into_iter()
            .chain([&generics.outer, &generics.stand_ins])
            .flatten()
            .cloned()
            .collect()
    }
    /// The function at `index` in `functions`, referred to where it's
    /// declared, so the generic parameters it can use stand for themselves.
    pub(super) fn own_fn(&self, index: usize) -> FnRef {
        let args = self.generics_of(index);
        FnRef { index, args }
    }
    /// The function at `index` in `functions`, from an `impl` of a type whose
    /// generic type's parameters stand for `args`. Its own stand for
    /// themselves.
    pub(super) fn fn_ref(&self, index: usize, mut args: Vec<Type>) -> FnRef {
        args.extend(self.functions[index].generics.stand_ins.iter().cloned());
        FnRef { index, args }
    }
    /// Whether `function` has generic parameters of its own, which have to be
    /// worked out when it's used.
    pub(super) fn is_generic_fn(&self, function: &FnRef) -> bool {
        !self.functions[function.index].generics.params.is_empty()
    }
    /// What each generic parameter that `function` can use stands for, by the
    /// `id` of its stand-in.
    pub(super) fn fn_params(&self, function: &FnRef) -> HashMap<usize, Type> {
        self.generics_of(function.index)
            .into_iter()
            .map(|stand_in| stand_in.id)
            .zip(function.args.iter().cloned())
            .collect()
    }
    /// The signature of `function`, with what the generic parameters it can use
    /// stand for in place of them, for the code at `span`.
    pub(super) fn signature_of(&mut self, function: &FnRef, span: Span) -> Signature<'a> {
        let signature = self.functions[function.index].clone();
        let params = self.fn_params(function);
        if params.is_empty() {
            return signature;
        }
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
    /// `function`, shown as `shown`, as a value, which is an `Fn` whose
    /// `RawPointer` holds its address. Calling it unpacks its `Input` into its
    /// parameters. It's used by the code at `span`, as `expected` if that's
    /// known, which its own generic parameters are worked out from.
    pub(super) fn function_value(
        &mut self,
        function: FnRef,
        shown: &str,
        expected: Option<&Type>,
        span: Span,
    ) -> Typed {
        let function = match self.generic_value_args(&function, expected, span) {
            Ok(function) => function,
            Err(params) => {
                let function = shown.to_string();
                self.error(span, CheckError::CannotInferGenericFn { function, params });
                return Typed::UNKNOWN;
            }
        };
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
    /// What's known of what the generic parameters that `function` can use
    /// stand for before it's called: all but its own.
    fn known_args(&self, function: &FnRef) -> Inferring {
        let stand_ins = self.generics_of(function.index);
        let own = self.functions[function.index].generics.stand_ins.len();
        let known = stand_ins.len() - own;
        let args = function.args.iter().take(known).cloned().map(Some);
        Inferring {
            args: args.chain(iter::repeat_n(None, own)).collect(),
            stand_ins,
        }
    }
    /// `function`, with its own generic parameters standing for what they do
    /// in `inferring`, or the names of the ones that aren't known.
    fn inferred_fn(&self, function: &FnRef, inferring: Inferring) -> Result<FnRef, Vec<String>> {
        let Inferring { stand_ins, args } = inferring;
        let unknown: Vec<_> = stand_ins
            .into_iter()
            .zip(&args)
            .filter(|(_, arg)| arg.is_none())
            .map(|(stand_in, _)| stand_in.name)
            .collect();
        match args.into_iter().collect() {
            Some(args) => Ok(FnRef { args, ..*function }),
            None => Err(unknown),
        }
    }
    /// `function`, with its own generic parameters, if it has any, standing for
    /// what makes it `expected` when it's used as a value, or the names of
    /// those that aren't known, for the code at `span`.
    pub(super) fn generic_value_args(
        &mut self,
        function: &FnRef,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<FnRef, Vec<String>> {
        let mut inferring = self.known_args(function);
        if self.is_generic_fn(function)
            && let Some(expected) = expected
        {
            let own = self.own_fn(function.index);
            if let Some(declared) = self.function_type(&own, span) {
                self.infer_from(&declared, expected, &mut inferring);
            }
        }
        self.inferred_fn(function, inferring)
    }
    /// `function`, with its own generic parameters, if it has any, standing for
    /// what they do in a call that's used as `expected`, with arguments of
    /// types `found`, or the names of those that aren't known.
    pub(super) fn generic_call_args(
        &self,
        function: &FnRef,
        found: &[Option<Type>],
        expected: Option<&Type>,
    ) -> Result<FnRef, Vec<String>> {
        let mut inferring = self.known_args(function);
        let signature = &self.functions[function.index];
        if let (Some(returns), Some(expected)) = (&signature.returns, expected) {
            self.infer_from(returns, expected, &mut inferring);
        }
        for (param, found) in signature.params.iter().zip(found) {
            if let (Some(param), Some(found)) = (&param.ty, found) {
                self.infer_from(param, found, &mut inferring);
            }
        }
        self.inferred_fn(function, inferring)
    }
    /// Checks `args`, the arguments of a call at `span` to `function`, called
    /// `name`, which has generic parameters of its own. They're worked out from
    /// what the call returns being used as `expected`, then from the type of
    /// each argument in order, which takes its type from its parameter as far
    /// as it's known by then, though one without a type of its own waits for the
    /// others, as `infer_ahead` says. Returns `function` with what they stand for, or
    /// `None` if that isn't known, which has been reported, along with what
    /// `Checker::args` does.
    pub(super) fn generic_args(
        &mut self,
        function: &FnRef,
        name: &str,
        args: &'a [Arg],
        expected: Option<&Type>,
        span: Span,
    ) -> (Option<FnRef>, CheckedArgs) {
        let Signature {
            params, returns, ..
        } = self.functions[function.index].clone();
        let mut inferring = self.known_args(function);
        if let (Some(returns), Some(expected)) = (&returns, expected) {
            self.infer_from(returns, expected, &mut inferring);
        }
        let mut typed = vec![];
        let mut kept = vec![];
        for (index, arg) in args.iter().enumerate() {
            let param = params.get(index);
            let param_ty = param.and_then(|param| param.ty.as_ref());
            self.infer_ahead(args, &params, index, &mut inferring, span);
            let expected = param_ty.and_then(|ty| self.expected_arg(ty, &inferring, span));
            let later = has_later_control(args, index);
            let param = (param, expected.as_ref());
            let checked = self.arg(arg, param, name, (later, &mut kept));
            if let (Some(param), Some(found)) = (param_ty, &checked.ty) {
                self.infer_from(param, found, &mut inferring);
            }
            typed.push(checked);
        }
        self.settle(kept);
        let checked = split(typed);
        if args.len() != params.len() {
            let error = CheckError::WrongArgumentCount {
                function: name.to_string(),
                expected: params.len(),
                found: args.len(),
            };
            self.error(span, error);
            return (None, checked);
        }
        match self.inferred_fn(function, inferring) {
            Ok(function) => (Some(function), checked),
            Err(params) => {
                // An unknown argument has been reported, and may be why.
                if checked.0.iter().all(Option::is_some) {
                    let function = name.to_string();
                    self.error(span, CheckError::CannotInferGenericFn { function, params });
                }
                (None, checked)
            }
        }
    }
    /// The type that an argument for a parameter of type `param` is expected to
    /// have, for the code at `span`, with a hole for each generic parameter that
    /// `inferring` doesn't know yet.
    pub(super) fn expected_arg(
        &mut self,
        param: &Type,
        inferring: &Inferring,
        span: Span,
    ) -> Option<Type> {
        let mut params = HashMap::new();
        for (stand_in, arg) in inferring.stand_ins.iter().zip(&inferring.args) {
            let arg = match arg {
                Some(arg) => arg.clone(),
                None => self.hole(self.is_value(stand_in)),
            };
            params.insert(stand_in.id, arg);
        }
        self.substitute(param, &params, span)
    }
    /// Adds what the arguments after the one at `index` in `args` show to
    /// `inferring`, if that one takes its type from its parameter in `params`,
    /// as `needs_type` says, and the parameter's type isn't known yet. So in
    /// `map(.none.new(), by: double)`, `double` says what's missing. They're only
    /// tried, since they're evaluated after it, for the code at `span`.
    pub(super) fn infer_ahead(
        &mut self,
        args: &'a [Arg],
        params: &[ParamSignature],
        index: usize,
        inferring: &mut Inferring,
        span: Span,
    ) {
        let param_ty = |index: usize| params.get(index).and_then(|param| param.ty.as_ref());
        let Some(ty) = param_ty(index).filter(|_| needs_type(&args[index].value)) else {
            return;
        };
        // Those with types of their own say more about it than those without.
        let (without, with): (Vec<_>, Vec<_>) =
            (index + 1..args.len()).partition(|&later| needs_type(&args[later].value));
        for later in with.into_iter().chain(without) {
            if !self
                .expected_arg(ty, inferring, span)
                .is_some_and(|ty| self.has_hole(&ty))
            {
                return;
            }
            let Some(later_ty) = param_ty(later) else {
                continue;
            };
            let expected = self.expected_arg(later_ty, inferring, span);
            let value = &args[later].value;
            let (found, _) = self.trial(|checker| checker.expr_as(value, expected.as_ref()).ty);
            if let Some(found) = found {
                self.infer_from(later_ty, &found, inferring);
            }
        }
    }
}

impl<'a> Generics<'a> {
    /// The scope that declares them.
    fn scope(&self) -> HashMap<&'a str, Binding> {
        self.params
            .iter()
            .zip(&self.stand_ins)
            .map(|(param, stand_in)| (param.name.as_str(), Binding::Type(stand_in.clone())))
            .collect()
    }
}
