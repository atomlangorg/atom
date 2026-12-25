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

use super::*;
use crate::syntax::parser::parse;

/// The standard library type called `name`.
fn ty(name: &str) -> Type {
    let mut checker = Checker::new(POINTER_WIDTH);
    checker.add_stdlib();
    checker.check_files();
    checker.std_type(name)
}

/// Parses each `(path, src)` pair as a file, with paths like
/// `/dir/other`.
fn parsed_files(files: &[(&str, &str)]) -> Vec<File> {
    files
        .iter()
        .map(|(path, src)| File {
            path: path[1..].split('/').map(str::to_string).collect(),
            program: parse(src).expect("source should parse"),
        })
        .collect()
}

/// How wide pointers are on the computer that programs are checked for,
/// unless a test says otherwise, which is how wide `IntS` and `IntU` are.
const POINTER_WIDTH: ir::IntWidth = ir::IntWidth::Bits64;

/// Checks each `(path, src)` pair as a file, with paths like
/// `/dir/other`.
fn check_files(files: &[(&str, &str)]) -> Result<(), Vec<FileError>> {
    let result = check(&parsed_files(files), POINTER_WIDTH).map(|_| ());
    // Every error must point at something in the file it's reported in.
    for err in result.as_ref().err().into_iter().flatten() {
        let found = pointed_at(files, err);
        assert!(!found.is_empty(), "`{err}` points at nothing: {err:?}");
    }
    result
}

/// The source that `err`, from checking `files`, points at.
fn pointed_at<'a>(files: &[(&'a str, &'a str)], err: &FileError) -> &'a str {
    let src = files
        .iter()
        .find(|(path, _)| *path == err.file)
        .map(|(_, src)| *src)
        .or_else(|| stdlib_source(&err.file))
        .unwrap_or_else(|| panic!("`{}` should be a file", err.file));
    src.get(err.span.start..err.span.end)
        .unwrap_or_else(|| panic!("`{err}` points outside its file: {err:?}"))
}

/// The source that each error from checking `src` as `/main` points at.
fn pointed_at_top(src: &str) -> Vec<&str> {
    let files = [("/main", src)];
    check_files(&files)
        .expect_err("`src` should have errors")
        .iter()
        .map(|err| pointed_at(&files, err))
        .collect()
}

/// The source that each error from checking `src` as the body of a function
/// points at.
fn pointed_at_body(src: &str) -> Vec<String> {
    let src = format!("fn body() {{\n{src}\n}}");
    pointed_at_top(&src)
        .into_iter()
        .map(str::to_string)
        .collect()
}

fn file_messages(files: &[(&str, &str)]) -> Vec<String> {
    match check_files(files) {
        Ok(()) => vec![],
        Err(errs) => errs.iter().map(ToString::to_string).collect(),
    }
}

/// Checks `src` as the only file, `/main`.
fn check_top(src: &str) -> Result<(), Vec<CheckError>> {
    check_files(&[("/main", src)]).map_err(|errs| errs.into_iter().map(|err| err.error).collect())
}

fn messages_top(src: &str) -> Vec<String> {
    match check_top(src) {
        Ok(()) => vec![],
        Err(errs) => errs.iter().map(ToString::to_string).collect(),
    }
}

/// Checks `src` as the body of a function, since statements other than
/// declarations aren't allowed at the top level.
fn check_body(src: &str) -> Result<(), Vec<CheckError>> {
    check_top(&format!("fn body() {{\n{src}\n}}"))
}

/// The error for the binary operator `op` used on a `Bool`, which doesn't
/// implement the trait it calls.
fn not_implemented(op: &'static str) -> CheckError {
    let (trait_name, _) = BinOp::ALL
        .into_iter()
        .find(|found| found.symbol() == op)
        .expect("`op` is a binary operator")
        .trait_function();
    CheckError::NotImplemented {
        op,
        trait_name,
        found: ty("Bool"),
    }
}

/// The error for `-` used on a `Bool`, which can't be negated.
fn not_negatable() -> CheckError {
    CheckError::NotImplemented {
        op: "-",
        trait_name: "Negate",
        found: ty("Bool"),
    }
}

fn invalid_operand(op: &'static str) -> CheckError {
    CheckError::InvalidOperand {
        op,
        expected: ty("Int"),
        found: ty("Bool"),
    }
}

#[test]
fn accepts_valid_program() {
    assert_eq!(
        check_body("let x = 1\nvar y = x\ny = y + x\ny = -y"),
        Ok(())
    );
}

#[test]
fn accepts_booleans() {
    assert_eq!(check_body("let t = true\nvar b = t\nb = false"), Ok(()));
}

#[test]
fn accepts_boolean_operators() {
    assert_eq!(
        check_body("let t = true\nvar b = !t & (false | t)\nb = !!b | b"),
        Ok(())
    );
}

#[test]
fn rejects_boolean_operators_on_integers() {
    let invalid = |op| CheckError::InvalidOperand {
        op,
        expected: ty("Bool"),
        found: ty("Int"),
    };

    assert_eq!(check_body("let x = true & 1"), Err(vec![invalid("&")]));
    assert_eq!(
        messages("let x = !1"),
        ["operator `!` expects a type that implements `Not`, found `Int`"]
    );
    // `Int` doesn't implement `Or`, so `|` can't be used on it.
    assert_eq!(
        check_body("let x = 1 | 2"),
        Err(vec![CheckError::NotImplemented {
            op: "|",
            trait_name: "Or",
            found: ty("Int"),
        }])
    );
    assert_eq!(
        messages("let x = 1 & true"),
        ["operator `&` expects a type that implements `And`, found `Int`"]
    );
}

#[test]
fn boolean_operators_call_and_and_or() {
    // `Bool` implements `And` and `Or` in the standard library, so they
    // can also be called directly.
    let src = "
        let a: Bool = true.and(false)
        let b: Bool = true.or(false) & a | !a
        ";
    assert_eq!(check_body(src), Ok(()));
}

#[test]
fn not_calls_not_and_keeps_its_type() {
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

        fn f(flags: Flags) -> Flags {
            let a: Bool = true.not() & !!false
            let b: Flags = !flags
            return !!b
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(
            "
            group Flags {
                bits: Int
            }
            fn f(flags: Flags) -> Bool {
                let a: Bool = !flags
                return !()
            }
            "
        ),
        [
            "operator `!` expects a type that implements `Not`, found `Flags`",
            "operator `!` expects a type that implements `Not`, found `()`",
        ]
    );
}

#[test]
fn any_type_implementing_and_or_or_can_use_their_operators() {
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

        fn f(a: Flags, b: Flags) -> Bool {
            // Each side is a `Bool`, which also implements them.
            return a & b | (b | a)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn boolean_operators_need_their_trait_and_the_same_type() {
    assert_eq!(
        messages_top(
            "
            group Flags {
                bits: Int
            }

            // An `and` method alone isn't enough.
            impl Flags {
                fn and(_ rhs: Self) -> Bool {
                    return true
                }
            }

            impl Flags with Or {
                alias Rhs = Self
                alias Output = Bool

                fn or(_ rhs: Self) -> Bool {
                    return true
                }
            }

            fn f(a: Flags) -> Bool {
                let b = a & a
                let c = a | true
                return true | a
            }
            "
        ),
        [
            "operator `&` expects a type that implements `And`, found `Flags`",
            "operator `|` expects `Flags`, found `Bool`",
            "operator `|` expects `Bool`, found `Flags`",
        ]
    );
}

#[test]
fn boolean_operators_do_not_need_their_implementation_imported() {
    let flags = "
        group Flags {
            bits: Int
        }
        ";
    let and = "
        use /flags
        impl Flags with And {
            alias Rhs = Self
            alias Output = Bool

            fn and(_ rhs: Flags) -> Bool {
                return true
            }
        }
        ";
    assert_eq!(
        check_files(&[
            ("/flags", flags),
            ("/and", and),
            (
                "/main",
                "use /flags\nfn f(a: Flags) -> Bool {\nreturn a & a\n}"
            ),
        ]),
        Ok(())
    );
}

#[test]
fn only_the_stdlib_can_declare_primitive_methods() {
    assert_eq!(
        messages_top(
            "
            trait Flip {
                fn flip() -> Self
            }
            impl Bool with Flip {
                primitive fn flip() -> Self
            }
            "
        ),
        ["`Bool.flip` can't be a primitive, since only the standard library can declare them"]
    );
}

#[test]
fn boolean_operators_produce_booleans() {
    assert_eq!(
        check_body("let x = (true | false) + 1"),
        Err(vec![not_implemented("+")])
    );
    assert_eq!(
        check_body("var n = 0\nn = !false"),
        Err(vec![CheckError::AssignTypeMismatch {
            name: "n".to_string(),
            expected: ty("Int"),
            found: ty("Bool"),
        }])
    );
}

#[test]
fn rejects_mixing_negations() {
    // `-` needs a signed integer and `!` needs a `Bool`, so `-!x` and
    // `!-x` can never be valid.
    assert_eq!(check_body("let x = -!true"), Err(vec![not_negatable()]));
}

#[test]
fn rejects_assignment_without_declaration() {
    assert_eq!(
        check_body("x = 1"),
        Err(vec![CheckError::Undeclared("x".to_string())])
    );
}

#[test]
fn rejects_assignment_to_constant() {
    assert_eq!(
        check_body("let x = 1\nx = 2"),
        Err(vec![CheckError::AssignToConstant("x".to_string())])
    );
}

#[test]
fn rejects_use_of_undeclared_name() {
    assert_eq!(
        check_body("let x = y + 1"),
        Err(vec![CheckError::Undeclared("y".to_string())])
    );
}

#[test]
fn rejects_self_reference_in_declaration() {
    assert_eq!(
        check_body("var x = x"),
        Err(vec![CheckError::Undeclared("x".to_string())])
    );
}

#[test]
fn rejects_redeclaration() {
    for src in [
        "let x = 1\nlet x = 2",
        "var x = 1\nlet x = 2",
        "let x = 1\nvar x = 2",
    ] {
        assert_eq!(
            check_body(src),
            Err(vec![CheckError::Redeclared("x".to_string())]),
            "{src:?}"
        );
    }
}

#[test]
fn accepts_comparisons_of_integers_and_booleans() {
    let src = "
        let a: Bool = 1 == 2
        let b: Bool = 1 + 2 != 3
        let c: Bool = true == false
        let d: Bool = (a != b) == !c
        ";
    assert_eq!(check_body(src), Ok(()));
}

#[test]
fn comparisons_produce_booleans() {
    assert_eq!(
        check_body("let x = (1 == 1) + 1"),
        Err(vec![not_implemented("+")])
    );
}

#[test]
fn rejects_comparing_different_types() {
    // The right operand must have the left operand's type.
    assert_eq!(
        check_body("let x = 1 == true"),
        Err(vec![invalid_operand("==")])
    );
    assert_eq!(
        check_body("let x = false != 0"),
        Err(vec![CheckError::InvalidOperand {
            op: "!=",
            expected: ty("Bool"),
            found: ty("Int"),
        }])
    );
}

#[test]
fn rejects_comparing_other_types() {
    // `Unit` doesn't implement `Equate`.
    let incomparable = |op| CheckError::NotImplemented {
        op,
        trait_name: "Equate",
        found: ty("Unit"),
    };
    assert_eq!(
        check_body("let x = () == ()"),
        Err(vec![incomparable("==")])
    );
    assert_eq!(check_body("let x = () != 1"), Err(vec![incomparable("!=")]));
    assert_eq!(
        messages("let x = () == ()"),
        vec!["operator `==` expects a type that implements `Equate`, found `()`"]
    );
}

#[test]
fn accepts_ordering_integers() {
    let src = "
        let a: Bool = 1 < 2
        let b: Bool = 1 + 2 <= 3
        let c: Bool = 4 > 5 * 6
        let d: Bool = -7 >= 8 & a
        ";
    assert_eq!(check_body(src), Ok(()));
}

#[test]
fn rejects_ordering_other_types() {
    assert_eq!(
        check_body("let x = true < false"),
        Err(vec![not_implemented("<")])
    );
    assert_eq!(
        check_body("let x = 1 <= true"),
        Err(vec![invalid_operand("<=")])
    );
    assert_eq!(
        check_body("let x = () > ()"),
        Err(vec![CheckError::NotImplemented {
            op: ">",
            trait_name: "Compare",
            found: ty("Unit"),
        }])
    );
    assert_eq!(
        messages("let x = true >= false"),
        vec!["operator `>=` expects a type that implements `Compare`, found `Bool`"]
    );
}

#[test]
fn accepts_bitwise_operators_on_integers() {
    let src = "
        fn f(byte: IntU8, small: IntS8, amount: Int) {
            let a: IntU8 = byte .& 15 .| 1 .^ byte
            let b: IntS8 = .!small .& -1
            let c: Int = .!1 .^ 2
            let d: IntU8 = byte .< amount .> 1
            let e: IntU8 = 1 .< amount
            let f: IntU8 = byte + (1 .< 3)
            let g: Bool = 3 .& 1 == 1
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn rejects_bitwise_operators_on_booleans() {
    assert_eq!(
        check_body("let x = true .& 1"),
        Err(vec![not_implemented(".&")])
    );
    assert_eq!(
        check_body("let x = 1 .| false"),
        Err(vec![invalid_operand(".|")])
    );
    assert_eq!(
        check_body("let x = true .^ true"),
        Err(vec![not_implemented(".^")])
    );
    assert_eq!(
        messages("let x = .!false"),
        vec!["operator `.!` expects a type that implements `BitNot`, found `Bool`"]
    );
}

#[test]
fn only_unsigned_integers_can_be_shifted() {
    assert_eq!(
        messages_top(
            "
            fn f(byte: IntU8, small: IntS8) {
                let a = small .< 1
                let b = 1 .> 2
                let c = true .< 1
                let d = byte .> true
                let e: IntU8 = small .< byte
                let f = byte .< byte
            }
            "
        ),
        [
            "operator `.<` expects a type that implements `ShiftLeft`, found `IntS8`",
            "operator `.>` expects a type that implements `ShiftRight`, found `Int`",
            "operator `.<` expects a type that implements `ShiftLeft`, found `Bool`",
            "operator `.>` expects `Int`, found `Bool`",
            "operator `.<` expects a type that implements `ShiftLeft`, found `IntS8`",
            "operator `.<` expects `Int`, found `IntU8`",
        ]
    );
}

#[test]
fn shifts_have_the_type_of_what_is_shifted() {
    assert_eq!(
        messages_top(
            "
            fn f(byte: IntU8, amount: Int) {
                let a: IntU64 = byte .< amount
            }
            "
        ),
        ["cannot assign `IntU8` to `a`, which has type `IntU64`"]
    );
}

#[test]
fn comparisons_with_unknown_operands_do_not_cascade() {
    assert_eq!(
        check_body("let x = y == 1"),
        Err(vec![CheckError::Undeclared("y".to_string())])
    );
    assert_eq!(
        check_body("let x = () == y"),
        Err(vec![
            CheckError::NotImplemented {
                op: "==",
                trait_name: "Equate",
                found: ty("Unit"),
            },
            CheckError::Undeclared("y".to_string()),
        ])
    );
}

#[test]
fn rejects_arithmetic_on_booleans() {
    assert_eq!(
        check_body("let x = true + 1"),
        Err(vec![not_implemented("+")])
    );
    assert_eq!(
        check_body("let x = 1 - false"),
        Err(vec![invalid_operand("-")])
    );
    assert_eq!(check_body("let x = -true"), Err(vec![not_negatable()]));
    assert_eq!(
        check_body("let x = 4 * (true)"),
        Err(vec![invalid_operand("*")])
    );
    assert_eq!(
        check_body("let b = true\nlet x = b * b"),
        Err(vec![not_implemented("*")])
    );
}

#[test]
fn integers_are_divided_with_idiv() {
    assert_eq!(check_body("let x: Int = 7.idiv(2)"), Ok(()));
    assert_eq!(
        check_body("let byte: IntU8 = 7\nlet half: IntU8 = byte.idiv(2)"),
        Ok(())
    );
    assert_eq!(
        check_body("let x = 7 / 2"),
        Err(vec![CheckError::DividedInteger { found: ty("Int") }])
    );
    assert_eq!(
        check_body("let byte: IntU8 = 7\nlet half = byte / 2"),
        Err(vec![CheckError::DividedInteger { found: ty("IntU8") }])
    );
    assert_eq!(
        messages("let x = 7 / 2"),
        [
            "`Int` is an integer, so it's divided with `idiv` rather than `/`, as in \
          `a.idiv(b)`, which rounds towards zero"
        ]
    );
    // Types other than integers still need `Divide` for `/`.
    assert_eq!(
        check_body("let x = true / false"),
        Err(vec![not_implemented("/")])
    );
}

#[test]
fn every_integer_type_has_a_remainder() {
    for name in [
        "Int", "IntS", "IntS8", "IntS16", "IntS32", "IntS64", "IntU", "IntU8", "IntU16", "IntU32",
        "IntU64",
    ] {
        // Literals take their type from the other operand, or from how the
        // result is used.
        let src = format!(
            "
            let a: {name} = 7 % 2
            let b: {name} = a % 2
            let c: {name} = 7 % a
            let d: {name} = a.remainder(by: b)
            "
        );
        assert_eq!(check_body(&src), Ok(()), "{name}");
    }
    assert_eq!(
        check_body("let x = 7 % true"),
        Err(vec![invalid_operand("%")])
    );
    assert_eq!(
        check_body("let x = true % false"),
        Err(vec![not_implemented("%")])
    );
}

#[test]
fn rejects_assignment_of_different_type() {
    assert_eq!(
        check_body("var x = 1\nx = true"),
        Err(vec![CheckError::AssignTypeMismatch {
            name: "x".to_string(),
            expected: ty("Int"),
            found: ty("Bool"),
        }])
    );
    assert_eq!(
        check_body("var b = false\nb = 1 + 2"),
        Err(vec![CheckError::AssignTypeMismatch {
            name: "b".to_string(),
            expected: ty("Bool"),
            found: ty("Int"),
        }])
    );
}

#[test]
fn does_not_cascade_errors() {
    // `x` has no known type, so later uses of it report nothing further.
    assert_eq!(
        check_body("var x = y\nlet z = x + 1\nx = true"),
        Err(vec![CheckError::Undeclared("y".to_string())])
    );
    assert_eq!(
        check_body("let x = -true\nlet y = x + 1"),
        Err(vec![not_negatable()])
    );
}

#[test]
fn type_errors_use_type_names() {
    let messages = |src| {
        check_body(src)
            .unwrap_err()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        messages("let x = true + 1"),
        ["operator `+` expects a type that implements `Add`, found `Bool`"]
    );
    assert_eq!(
        messages("var b = false\nb = 1"),
        ["cannot assign `Int` to `b`, which has type `Bool`"]
    );
    assert_eq!(
        messages("if 1 {}"),
        ["`if` condition must be `Bool`, found `Int`"]
    );
    assert_eq!(messages("let x: int = 1"), ["unknown type `int`"]);
}

#[test]
fn accepts_matching_explicit_types() {
    assert_eq!(
        check_body(
            "
            let x: Int = 3
            var y: Bool = true
            var z: Int = x * 2
            y = !y
            z = 4
            "
        ),
        Ok(())
    );
}

#[test]
fn rejects_value_of_wrong_explicit_type() {
    assert_eq!(
        check_body("let x: Int = true"),
        Err(vec![CheckError::AssignTypeMismatch {
            name: "x".to_string(),
            expected: ty("Int"),
            found: ty("Bool"),
        }])
    );
    assert_eq!(
        check_body("var y: Bool = 1 + 2"),
        Err(vec![CheckError::AssignTypeMismatch {
            name: "y".to_string(),
            expected: ty("Bool"),
            found: ty("Int"),
        }])
    );
}

#[test]
fn rejects_unknown_types() {
    for name in ["Foo", "int", "bool", "x"] {
        assert_eq!(
            check_body(&format!("let x: {name} = 1")),
            Err(vec![CheckError::UnknownType(name.to_string())]),
            "{name:?}"
        );
    }
}

#[test]
fn explicit_type_is_used_after_a_mismatch() {
    // `x` is an `Int` as written, so only the declaration is an error.
    assert_eq!(
        check_body("var x: Int = true\nx = 1\nlet y = x + 1"),
        Err(vec![CheckError::AssignTypeMismatch {
            name: "x".to_string(),
            expected: ty("Int"),
            found: ty("Bool"),
        }])
    );
}

#[test]
fn unknown_type_does_not_cascade() {
    assert_eq!(
        check_body("var x: Foo = 1\nx = true\nlet y = x + 1"),
        Err(vec![CheckError::UnknownType("Foo".to_string())])
    );
}

#[test]
fn own_names_come_before_std_names() {
    // `/main` and `stdlib/int` are different files, so both can declare
    // `Int`, and in `/main` a bare `Int` means its own.
    assert_eq!(
        messages_top(
            "
            group Int {}
            let a: Int = 1
            let b: int::Int = 1
            fn f(x: main::Int) -> bool::Bool {
                return true
            }
            "
        ),
        ["cannot assign `Int` to `a`, which has type `Int`"]
    );
}

#[test]
fn functions_can_reuse_std_names() {
    // Like any other outer name.
    assert_eq!(
        check_body(
            "
            fn f(Int: Int) {
                let Bool = 1
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn std_types_are_groups() {
    assert_eq!(
        check_body(
            "
            group Wrapper {
                int: Int
                bool: Bool
                unit: Unit
            }
            fn unwrap(wrapper: Wrapper) -> Wrapper {
                return wrapper
            }
            "
        ),
        Ok(())
    );
    assert_eq!(
        messages("fn f(flag: Bool) -> Int {\nreturn flag\n}"),
        ["`f` must return `Int`, found `Bool`"]
    );
}

#[test]
fn accepts_if_else() {
    assert_eq!(
        check_body(
            "
            let a = true
            var x = 0
            if a {
                x = 1
            } else if !a {
                x = 2
            } else {
                x = 3
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn rejects_non_boolean_condition() {
    assert_eq!(
        check_body("if 1 + 2 {}"),
        Err(vec![CheckError::ConditionNotBool {
            keyword: "if",
            found: ty("Int")
        }])
    );
    assert_eq!(
        check_body("if true {} else if 0 {}"),
        Err(vec![CheckError::ConditionNotBool {
            keyword: "if",
            found: ty("Int")
        }])
    );
    // An undeclared condition is only reported once.
    assert_eq!(
        check_body("if c {}"),
        Err(vec![CheckError::Undeclared("c".to_string())])
    );
}

#[test]
fn accepts_require_whose_else_never_finishes() {
    assert_eq!(
        check_top(
            "
            fn fail() -> Never {
                exit()
            }
            fn f(a: Bool, b: Bool) -> Int {
                let ready = a & b
                require ready else {
                    return 0
                }
                require a else {
                    exit()
                }
                require b else {
                    if a {
                        return 1
                    } else {
                        fail()
                    }
                }
                require !b else {
                    match a {
                        true => {
                            return 2
                        }
                        false => {
                            return 3
                        }
                    }
                }
                return 4
            }
            fn g(a: Bool) {
                require a else {
                    return
                }
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn rejects_require_whose_else_can_finish() {
    assert_eq!(
        check_body("require true else {}"),
        Err(vec![CheckError::RequireElseFinishes])
    );
    assert_eq!(
        check_body(
            "
            let a = true
            var x = 0
            require a else {
                x = 1
            }
            "
        ),
        Err(vec![CheckError::RequireElseFinishes])
    );
    assert_eq!(
        check_body(
            "
            let a = true
            require a else {
                if !a {
                    return
                }
            }
            "
        ),
        Err(vec![CheckError::RequireElseFinishes])
    );
    let message = "the `else` of `require` must not finish, so it needs to `return`, `break`, \
                   `continue`, or call a function that returns `Never`, such as `exit()`, on \
                   every path";
    assert_eq!(messages("require true else {}"), [message]);
}

#[test]
fn loops_only_finish_when_a_break_leaves_them() {
    // Nothing leaves these loops, so the code after them can't run, and they
    // don't need a `return` after them.
    assert_eq!(
        check_top(
            "
            fn forever() -> Int {
                loop {}
            }

            fn first(above limit: Int) -> Int {
                var n = 0
                search: loop {
                    n = n + 1
                    if n > limit {
                        return n
                    }
                    continue search
                }
            }

            fn never() -> Never {
                loop {}
            }
            "
        ),
        Ok(())
    );
    // Leaving the outer loop from the inner one means the outer one can
    // finish, so a `return` is needed after it.
    assert_eq!(
        check_top(
            "
            fn f() -> Int {
                outer: loop {
                    loop {
                        break outer
                    }
                }
            }
            "
        ),
        Err(vec![CheckError::MissingReturn {
            function: "f".to_string(),
            expected: ty("Int"),
        }])
    );
}

#[test]
fn break_and_continue_never_finish() {
    assert_eq!(
        check_body(
            "
            let a = true
            outer: loop {
                require a else {
                    continue outer
                }
                require a else {
                    break outer
                }
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn break_and_continue_need_a_loop_around_them_with_their_label() {
    let not_found = |keyword, label: &str| CheckError::LabelNotFound {
        keyword,
        label: label.to_string(),
    };
    assert_eq!(
        check_body("break outer"),
        Err(vec![not_found("break", "outer")])
    );
    assert_eq!(
        check_body("loop {\ncontinue outer\n}"),
        Err(vec![not_found("continue", "outer")])
    );
    // Only loops it's inside count, and not ones outside its function.
    assert_eq!(
        check_body(
            "
            first: loop {
                break first
            }
            second: loop {
                break first
            }
            "
        ),
        Err(vec![not_found("break", "first")])
    );
    assert_eq!(
        check_body(
            "
            outer: loop {
                fn inner() {
                    continue outer
                }
            }
            "
        ),
        Err(vec![not_found("continue", "outer")])
    );
    assert_eq!(
        messages("break outer"),
        ["`break outer` isn't inside a loop labelled `outer` in the same function"]
    );
}

#[test]
fn break_and_continue_need_no_label_inside_one_loop() {
    // Loops one after another aren't inside each other, and neither are ones
    // in a function nested in a loop. A loop can still have a label.
    assert_eq!(
        check_body(
            "
            let a = true
            loop {
                if a {
                    continue
                }
                break
            }
            labelled: loop {
                fn f() {
                    loop {
                        break
                    }
                }
                require a else {
                    break
                }
                break labelled
            }
            "
        ),
        Ok(())
    );
    // Before and after a loop nested in it, they're still only inside one.
    assert_eq!(
        check_body(
            "
            let a = true
            outer: loop {
                if a {
                    continue
                }
                loop {
                    break outer
                }
                break
            }
            "
        ),
        Ok(())
    );
    // Without a label, a `break` still means the loop can finish, so a
    // `return` is needed after it.
    assert_eq!(
        check_top(
            "
            fn f() -> Int {
                loop {
                    break
                }
            }
            "
        ),
        Err(vec![CheckError::MissingReturn {
            function: "f".to_string(),
            expected: ty("Int"),
        }])
    );
}

#[test]
fn break_and_continue_need_a_label_inside_more_than_one_loop() {
    // They need one even if the loops have labels, and however deep in other
    // blocks they are.
    assert_eq!(
        check_body(
            "
            let a = true
            outer: loop {
                if a {
                    inner: loop {
                        require a else {
                            continue
                        }
                        break
                    }
                }
                break
            }
            "
        ),
        Err(vec![
            CheckError::LabelRequired("continue"),
            CheckError::LabelRequired("break"),
        ])
    );
    assert_eq!(
        messages(
            "
            loop {
                loop {
                    break
                }
            }
            "
        ),
        ["`break` needs a loop's label when it's inside more than one, as in `break outer`"]
    );
}

#[test]
fn break_and_continue_need_a_loop_around_them() {
    assert_eq!(
        check_body("break"),
        Err(vec![CheckError::LoopNotFound("break")])
    );
    assert_eq!(
        check_body(
            "
            loop {
                fn inner() {
                    continue
                }
            }
            "
        ),
        Err(vec![CheckError::LoopNotFound("continue")])
    );
    assert_eq!(
        messages("continue"),
        ["`continue` isn't inside a loop in the same function"]
    );
}

#[test]
fn loops_cannot_reuse_the_label_of_a_loop_they_are_inside() {
    let src = "
        outer: loop {
            outer: loop {
                break outer
            }
        }
        ";
    assert_eq!(
        check_body(src),
        Err(vec![CheckError::LabelRedeclared("outer".to_string())])
    );
    assert_eq!(
        messages(src),
        ["`outer` already labels a loop that this one is inside"]
    );
    // Loops one after another can share a label, and so can loops in a
    // function nested in one.
    assert_eq!(
        check_body(
            "
            again: loop {
                break again
            }
            again: loop {
                fn f() {
                    again: loop {
                        break again
                    }
                }
                break again
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn loops_check_their_block_in_its_own_scope() {
    assert_eq!(
        check_body(
            "
            outer: loop {
                let x = 1
                let y = missing
                break outer
            }
            let z = x
            "
        ),
        Err(vec![
            CheckError::Undeclared("missing".to_string()),
            CheckError::Undeclared("x".to_string()),
        ])
    );
}

#[test]
fn require_checks_its_condition_and_block() {
    assert_eq!(
        check_body("require 1 else {\nreturn\n}"),
        Err(vec![CheckError::ConditionNotBool {
            keyword: "require",
            found: ty("Int"),
        }])
    );
    assert_eq!(
        messages("require 1 else {\nreturn\n}"),
        ["`require` condition must be `Bool`, found `Int`"]
    );
    // What the `else` block declares isn't visible after it.
    assert_eq!(
        check_body(
            "
            require true else {
                let x = 1
                return
            }
            let y = x
            "
        ),
        Err(vec![CheckError::Undeclared("x".to_string())])
    );
}

#[test]
fn require_alone_doesnt_return_on_every_path() {
    // Its condition can be true, so the code after it still has to return.
    assert_eq!(
        check_body(
            "
            fn f(c: Bool) -> Int {
                require c else {
                    return 0
                }
            }
            "
        ),
        Err(vec![CheckError::MissingReturn {
            function: "f".to_string(),
            expected: ty("Int"),
        }])
    );
}

#[test]
fn if_binds_its_pattern_only_in_its_first_block() {
    assert_eq!(
        check_top(
            "
            fn f(_ user: Option<Int>) -> Int {
                if user => .some.new(let u) {
                    return u
                } else if (user, 2) => (.none.new(_), let n) {
                    return n
                }
                return 0
            }
            "
        ),
        Ok(())
    );
    let undeclared = || Err(vec![CheckError::Undeclared("u".to_string())]);
    assert_eq!(
        check_body(
            "
            let user = Option.some.new(1)
            if user => .some.new(let u) {} else {
                let x = u
            }
            "
        ),
        undeclared()
    );
    assert_eq!(
        check_body(
            "
            let user = Option.some.new(1)
            if user => .some.new(let u) {}
            let x = u
            "
        ),
        undeclared()
    );
}

#[test]
fn require_binds_its_pattern_only_after_it() {
    assert_eq!(
        check_top(
            "
            fn f(_ user: Option<Int>) -> Int {
                require user => .some.new(let u) else {
                    return 0
                }
                require u => 3 else {
                    exit()
                }
                return u
            }
            "
        ),
        Ok(())
    );
    assert_eq!(
        check_body(
            "
            let user = Option.some.new(1)
            require user => .some.new(let u) else {
                let x = u
                return
            }
            "
        ),
        Err(vec![CheckError::Undeclared("u".to_string())])
    );
    // Its `else` must still never finish.
    assert_eq!(
        check_body(
            "
            let user = Option.some.new(1)
            require user => .some.new(let u) else {}
            "
        ),
        Err(vec![CheckError::RequireElseFinishes])
    );
}

#[test]
fn conditions_check_their_patterns_like_match_arms() {
    // Patterns don't have to match every value, and their values can be
    // any type.
    assert_eq!(check_body("if 1 => 2 {}"), Ok(()));
    assert_eq!(
        messages(
            "
            let user = Option.some.new(1)
            if user => true {}
            "
        ),
        ["pattern `true` can't match `Option<Int>`"]
    );
    assert_eq!(
        messages(
            "
            let user = Option.some.new(1)
            require user => .circle.new(let r) else {
                return
            }
            "
        ),
        ["`Option<Int>` has no option `circle`"]
    );
    // A binding can't reuse a name, even after a `require`'s `else`.
    assert_eq!(
        check_body(
            "
            let u = 1
            let user = Option.some.new(1)
            require user => .some.new(let u) else {
                return
            }
            "
        ),
        Err(vec![CheckError::Redeclared("u".to_string())])
    );
    // Uses of a binding whose pattern has an error aren't reported.
    assert_eq!(
        check_body(
            "
            if missing => .some.new(let u) {
                let x = u
            }
            "
        ),
        Err(vec![CheckError::Undeclared("missing".to_string())])
    );
}

#[test]
fn checks_statements_inside_blocks() {
    assert_eq!(
        check_body(
            "
            let x = 1
            if true {
                x = 2
            } else {
                let y = z
            }
            "
        ),
        Err(vec![
            CheckError::AssignToConstant("x".to_string()),
            CheckError::Undeclared("z".to_string()),
        ])
    );
}

#[test]
fn blocks_can_use_and_assign_outer_names() {
    assert_eq!(
        check_body(
            "
            let a = 1
            var b = 2
            if true {
                if true {
                    b = a + b
                }
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn block_declarations_are_not_visible_outside() {
    assert_eq!(
        check_body(
            "
            if true {
                let y = 1
            }
            let z = y
            "
        ),
        Err(vec![CheckError::Undeclared("y".to_string())])
    );
    assert_eq!(
        check_body(
            "
            if true {
                let y = 1
            } else {
                y = 2
            }
            "
        ),
        Err(vec![CheckError::Undeclared("y".to_string())])
    );
}

#[test]
fn separate_blocks_can_reuse_names() {
    assert_eq!(
        check_body(
            "
            if true {
                let y = 1
            } else {
                let y = false
            }
            let y = 2
            "
        ),
        Ok(())
    );
}

#[test]
fn rejects_shadowing_outer_names() {
    assert_eq!(
        check_body(
            "
            let x = 1
            if true {
                let x = 2
            }
            "
        ),
        Err(vec![CheckError::Redeclared("x".to_string())])
    );
}

#[test]
fn errors_are_in_the_order_they_are_written() {
    // Types are declared before function bodies are checked, but their
    // errors still come after the errors written before them.
    let src = "
        fn f() {
            let x: Missing = y
        }
        group Twice {}
        group Twice {}
        ";
    assert_eq!(
        messages_top(src),
        [
            "unknown type `Missing`",
            "`y` is not declared",
            "`Twice` is already declared",
        ]
    );
}

#[test]
fn reports_every_error() {
    assert_eq!(
        check_body("let x = 1\nx = 2\ny = z"),
        Err(vec![
            CheckError::AssignToConstant("x".to_string()),
            CheckError::Undeclared("y".to_string()),
            CheckError::Undeclared("z".to_string()),
        ])
    );
}

fn messages(src: &str) -> Vec<String> {
    match check_body(src) {
        Ok(()) => vec![],
        Err(errs) => errs.iter().map(ToString::to_string).collect(),
    }
}

#[test]
fn accepts_function_definition_and_calls() {
    assert_eq!(
        check_body(
            "
            fn addFive(to value: Int) -> Int {
                return value + 5
            }
            let x: Int = addFive(to: 3)
            let y = addFive(to: addFive(to: x))
            addFive(to: 1) // The result can be ignored.
            "
        ),
        Ok(())
    );
}

#[test]
fn accepts_all_label_forms() {
    assert_eq!(
        check_body(
            "
            fn f(a: Int, to b: Bool, _ c: Int) -> Bool {
                return b & !b | b
            }
            let r: Bool = f(a: 1, to: true, 2)
            "
        ),
        Ok(())
    );
}

#[test]
fn accepts_function_without_return_type() {
    assert_eq!(
        check_body(
            "
            fn reset() {
                var count = 1
                count = 0
                return
            }
            reset()
            "
        ),
        Ok(())
    );
}

#[test]
fn functions_cannot_capture_values() {
    assert_eq!(
        messages(
            "
            let step = 2
            var total = 0
            fn add(amount: Int) {
                total = total + amount * step
            }
            add(amount: 3)
            "
        ),
        [
            "functions can't use `total`, because it is declared outside the function",
            "functions can't use `total`, because it is declared outside the function",
            "functions can't use `step`, because it is declared outside the function",
        ]
    );
    // Not even from an enclosing function, or a block around them.
    assert_eq!(
        check_body(
            "
            fn outer(x: Int) {
                let y = 1
                fn inner() -> Int {
                    return x + y
                }
            }
            if true {
                let z = 1
                fn f() -> Int {
                    return z
                }
            }
            "
        ),
        Err(vec![
            CheckError::Captured("x".to_string()),
            CheckError::Captured("y".to_string()),
            CheckError::Captured("z".to_string()),
        ])
    );
}

#[test]
fn functions_can_use_outer_functions_and_types() {
    assert_eq!(
        check_body(
            "
            fn outer() {
                group Point {}
                fn helper(point: Point) {}
                fn inner(point: Point) {
                    helper(point: point)
                    outer()
                }
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn functions_can_recurse() {
    assert_eq!(
        check_body(
            "
            fn sum(upTo n: Int, acc: Int) -> Int {
                return sum(upTo: n - 1, acc: acc + n)
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn top_level_functions_can_be_used_in_any_order() {
    assert_eq!(
        check_top(
            "
            let x: Int = f()
            fn f() -> Int {
                return g(flag: true)
            }
            fn g(flag: Bool) -> Int {
                if flag {
                    return f()
                }
                return 1
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn nested_functions_cannot_be_called_before_declaration() {
    for src in [
        "
        fn outer() {
            let x = f()
            fn f() -> Int {
                return 1
            }
        }
        ",
        "
        if true {
            let x = f()
            fn f() -> Int {
                return 1
            }
        }
        ",
    ] {
        assert_eq!(
            check_body(src),
            Err(vec![CheckError::Undeclared("f".to_string())]),
            "{src:?}"
        );
    }
}

#[test]
fn parameters_are_constants() {
    assert_eq!(
        check_body(
            "
            fn f(x: Int) {
                x = 2
            }
            "
        ),
        Err(vec![CheckError::AssignToConstant("x".to_string())])
    );
}

#[test]
fn function_scope_is_not_visible_outside() {
    assert_eq!(
        check_body(
            "
            fn f(x: Int) {
                let y = x
            }
            let a = x
            let b = y
            "
        ),
        Err(vec![
            CheckError::Undeclared("x".to_string()),
            CheckError::Undeclared("y".to_string()),
        ])
    );
}

#[test]
fn functions_can_reuse_outer_names() {
    assert_eq!(
        check_body(
            "
            let x = true
            fn f(x: Int) -> Int {
                let y = x + 1
                return y
            }
            let y = false
            "
        ),
        Ok(())
    );
}

#[test]
fn rejects_redeclaration_within_function() {
    assert_eq!(
        check_body("fn f(x: Int, x: Int) {}"),
        Err(vec![CheckError::Redeclared("x".to_string())])
    );
    assert_eq!(
        check_body(
            "
            fn f(x: Int) {
                let x = 1
            }
            "
        ),
        Err(vec![CheckError::Redeclared("x".to_string())])
    );
    // Blocks inside a function still can't shadow.
    assert_eq!(
        check_body(
            "
            fn f(x: Int) {
                if true {
                    let x = 1
                }
            }
            "
        ),
        Err(vec![CheckError::Redeclared("x".to_string())])
    );
    // Functions share names with values.
    assert_eq!(
        check_body("let f = 1\nfn f() {}"),
        Err(vec![CheckError::Redeclared("f".to_string())])
    );
}

#[test]
fn rejects_wrong_argument_count() {
    assert_eq!(
        messages("fn f(a: Int) {}\nf()\nf(a: 1, a: 2)"),
        [
            "`f` takes 1 argument, found 0",
            "`f` takes 1 argument, found 2",
        ]
    );
    assert_eq!(
        messages("fn g() {}\ng(1)"),
        ["`g` takes 0 arguments, found 1"]
    );
}

#[test]
fn rejects_wrong_labels() {
    assert_eq!(
        messages(
            "
            fn f(to value: Int, _ other: Int) {}
            f(from: 1, 2)
            f(1, 2)
            f(to: 1, other: 2)
            f(value: 1, 2)
            "
        ),
        [
            "argument to `f` should be labelled `to`, found `from`",
            "argument to `f` is missing the label `to`",
            "argument to `f` should not have a label, found `other`",
            "argument to `f` should be labelled `to`, found `value`",
        ]
    );
}

#[test]
fn labels_must_be_in_order() {
    assert_eq!(
        messages("fn f(a: Int, b: Int) {}\nf(b: 1, a: 2)"),
        [
            "argument to `f` should be labelled `a`, found `b`",
            "argument to `f` should be labelled `b`, found `a`",
        ]
    );
}

#[test]
fn rejects_wrong_argument_types() {
    assert_eq!(
        messages("fn f(to value: Int, _ flag: Bool) {}\nf(to: true, 1)"),
        [
            "argument `to` of `f` expects `Int`, found `Bool`",
            "argument `flag` of `f` expects `Bool`, found `Int`",
        ]
    );
}

#[test]
fn checks_arguments_even_when_call_is_wrong() {
    assert_eq!(
        check_body("fn f() {}\nf(x)\nlet y = 1\ny(z)"),
        Err(vec![
            CheckError::WrongArgumentCount {
                function: "f".to_string(),
                expected: 0,
                found: 1,
            },
            CheckError::Undeclared("x".to_string()),
            CheckError::NotCallable {
                name: "y".to_string(),
                ty: ty("Int"),
            },
            CheckError::Undeclared("z".to_string()),
        ])
    );
}

#[test]
fn rejects_assigning_to_functions() {
    assert_eq!(
        messages("fn f() {}\nf = 2"),
        ["cannot assign to `f`, since it's a function"]
    );
}

#[test]
fn rejects_calling_undeclared_or_non_functions() {
    assert_eq!(
        messages("let x = 1\nx()\ng()"),
        [
            "`x` is `Int`, which doesn't implement `Call`, so it can't be called",
            "`g` is not declared",
        ]
    );
}

#[test]
fn functions_without_return_type_return_unit() {
    assert_eq!(
        messages(
            "
            fn f() {}
            let x = f()
            let y: Unit = x
            let z = 1 + f()
            let w: Int = f()
            if f() {}
            "
        ),
        [
            "operator `+` expects `Int`, found `Unit`",
            "cannot assign `Unit` to `w`, which has type `Int`",
            "`if` condition must be `Bool`, found `Unit`",
        ]
    );
}

#[test]
fn return_type_is_used_by_callers() {
    assert_eq!(
        messages(
            "
            fn f() -> Bool {
                return true
            }
            let x = f() + 1
            let y: Int = f()
            "
        ),
        [
            "operator `+` expects a type that implements `Add`, found `Bool`",
            "cannot assign `Bool` to `y`, which has type `Int`",
        ]
    );
}

#[test]
fn rejects_wrong_return_values() {
    assert_eq!(
        messages(
            "
            fn a() -> Int {
                return true
            }
            fn b() -> Int {
                return
            }
            fn c() {
                return 1
            }
            "
        ),
        [
            "`a` must return `Int`, found `Bool`",
            "`b` must return a value of type `Int`",
            "`c` must return `Unit`, found `Int`",
        ]
    );
}

#[test]
fn explicit_unit_is_the_same_as_no_return_type() {
    assert_eq!(
        check_body(
            "
            fn a() -> Unit {}
            fn b() {}
            fn c(flag: Bool) -> Unit {
                if flag {
                    return
                }
            }
            let x: Unit = a()
            let y: Unit = b()
            "
        ),
        Ok(())
    );
}

#[test]
fn unit_functions_can_return_unit_values() {
    assert_eq!(
        check_body(
            "
            fn log() {}
            fn wrapper() -> Unit {
                return log()
            }
            fn other() {
                return wrapper()
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn unit_can_be_used_like_other_types() {
    assert_eq!(
        check_body(
            "
            fn take(value: Unit) -> Unit {
                return value
            }
            fn nothing() {}
            take(value: nothing())
            "
        ),
        Ok(())
    );
    assert_eq!(
        messages("fn take(value: Unit) {}\ntake(value: 1)"),
        ["argument `value` of `take` expects `Unit`, found `Int`"]
    );
}

#[test]
fn non_unit_function_cannot_return_unit() {
    assert_eq!(
        messages(
            "
            fn log() {}
            fn f() -> Int {
                return log()
            }
            "
        ),
        ["`f` must return `Int`, found `Unit`"]
    );
}

#[test]
fn requires_return_on_every_path() {
    let missing = |function: &str| CheckError::MissingReturn {
        function: function.to_string(),
        expected: ty("Int"),
    };

    assert_eq!(check_body("fn f() -> Int {}"), Err(vec![missing("f")]));
    assert_eq!(
        check_body(
            "
            fn f(c: Bool) -> Int {
                if c {
                    return 1
                }
            }
            "
        ),
        Err(vec![missing("f")])
    );
    assert_eq!(
        check_body(
            "
            fn f(c: Bool) -> Int {
                if c {
                    return 1
                } else if !c {
                    return 2
                }
            }
            "
        ),
        Err(vec![missing("f")])
    );
}

// A choice with too many options would take billions of lines, so only the
// message is checked.
#[test]
fn choices_have_at_most_as_many_options_as_their_tag_can_number() {
    assert_eq!(
        CheckError::TooManyOptions("Many".to_string()).to_string(),
        "`Many` has more than 4294967296 options, which is the most a choice can have"
    );
}

#[test]
#[should_panic(expected = "pointers must be at least 16 bits, not 8")]
fn checking_needs_pointers_of_at_least_16_bits() {
    Checker::new(ir::IntWidth::Bits8);
}

#[test]
fn integers_convert_from_every_other_integer_type() {
    // Each type's name, whether it's signed, and the fewest and most bits
    // it can have. `IntS` and `IntU` are assumed to be at least 16 bits, with
    // no most, so a conversion only keeps every value if it would for every
    // width they could be. Nothing fixed can hold all of theirs.
    const INTS: [(&str, bool, u32, Option<u32>); 10] = [
        ("IntS8", true, 8, Some(8)),
        ("IntS16", true, 16, Some(16)),
        ("IntS32", true, 32, Some(32)),
        ("IntS64", true, 64, Some(64)),
        ("IntS", true, 16, None),
        ("IntU8", false, 8, Some(8)),
        ("IntU16", false, 16, Some(16)),
        ("IntU32", false, 32, Some(32)),
        ("IntU64", false, 64, Some(64)),
        ("IntU", false, 16, None),
    ];
    let mut lossless = 0;
    for (from, from_signed, _, from_max) in INTS {
        for (to, to_signed, to_min, _) in INTS {
            if from == to {
                continue;
            }
            // An unsigned integer needs a bit more to be held as signed.
            let keeps_values = from_max.is_some_and(|from_max| match (from_signed, to_signed) {
                (true, false) => false,
                (false, true) => from_max < to_min,
                _ => from_max <= to_min,
            });
            let option = format!("Option<{to}>");
            let (returns, not_returns) = if keeps_values {
                lossless += 1;
                (to, option.as_str())
            } else {
                (option.as_str(), to)
            };
            let src =
                |returns| format!("fn f(_ int: {from}) -> {returns} {{\nreturn {to}.new(int)\n}}");
            assert_eq!(
                check_top(&src(returns)),
                Ok(()),
                "`{to}.new` from `{from}` should give `{returns}`"
            );
            assert!(
                check_top(&src(not_returns)).is_err(),
                "`{to}.new` from `{from}` shouldn't give `{not_returns}`"
            );
        }
    }
    assert_eq!(lossless, 23);
    // Converting to its own type isn't needed.
    assert!(check_body("let x: IntS8 = 1\nlet y = IntS8.new(x)").is_err());
}

#[test]
fn calls_that_never_return_end_their_path() {
    // `exit` returns `Never`, and so does `fail`, which calls it.
    let src = "
        fn fail() -> Never {
            exit()
        }
        fn f() -> Int {
            exit()
        }
        fn g(c: Bool) -> Int {
            if c {
                return 1
            } else {
                fail()
            }
        }
        fn h(c: Bool) {
            if c {
                exit()
            }
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn evaluating_never_anywhere_in_a_statement_ends_its_path() {
    // `describe` and `is_done` take a `Never`, so their arguments never
    // finish being evaluated, and they're never called.
    let src = "
        choice Answer {
            yes: Unit
            no: Unit
        }
        fn describe(_ never: Never) -> Int {
            match never {}
        }
        fn is_done(_ never: Never) -> Bool {
            match never {}
        }
        fn answer(_ never: Never) -> Answer {
            match never {}
        }

        fn declares() -> Int {
            let stopped = exit()
        }
        fn declares_with_a_type() {
            var stopped: Never = exit()
        }
        fn assigns() -> Int {
            var total = 0
            total = describe(exit())
        }
        fn returns() -> Never {
            return exit()
        }
        fn calls_with() -> Int {
            let total = 1 + describe(exit())
        }
        fn conditions() -> Int {
            if is_done(exit()) {}
        }
        fn matches() -> Int {
            match answer(exit()) {
                Answer.yes.new(()) => {}
                Answer.no.new(()) => {}
            }
        }
        fn uses_a_never(never: Never) -> Int {
            let stopped = never
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn calls_that_never_return_only_end_their_own_path() {
    let missing = |function: &str| CheckError::MissingReturn {
        function: function.to_string(),
        expected: ty("Int"),
    };
    assert_eq!(
        check_top(
            "
            fn f(c: Bool) -> Int {
                if c {
                    exit()
                }
            }
            fn g() -> Int {
                fn nested() -> Never {
                    exit()
                }
            }
            fn nothing() {}
            fn h() -> Int {
                nothing()
            }
            fn i(c: Bool) -> Int {
                if c {
                    let stopped = exit()
                }
            }
            "
        ),
        Err(vec![missing("f"), missing("g"), missing("h"), missing("i")])
    );
}

#[test]
fn accepts_return_on_every_path() {
    assert_eq!(
        check_body(
            "
            fn f(c: Bool) -> Int {
                if c {
                    return 1
                } else if !c {
                    return 2
                } else {
                    return 3
                }
            }
            fn g(c: Bool) -> Int {
                if c {
                    return 1
                }
                return 2
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn groups_can_be_used_as_types() {
    assert_eq!(
        check_body(
            "
            group User {
                age: Int
                isAdmin: Bool
            }
            group Post {
                author: User
            }
            fn pick(first a: User, or b: User) -> User {
                let user: User = a
                var other = b
                other = user
                return other
            }
            fn repost(post: Post) -> Post {
                return repost(post: post)
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn accepts_empty_and_unit_groups() {
    assert_eq!(
        check_body(
            "
            group Empty {}
            group Nothing {
                value: Unit
                empty: Empty
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn type_errors_use_group_names() {
    assert_eq!(
        messages(
            "
            group User {}
            fn f(user: User) -> User {
                let x: Int = user
                let y = user + 1
                if user {}
                f(user: 1)
                return true
            }
            "
        ),
        [
            "cannot assign `User` to `x`, which has type `Int`",
            "operator `+` expects a type that implements `Add`, found `User`",
            "`if` condition must be `Bool`, found `User`",
            "argument `user` of `f` expects `User`, found `Int`",
            "`f` must return `User`, found `Bool`",
        ]
    );
}

#[test]
fn different_groups_are_different_types() {
    assert_eq!(
        messages(
            "
            group A {
                x: Int
            }
            group B {
                x: Int
            }
            fn f(a: A) -> B {
                return a
            }
            "
        ),
        ["`f` must return `B`, found `A`"]
    );
}

#[test]
fn groups_with_the_same_name_are_different_types() {
    // The inner `A` is a different group, even though it has the same
    // name and fields.
    assert_eq!(
        messages(
            "
            group A {}
            fn f(a: A) {
                group A {}
                fn g(b: A) {}
                g(b: a)
            }
            "
        ),
        ["argument `b` of `g` expects `A`, found `A`"]
    );
}

#[test]
fn rejects_unknown_field_types() {
    assert_eq!(
        check_body(
            "
            group User {
                age: int
                friend: Person
            }
            "
        ),
        Err(vec![
            CheckError::UnknownType("int".to_string()),
            CheckError::UnknownType("Person".to_string()),
        ])
    );
}

#[test]
fn rejects_duplicate_fields() {
    assert_eq!(
        messages(
            "
            group User {
                age: Int
                age: Bool
            }
            "
        ),
        ["`User` already has a field `age`"]
    );
}

#[test]
fn fields_can_reuse_outer_names() {
    assert_eq!(
        check_body(
            "
            let age = 1
            group A {
                age: Int
            }
            group B {
                age: Int
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn top_level_groups_can_be_used_in_any_order() {
    assert_eq!(
        check_top(
            "
            fn f(user: User) -> Post {
                return f(user: user)
            }
            group Post {
                author: User
            }
            group User {
                address: Address
            }
            group Address {}
            "
        ),
        Ok(())
    );
}

#[test]
fn nested_groups_must_be_declared_before_use() {
    assert_eq!(
        check_body(
            "
            fn outer() {
                fn f(user: User) {}
                group Post {
                    author: User
                }
                group User {}
            }
            "
        ),
        Err(vec![
            CheckError::UnknownType("User".to_string()),
            CheckError::UnknownType("User".to_string()),
        ])
    );
}

#[test]
fn groups_cannot_contain_themselves() {
    assert_eq!(
        check_body(
            "
            group Node {
                next: Node
            }
            fn f() {
                group Inner {
                    inner: Inner
                }
            }
            "
        ),
        Err(vec![
            CheckError::RecursiveType("Node".to_string()),
            CheckError::RecursiveType("Inner".to_string()),
        ])
    );
    // Every group in a cycle is reported, but not one that only contains
    // a group in a cycle.
    assert_eq!(
        check_top(
            "
            group A {
                b: B
            }
            group B {
                c: C
            }
            group C {
                a: A
            }
            group D {
                a: A
            }
            "
        ),
        Err(vec![
            CheckError::RecursiveType("A".to_string()),
            CheckError::RecursiveType("B".to_string()),
            CheckError::RecursiveType("C".to_string()),
        ])
    );
}

#[test]
fn groups_can_contain_the_same_group_twice() {
    assert_eq!(
        check_top(
            "
            group Line {
                start: Point
                end: Point
            }
            group Point {}
            "
        ),
        Ok(())
    );
}

#[test]
fn rejects_redeclared_groups() {
    assert_eq!(
        check_body("group A {}\ngroup A {}"),
        Err(vec![CheckError::Redeclared("A".to_string())])
    );
    // A function can declare its own `Int`, which is a different type,
    // but literals still have the standard library's `Int`.
    assert_eq!(
        messages(
            "
            fn f() {
                group Int {}
                let x: Int = 1
            }
            "
        ),
        ["cannot assign `Int` to `x`, which has type `Int`"]
    );
}

#[test]
fn groups_share_names_with_values_and_functions() {
    for src in [
        "group User {}\nlet User = 1",
        "let User = 1\ngroup User {}",
        "group User {}\nfn User() {}",
        "fn User() {}\ngroup User {}",
        "fn f(User: Int) {\ngroup User {}\n}",
    ] {
        assert_eq!(
            check_body(src),
            Err(vec![CheckError::Redeclared("User".to_string())]),
            "{src:?}"
        );
    }
}

#[test]
fn rejects_using_types_as_values() {
    assert_eq!(
        messages(
            "
            group User {}
            let x = User
            User = 1
            let y = Int + 1
            User()
            "
        ),
        [
            "`User` is a type, not a value",
            "`User` is a type, not a value",
            "`Int` is a type, not a value",
            "`User` is not a function",
        ]
    );
}

#[test]
fn rejects_using_values_and_functions_as_types() {
    assert_eq!(
        messages(
            "
            let x = 1
            let y: x = 1
            fn f() {}
            fn g(a: f) {}
            fn h(a: Int) {
                let b: a = 1
                let c: x = 1
                group S {
                    field: f
                }
            }
            "
        ),
        [
            "`x` is not a type",
            "`f` is not a type",
            "`a` is not a type",
            "`x` is not a type",
            "`f` is not a type",
        ]
    );
}

#[test]
fn groups_are_scoped_like_other_names() {
    assert_eq!(
        check_body(
            "
            if true {
                group A {}
                fn f(a: A) {}
            }
            fn g(a: A) {}
            "
        ),
        Err(vec![CheckError::UnknownType("A".to_string())])
    );
    assert_eq!(
        check_body(
            "
            fn f() {
                group A {}
                fn g(a: A) {}
            }
            fn h(a: A) {}
            "
        ),
        Err(vec![CheckError::UnknownType("A".to_string())])
    );
    // Separate blocks can reuse names.
    assert_eq!(
        check_body(
            "
            if true {
                group A {}
            } else {
                group A {}
            }
            "
        ),
        Ok(())
    );
    // Blocks can't shadow, but functions can.
    assert_eq!(
        check_body(
            "
            group A {}
            if true {
                group A {}
            }
            fn f() {
                group A {}
            }
            "
        ),
        Err(vec![CheckError::Redeclared("A".to_string())])
    );
}

#[test]
fn nested_functions_have_their_own_return_type() {
    assert_eq!(
        check_body(
            "
            fn outer() -> Bool {
                fn inner() -> Int {
                    return 1
                }
                // `inner`'s `return` is checked against `Int`, and this
                // one against `Bool`.
                return inner()
            }
            "
        ),
        Err(vec![CheckError::ReturnTypeMismatch {
            function: "outer".to_string(),
            expected: ty("Bool"),
            found: ty("Int"),
        }])
    );
}

#[test]
fn checks_the_standard_library_alone() {
    assert!(check(&[], POINTER_WIDTH).is_ok());
}

/// Whether checking `src` as `path` finds the program's `main`.
fn has_main(path: &str, src: &str) -> bool {
    check(&parsed_files(&[(path, src)]), POINTER_WIDTH)
        .expect("source should check")
        .main
        .is_some()
}

#[test]
fn main_must_return_int_from_the_main_file() {
    assert!(has_main("/main", "fn main() -> Int { return 0 }"));
    assert!(!has_main("/main", "fn main() {}"));
    assert!(!has_main(
        "/main",
        "fn main(code: Int) -> Int { return code }"
    ));
    assert!(!has_main("/main", "let main = 0"));
    assert!(!has_main("/other", "fn main() -> Int { return 0 }"));
    assert!(!has_main("/dir/main", "fn main() -> Int { return 0 }"));
}

#[test]
fn imports_every_top_level_name() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /lib
                use ./dir/other

                let total: Int = limit + 1
                fn f(point: Point) -> Point {
                    return identity(of: point)
                }
                ",
            ),
            ("/lib", "let limit = 10"),
            (
                "/dir/other",
                "
                group Point {}
                fn identity(of point: Point) -> Point {
                    return point
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn relative_paths_start_from_the_current_directory() {
    assert_eq!(
        check_files(&[
            ("/dir/a", "use ./b\nuse ./sub/c\nlet x = b + c"),
            ("/dir/b", "let b = 1"),
            ("/dir/sub/c", "let c = 2"),
            // Not found by `./b`, since `/dir/a` isn't at the root.
            ("/b", "let b = true"),
        ]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[("/dir/a", "use ./dir/b"), ("/dir/b", "")]),
        ["/dir/a: cannot find file `./dir/b`"]
    );
}

#[test]
fn parent_paths_start_above_the_current_directory() {
    assert_eq!(
        check_files(&[
            (
                "/a/b/main",
                "
                use ../sibling
                use ../../root
                use ../other/nested
                let x: Int = sibling::s + root::r + nested::n
                ",
            ),
            ("/a/sibling", "let s = 1"),
            ("/root", "let r = 2"),
            ("/a/other/nested", "let n = 3"),
        ]),
        Ok(())
    );
}

#[test]
fn parent_paths_can_have_aliases() {
    assert_eq!(
        check_files(&[
            (
                "/dir/main",
                "use ../lib as renamed\nuse ./lib\nlet a: Int = renamed::x\nlet b: Bool = lib::x"
            ),
            ("/lib", "let x = 1"),
            ("/dir/lib", "let x = true"),
        ]),
        Ok(())
    );
}

#[test]
fn parent_paths_can_import_modules() {
    let files = |main| {
        [
            ("/a/b/main", main),
            ("/a/b/own", "let o = 1"),
            ("/a/sibling", "let s = 2"),
            ("/a/other/nested", "let n = 3"),
            ("/outside", "let t = 4"),
        ]
    };
    // `../` is everything in `/a/`, including the current directory.
    assert_eq!(check_files(&files("use ../\nlet x = o + s + n")), Ok(()));
    assert_eq!(
        file_messages(&files("use ../\nlet x = t")),
        ["/a/b/main: `t` is not declared"]
    );
    // The root of the project is still in the project.
    assert_eq!(
        check_files(&files("use ../../\nlet x = o + s + n + t")),
        Ok(())
    );
    assert_eq!(check_files(&files("use ../other/\nlet x = n")), Ok(()));
}

#[test]
fn parent_paths_can_not_go_above_the_root() {
    // Even if what they name exists, so they aren't stopped at the root.
    for (file, main, path) in [
        ("/main", "use ../lib", "../lib"),
        ("/main", "use ../", "../"),
        ("/main", "use ../dir/", "../dir/"),
        ("/main", "use ../../lib as x", "../../lib"),
        ("/dir/main", "use ../../lib", "../../lib"),
        ("/dir/main", "use ../../", "../../"),
        (
            "/dir/main",
            "use ../../../../../../lib",
            "../../../../../../lib",
        ),
        ("/dir/main", "use ../../dir/lib", "../../dir/lib"),
    ] {
        let files = [(file, main), ("/lib", ""), ("/dir/lib", "")];
        assert_eq!(
            file_messages(&files),
            [format!("{file}: `{path}` goes above the root directory")]
        );
        let errs = check_files(&files).expect_err("the path goes above the root");
        assert_eq!(pointed_at(&files, &errs[0]), main);
    }
}

#[test]
fn parent_paths_can_not_reach_the_stdlib_from_the_project() {
    assert_eq!(
        file_messages(&[("/main", "use ../stdlib/int")]),
        ["/main: `../stdlib/int` goes above the root directory"]
    );
    assert_eq!(
        file_messages(&[("/dir/main", "use ../stdlib/int")]),
        ["/dir/main: cannot find file `../stdlib/int`"]
    );
}

#[test]
fn parent_paths_can_not_leave_the_stdlib() {
    assert_eq!(
        messages_in_stdlib(&["extra"], "use ../secret"),
        ["stdlib/extra: `../secret` goes above the root directory"]
    );
    // Going up inside it stays inside it.
    assert_eq!(
        messages_in_stdlib(&["sub", "extra"], "use ../secret"),
        ["stdlib/sub/extra: cannot find file `../secret`"]
    );
    assert!(messages_in_stdlib(&["sub", "extra"], "use ../int").is_empty());
}

#[test]
fn absolute_paths_in_the_stdlib_start_from_its_root() {
    assert!(messages_in_stdlib(&["sub", "extra"], "use /int").is_empty());
    assert!(messages_in_stdlib(&["sub", "extra"], "use /\nlet a: int::Int = 1").is_empty());
    // Which means they can't reach the project's files.
    assert_eq!(
        messages_in_stdlib(&["extra"], "use /secret"),
        ["stdlib/extra: cannot find file `/secret`"]
    );
    assert_eq!(
        messages_in_stdlib(&["extra"], "use /\nlet a = hidden"),
        ["stdlib/extra: `hidden` is not declared"]
    );
}

/// The errors from checking `src` as a file of the standard library at
/// `path`, in a project that has a file called `/secret`.
fn messages_in_stdlib(path: &[&str], src: &str) -> Vec<String> {
    let stdlib = File {
        path: path.iter().map(|s| s.to_string()).collect(),
        program: parse(src).expect("source should parse"),
    };
    let project = parsed_files(&[("/secret", "let hidden = 1")]);
    let mut checker = Checker::new(POINTER_WIDTH);
    checker.add_stdlib();
    checker.add_file(Some(STDLIB_PACKAGE), &stdlib);
    checker.add_file(None, &project[0]);
    checker.check_files();
    checker.errors.iter().map(ToString::to_string).collect()
}

#[test]
fn parent_paths_get_the_same_advice_as_other_paths() {
    let files = |main| [("/dir/main", main), ("/lib", ""), ("/other/x", "")];
    assert_eq!(
        file_messages(&files("use ../other")),
        ["/dir/main: `../other` is a module, so use `../other/` to import every file in it"]
    );
    assert_eq!(
        file_messages(&files("use ../lib/")),
        ["/dir/main: `../lib` is a file, so use it without the trailing slash"]
    );
    assert_eq!(
        file_messages(&files("use ../missing")),
        ["/dir/main: cannot find file `../missing`"]
    );
    assert_eq!(
        file_messages(&files("use ../missing/")),
        ["/dir/main: cannot find module `../missing/`"]
    );
}

#[test]
fn rejects_unknown_files() {
    assert_eq!(
        file_messages(&[("/main", "use /missing\nuse ./missing\nuse other")]),
        [
            "/main: cannot find file `/missing`",
            "/main: cannot find file `./missing`",
            "/main: cannot find file `other`",
        ]
    );
}

#[test]
fn names_need_importing() {
    assert_eq!(
        file_messages(&[
            ("/main", "let a = x\nlet b = lib::x"),
            ("/lib", "let x = 1"),
        ]),
        [
            "/main: `x` is not declared",
            "/main: `lib` is not an imported file",
        ]
    );
}

#[test]
fn imports_are_not_transitive() {
    assert_eq!(
        file_messages(&[
            ("/main", "use /a\nlet x = y"),
            ("/a", "use /b"),
            ("/b", "let y = 1"),
        ]),
        ["/main: `y` is not declared"]
    );
}

#[test]
fn importing_twice_or_importing_itself_is_harmless() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /main
                use ./main
                use /lib
                use ./lib
                use stdlib/int
                let x: Int = y + 1
                let z = x
                ",
            ),
            ("/lib", "let y = 1"),
        ]),
        Ok(())
    );
}

#[test]
fn names_from_several_files_must_be_qualified() {
    let a = "fn f() -> Int {\nreturn 1\n}";
    let b = "fn f() -> Bool {\nreturn true\n}";
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use /a
                use /dir/b
                let x = f()
                let y: Int = a::f()
                let z: Bool = b::f()
                ",
            ),
            ("/a", a),
            ("/dir/b", b),
        ]),
        ["/main: `f` is declared in `/a` and `/dir/b`, so it must be qualified"]
    );
}

#[test]
fn own_names_come_before_imported_names() {
    let a = "fn f() -> Int {\nreturn 1\n}";
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /a
                fn f() -> Bool {
                    return f()
                }
                let x: Bool = f()
                let y: Int = a::f()
                let z: Bool = main::f()
                ",
            ),
            ("/a", a),
        ]),
        Ok(())
    );
}

#[test]
fn files_with_the_same_name_need_aliases() {
    // Only if the name is used.
    assert_eq!(
        check_files(&[
            ("/main", "use /a/other\nuse /b/other"),
            ("/a/other", "let value = 1"),
            ("/b/other", "let value = true"),
        ]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[
            ("/main", "use /a/other\nuse /b/other\nlet x = other::value"),
            ("/a/other", "let value = 1"),
            ("/b/other", "let value = true"),
        ]),
        [
            "/main: `other` is the name of `/a/other` and `/b/other`, so use `as` to give them different names"
        ]
    );
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /a/other as first
                use /b/other as second
                let x: Int = first::value
                let y: Bool = second::value
                ",
            ),
            ("/a/other", "let value = 1"),
            ("/b/other", "let value = true"),
        ]),
        Ok(())
    );
    // Aliasing one is enough to leave the name for the other.
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /a/other as first
                use /b/other
                let x: Int = first::value
                let y: Bool = other::value
                ",
            ),
            ("/a/other", "let value = 1"),
            ("/b/other", "let value = true"),
        ]),
        Ok(())
    );
}

#[test]
fn top_level_values_can_be_qualified_by_file_name_or_alias() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use ./filea
                use ./fileb

                let x: Int = filea::temp
                let y: Bool = fileb::temp
                ",
            ),
            ("/filea", "let temp = 1"),
            ("/fileb", "let temp = true"),
        ]),
        Ok(())
    );
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use ./filea as aliasa
                use ./dir/filea as aliasb

                let x: Int = aliasa::temp
                let y: Bool = aliasb::temp
                ",
            ),
            ("/filea", "let temp = 1"),
            ("/dir/filea", "let temp = true"),
        ]),
        Ok(())
    );
}

#[test]
fn names_from_files_with_the_same_name_only_clash_if_they_are_used() {
    let files = |main| {
        [
            ("/main", main),
            (
                "/a/other",
                "fn foo() -> Int {\nreturn 1\n}\nfn bar() -> Int {\nreturn 2\n}",
            ),
            ("/b/other", "fn foo() -> Bool {\nreturn true\n}"),
        ]
    };
    // `bar` only has one definition, so it doesn't need qualifying.
    assert_eq!(
        check_files(&files("use /a/other\nuse /b/other\nlet x: Int = bar()")),
        Ok(())
    );
    assert_eq!(
        file_messages(&files("use /a/other\nuse /b/other\nlet x = foo()")),
        ["/main: `foo` is declared in `/a/other` and `/b/other`, so it must be qualified"]
    );
    // A qualifier that could be either file is never allowed, so that
    // adding a name to a file can't break a file that doesn't use it.
    assert_eq!(
        file_messages(&files("use /a/other\nuse /b/other\nlet x = other::bar()")),
        [
            "/main: `other` is the name of `/a/other` and `/b/other`, so use `as` to give them different names"
        ]
    );
    assert_eq!(
        check_files(&files(
            "use /a/other as first\nuse /b/other\nlet x: Int = first::foo()\nlet y: Bool = other::foo()"
        )),
        Ok(())
    );
}

#[test]
fn aliases_replace_the_names_of_files() {
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "use /lib as renamed\nlet x = renamed::y\nlet z = lib::y"
            ),
            ("/lib", "let y = 1"),
        ]),
        ["/main: `lib` is not an imported file"]
    );
}

#[test]
fn aliased_files_are_still_imported() {
    assert_eq!(
        check_files(&[
            ("/main", "use /lib as renamed\nlet a: Int = y"),
            ("/lib", "let y = 1"),
        ]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[
            ("/main", "use /a as x\nuse /b as y\nlet z = value"),
            ("/a", "let value = 1"),
            ("/b", "let value = 2"),
        ]),
        ["/main: `value` is declared in `/a` and `/b`, so it must be qualified"]
    );
}

#[test]
fn aliases_qualify_types_and_functions() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use ./users/user as person
                alias Person = person::User
                let a: person::User = person::make()
                let b: Person = person::User.new()
                let c = a.age + b.age
                ",
            ),
            (
                "/users/user",
                "
                group User {
                    age: Int
                }
                impl User {
                    static fn new() -> User {
                        return Self { age: 1 }
                    }
                }
                fn make() -> User {
                    return User.new()
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn aliases_are_only_visible_in_their_own_file() {
    assert_eq!(
        file_messages(&[
            ("/main", "use /a\nlet x = renamed::y"),
            ("/a", "use /lib as renamed"),
            ("/lib", "let y = 1"),
        ]),
        ["/main: `renamed` is not an imported file"]
    );
}

#[test]
fn aliases_replace_a_file_s_name_wherever_it_s_imported() {
    for main in [
        "use /lib\nuse /lib as x\nlet a = x::z\nlet b = lib::z",
        "use /lib as x\nuse /lib\nlet a = x::z\nlet b = lib::z",
    ] {
        assert_eq!(
            file_messages(&[("/main", main), ("/lib", "let z = 1")]),
            ["/main: `lib` is not an imported file"]
        );
    }
}

#[test]
fn files_can_only_have_one_alias() {
    assert_eq!(
        file_messages(&[
            ("/main", "use /lib as x\nuse /lib as y"),
            ("/lib", "let z = 1"),
        ]),
        ["/main: `/lib` is already imported as `x`"]
    );
    // Giving it the same one again is harmless.
    assert_eq!(
        check_files(&[
            ("/main", "use /lib as x\nuse ./lib as x\nlet a = x::z"),
            ("/lib", "let z = 1"),
        ]),
        Ok(())
    );
}

#[test]
fn files_can_alias_themselves() {
    assert_eq!(
        check_files(&[("/main", "use /main as me\nlet a = 1\nlet b = me::a")]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[("/main", "use /main as me\nlet a = 1\nlet b = main::a")]),
        ["/main: `main` is not an imported file"]
    );
}

#[test]
fn rejects_the_same_alias_for_two_files() {
    // Even if it's never used, and only once if it is.
    for main in [
        "use /a as x\nuse /b as x",
        "use /a as x\nuse /b as x\nlet y = x::value\nlet z = x::missing",
    ] {
        assert_eq!(
            file_messages(&[
                ("/main", main),
                ("/a", "let value = 1"),
                ("/b", "let value = 2"),
            ]),
            ["/main: `x` is the name of `/a` and `/b`, so use `as` to give them different names"]
        );
    }
    let files = [
        ("/main", "use /a as x\nuse /b as x"),
        ("/a", ""),
        ("/b", ""),
    ];
    let errs = check_files(&files).expect_err("the alias should be rejected");
    assert_eq!(pointed_at(&files, &errs[0]), "use /b as x");
}

#[test]
fn rejects_aliases_that_match_another_file_s_name() {
    for (main, names) in [
        ("use /a as b\nuse /b", "`/a` and `/b`"),
        ("use /b\nuse /a as b", "`/b` and `/a`"),
    ] {
        let files = [("/main", main), ("/a", ""), ("/b", "")];
        assert_eq!(
            file_messages(&files),
            [format!(
                "/main: `b` is the name of {names}, so use `as` to give them different names"
            )]
        );
        let errs = check_files(&files).expect_err("the alias should be rejected");
        assert_eq!(pointed_at(&files, &errs[0]), "use /a as b");
    }
    // Unless that file has an alias of its own.
    assert_eq!(
        check_files(&[
            (
                "/main",
                "use /a as b\nuse /b as c\nlet x: Int = b::y\nlet z: Bool = c::y"
            ),
            ("/a", "let y = 1"),
            ("/b", "let y = true"),
        ]),
        Ok(())
    );
}

#[test]
fn imports_can_share_their_own_file_s_name_unless_it_s_used() {
    assert_eq!(
        check_files(&[
            ("/main", "use /dir/main\nlet a = b"),
            ("/dir/main", "let b = 1")
        ]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[
            ("/main", "use /dir/main\nlet a = main::b"),
            ("/dir/main", "let b = 1")
        ]),
        [
            "/main: `main` is the name of `/main` and `/dir/main`, so use `as` to give them different names"
        ]
    );
    assert_eq!(
        file_messages(&[("/main", "use /dir as main"), ("/dir", "")]),
        [
            "/main: `main` is the name of `/main` and `/dir`, so use `as` to give them different names"
        ]
    );
    assert_eq!(
        check_files(&[
            (
                "/main",
                "use /dir/main as other\nlet a = other::b\nlet c = main::a"
            ),
            ("/dir/main", "let b = 1"),
        ]),
        Ok(())
    );
}

#[test]
fn module_imports_can_import_files_with_the_same_name() {
    let files = |main| {
        [
            ("/main", main),
            ("/a/b/x", "let p = 1"),
            ("/a/x", "let q = 2"),
        ]
    };
    assert_eq!(check_files(&files("use /a/")), Ok(()));
    assert_eq!(check_files(&files("use /a/\nlet z = p + q")), Ok(()));
    assert_eq!(
        file_messages(&files("use /a/\nlet z = x::p")),
        ["/main: `x` is the name of `/a/b/x` and `/a/x`, so use `as` to give them different names"]
    );
}

#[test]
fn aliases_fix_module_imports_of_files_with_the_same_name() {
    for main in [
        "use ./\nuse ./a/other as first\nlet z = first::x + other::y + x + y",
        "use ./a/other as first\nuse ./\nlet z = first::x + other::y + x + y",
    ] {
        assert_eq!(
            check_files(&[
                ("/main", main),
                ("/a/other", "let x = 1"),
                ("/b/other", "let y = 2"),
            ]),
            Ok(())
        );
    }
}

#[test]
fn unknown_files_can_not_be_aliased() {
    assert_eq!(
        file_messages(&[("/main", "use /missing as x\nlet y = x::z")]),
        [
            "/main: cannot find file `/missing`",
            "/main: `x` is not an imported file",
        ]
    );
}

#[test]
fn aliases_are_not_values() {
    assert_eq!(
        file_messages(&[
            ("/main", "use /lib as renamed\nlet x = renamed.y"),
            ("/lib", "let y = 1"),
        ]),
        ["/main: `renamed` is a file, not a value, so use `renamed::y` to refer to a name in it"]
    );
}

#[test]
fn qualified_names_must_exist() {
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "use /lib\nlet x = lib::missing\nlet y: lib::Missing = 1",
            ),
            ("/lib", ""),
        ]),
        [
            "/main: `lib::missing` is not declared",
            "/main: unknown type `lib::Missing`",
        ]
    );
}

#[test]
fn std_names_can_be_qualified() {
    assert_eq!(
        check_top("let x: int::Int = 1\nlet y: Int = x\nlet z: bool::Bool = true"),
        Ok(())
    );
}

#[test]
fn files_can_import_each_other() {
    assert_eq!(
        check_files(&[
            (
                "/a",
                "
                use /b
                group A {
                    b: B
                }
                fn f(b: B) -> Int {
                    return g(b: b)
                }
                let x = y + 1
                ",
            ),
            (
                "/b",
                "
                use /a
                group B {}
                fn g(b: B) -> Int {
                    return 1
                }
                let y = 2
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn groups_cannot_contain_themselves_across_files() {
    assert_eq!(
        file_messages(&[
            ("/a", "use /b\ngroup A {\nb: B\n}"),
            ("/b", "use /a\ngroup B {\na: A\n}"),
        ]),
        ["/a: `A` contains itself", "/b: `B` contains itself"]
    );
}

#[test]
fn top_level_values_can_be_used_in_any_order() {
    assert_eq!(
        check_top("let a: Int = b + c\nlet b = c * 2\nlet c = 1"),
        Ok(())
    );
    // Their types are known wherever they're used first.
    assert_eq!(
        messages_top("let a = b + 1\nlet b = true"),
        ["operator `+` expects a type that implements `Add`, found `Bool`"]
    );
}

#[test]
fn rejects_values_that_depend_on_themselves() {
    assert_eq!(
        check_top("let a = b\nlet b = a + 1\nvar c: Int = c"),
        Err(vec![
            CheckError::CyclicValue("a".to_string()),
            CheckError::CyclicValue("c".to_string()),
        ])
    );
    assert_eq!(
        file_messages(&[
            ("/main", "use /other\nlet a = b"),
            ("/other", "use /main\nlet b = a"),
        ]),
        ["/main: `a` depends on its own value"]
    );
}

#[test]
fn functions_cannot_use_top_level_values() {
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use /lib
                let a = 1
                fn f() -> Int {
                    return a + b + lib::b
                }
                // So a value can't depend on itself through a function.
                let c = g()
                fn g() -> Int {
                    return c
                }
                ",
            ),
            ("/lib", "let b = 2"),
        ]),
        [
            "/main: functions can't use `a`, because it is declared outside the function",
            "/main: functions can't use `b`, because it is declared outside the function",
            "/main: functions can't use `lib::b`, because it is declared outside the function",
            "/main: functions can't use `c`, because it is declared outside the function",
        ]
    );
}

#[test]
fn rejects_redeclaration_within_a_file() {
    assert_eq!(
        check_top("group a {}\nfn a() {}\nlet a = 1"),
        Err(vec![
            CheckError::Redeclared("a".to_string()),
            CheckError::Redeclared("a".to_string()),
        ])
    );
}

#[test]
fn errors_point_at_names() {
    assert_eq!(pointed_at_body("let x = 1 + y"), ["y"]);
    assert_eq!(pointed_at_body("x = 1"), ["x = 1"]);
    assert_eq!(pointed_at_body("missing(a: 1)"), ["missing"]);
    assert_eq!(pointed_at_body("let x: Missing = 1"), ["Missing"]);
    assert_eq!(
        pointed_at_body("let x: other::Missing = 1"),
        ["other::Missing"]
    );
    assert_eq!(
        pointed_at_top("group Box<T> {}\nfn f(a: Box<Missing>) {}"),
        ["Missing"]
    );
    assert_eq!(pointed_at_top("fn f(a: Missing) {}"), ["Missing"]);
    assert_eq!(pointed_at_top("fn f() -> Missing {}"), ["Missing"]);
    assert_eq!(pointed_at_top("use /missing"), ["use /missing"]);
}

#[test]
fn errors_point_at_the_values_with_the_wrong_type() {
    assert_eq!(pointed_at_body("let x: Bool = 1 + 2"), ["1 + 2"]);
    assert_eq!(pointed_at_body("if 1 + 2 {}"), ["1 + 2"]);
    assert_eq!(pointed_at_body("let x = 1 + true"), ["true"]);
    assert_eq!(pointed_at_body("let x = true + 1"), ["true"]);
    assert_eq!(pointed_at_body("let x = true < 1"), ["true"]);
    assert_eq!(pointed_at_body("let x = 1 == true"), ["true"]);
    assert_eq!(pointed_at_body("let x = -true"), ["true"]);
    assert_eq!(pointed_at_body("let x = !1"), ["1"]);
    assert_eq!(
        pointed_at_body("let x = (1 + 2).missing"),
        ["(1 + 2).missing"]
    );
    assert_eq!(pointed_at_top("fn f() -> Int { return true }"), ["true"]);
    assert_eq!(pointed_at_top("fn f() -> Int { return }"), ["return"]);
}

#[test]
fn errors_point_at_the_arguments_of_calls() {
    let f = "fn f(to value: Int) -> Int { return value }";
    let in_main = |call: &str| format!("{f}\nlet x = {call}");
    assert_eq!(pointed_at_top(&in_main("f(to: true)")), ["true"]);
    assert_eq!(pointed_at_top(&in_main("f(from: 1)")), ["from: 1"]);
    assert_eq!(pointed_at_top(&in_main("f()")), ["f()"]);
    assert_eq!(
        pointed_at_top(&in_main("f(to: 1, to: 2)")),
        ["f(to: 1, to: 2)"]
    );
}

#[test]
fn errors_point_at_the_first_line_of_statements_with_blocks() {
    assert_eq!(
        pointed_at_top(
            "
            fn f() -> Int {
                let x = 1
            }
            "
        ),
        ["fn f() -> Int"]
    );
    assert_eq!(
        pointed_at_top(
            "
            group Point {
                x: Point
            }
            "
        ),
        ["group Point"]
    );
    assert_eq!(
        pointed_at_top(
            "
            choice Answer {
                yes: Unit
                no: Unit
            }
            fn f(answer: Answer) {
                match answer {
                    Answer.yes.new(()) => {}
                }
            }
            "
        ),
        ["match answer"]
    );
}

#[test]
fn errors_point_at_redeclarations() {
    assert_eq!(pointed_at_body("let x = 1\nlet x = 2"), ["let x = 2"]);
    assert_eq!(pointed_at_top("fn f(a: Int, a: Int) {}"), ["a: Int"]);
    assert_eq!(
        pointed_at_top(
            "
            group Point {
                x: Int
                x: Int
            }
            "
        ),
        ["x: Int"]
    );
    assert_eq!(
        pointed_at_top(
            "
            fn f() {}
            fn f() {}
            "
        ),
        ["fn f()"]
    );
}

#[test]
fn errors_point_at_patterns() {
    let in_match = |patterns: &str| {
        format!(
            "
            fn f(point: (x: Int, y: Int)) {{
                match point {{
                    {patterns}
                }}
            }}
            "
        )
    };
    assert_eq!(
        pointed_at_top(&in_match("(x: true, y: _) => {}\n_ => {}")),
        ["true"]
    );
    assert_eq!(
        pointed_at_top(&in_match("_ => {}\n(x: 1, y: _) => {}")),
        ["(x: 1, y: _)"]
    );
    assert_eq!(
        pointed_at_top(&in_match("(x: let a, y: let a) => {}")),
        ["let a"]
    );
    assert_eq!(pointed_at_body("(let a, 1) = (1, 2)"), ["(let a, 1)"]);
}

#[test]
fn errors_point_at_groups_being_constructed() {
    const POINT: &str = "
        group Point {
            x: Int
            y: Int
        }
    ";
    let in_impl = |construct: &str| {
        format!(
            "{POINT}
            impl Point {{
                static fn new() -> Point {{
                    return {construct}
                }}
            }}
            "
        )
    };
    assert_eq!(pointed_at_top(&in_impl("Self { x: 1, y: true }")), ["true"]);
    assert_eq!(pointed_at_top(&in_impl("Self { x: 1, z: 2 }")), ["z: 2"]);
    assert_eq!(pointed_at_top(&in_impl("Self { x: 1 }")), ["Self { x: 1 }"]);
}

#[test]
fn errors_point_at_impls_of_traits() {
    const TRAIT: &str = "
        trait Named {
            fn name() -> Int
        }
        group Thing {}
    ";
    let with_impl = |functions: &str| {
        format!(
            "{TRAIT}
            impl Thing with Named {{
                {functions}
            }}
            "
        )
    };
    assert_eq!(pointed_at_top(&with_impl("")), ["Named"]);
    assert_eq!(
        pointed_at_top(&with_impl("fn name() -> Bool { return true }")),
        ["fn name() -> Bool"]
    );
    assert_eq!(
        pointed_at_top(&with_impl(
            "
            fn name() -> Int { return 1 }
            fn other() {}
            "
        )),
        ["fn other()"]
    );
}

#[test]
fn errors_point_at_self_params() {
    assert_eq!(pointed_at_top("let x: Self.T = 1"), ["Self.T"]);
}

#[test]
fn errors_in_default_trait_functions_point_at_the_trait() {
    let files = [
        (
            "/main",
            "
            use /named
            group Thing {}
            impl Thing with Named {
                fn name() -> Int { return 1 }
            }
            ",
        ),
        (
            "/named",
            "
            trait Named {
                fn name() -> Int
                fn other() -> Int { return missing }
            }
            ",
        ),
    ];
    let errs = check_files(&files).expect_err("`missing` isn't declared");
    assert!(errs.iter().all(|err| err.file == "/named"), "{errs:?}");
    assert!(
        errs.iter().all(|err| pointed_at(&files, err) == "missing"),
        "{errs:?}"
    );
}

#[test]
fn missing_types_that_were_not_written_point_at_their_declaration() {
    assert_eq!(
        pointed_at_top(
            "
            let Unit = 1
            fn f() {}
            "
        ),
        ["fn f()"]
    );
}

#[test]
fn stdlib_sources_are_found_by_file() {
    assert!(stdlib_source("stdlib/int").is_some());
    assert_eq!(stdlib_source("stdlib/missing"), None);
    assert_eq!(stdlib_source("/int"), None);
}

#[test]
fn errors_name_their_file() {
    assert_eq!(
        file_messages(&[("/main", "let x = 1"), ("/dir/other", "let y = z"),]),
        ["/dir/other: `z` is not declared"]
    );
}

const USER: &str = "
    group User {
        age: Int
        isAdmin: Bool
    }
    impl User {
        static fn new(age: Int, isAdmin: Bool) -> User {
            return Self { age: age, isAdmin: isAdmin }
        }
    }
";

#[test]
fn constructs_groups() {
    assert_eq!(
        check_top(&format!(
            "
            {USER}
            group Team {{
                lead: User
                size: Int
            }}
            group Empty {{}}
            impl Team {{
                static fn new() -> Team {{
                    return Self {{ lead: User.new(age: 30, isAdmin: false), size: 1 + 2 }}
                }}
                fn withLead(lead: User) -> Team {{
                    return Self {{ lead: lead, size: 1 }}
                }}
            }}
            impl Empty {{
                static fn new() -> Empty {{
                    let empty = Self {{}}
                    return empty
                }}
            }}

            let admin: User = User.new(age: 42, isAdmin: true)
            let team = Team.new().withLead(lead: admin)
            let empty = Empty.new()
            "
        )),
        Ok(())
    );
}

#[test]
fn constructors_give_the_group_type() {
    assert_eq!(
        messages_top(&format!(
            "
            {USER}
            impl User {{
                static fn make() {{
                    let x: Int = Self {{ age: 1, isAdmin: true }}
                    let y = Self {{ age: 1, isAdmin: true }} + 1
                }}
            }}
            "
        )),
        [
            "cannot assign `User` to `x`, which has type `Int`",
            "operator `+` expects a type that implements `Add`, found `User`",
        ]
    );
}

#[test]
fn constructors_need_every_field() {
    assert_eq!(
        messages_top(&format!(
            "
            {USER}
            impl User {{
                static fn make() {{
                    let a = Self {{ age: 1 }}
                    let b = Self {{ age: 1, isAdmin: true, extra: 2 }}
                    let c = Self {{}}
                }}
            }}
            "
        )),
        [
            "`User` has 2 fields, found 1",
            "`User` has 2 fields, found 3",
            "`User` has 2 fields, found 0",
        ]
    );
}

#[test]
fn constructor_fields_must_be_in_order() {
    assert_eq!(
        messages_top(&format!(
            "
            {USER}
            impl User {{
                static fn make() {{
                    let a = Self {{ isAdmin: true, age: 1 }}
                    let b = Self {{ age: 1, admin: true }}
                }}
            }}
            "
        )),
        [
            "expected field `age` of `User`, found `isAdmin`",
            "expected field `isAdmin` of `User`, found `age`",
            "expected field `isAdmin` of `User`, found `admin`",
        ]
    );
}

#[test]
fn constructor_fields_are_type_checked() {
    assert_eq!(
        messages_top(&format!(
            "
            {USER}
            impl User {{
                static fn make() {{
                    let a = Self {{ age: true, isAdmin: 1 }}
                    let b = Self {{ age: -true, isAdmin: false }}
                }}
            }}
            "
        )),
        [
            "field `age` of `User` expects `Int`, found `Bool`",
            "field `isAdmin` of `User` expects `Bool`, found `Int`",
            "operator `-` expects a type that implements `Negate`, found `Bool`",
        ]
    );
}

#[test]
fn unknown_field_types_accept_any_value() {
    assert_eq!(
        messages_top(
            "
            group Box {
                value: Missing
            }
            impl Box {
                static fn make() -> Box {
                    return Self { value: 1 }
                }
            }
            "
        ),
        ["unknown type `Missing`"]
    );
}

#[test]
fn groups_are_only_constructed_in_their_own_file() {
    // Even in an `impl` of the type, another file can't construct it,
    // but it can use the type's own functions.
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use ./users/user
                impl User {
                    static fn admin(age: Int) -> User {
                        return Self { age: age, isAdmin: true }
                    }
                    static fn guest() -> User {
                        return User.new(age: 3, isAdmin: false)
                    }
                }
                let b: User = User.guest()
                ",
            ),
            ("/users/user", USER),
        ]),
        ["/main: `User` can only be constructed in `/users/user`, which declares it"]
    );
}

#[test]
fn only_literals_create_ints_and_bools() {
    assert_eq!(
        check_body("let v: Unit = ()\nlet w: unit::Unit = ()"),
        Ok(())
    );
    assert_eq!(
        messages_top(
            "
            impl Int {
                static fn made() -> Int {
                    return Self {}
                }
            }
            impl Bool {
                static fn made() -> Bool {
                    return Self { value: c }
                }
            }
            fn f() {
                let d = 1.value
            }
            "
        ),
        [
            "`Int` is a primitive, so it can only be created by the compiler, such as with a literal",
            "`Bool` is a primitive, so it can only be created by the compiler, such as with a literal",
            "`c` is not declared",
            "`Int` has no field or method `value`",
        ]
    );
}

#[test]
fn constructor_values_follow_capture_rules() {
    assert_eq!(
        file_messages(&[(
            "/main",
            &format!(
                "
                {USER}
                let age = 1
                impl User {{
                    static fn make() -> User {{
                        return Self {{ age: age, isAdmin: true }}
                    }}
                }}
                // A value can't contain itself.
                let b: User = User.new(age: b.age, isAdmin: true)
                "
            ),
        )]),
        [
            "/main: functions can't use `age`, because it is declared outside the function",
            "/main: `b` depends on its own value",
        ]
    );
}

#[test]
fn rejects_qualifying_with_identifiers() {
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use /lib
                group Point {}
                let x = 1
                let a = x::y
                let b = Point::origin
                let c = helper::y
                let d = missing::y
                fn f(user: Int) -> Int {
                    let local = 1
                    return local::y + user::y + x::y
                }
                ",
            ),
            ("/lib", "fn helper() {}"),
        ]),
        [
            "/main: `x` is not a file, so it can't be followed by `::`",
            "/main: `Point` is not a file, so it can't be followed by `::`",
            "/main: `helper` is not a file, so it can't be followed by `::`",
            "/main: `missing` is not an imported file",
            "/main: `local` is not a file, so it can't be followed by `::`",
            "/main: `user` is not a file, so it can't be followed by `::`",
            // Even though functions can't use `x`, it's still declared.
            "/main: `x` is not a file, so it can't be followed by `::`",
        ]
    );
}

#[test]
fn files_and_identifiers_can_share_names() {
    // `::` always follows a file, so `user::age` is the file even
    // where `user` is also a value.
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /user
                let user = 1
                fn f(user: Int) -> Int {
                    return user::age() + user
                }
                ",
            ),
            ("/user", "fn age() -> Int {\nreturn 2\n}"),
        ]),
        Ok(())
    );
}

const COUNTER: &str = "
    group Counter {}
    impl Counter {
        static fn new() -> Counter {
            return Self {}
        }
        fn me() -> Counter {
            return self
        }
        fn once() -> Int {
            return 1
        }
        fn twice() -> Int {
            return self.once() + self.once()
        }
        fn add(amount: Int) -> Int {
            return self.once() + amount
        }
    }
";

#[test]
fn calls_methods() {
    assert_eq!(
        check_top(&format!(
            "
            {COUNTER}
            let counter = Counter.new()
            let a: Int = counter.twice() + counter.add(amount: 2)
            let b: Counter = Counter.new().me().me()
            fn f(counter: Counter) -> Int {{
                counter.once()
                return counter.me().twice()
            }}
            "
        )),
        Ok(())
    );
}

#[test]
fn methods_call_each_other_through_self() {
    assert_eq!(
        messages_top(
            "
            group Counter {}
            impl Counter {
                fn once() -> Int {
                    return 1
                }
                fn twice() -> Int {
                    return once() + once()
                }
            }
            "
        ),
        ["`once` is not declared", "`once` is not declared"]
    );
    // A bare name finds a function outside the `impl` instead.
    assert_eq!(
        messages_top(
            "
            fn once() -> Bool {
                return true
            }
            group Counter {}
            impl Counter {
                fn once() -> Int {
                    return 1
                }
                fn twice() -> Int {
                    return once() + self.once()
                }
            }
            "
        ),
        ["operator `+` expects a type that implements `Add`, found `Bool`"]
    );
}

#[test]
fn self_is_only_available_in_methods() {
    assert_eq!(
        messages_top(&format!(
            "
            {COUNTER}
            let x = self
            fn f() -> Int {{
                return self.once()
            }}
            impl Counter {{
                fn nested() {{
                    fn inner() -> Counter {{
                        return self
                    }}
                }}
            }}
            "
        )),
        [
            "`self` can only be used inside an `impl`",
            "`self` can only be used inside an `impl`",
            "functions can't use `self`, because it is declared outside the function",
        ]
    );
}

#[test]
fn rejects_unknown_methods() {
    assert_eq!(
        messages_top(&format!(
            "
            {COUNTER}
            let a = Counter.new().missing()
            let b = 1.double()
            // Unknown receivers aren't reported again.
            let c = missing.f(x: y)
            "
        )),
        [
            "`Counter` has no field or method `missing`",
            "`Int` has no field or method `double`",
            "`missing` is not declared",
            "`y` is not declared",
        ]
    );
}

#[test]
fn checks_method_arguments() {
    assert_eq!(
        messages_top(&format!(
            "
            {COUNTER}
            let c = Counter.new()
            let a = c.add()
            let b = c.add(by: 1)
            let d = c.add(amount: true)
            let e: Bool = c.add(amount: 1)
            "
        )),
        [
            "`Counter.add` takes 1 argument, found 0",
            "argument to `Counter.add` should be labelled `amount`, found `by`",
            "argument `amount` of `Counter.add` expects `Int`, found `Bool`",
            "cannot assign `Int` to `e`, which has type `Bool`",
        ]
    );
}

#[test]
fn checks_method_bodies() {
    assert_eq!(
        messages_top(
            "
            group Counter {}
            impl Counter {
                fn a() -> Int {
                    return true
                }
                fn b() -> Int {}
                fn c(x: Missing) {}
            }
            "
        ),
        [
            "`a` must return `Int`, found `Bool`",
            "`b` must return a value of type `Int` on every path",
            "unknown type `Missing`",
        ]
    );
}

#[test]
fn impls_can_extend_std_types() {
    assert_eq!(
        check_top(
            "
            impl Int {
                fn doubled() -> Int {
                    return self * 2
                }
            }
            impl bool::Bool {
                fn flipped() -> Bool {
                    return !self
                }
            }
            let x: Int = 21.doubled().doubled()
            let y: Bool = true.flipped()
            "
        ),
        Ok(())
    );
}

#[test]
fn types_can_have_several_impls() {
    assert_eq!(
        check_top(&format!(
            "
            {COUNTER}
            impl Counter {{
                fn thrice() -> Int {{
                    return self.twice() + self.once()
                }}
            }}
            let x = Counter.new().thrice()
            "
        )),
        Ok(())
    );
    assert_eq!(
        messages_top(&format!(
            "
            {COUNTER}
            impl Counter {{
                fn once() -> Int {{
                    return 2
                }}
            }}
            "
        )),
        ["`Counter` already has a method `once`"]
    );
}

#[test]
fn methods_can_share_names_with_other_declarations() {
    assert_eq!(
        check_top(
            "
            group Counter {}
            fn count() {}
            let total = 1
            impl Counter {
                fn count() {}
                fn total() {}
                fn Counter() {}
            }
            group Other {}
            impl Other {
                fn count() {}
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn impls_work_across_files() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /users/user
                use /users/score
                let score: Int = User.new().score()
                ",
            ),
            (
                "/users/user",
                "group User {}\nimpl User {\nstatic fn new() -> User {\nreturn Self {}\n}\n}"
            ),
            (
                "/users/score",
                "
                use ./user
                impl User {
                    fn score() -> Int {
                        return 1
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[
            ("/main", "group User {}\nimpl User {\nfn f() {}\n}"),
            ("/other", "use /main\nimpl main::User {\nfn f() {}\n}"),
        ]),
        ["/other: `User` already has a method `f`"]
    );
}

#[test]
fn methods_do_not_need_their_file_imported() {
    let score = "
        use /user
        impl User {
            fn score() -> Int {
                return 1
            }
        }
    ";
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /user
                let a = User.new().score()
                fn f(user: User) {
                    user.score()
                }
                ",
            ),
            (
                "/user",
                "group User {}\nimpl User {\nstatic fn new() -> User {\nreturn Self {}\n}\n}"
            ),
            ("/score", score),
        ]),
        Ok(())
    );
}

#[test]
fn methods_on_std_types_do_not_need_their_file_imported() {
    assert_eq!(
        check_files(&[
            ("/main", "let a = 1.doubled()"),
            (
                "/ints",
                "
                impl Int {
                    fn doubled() -> Int {
                        return self * 2
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn methods_are_unique_across_files_that_do_not_import_each_other() {
    let user = "group User {}";
    let score = "
        use /user
        impl User {
            fn score() -> Int {
                return 1
            }
        }
    ";
    assert_eq!(
        file_messages(&[("/user", user), ("/a", score), ("/b", score)]),
        ["/b: `User` already has a method `score`"]
    );
}

#[test]
fn functions_need_their_file_imported() {
    assert_eq!(
        file_messages(&[
            ("/main", "use /a\nlet x = f()\nlet y = b::f()"),
            ("/a", "use /b"),
            ("/b", "fn f() -> Int {\nreturn 1\n}"),
        ]),
        [
            "/main: `f` is not declared",
            "/main: `b` is not an imported file",
        ]
    );
}

#[test]
fn impls_need_a_type() {
    assert_eq!(
        messages_top(
            "
            let x = 1
            impl x {}
            impl Missing {
                // `self` has an unknown type, so this isn't reported.
                fn f() -> Int {
                    return self
                }
            }
            "
        ),
        ["`x` is not a type", "unknown type `Missing`"]
    );
}

#[test]
fn methods_are_hoisted() {
    assert_eq!(
        check_top(
            "
            let x: Int = Counter.new().once()
            impl Counter {
                static fn new() -> Counter {
                    return Self {}
                }
                fn once() -> Int {
                    return 1
                }
            }
            group Counter {}
            "
        ),
        Ok(())
    );
}

#[test]
fn self_is_immutable_and_not_a_name() {
    // `self` isn't declared like other names, so it doesn't clash with a
    // group's methods or the program's names.
    assert_eq!(
        check_top(
            "
            group Box {}
            impl Box {
                fn same(as other: Box) -> Box {
                    let copy: Box = self
                    return other
                }
            }
            "
        ),
        Ok(())
    );
}

const TEAM: &str = "
    group User {
        age: Int
        isAdmin: Bool
    }
    impl User {
        static fn new(age: Int, isAdmin: Bool) -> User {
            return Self { age: age, isAdmin: isAdmin }
        }
    }
    group Team {
        lead: User
        size: Int
    }
    impl Team {
        static fn new(lead: User, size: Int) -> Team {
            return Self { lead: lead, size: size }
        }
    }
";

#[test]
fn reads_fields() {
    assert_eq!(
        check_top(&format!(
            "
            {TEAM}
            let user = User.new(age: 42, isAdmin: true)
            let team = Team.new(lead: user, size: 3)
            let age: Int = user.age
            let isAdmin: Bool = team.lead.isAdmin
            let total: Int = team.lead.age + team.size
            fn leadAge(of team: Team) -> Int {{
                return team.lead.age
            }}
            "
        )),
        Ok(())
    );
}

#[test]
fn fields_have_their_declared_types() {
    assert_eq!(
        messages_top(&format!(
            "
            {TEAM}
            let user = User.new(age: 42, isAdmin: true)
            let a: Bool = user.age
            let b = user.isAdmin + 1
            let c: Int = Team.new(lead: user, size: 1).lead
            "
        )),
        [
            "cannot assign `Int` to `a`, which has type `Bool`",
            "operator `+` expects a type that implements `Add`, found `Bool`",
            "cannot assign `User` to `c`, which has type `Int`",
        ]
    );
}

#[test]
fn rejects_unknown_fields() {
    assert_eq!(
        messages_top(&format!(
            "
            {TEAM}
            let user = User.new(age: 42, isAdmin: true)
            let a = user.name
            let b = 1.value
            // Not reported again.
            let c = user.name.length
            let d = missing.field
            "
        )),
        [
            "`User` has no field or method `name`",
            "`Int` has no field or method `value`",
            "`User` has no field or method `name`",
            "`missing` is not declared",
        ]
    );
}

#[test]
fn unknown_field_types_are_not_reported_again() {
    assert_eq!(
        messages_top(
            "
            group Box {
                value: Missing
            }
            fn f(box: Box) -> Int {
                return box.value + true
            }
            "
        ),
        ["unknown type `Missing`"]
    );
}

#[test]
fn methods_read_fields_through_self() {
    assert_eq!(
        check_top(&format!(
            "
            {TEAM}
            impl User {{
                fn nextAge() -> Int {{
                    return self.age + 1
                }}
            }}
            let x: Int = User.new(age: 1, isAdmin: true).nextAge()
            "
        )),
        Ok(())
    );
}

#[test]
fn fields_and_methods_share_names() {
    assert_eq!(
        messages_top(&format!(
            "
            {TEAM}
            impl User {{
                fn age() -> Int {{
                    return 1
                }}
                fn nextAge() -> Int {{
                    return 2
                }}
            }}
            impl Team {{
                fn size() {{}}
            }}
            "
        )),
        [
            "`User` already has a field `age`",
            "`Team` already has a field `size`",
        ]
    );
}

#[test]
fn brackets_decide_whether_members_are_called() {
    assert_eq!(
        messages_top(&format!(
            "
            {TEAM}
            impl User {{
                fn nextAge() -> Int {{
                    return self.age() + self.nextAge
                }}
            }}
            fn f(user: User) {{
                // Arguments are still checked.
                user.isAdmin(x: missing)
            }}
            "
        )),
        [
            "`age` is `Int`, which doesn't implement `Call`, so it can't be called",
            "`User.nextAge` is a method, not a value",
            "`isAdmin` is `Bool`, which doesn't implement `Call`, so it can't be called",
            "`missing` is not declared",
        ]
    );
}

#[test]
fn fields_follow_capture_rules() {
    assert_eq!(
        messages_top(&format!(
            "
            {TEAM}
            let admin = User.new(age: 42, isAdmin: true)
            let age = admin.age
            fn f() -> Int {{
                return admin.age
            }}
            "
        )),
        ["functions can't use `admin`, because it is declared outside the function"]
    );
}

#[test]
fn fields_need_no_import() {
    // Fields are part of their group, so a value's fields can be read
    // without importing the file that declares it.
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /make
                let age: Int = make().age
                ",
            ),
            (
                "/make",
                "
                use /user
                fn make() -> User {
                    return User.new(age: 1)
                }
                ",
            ),
            (
                "/user",
                "
                group User {
                    age: Int
                }
                impl User {
                    static fn new(age: Int) -> User {
                        return Self { age: age }
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn suggests_colons_after_files() {
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use /user
                let a = user.User
                let b = user.make()
                // A value with the file's name takes precedence.
                fn f(user: Int) -> Int {
                    return user.age
                }
                ",
            ),
            ("/user", "group User {}\nfn make() {}"),
        ]),
        [
            "/main: `user` is a file, not a value, so use `user::User` to refer to a name in it",
            "/main: `user` is a file, not a value, so use `user::make` to refer to a name in it",
            "/main: `Int` has no field or method `age`",
        ]
    );
}

const POINT: &str = "
    group Point {
        x: Int
    }
    impl Int {
        static fn zero() -> Int {
            return 0
        }
    }
    impl Point {
        static fn origin() -> Point {
            return Self { x: Int.zero() }
        }
        static fn at(x: Int) -> Point {
            return Self { x: x }
        }
        fn moved(by amount: Int) -> Point {
            return Point.at(x: self.x + amount)
        }
    }
";

#[test]
fn calls_static_functions_on_types() {
    assert_eq!(
        check_top(&format!(
            "
            {POINT}
            let zero: Int = Int.zero()
            let alsoZero: Int = int::Int.zero()
            let origin: Point = Point.origin()
            let moved: Point = Point.at(x: 1).moved(by: 2)
            fn f() -> Int {{
                Point.origin()
                return main::Point.origin().x
            }}
            "
        )),
        Ok(())
    );
}

#[test]
fn static_functions_on_types_from_other_files() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /geometry
                let a: Point = geometry::Point.origin()
                let b: Point = Point.origin()
                ",
            ),
            (
                "/geometry",
                "
                group Point {}
                impl Point {
                    static fn origin() -> Point {
                        return Self {}
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn static_functions_have_no_self() {
    assert_eq!(
        messages_top(
            "
            impl Int {
                static fn zero() -> Int {
                    return self
                }
                static fn one() -> Int {
                    fn nested() -> Int {
                        return self
                    }
                    return 1
                }
            }
            "
        ),
        [
            "`self` can't be used in a static function",
            "`self` can only be used inside an `impl`",
        ]
    );
}

#[test]
fn static_functions_are_used_on_types_not_values() {
    assert_eq!(
        messages_top(&format!(
            "
            {POINT}
            let a = 1.zero()
            let b = Point.origin().origin()
            let c = 1.zero
            "
        )),
        [
            "`Int.zero` is a static function, so it must be used on `Int` itself rather than a value",
            "`Point.origin` is a static function, so it must be used on `Point` itself rather than a value",
            "`Int.zero` is a static function, so it must be used on `Int` itself rather than a value",
        ]
    );
}

#[test]
fn methods_and_fields_are_used_on_values_not_types() {
    assert_eq!(
        messages_top(&format!(
            "
            {POINT}
            let a = Point.moved(by: 1)
            let b = Point.x
            let c = Point.x()
            "
        )),
        [
            "`Point.moved` is a method, so it must be used on a value of `Point` rather than `Point` itself",
            "`Point.x` is a field, so it must be used on a value of `Point` rather than `Point` itself",
            "`Point.x` is a field, so it must be used on a value of `Point` rather than `Point` itself",
        ]
    );
}

#[test]
fn types_are_not_values() {
    assert_eq!(
        messages_top(&format!(
            "
            {POINT}
            let a = Int
            "
        )),
        ["`Int` is a type, not a value"]
    );
}

#[test]
fn checks_static_function_calls() {
    assert_eq!(
        messages_top(&format!(
            "
            {POINT}
            let a = Int.zero(1)
            let b = Point.at(y: 1)
            let c = Point.at(x: true)
            let d: Bool = Int.zero()
            let e = Int.missing()
            "
        )),
        [
            "`Int.zero` takes 0 arguments, found 1",
            "argument to `Point.at` should be labelled `x`, found `y`",
            "argument `x` of `Point.at` expects `Int`, found `Bool`",
            "cannot assign `Int` to `d`, which has type `Bool`",
            "`Int` has no static function `missing`",
        ]
    );
    assert_eq!(
        messages_top(
            "
            impl Int {
                static fn zero() -> Int {
                    return true
                }
            }
            "
        ),
        ["`zero` must return `Int`, found `Bool`"]
    );
}

#[test]
fn static_functions_have_their_own_names() {
    // Separate from the type's fields and methods, which share names with
    // each other.
    assert_eq!(
        check_top(
            "
            group Point {
                x: Int
            }
            impl Point {
                static fn x() -> Bool {
                    return true
                }
                fn make() -> Int {
                    return 1
                }
                static fn make() -> Point {
                    return Self { x: 0 }
                }
            }
            let a: Int = Point.make().x
            let b: Bool = Point.x()
            let c: Int = Point.make().make()
            "
        ),
        Ok(())
    );
    assert_eq!(
        messages_top(
            "
            group Point {}
            impl Point {
                static fn make() {}
            }
            impl Point {
                static fn make() {}
                fn make() {}
                fn make() {}
            }
            "
        ),
        [
            "`Point` already has a static function `make`",
            "`Point` already has a method `make`",
        ]
    );
}

#[test]
fn static_functions_do_not_need_their_file_imported() {
    let ints = "
        impl Int {
            static fn zero() -> Int {
                return 0
            }
        }
    ";
    assert_eq!(
        check_files(&[("/main", "let a = Int.zero()"), ("/ints", ints)]),
        Ok(())
    );
}

#[test]
fn static_functions_are_hoisted() {
    assert_eq!(
        check_top(
            "
            let p: Point = Point.origin()
            impl Point {
                static fn origin() -> Point {
                    return Self {}
                }
            }
            group Point {}
            "
        ),
        Ok(())
    );
}

#[test]
fn stdlib_is_a_package() {
    assert_eq!(
        file_messages(&[(
            "/main",
            "
            use stdlib
            use stdlib/int
            use stdlib/missing
            let a: stdlib::Int = 1
            ",
        )]),
        [
            "/main: `stdlib` is a package, so use one of its files, such as `stdlib/bool`",
            "/main: cannot find file `stdlib/missing`",
            "/main: `stdlib` is a package, so use one of its files, such as `stdlib/bool`",
        ]
    );
}

#[test]
fn self_type_is_the_type_of_its_impl() {
    let src = "
        group Point {
            x: Int
        }
        choice Shape {
            circle: Int
            dot: Unit
        }

        impl Point {
            static fn origin() -> Self {
                return Self { x: 0 }
            }

            fn moved(by amount: Int) -> Self {
                let moved: Self = Self.origin()
                return Self { x: self.x + moved.x + amount }
            }

            fn is_same(as other: Self) -> Bool {
                fn origin() -> Self {
                    return Self.origin()
                }
                return self.x == other.x & origin().x == 0
            }
        }

        impl Shape {
            fn size() -> Int {
                match self {
                    Self.circle.new(let radius) => {
                        return radius
                    }
                    Self.dot.new(()) => {
                        return 0
                    }
                }
            }

            static fn unit() -> Self {
                return Self.circle.new(1)
            }
        }

        impl Int {
            fn doubled() -> Self {
                return self * 2
            }
        }

        fn f(point: Point, shape: Shape) -> Bool {
            let moved: Point = point.moved(by: 1)
            let unit: Shape = Shape.unit()
            return moved.is_same(as: point) & unit.size() == 1.doubled()
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn self_type_errors_use_the_impl_type() {
    assert_eq!(
        messages_top(
            "
            group Point {
                x: Int
            }
            impl Point {
                fn f() -> Self {
                    return 1
                }
            }
            "
        ),
        ["`f` must return `Point`, found `Int`"]
    );
}

#[test]
fn rejects_self_type_outside_impl() {
    assert_eq!(
        messages_top(
            "
            group Node {
                next: Self
            }
            alias Current = Self
            impl Self {}
            fn f(x: Self) -> Self {
                let y: Self = x
                return Self.new()
            }
            "
        ),
        [
            "`Self` can only be used inside an `impl` or a `trait`",
            "`Self` can only be used inside an `impl` or a `trait`",
            "`Self` can only be used inside an `impl` or a `trait`",
            "`Self` can only be used inside an `impl` or a `trait`",
            "`Self` can only be used inside an `impl` or a `trait`",
            "`Self` can only be used inside an `impl` or a `trait`",
            "`Self` can only be used inside an `impl` or a `trait`",
        ]
    );
}

#[test]
fn self_type_in_an_unknown_impl_is_not_reported_again() {
    assert_eq!(
        messages_top(
            "
            impl Missing {
                static fn new() -> Self {
                    let x: Self = Self.new()
                    return x
                }
            }
            "
        ),
        ["unknown type `Missing`"]
    );
}

/// `Custom` and the `And` trait, for trait tests.
const AND: &str = "
    group Custom {
        value: Int
    }

    trait And {
        fn and(_ rhs: Self) -> Bool
        static fn zero() -> Self
    }
    ";

#[test]
fn impls_can_implement_traits() {
    // Parameter names don't need to match, and `Self` is the type being
    // implemented, however it's written.
    let src = format!(
        "
        {AND}
        impl Custom with And {{
            fn and(_ other: Self) -> Bool {{
                return self.value == other.value
            }}

            static fn zero() -> Custom {{
                return Self {{ value: 0 }}
            }}
        }}

        impl Int with And {{
            fn and(_ rhs: Int) -> Bool {{
                return self == rhs
            }}

            static fn zero() -> Self {{
                return 0
            }}
        }}

        fn f(custom: Custom) -> Bool {{
            return custom.and(Custom.zero()) & 1.and(Int.zero())
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

/// A trait with aliases, for trait alias tests.
const COMBINE: &str = "
    trait Combine {
        alias Rhs
        alias Output

        fn combine(with rhs: Rhs) -> Output
    }
    ";

#[test]
fn impls_give_the_types_of_trait_aliases() {
    // The aliases can be used in the `impl`'s signatures and bodies,
    // including in functions nested in them, and by later aliases.
    let src = format!(
        "
        {COMBINE}
        impl Int with Combine {{
            alias Rhs = Bool
            alias Output = Rhs

            fn combine(with rhs: Rhs) -> Bool {{
                fn check(_ value: Output) -> Rhs {{
                    return value
                }}
                let checked: Output = check(rhs)
                return checked & self == 0
            }}
        }}

        impl Bool with Combine {{
            alias Rhs = Int
            alias Output = Self

            fn combine(with rhs: Int) -> Output {{
                return self | rhs == 0
            }}
        }}

        fn f() -> Bool {{
            return 1.combine(with: true) & false.combine(with: 2)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn impls_infer_aliases_they_do_not_give() {
    // `Rhs` and `Output` are inferred from `combine`, so its body can use
    // them, and given ones are still checked.
    let src = format!(
        "
        {COMBINE}
        impl Int with Combine {{
            fn combine(with rhs: Bool) -> Self {{
                let keep: Rhs = rhs
                if keep {{
                    let kept: Output = self
                    return kept
                }}
                return 0
            }}
        }}

        impl Bool with Combine {{
            alias Output = Bool

            fn combine(with rhs: Self) -> Bool {{
                return self & rhs
            }}
        }}

        fn f() -> Int {{
            let a: Bool = true.combine(with: false)
            return 1.combine(with: a)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn operators_work_with_inferred_aliases() {
    let src = "
        group Flags {
            bits: Int
        }

        impl Flags with And {
            fn and(_ rhs: Self) -> Bool {
                return self.bits .& rhs.bits != 0
            }
        }

        impl Flags with Not {
            fn not() -> Self {
                return Self { bits: .!self.bits }
            }
        }

        fn f(a: Flags) -> Bool {
            let b: Flags = !a
            return a & b
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn inferred_aliases_must_be_used_consistently() {
    // `first` decides `Item`, so `second` doesn't match.
    let src = "
        trait Pair {
            alias Item
            fn first() -> Item
            fn second() -> Item
        }

        impl Int with Pair {
            fn first() -> Int {
                return self
            }
            fn second() -> Bool {
                return true
            }
        }
        ";
    assert_eq!(
        messages_top(src),
        ["trait `Pair` declares this function as `fn second() -> Item`"]
    );
}

#[test]
fn traits_can_use_self_and_aliases_inside_other_types() {
    let wrap = format!(
        "
        {GENERICS}
        trait Wrap {{
            alias Inner
            fn wrap(_ value: Inner) -> Optional<Self>
            fn pair(with other: (first: Self, second: Inner)) -> Box<Inner>
        }}
        "
    );
    // `Inner` is inferred from inside another type as well.
    let src = format!(
        "
        {wrap}
        impl Int with Wrap {{
            fn wrap(_ value: Bool) -> Optional<Int> {{
                return Optional.none.new(())
            }}
            fn pair(with other: (first: Int, second: Bool)) -> Box<Bool> {{
                return Box.of(other.second)
            }}
        }}

        impl Bool with Wrap {{
            fn pair(with other: (first: Bool, second: Int)) -> Box<Int> {{
                return Box.of(other.second)
            }}
            fn wrap(_ value: Int) -> Optional<Bool> {{
                return Optional.some.new(true)
            }}
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {wrap}
            impl Int with Wrap {{
                fn wrap(_ value: Bool) -> Optional<Bool> {{
                    return Optional.none.new(())
                }}
                fn pair(with other: (first: Int, second: Int)) -> Box<Bool> {{
                    return Box.of(true)
                }}
            }}
            "
        )),
        [
            "trait `Wrap` declares this function as `fn wrap(_ value: Inner) -> Optional<Self>`",
            "trait `Wrap` declares this function as `fn pair(with other: (first: Self, second: Inner)) -> Box<Inner>`",
        ]
    );
}

#[test]
fn inferred_aliases_cannot_be_used_in_signatures() {
    let src = format!(
        "
        {COMBINE}
        trait Make {{
            alias Output
            alias Unused
            fn make() -> Output
        }}

        impl Int with Combine {{
            alias Copy = Rhs
            fn combine(with rhs: Bool) -> Rhs {{
                return rhs
            }}
        }}

        impl Bool with Make {{
            fn make() -> Bool {{
                return true
            }}
        }}

        impl Unit with Combine {{}}
        "
    );
    // A trait's alias that none of its functions use can't be inferred,
    // but one whose function is missing is only reported as that.
    let inferred = |name| {
        format!(
            "`{name}` is inferred from this `impl`'s signatures, so they can't use it unless it's given with `alias {name} = ...`"
        )
    };
    assert_eq!(
        messages_top(&src),
        [
            "`Copy` is not declared by trait `Combine`".to_string(),
            inferred("Rhs"),
            inferred("Rhs"),
            "`impl Bool with Make` must give `alias Unused`, since it can't be inferred from the `impl`'s functions".to_string(),
            "`impl Unit with Combine` is missing `fn combine(with rhs: Rhs) -> Output`".to_string(),
        ]
    );
}

#[test]
fn impl_aliases_are_only_visible_in_their_impl() {
    let src = format!(
        "
        {COMBINE}
        impl Int with Combine {{
            alias Rhs = Bool
            alias Output = Bool

            fn combine(with rhs: Rhs) -> Output {{
                return rhs
            }}
        }}

        impl Int {{
            fn other(_ rhs: Rhs) {{}}
        }}

        fn f(rhs: Rhs) {{}}
        "
    );
    assert_eq!(
        messages_top(&src),
        ["unknown type `Rhs`", "unknown type `Rhs`"]
    );
}

#[test]
fn impls_can_only_give_their_traits_aliases() {
    let src = format!(
        "
        {COMBINE}
        impl Int with Combine {{
            alias Rhs = Bool
            alias Extra = Int
            alias Rhs = Int

            fn combine(with rhs: Rhs) -> Bool {{
                return true
            }}
        }}

        impl Bool {{
            alias Output = Bool
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        // `Output` isn't given, so it's inferred from `combine`.
        [
            "`Extra` is not declared by trait `Combine`",
            "`Rhs` is already declared",
            "`alias Output` can only be given in an `impl` with a trait that declares it",
        ]
    );
}

#[test]
fn trait_functions_must_match_with_their_aliases() {
    let src = format!(
        "
        {COMBINE}
        trait Twice {{
            alias Same
            alias Same
        }}

        impl Int with Combine {{
            alias Rhs = Bool
            alias Output = Int

            fn combine(with rhs: Int) -> Int {{
                return rhs
            }}
        }}

        impl Bool with Combine {{
            alias Rhs = Missing
            alias Output = Bool

            fn combine(with rhs: Int) -> Bool {{
                return true
            }}
        }}
        "
    );
    // An unknown alias type isn't reported again.
    assert_eq!(
        messages_top(&src),
        [
            "trait `Twice` already declares `Same`",
            "trait `Combine` declares this function as `fn combine(with rhs: Rhs) -> Output`",
            "unknown type `Missing`",
        ]
    );
}

#[test]
fn operators_use_their_implementations_aliases() {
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

        fn f() -> Int {
            let a: Int = 5 & true
            let b: Bool = !0 & !1
            return a
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(&format!("{src}\nlet c = 5 & 1\nlet d: Int = !1")),
        [
            "operator `&` expects `Bool`, found `Int`",
            "cannot assign `Bool` to `d`, which has type `Int`",
        ]
    );
}

#[test]
fn impls_use_default_trait_functions() {
    // Defaults can call the trait's other functions, including other
    // defaults, and use `Self` and the `impl`'s aliases.
    let src = "
        trait Size {
            alias Amount

            fn size() -> Amount
            static fn zero() -> Amount

            fn doubled() -> Amount {
                return self.size() + self.size()
            }

            fn isEmpty() -> Bool {
                return self.size() == Self.zero()
            }

            fn same() -> Self {
                let amount: Amount = self.doubled()
                return self
            }
        }

        group Box {
            width: Int
        }

        impl Box with Size {
            fn size() -> Int {
                return self.width
            }

            static fn zero() -> Int {
                return 0
            }
        }

        fn f(box: Box) -> Bool {
            let size: Int = box.same().doubled()
            return box.isEmpty() & Box.zero() == 0
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn impls_can_implement_default_trait_functions_themselves() {
    let src = "
        trait Describe {
            fn size() -> Int

            fn doubled() -> Int {
                return self.size() * 2
            }
        }

        impl Int with Describe {
            fn size() -> Int {
                return self
            }

            fn doubled() -> Int {
                return self + self
            }
        }

        impl Bool with Describe {
            fn size() -> Int {
                return 1
            }

            fn doubled() -> Bool {
                return true
            }
        }

        impl Unit with Describe {}
        ";
    // Only functions without a default must be implemented.
    assert_eq!(
        messages_top(src),
        [
            "trait `Describe` declares this function as `fn doubled() -> Int`",
            "`impl Unit with Describe` is missing `fn size() -> Int`",
        ]
    );
}

/// `/main`, with a `User` that `impl`s `Greet` from `/greet`, and `extra`.
fn main_with_greet(extra: &str) -> String {
    format!(
        "
        use /greet
        group User {{}}
        impl User with Greet {{}}
        {extra}
        "
    )
}

#[test]
fn default_trait_functions_use_their_own_file_s_names() {
    let greet = "
        trait Greet {
            fn greet() -> Int {
                return helper()
            }
        }
        fn helper() -> Int {
            return 1
        }
        ";
    assert_eq!(
        check_files(&[("/greet", greet), ("/main", &main_with_greet(""))]),
        Ok(())
    );
    // A name in the `impl`'s file doesn't take its place.
    let helper = "
        fn helper() -> Bool {
            return true
        }
        ";
    assert_eq!(
        check_files(&[("/greet", greet), ("/main", &main_with_greet(helper))]),
        Ok(())
    );
}

#[test]
fn default_trait_functions_use_their_own_file_s_imports() {
    let greet = "
        use /helpers
        trait Greet {
            fn greet() -> Count {
                return helper()
            }
        }
        ";
    let helpers = "
        alias Count = Int
        fn helper() -> Count {
            return 1
        }
        ";
    assert_eq!(
        check_files(&[
            ("/greet", greet),
            ("/helpers", helpers),
            ("/main", &main_with_greet("")),
        ]),
        Ok(())
    );
}

#[test]
fn default_trait_functions_use_their_own_file_s_qualifiers() {
    let greet = "
        trait Greet {
            fn greet() -> Int {
                return greet::helper()
            }
        }
        fn helper() -> Int {
            return 1
        }
        ";
    let main = "
        use /greet as renamed
        group User {}
        impl User with renamed::Greet {}
        ";
    assert_eq!(check_files(&[("/greet", greet), ("/main", main)]), Ok(()));
}

#[test]
fn default_trait_functions_can_not_use_names_from_the_impl_s_file() {
    let greet = "
        trait Greet {
            fn greet() -> Int {
                return helper()
            }
        }
        ";
    let helper = "
        fn helper() -> Int {
            return 1
        }
        ";
    assert_eq!(
        file_messages(&[("/greet", greet), ("/main", &main_with_greet(helper))]),
        ["/greet: `helper` is not declared"]
    );
}

#[test]
fn default_trait_functions_can_call_methods_from_the_impl_s_file() {
    let greet = "
        trait Greet {
            fn name() -> Int
            fn greet() -> Int {
                return self.name() + self.extra()
            }
        }
        ";
    let main = "
        use /greet
        group User {}
        impl User {
            fn extra() -> Int {
                return 1
            }
        }
        impl User with Greet {
            fn name() -> Int {
                return 2
            }
        }
        ";
    // `extra` isn't part of `Greet`, but each `impl` checks its own copy,
    // where `Self` is known.
    assert_eq!(check_files(&[("/greet", greet), ("/main", main)]), Ok(()));
}

#[test]
fn default_trait_functions_can_only_construct_groups_from_their_own_file() {
    let make = "
        trait Make {
            static fn make() -> Self {
                return Self {}
            }
        }
        ";
    let main = "
        use /make
        group User {}
        impl User with Make {}
        ";
    assert_eq!(
        file_messages(&[("/make", make), ("/main", main)]),
        ["/make: `User` can only be constructed in `/main`, which declares it"]
    );
}

#[test]
fn default_trait_functions_are_checked_for_each_impl() {
    // `Self` is a different type in each `impl`, so the default is
    // checked in each one, as if it were written there.
    let src = "
        trait Bump {
            fn bumped() -> Self {
                return self + 1
            }
        }

        impl Int with Bump {}
        impl Bool with Bump {}
        ";
    assert_eq!(
        messages_top(src),
        ["operator `+` expects a type that implements `Add`, found `Bool`"]
    );
}

#[test]
fn aliases_only_used_by_defaults_must_be_given() {
    let src = "
        trait Echo {
            alias Value
            fn echo(_ value: Value) -> Value {
                return value
            }
        }

        impl Int with Echo {
            alias Value = Bool
        }

        impl Bool with Echo {}

        fn f() -> Bool {
            return 1.echo(true)
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "`impl Bool with Echo` must give `alias Value`, since it can't be inferred from the `impl`'s functions"
        ]
    );
}

#[test]
fn equality_operators_call_equal() {
    // `Point` only implements `isEqual`, so `!=` uses the default
    // `isNotEqual`. Integer literals take the other operand's type.
    let src = "
        group Point {
            x: Int
        }

        impl Point with Equate {
            fn isEqual(to rhs: Self) -> Bool {
                return self.x == rhs.x
            }
        }

        fn f(a: Point, b: Point, byte: IntU8) -> Bool {
            let same: Bool = a == b & a.isNotEqual(to: b)
            return a != b & 0 == byte & byte != 255 & true != false
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(
            "
            group Point {
                x: Int
            }
            fn f(a: Point, byte: IntU8) -> Bool {
                let b = byte == 256
                let c = 1 == true
                return a == a
            }
            "
        ),
        [
            "`256` doesn't fit in `IntU8`, which holds `0` to `255`",
            "operator `==` expects `Int`, found `Bool`",
            "operator `==` expects a type that implements `Equate`, found `Point`",
        ]
    );
}

#[test]
fn traits_can_be_implemented_from_other_files() {
    assert_eq!(
        check_files(&[
            (
                "/logic",
                "
                trait Flip {
                    fn flipped() -> Self
                }
                ",
            ),
            (
                "/main",
                "
                use /logic
                impl Bool with Flip {
                    fn flipped() -> Bool {
                        return !self
                    }
                }
                impl Int with logic::Flip {
                    fn flipped() -> Int {
                        return .!self
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn trait_functions_must_match_their_declarations() {
    let src = format!(
        "
        {AND}
        trait Reset {{
            fn reset(to value: Int)
        }}

        impl Custom with And {{
            fn and(rhs: Self) -> Bool {{
                return true
            }}

            fn zero() -> Self {{
                return self
            }}
        }}

        impl Int with And {{
            fn and(_ rhs: Bool) -> Bool {{
                return true
            }}

            static fn zero() -> Bool {{
                return true
            }}
        }}

        impl Bool with Reset {{
            fn reset(to value: Int, twice: Bool) {{}}
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "trait `And` declares this function as `fn and(_ rhs: Self) -> Bool`",
            "trait `And` declares this function as `static fn zero() -> Self`",
            "trait `And` declares this function as `fn and(_ rhs: Self) -> Bool`",
            "trait `And` declares this function as `static fn zero() -> Self`",
            "trait `Reset` declares this function as `fn reset(to value: Int)`",
        ]
    );
}

#[test]
fn impls_with_traits_have_exactly_their_functions() {
    let src = format!(
        "
        {AND}
        impl Custom with And {{
            fn and(_ rhs: Self) -> Bool {{
                return true
            }}

            fn or(_ rhs: Self) -> Bool {{
                return true
            }}
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`impl Custom with And` is missing `static fn zero() -> Self`",
            "`or` is not declared by trait `And`",
        ]
    );
}

#[test]
fn traits_are_not_types_or_values() {
    let src = format!(
        "
        {AND}
        impl Custom with Missing {{}}
        impl Custom with Int {{}}
        impl And {{}}
        fn f(x: And) {{
            let y = And
            And()
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "unknown trait `Missing`",
            "`Int` is not a trait",
            "`And` is not a type",
            "`And` is not a type",
            "`And` is a trait, not a value",
            "`And` is not a function",
        ]
    );
}

#[test]
fn traits_report_their_own_errors_once() {
    assert_eq!(
        messages_top(
            "
            trait Broken {
                fn f(_ x: Missing)
                fn f()
            }
            trait Twice {}
            group Twice {}
            impl Int with Broken {
                fn f(_ x: Int) {}
            }
            impl Bool with Broken {
                fn f(_ x: Bool) {}
            }
            "
        ),
        [
            "unknown type `Missing`",
            "trait `Broken` already declares `f`",
            "`Twice` is already declared",
        ]
    );
}

#[test]
fn only_the_stdlib_can_declare_primitive_functions() {
    assert_eq!(
        messages_top("primitive fn stop() -> Never"),
        ["`stop` can't be a primitive, since only the standard library can declare them"]
    );
}

#[test]
fn only_the_stdlib_can_declare_primitives() {
    assert_eq!(
        check_top(
            "primitive Int
primitive Float"
        ),
        Err(vec![
            CheckError::PrimitiveOutsideStdlib("Int".to_string()),
            CheckError::PrimitiveOutsideStdlib("Float".to_string()),
        ])
    );
    assert_eq!(
        messages_top("primitive Int"),
        ["`Int` can't be a primitive, since only the standard library can declare them"]
    );
}

#[test]
fn relative_paths_stay_in_their_package() {
    // `./int` from the project looks in the project, not the standard
    // library.
    assert_eq!(
        file_messages(&[("/main", "use ./int")]),
        ["/main: cannot find file `./int`"]
    );
    assert_eq!(
        check_files(&[("/main", "use ./int"), ("/int", "group Int {}")]),
        Ok(())
    );
}

#[test]
fn project_files_can_share_names_with_stdlib_files() {
    let clash =
        "`int` is the name of `stdlib/int` and `/int`, so use `as` to give them different names";
    assert_eq!(
        check_files(&[
            ("/main", "use /int\nlet a: Bool = flag"),
            ("/int", "let flag = true"),
        ]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[
            ("/main", "use /int\nlet a = int::flag"),
            ("/int", "let flag = true"),
        ]),
        [format!("/main: {clash}")]
    );
    // Aliasing the standard library's leaves the name for the project's.
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /int
                use stdlib/int as std
                let a: Bool = int::flag
                let b: std::Int = 1
                ",
            ),
            ("/int", "let flag = true"),
        ]),
        Ok(())
    );
    // It's the same in `/int` itself.
    assert_eq!(
        file_messages(&[("/int", "let a = 1\nlet b = int::a")]),
        [
            "/int: `int` is the name of `/int` and `stdlib/int`, so use `as` to give them different names"
        ]
    );
    assert_eq!(
        check_files(&[(
            "/int",
            "use stdlib/int as std\nlet a = 1\nlet b: std::Int = int::a"
        )]),
        Ok(())
    );
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /int as mine
                let a: Bool = flag
                let b: Bool = mine::flag
                let c: Int = int::Int.zero()
                ",
            ),
            (
                "/int",
                "
                let flag = true
                impl Int {
                    static fn zero() -> Int {
                        return 0
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn programs_import_the_stdlib_without_a_use() {
    assert_eq!(
        check_top("let x: Unit = ()\nlet y: Bool = true\nlet z: int::Int = 1"),
        Ok(())
    );
}

#[test]
fn programs_import_the_whole_stdlib_without_a_use() {
    // Including a file added to it, as well as its own.
    let stdlib = parsed_files(&[("/extra", "let fromExtra = 1")]);
    let project = parsed_files(&[(
        "/main",
        "let a: Int = fromExtra\nlet b: Int = extra::fromExtra",
    )]);
    let mut checker = Checker::new(POINTER_WIDTH);
    checker.add_stdlib();
    checker.add_file(Some(STDLIB_PACKAGE), &stdlib[0]);
    checker.add_file(None, &project[0]);
    checker.check_files();
    assert_eq!(checker.errors, []);
}

#[test]
fn modules_need_a_slash_to_be_imported() {
    // Whichever way the path is written, including when its files are
    // only in its subdirectories.
    for (main, path) in [
        ("use ./dir", "./dir"),
        ("use /dir", "/dir"),
        ("use ./dir/sub", "./dir/sub"),
        ("use /dir/sub", "/dir/sub"),
    ] {
        let files = [("/main", main), ("/dir/sub/other", "let x = 1")];
        assert_eq!(
            file_messages(&files),
            [format!(
                "/main: `{path}` is a module, so use `{path}/` to import every file in it"
            )]
        );
        let errs = check_files(&files).expect_err("the slash is missing");
        assert_eq!(pointed_at(&files, &errs[0]), main);

        // Following the advice works.
        let fixed = format!("{main}/\nlet y = x");
        assert_eq!(
            check_files(&[("/main", &fixed), ("/dir/sub/other", "let x = 1")]),
            Ok(())
        );
    }
}

#[test]
fn files_can_not_be_imported_with_a_slash() {
    for (main, path) in [
        ("use ./lib/", "./lib"),
        ("use /lib/", "/lib"),
        ("use stdlib/int/", "stdlib/int"),
    ] {
        let files = [("/main", main), ("/lib", "let x = 1")];
        assert_eq!(
            file_messages(&files),
            [format!(
                "/main: `{path}` is a file, so use it without the trailing slash"
            )]
        );
        let errs = check_files(&files).expect_err("the slash shouldn't be there");
        assert_eq!(pointed_at(&files, &errs[0]), main);
    }
    // Without any segments, it's not a file's path, even if `./` is
    // `/dir/`, which has the same path as the file `/dir`.
    assert_eq!(
        file_messages(&[("/dir/main", "use ./"), ("/dir", "")]),
        ["/dir/main: `./` doesn't contain any files that can be imported"]
    );
}

#[test]
fn paths_without_a_start_suggest_what_exists() {
    let message = |paths: &str| format!("/main: paths start with `./` or `/`, so use {paths}");
    let files = |main| [("/main", main), ("/dir/sub/other", ""), ("/lib", "")];
    assert_eq!(
        file_messages(&files("use dir")),
        [message("`./dir/` or `/dir/`")]
    );
    assert_eq!(
        file_messages(&files("use dir/")),
        [message("`./dir/` or `/dir/`")]
    );
    assert_eq!(
        file_messages(&files("use dir/sub")),
        [message("`./dir/sub/` or `/dir/sub/`")]
    );
    assert_eq!(
        file_messages(&files("use dir/sub/other")),
        [message("`./dir/sub/other` or `/dir/sub/other`")]
    );
    assert_eq!(
        file_messages(&files("use lib")),
        [message("`./lib` or `/lib`")]
    );
    assert_eq!(
        file_messages(&files("use lib/")),
        [message("`./lib` or `/lib`")]
    );
    // Only `/` leads to it from `/a/main`.
    assert_eq!(
        file_messages(&[("/a/main", "use lib"), ("/lib", "")]),
        ["/a/main: paths start with `./` or `/`, so use `/lib`"]
    );
    // Each is what it looks like when it could be either.
    let both = |main| [("/main", main), ("/dir", ""), ("/dir/other", "")];
    assert_eq!(
        file_messages(&both("use dir")),
        [message("`./dir` or `/dir`")]
    );
    assert_eq!(
        file_messages(&both("use dir/")),
        [message("`./dir/` or `/dir/`")]
    );
}

#[test]
fn paths_without_a_start_are_unknown_if_nothing_exists() {
    assert_eq!(
        file_messages(&[("/main", "use missing\nuse missing/\nuse missing/file")]),
        [
            "/main: cannot find file `missing`",
            "/main: cannot find module `missing/`",
            "/main: cannot find file `missing/file`",
        ]
    );
}

#[test]
fn modules_with_aliases_are_told_they_can_not_have_one() {
    assert_eq!(
        file_messages(&[("/main", "use ./dir as x"), ("/dir/other", "let y = 1")]),
        [
            "/main: `./dir` is a module, so it can't have an alias, but `./dir/` imports every file in it"
        ]
    );
}

#[test]
fn modules_are_only_suggested_if_they_have_files_to_import() {
    // `/dir/main` itself is the only file in `/dir`.
    assert_eq!(
        file_messages(&[("/dir/main", "use /dir")]),
        ["/dir/main: cannot find file `/dir`"]
    );
    assert_eq!(
        file_messages(&[("/main", "use ./missing"), ("/dir/other", "")]),
        ["/main: cannot find file `./missing`"]
    );
    // `/dir/other` is in the module `/dir/`, but `/di/` doesn't exist.
    assert_eq!(
        file_messages(&[("/main", "use /di"), ("/dir/other", "")]),
        ["/main: cannot find file `/di`"]
    );
}

#[test]
fn files_with_the_same_name_as_a_module_are_imported_as_files() {
    assert_eq!(
        check_files(&[
            ("/main", "use /dir\nlet a: Int = x"),
            ("/dir", "let x = 1"),
            ("/dir/other", "let y = true"),
        ]),
        Ok(())
    );
}

#[test]
fn imports_every_file_in_a_module() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use ./users/
                let user: User = User.new(age: maxAge)
                let admin: Admin = Admin.promote(user: user)
                ",
            ),
            (
                "/users/user",
                "
                group User {
                    age: Int
                }
                impl User {
                    static fn new(age: Int) -> User {
                        return Self { age: age }
                    }
                }
                let maxAge = 120
                ",
            ),
            (
                "/users/admin",
                "
                use ./user
                group Admin {}
                impl Admin {
                    static fn promote(user: User) -> Admin {
                        return Self {}
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn directory_imports_include_subdirectories() {
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "use /users/\nlet a = top\nlet b = nested\nlet c = deeper\nlet d = outside",
            ),
            ("/users/user", "let top = 1"),
            ("/users/admins/admin", "let nested = 2"),
            ("/users/admins/super/root", "let deeper = 3"),
            ("/other/thing", "let outside = 4"),
            // Only whole directory names match, not prefixes.
            ("/usersExtra/x", "let outside = 5"),
        ]),
        ["/main: `outside` is not declared"]
    );
}

#[test]
fn root_directory_imports_cover_the_whole_project() {
    assert_eq!(
        check_files(&[
            ("/main", "use /\nlet x = a + b + c"),
            ("/a", "let a = 1"),
            ("/dir/b", "let b = 2"),
            ("/dir/sub/c", "let c = 3"),
        ]),
        Ok(())
    );
    // `./` from inside a directory doesn't reach outside it.
    assert_eq!(
        file_messages(&[
            ("/dir/main", "use ./\nlet x = b + a"),
            ("/a", "let a = 1"),
            ("/dir/sub/b", "let b = 2"),
        ]),
        ["/dir/main: `a` is not declared"]
    );
}

#[test]
fn directory_imports_are_relative_or_absolute() {
    assert_eq!(
        check_files(&[
            ("/dir/main", "use ./\nuse /\nlet x = sibling + root"),
            ("/dir/sibling", "let sibling = 1"),
            ("/root", "let root = 2"),
        ]),
        Ok(())
    );
}

#[test]
fn modules_that_do_not_exist_can_not_be_found() {
    for (main, path) in [
        ("use /missing/", "/missing/"),
        ("use ./missing/", "./missing/"),
        ("use /dir/missing/", "/dir/missing/"),
        ("use ./dir/missing/", "./dir/missing/"),
        ("use stdlib/missing/", "stdlib/missing/"),
    ] {
        let files = [("/main", main), ("/dir/other", "")];
        assert_eq!(
            file_messages(&files),
            [format!("/main: cannot find module `{path}`")]
        );
        let errs = check_files(&files).expect_err("the module doesn't exist");
        assert_eq!(pointed_at(&files, &errs[0]), main);
    }
}

#[test]
fn modules_with_only_the_importing_file_have_nothing_to_import() {
    let message = "doesn't contain any files that can be imported";
    assert_eq!(
        file_messages(&[("/dir/main", "use /dir/")]),
        [format!("/dir/main: `/dir/` {message}")]
    );
    assert_eq!(
        file_messages(&[("/dir/sub/main", "use /dir/")]),
        [format!("/dir/sub/main: `/dir/` {message}")]
    );
    assert_eq!(
        file_messages(&[("/dir/main", "use ./")]),
        [format!("/dir/main: `./` {message}")]
    );
    assert_eq!(
        file_messages(&[("/main", "use /")]),
        [format!("/main: `/` {message}")]
    );
    // It exists even if there's also a file with its path.
    assert_eq!(
        file_messages(&[("/dir/main", "use /dir/"), ("/dir", "")]),
        [format!("/dir/main: `/dir/` {message}")]
    );
}

#[test]
fn module_imports_skip_the_importing_file() {
    // Only `/main` is in the root, so `/` has nothing else to import.
    assert_eq!(
        file_messages(&[("/main", "use ./\nuse /missing/")]),
        [
            "/main: `./` doesn't contain any files that can be imported",
            "/main: cannot find module `/missing/`",
        ]
    );
}

#[test]
fn module_imports_can_import_the_stdlib() {
    // The standard library is imported anyway, so this changes nothing.
    assert_eq!(
        check_files(&[("/main", "use stdlib/\nlet a: int::Int = 1")]),
        Ok(())
    );
}

#[test]
fn names_from_module_imports_can_be_ambiguous() {
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use ./shapes/
                let a = size
                let b: Int = circle::size
                let c: Bool = square::size
                ",
            ),
            ("/shapes/circle", "let size = 1"),
            ("/shapes/square", "let size = true"),
        ]),
        [
            "/main: `size` is declared in `/shapes/circle` and `/shapes/square`, so it must be qualified",
        ]
    );
}

#[test]
fn importing_a_module_and_its_files_is_harmless() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "use ./lib/\nuse ./lib/a\nuse ./lib/\nlet x = a + b"
            ),
            ("/lib/a", "let a = 1"),
            ("/lib/b", "let b = 2"),
        ]),
        Ok(())
    );
}

#[test]
fn creates_unit_values() {
    assert_eq!(
        check_top(
            "
            let a: Unit = ()
            fn nothing() {}
            let b: Unit = nothing()
            let c: () = nothing()
            fn f() -> unit::Unit {
                return ()
            }
            "
        ),
        Ok(())
    );
    assert_eq!(
        messages_top("let a: Int = ()\nlet b: Int = Unit.new()"),
        [
            "cannot assign `()` to `a`, which has type `Int`",
            "`Unit` has no static function `new`",
        ]
    );
}

#[test]
fn self_constructs_the_type_of_its_impl() {
    // So it's only in an `impl`, and never constructs another type. Its
    // values are still checked outside one.
    assert_eq!(
        messages_top(
            "
            group Point {}
            group Other {}
            let a = Self { value: y }
            fn f() -> Point {
                return Self {}
            }
            impl Other {
                static fn make() -> Point {
                    return Self {}
                }
            }
            "
        ),
        [
            "`Self` can only be used inside an `impl` or a `trait`",
            "`y` is not declared",
            "`Self` can only be used inside an `impl` or a `trait`",
            "`make` must return `Point`, found `Other`",
        ]
    );
}

#[test]
fn methods_static_functions_and_nested_functions_can_construct() {
    assert_eq!(
        check_top(
            "
            group Point {}
            impl Point {
                static fn origin() -> Point {
                    return Self {}
                }
                fn copy() -> Point {
                    fn make() -> Point {
                        return Self {}
                    }
                    return make()
                }
            }
            let p: Point = Point.origin().copy()
            "
        ),
        Ok(())
    );
}

#[test]
fn unknown_impl_types_do_not_report_constructors() {
    assert_eq!(
        messages_top(
            "
            group Point {}
            impl Missing {
                static fn make() -> Point {
                    return Self {}
                }
            }
            "
        ),
        ["unknown type `Missing`"]
    );
}

/// A choice for tests, with options holding values of different types, and
/// two holding nothing useful.
const SHAPE: &str = "
    choice Shape {
        circle: Int
        empty: Unit
        nothing: Unit
    }
    ";

#[test]
fn accepts_choices() {
    let src = format!(
        "
        {SHAPE}
        let a: Shape = Shape.circle.new(3)
        let b: Shape = Shape.empty.new(())
        let c: Shape = Shape.nothing.new(())
        fn f() -> Shape {{
            choice Inner {{
                only: Unit
            }}
            let inner: Inner = Inner.only.new(())
            return Shape.circle.new(1 + 2)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn options_can_be_used_anywhere() {
    // Unlike groups, choices can be created outside their `impl` and
    // their file.
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /shapes
                let a = Shape.circle.new(1)
                fn f() -> Shape {
                    return Shape.empty.new(())
                }
                ",
            ),
            ("/shapes", SHAPE),
        ]),
        Ok(())
    );
}

#[test]
fn choices_can_have_impls() {
    let src = format!(
        "
        {SHAPE}
        impl Shape {{
            static fn unit() -> Shape {{
                return Shape.circle.new(1)
            }}

            // Methods are used on values, so they can share names with
            // options.
            fn circle() -> Int {{
                return 1
            }}
        }}
        let x: Int = Shape.unit().circle()
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn rejects_wrong_option_values() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            let a = Shape.circle.new(true)
            let b = Shape.circle.new(radius: 1)
            let c = Shape.circle.new()
            let d = Shape.circle.new(1, 2)
            let e = Shape.empty.new(1)
            // An option holding `Unit` can leave it out.
            let f = Shape.empty.new()
            "
        )),
        [
            "argument `value` of `ChoiceOption<Shape, Int>.new` expects `Int`, found `Bool`",
            "argument to `ChoiceOption<Shape, Int>.new` should not have a label, found `radius`",
            "`ChoiceOption<Shape, Int>` only has `new` where `Self.Value == Unit`, but its \
             `Value` is `Int`",
            "`ChoiceOption<Shape, Int>.new` takes 1 argument, found 2",
            "argument `value` of `ChoiceOption<Shape, Unit>.new` expects `Unit`, found `Int`",
        ]
    );
}

#[test]
fn naming_an_option_does_not_create_the_choice() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            let a: Shape = Shape.circle
            let b: Shape = Shape.empty
            let c: ChoiceOption<Shape, Bool> = Shape.circle
            "
        )),
        [
            "cannot assign `ChoiceOption<Shape, Int>` to `a`, which has type `Shape`",
            "cannot assign `ChoiceOption<Shape, Unit>` to `b`, which has type `Shape`",
            "cannot assign `ChoiceOption<Shape, Int>` to `c`, which has type `ChoiceOption<Shape, Bool>`",
        ]
    );
}

#[test]
fn options_are_values_with_tags() {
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
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn stored_options_create_their_choice_with_new() {
    let src = format!(
        "
        {SHAPE}
        group Maker {{
            make: ChoiceOption<Shape, Int>
        }}

        fn make(with option: ChoiceOption<Shape, Int>) -> Shape {{
            return option.new(1)
        }}

        fn f(maker: Maker) {{
            let circle = Shape.circle
            let a: Shape = circle.new(1)
            let b: Shape = make(with: Shape.circle)
            let c: Shape = maker.make.new(1)
            let empty = Shape.empty
            let d: Shape = empty.new(())
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn options_are_not_called() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            group Maker {{
                make: ChoiceOption<Shape, Int>
            }}

            fn f(maker: Maker) {{
                let a = Shape.circle(1)
                let b = Shape.empty()
                let circle = Shape.circle
                let c = circle(1)
                let d = maker.make(1)
                let e = Shape.circle.call(input: 1)
            }}
            "
        )),
        [
            "`Shape.circle` is `ChoiceOption<Shape, Int>`, which doesn't implement `Call`, so it can't be called",
            "`Shape.empty` is `ChoiceOption<Shape, Unit>`, which doesn't implement `Call`, so it can't be called",
            "`circle` is `ChoiceOption<Shape, Int>`, which doesn't implement `Call`, so it can't be called",
            "`make` is `ChoiceOption<Shape, Int>`, which doesn't implement `Call`, so it can't be called",
            "`ChoiceOption<Shape, Int>` has no field or method `call`",
        ]
    );
}

#[test]
fn rejects_wrong_values_for_stored_options() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            fn f() {{
                let circle = Shape.circle
                let a = circle.new(true)
                let b = circle.new(radius: 1)
                let c = circle.new()
                let d = circle.new(1, 2)
                let empty = Shape.empty
                let e = empty.new(1)
                // An option holding `Unit` can leave it out.
                let f = empty.new()
            }}
            "
        )),
        [
            "argument `value` of `ChoiceOption<Shape, Int>.new` expects `Int`, found `Bool`",
            "argument to `ChoiceOption<Shape, Int>.new` should not have a label, found `radius`",
            "`ChoiceOption<Shape, Int>` only has `new` where `Self.Value == Unit`, but its \
             `Value` is `Int`",
            "`ChoiceOption<Shape, Int>.new` takes 1 argument, found 2",
            "argument `value` of `ChoiceOption<Shape, Unit>.new` expects `Unit`, found `Int`",
        ]
    );
}

#[test]
fn options_take_their_value_as_one_argument() {
    // A tuple value is given as a tuple, rather than built from the
    // arguments.
    let pair = "
        choice Shape {
            pair: (a: Int, b: Int)
        }
        ";
    let src = format!(
        "
        {pair}
        fn f() {{
            let a: Shape = Shape.pair.new((a: 1, b: 2))
            let pair = Shape.pair
            let b: Shape = pair.new((a: 1, b: 2))
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {pair}
            fn f() {{
                let a = Shape.pair.new(a: 1, b: 2)
                let pair = Shape.pair
                let b = pair.new(a: 1, b: 2)
            }}
            "
        )),
        [
            "`ChoiceOption<Shape, (a: Int, b: Int)>.new` takes 1 argument, found 2",
            "`ChoiceOption<Shape, (a: Int, b: Int)>.new` takes 1 argument, found 2",
        ]
    );
}

#[test]
fn values_taking_unit_are_called_without_arguments() {
    // The arguments are built into `()`, which is `Unit`.
    let runner = "
        group Runner {}

        impl Runner with Call {
            fn call(input: Unit) -> Int {
                return 1
            }
        }
        ";
    assert_eq!(
        check_top(&format!(
            "
            {runner}
            fn f(runner: Runner) -> Int {{
                return runner() + runner.call(input: ())
            }}
            "
        )),
        Ok(())
    );
    assert_eq!(
        messages_top(&format!(
            "
            {runner}
            fn f(runner: Runner) -> Int {{
                return runner(1)
            }}
            "
        )),
        ["`runner` takes 0 arguments, found 1"]
    );
}

#[test]
fn options_of_generic_choices_infer_their_arguments() {
    let src = format!(
        "
        {GENERICS}
        let a: ChoiceOption<Optional<Int>, Unit> = Optional.none
        let b: ChoiceOption<Optional<Int>, Int> = Optional.some
        let c: Optional<Int> = Optional.none.new(())
        let d: Optional<Int> = Optional<Int>.some.new(1)
        let e: Optional<Int> = Optional.some.new(1)
        let f: ChoiceTag<Optional<Int>> = Optional<Int>.none.tag()
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            let a: Optional<Int> = Optional.none
            let b = Optional.none.tag()
            "
        )),
        [
            "cannot assign `ChoiceOption<Optional<Int>, Unit>` to `a`, which has type `Optional<Int>`",
            "the arguments of `Optional` can't be inferred here, so they must be given, as in `Optional<...>`",
        ]
    );
}

#[test]
fn tags_can_be_compared() {
    let src = format!(
        "
        {SHAPE}
        fn isEmpty(shape: Shape) -> Bool {{
            return ChoiceTag<Shape>.new(shape) == Shape.empty.tag()
        }}

        fn isNotEmpty(shape: Shape) -> Bool {{
            return Shape.empty.tag() != ChoiceTag.new(shape)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            choice Other {{
                only: Unit
            }}
            let a = Shape.empty.tag() == Other.only.tag()
            let b = Shape.empty.tag() == Shape.empty
            let c: ChoiceTag<Shape> = 0
            let d: ChoiceTag<Shape> = Other.only.tag()
            "
        )),
        [
            "operator `==` expects `ChoiceTag<Shape>`, found `ChoiceTag<Other>`",
            "operator `==` expects `ChoiceTag<Shape>`, found `ChoiceOption<Shape, Unit>`",
            "cannot assign `Int` to `c`, which has type `ChoiceTag<Shape>`",
            "cannot assign `ChoiceTag<Other>` to `d`, which has type `ChoiceTag<Shape>`",
        ]
    );
}

#[test]
fn options_and_tags_cannot_be_matched() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            fn f() {{
                match Shape.empty.tag() {{
                    Shape.empty.new(()) => {{}}
                    _ => {{}}
                }}
                match Shape.empty {{
                    Shape.empty.new(()) => {{}}
                    _ => {{}}
                }}
            }}
            "
        )),
        [
            "`match` is on `ChoiceTag<Shape>`, so it can't match an option of `Shape`",
            "`match` is on `ChoiceOption<Shape, Unit>`, so it can't match an option of `Shape`",
        ]
    );
}

#[test]
fn errors_in_impls_of_tags_are_reported() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            impl ChoiceTag {{
                fn broken() -> Int {{
                    return true
                }}
            }}
            "
        )),
        ["`broken` must return `Int`, found `Bool`"]
    );
}

#[test]
fn tags_and_options_can_have_impls() {
    let src = format!(
        "
        {SHAPE}
        impl ChoiceTag {{
            fn isSame(as other: Self) -> Bool {{
                return self == other
            }}

            static fn from(value: Self.Base) -> ChoiceTag<Self.Base> {{
                return Self.new(value)
            }}
        }}

        // An option's value might not be `Copy`, so it's consumed to be
        // held.
        impl ChoiceOption {{
            fn make(with value: consuming Self.Value) -> Self.Base {{
                return self.new(value)
            }}
        }}

        let a: Bool = Shape.empty.tag().isSame(as: ChoiceTag.from(value: Shape.empty.new(())))
        let b: Shape = Shape.circle.make(with: 1)
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn tag_types_can_be_used_anywhere() {
    let src = "
        alias ShapeTag = ChoiceTag<Shape>

        group Holder {
            tag: ChoiceTag<Later>
        }

        choice Nested {
            tag: ChoiceTag<Nested>
            other: ChoiceTag<Later>
        }

        choice Generic<T> {
            value: T
            tag: ChoiceTag<Generic<T>>
        }

        let a: ShapeTag = Shape.empty.tag()

        fn f() {
            choice Local {
                only: Unit
                tag: ChoiceTag<Local>
            }
            let tag: ChoiceTag<Local> = Local.only.tag()
            let b: ChoiceTag<Generic<Int>> = Generic<Int>.value.tag()
        }

        choice Shape {
            empty: Unit
        }

        choice Later {
            empty: Unit
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn rejects_wrong_values_for_tags() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            choice Other {{
                only: Unit
            }}
            let a = ChoiceTag<Shape>.new(Other.only.new(()))
            let b = ChoiceTag<Shape>.new(of: Shape.empty.new(()))
            let c = ChoiceTag<Shape>.new()
            let d = ChoiceTag.new()
            "
        )),
        [
            "argument `value` of `ChoiceTag<Shape>.new` expects `Shape`, found `Other`",
            "argument to `ChoiceTag<Shape>.new` should not have a label, found `of`",
            "`ChoiceTag<Shape>.new` takes 1 argument, found 0",
            "the arguments of `ChoiceTag` can't be inferred here, so they must be given, as in `ChoiceTag<...>`",
        ]
    );
}

#[test]
fn tags_and_options_are_only_for_choices() {
    assert_eq!(
        messages_top(
            "
            group Point {}
            let a: ChoiceTag<Int> = 1
            let b: ChoiceOption<Point, Int> = 1
            let c = ChoiceTag<Int>.new(1)
            let d: ChoiceTag<Missing> = 1
            alias Tag = ChoiceTag<Bool>

            group Holder<T> {
                tag: ChoiceTag<T>
            }
            "
        ),
        [
            "`ChoiceTag<Int>` can only be used where `Base == some Choice`, but its `Base` is \
             `Int`",
            "`ChoiceOption<Point, Int>` can only be used where `Base == some Choice`, but its \
             `Base` is `Point`",
            "`ChoiceTag<Int>` can only be used where `Base == some Choice`, but its `Base` is \
             `Int`",
            "unknown type `Missing`",
            "`ChoiceTag<Bool>` can only be used where `Base == some Choice`, but its `Base` is \
             `Bool`",
            "`ChoiceTag<T>` can only be used where `Base == some Choice`, but its `Base` is `T`",
        ]
    );
}

#[test]
fn choices_implement_choice() {
    // `Holder` can hold a tag of any choice, since `T` is one.
    let src = format!(
        "
        {SHAPE}
        {GENERICS}
        group Holder<T> where T == some Choice {{
            tag: ChoiceTag<T>
            option: ChoiceOption<T, Unit>
        }}

        impl Holder {{
            fn same(as value: Self.T) -> Bool {{
                return self.tag == ChoiceTag.new(value)
            }}
        }}

        fn f(shape: Holder<Shape>, optional: Holder<Optional<Int>>) -> Bool {{
            let tag: ChoiceTag<Optional<Bool>> = Optional.some.tag()
            return shape.same(as: Shape.empty.new()) & optional.same(as: .none.new())
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn choice_cannot_be_implemented() {
    let src = format!(
        "
        {SHAPE}
        group Point {{}}
        impl Point with Choice {{}}
        impl Shape with Choice {{}}
        "
    );
    assert_eq!(pointed_at_top(&src), ["Choice", "Choice"]);
    assert_eq!(
        messages_top(&src),
        [
            "`Choice` can't be implemented, since every choice implements it, and nothing else \
             can",
            "`Choice` can't be implemented, since every choice implements it, and nothing else \
             can",
        ]
    );
}

#[test]
fn tags_are_available_from_any_file() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /shapes
                let a: ChoiceTag<Shape> = Shape.empty.tag()
                let b: ChoiceTag<Shape> = ChoiceTag.new(Shape.empty.new(()))
                ",
            ),
            ("/shapes", SHAPE),
        ]),
        Ok(())
    );
}

#[test]
fn choices_have_no_reserved_names() {
    let src = "
        choice Shape {
            tag: Int
            Tag: Unit
        }

        impl Shape {
            fn tag() -> Int {
                return 1
            }
        }

        trait Choice {}

        let a: Int = Shape.tag.new(1).tag()
        let b: ChoiceTag<Shape> = Shape.tag.tag()
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            let a = Shape.empty.new(()).tag()
            "
        )),
        ["`Shape` has no field or method `tag`"]
    );
}

#[test]
fn rejects_unknown_options() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            let a = Shape.square(size: 1)
            let b = Shape.square
            "
        )),
        [
            "`Shape` has no option or static function `square`",
            "`Shape` has no option or static function `square`",
        ]
    );
}

#[test]
fn options_are_used_on_types_not_values() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            let shape = Shape.empty.new(())
            let a = shape.empty
            let b = shape.circle(radius: 1)
            "
        )),
        [
            "`Shape.empty` is an option, so it must be used on `Shape` itself rather than a value",
            "`Shape.circle` is an option, so it must be used on `Shape` itself rather than a value",
        ]
    );
}

#[test]
fn rejects_constructing_choices_like_groups() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            impl Shape {{
                static fn new() -> Shape {{
                    return Self {{}}
                }}
            }}
            "
        )),
        ["`Shape` is a choice, so it can only be created from one of its options"]
    );
}

#[test]
fn option_names_are_unique() {
    assert_eq!(
        messages_top(
            "
            choice Shape {
                circle: Int
                circle: Bool
            }
            impl Shape {
                static fn circle() -> Shape {
                    return Shape.circle.new(1)
                }
            }
            "
        ),
        [
            "`Shape` already has an option `circle`",
            "`Shape` already has an option `circle`",
        ]
    );
}

#[test]
fn rejects_recursive_choices() {
    assert_eq!(
        check_top(
            "
            choice List {
                empty: Unit
                node: List
            }
            group Node {
                next: Link
            }
            choice Link {
                none: Unit
                some: Node
            }
            "
        ),
        Err(vec![
            CheckError::RecursiveType("List".to_string()),
            CheckError::RecursiveType("Node".to_string()),
            CheckError::RecursiveType("Link".to_string()),
        ])
    );
}

#[test]
fn unknown_option_types_do_not_cascade() {
    assert_eq!(
        check_top(
            "
            choice Shape {
                circle: Circle
            }
            let a = Shape.circle.new(1)
            "
        ),
        Err(vec![CheckError::UnknownType("Circle".to_string())])
    );
}

#[test]
fn choices_are_not_comparable() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            let a = Shape.empty.new(()) == Shape.empty.new(())
            "
        )),
        ["operator `==` expects a type that implements `Equate`, found `Shape`"]
    );
}

#[test]
fn accepts_match() {
    let src = format!(
        "
        {SHAPE}
        fn area(of shape: Shape) -> Int {{
            var area = 0
            match shape {{
                Shape.circle.new(let radius) => {{
                    area = radius * radius * 3
                }}
                // The value doesn't have to be matched.
                Shape.empty.new(()) => {{}}
                Shape.nothing.new(()) => {{}}
            }}
            return area
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn match_bindings_have_their_options_types() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            fn f(shape: Shape) {{
                match shape {{
                    Shape.circle.new(let value) => {{
                        let wrong: Bool = value
                    }}
                    Shape.empty.new(()) => {{}}
                    Shape.nothing.new(()) => {{}}
                }}
            }}
            "
        )),
        ["cannot assign `Int` to `wrong`, which has type `Bool`"]
    );
}

#[test]
fn var_patterns_bind_variables() {
    // `var` bindings can be given new values in every kind of pattern,
    // unlike `let` ones.
    let src = "
        fn f(pair: (left: Int, right: Bool), maybe: Option<Int>) -> Int {
            (left: var left, right: let right) = pair
            left = left + 1
            match maybe {
                .some.new(var value) => {
                    value = value + left
                }
                .none.new(_) => {}
            }
            if maybe => .some.new(var value) {
                value = 2
            }
            require maybe => .some.new(var value) else {
                return left
            }
            value = value * 2
            return value
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(
            "
            fn f(pair: (left: Int, right: Bool)) {
                (left: var left, right: let right) = pair
                right = false
                left = true
            }
            "
        ),
        [
            "cannot assign to `right` because it was declared with `let`",
            "cannot assign `Bool` to `left`, which has type `Int`",
        ]
    );
}

#[test]
fn match_bindings_are_constants_in_their_own_option() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            fn f(shape: Shape, taken: Int) {{
                match shape {{
                    Shape.circle.new(let radius) => {{
                        radius = 1
                    }}
                    Shape.empty.new(()) => {{}}
                    Shape.nothing.new(()) => {{
                        let x = radius
                    }}
                }}
                match shape {{
                    Shape.circle.new(let taken) => {{}}
                    _ => {{}}
                }}
                let y = radius
            }}
            "
        )),
        [
            "cannot assign to `radius` because it was declared with `let`",
            "`radius` is not declared",
            "`taken` is already declared",
            "`radius` is not declared",
        ]
    );
}

#[test]
fn tuples_are_built_with_labels_and_read_by_names() {
    let src = "
        alias Point = (at x: Int, y: Int)

        fn make() -> Point {
            return (at: 1, y: 2)
        }

        fn f(point: Point, pair: (_ first: Bool, _: Int)) -> Int {
            let unit: () = ()
            let single: (_: Int) = (1)
            let plain: Int = (1) + 2
            let named = (count: 3)
            let first: Bool = pair.first
            return point.x + point.y + make().x + named.count + (x: 4).x
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn tuples_without_names_cannot_be_read() {
    assert_eq!(
        messages_top(
            "
            fn f(point: (at x: Int, _: Int)) -> Int {
                let a = (1, 2).x
                return point.at
            }
            "
        ),
        [
            "`(_: Int, _: Int)` has no field or method `x`",
            "`(at x: Int, _: Int)` has no field or method `at`",
        ]
    );
}

#[test]
fn tuples_are_the_same_type_only_if_their_contracts_match() {
    // Labels, types and their order all count, but names don't.
    assert_eq!(
        messages_top(
            "
            fn f(point: (x: Int, y: Int)) -> (at x: Int, y: Int) {
                let a: (y: Int, x: Int) = point
                let b: (x: Bool, y: Int) = (x: 1, y: 2)
                let c: (_: Int) = 1
                let d: (x: Int) = (x: 1, y: 2)
                return point
            }
            "
        ),
        [
            "cannot assign `(x: Int, y: Int)` to `a`, which has type `(y: Int, x: Int)`",
            "cannot assign `(x: Int, y: Int)` to `b`, which has type `(x: Bool, y: Int)`",
            "cannot assign `Int` to `c`, which has type `(_: Int)`",
            "cannot assign `(x: Int, y: Int)` to `d`, which has type `(x: Int)`",
            "`f` must return `(at x: Int, y: Int)`, found `(x: Int, y: Int)`",
        ]
    );
}

#[test]
fn tuples_are_read_by_the_names_they_were_found_with() {
    // A tuple's names are only what its elements are read by, so tuples with
    // the same labels and types are the same type, whatever their names.
    assert_eq!(
        check_top(
            "
            fn f() -> Int {
                let n: (at x: Int) = (at: 3)
                let o: Int = n.x
                let p: (at: Int) = n
                let q = p.at
                let r: (_ first: Int, b: Int) = (3, b: 5)
                let s: (_: Int, b: Int) = r
                let t: (_ first: Int, b: Int) = s
                return o + q + r.first + t.first + s.b
            }
            "
        ),
        Ok(())
    );
    assert_eq!(
        messages_top(
            "
            fn f(n: (at x: Int), s: (_: Int, b: Int)) {
                let a = n.at
                let b = s.first
            }
            "
        ),
        [
            "`(at x: Int)` has no field or method `at`",
            "`(_: Int, b: Int)` has no field or method `first`",
        ]
    );
}

#[test]
fn types_keep_the_names_they_were_found_with() {
    // Each plain type is used first, so its parts are made without names.
    let src = format!(
        "
        {GENERICS}
        impl Box {{
            static fn new(_ value: consuming Self.T) -> Self {{
                return Self {{ value: value }}
            }}
        }}

        fn plain(box: Box<(at: Int)>, pair: (a: (b: Int)), maybe: Optional<(at: Int)>) {{}}

        fn f(maybe: Optional<(at x: Int)>) -> Int {{
            let a: Box<(at x: Int)> = Box.new((at: 3))
            let b = a
            let c: Box<(at: Int)> = a
            let pair: (a: (b x: Int)) = (a: (b: 4))
            let total = b.get().x + b.value.x + c.get().at + pair.a.x
            (a: let inner) = pair
            match maybe {{
                Optional.some.new(let value) => {{
                    return total + inner.x + value.x
                }}
                Optional.none.new(()) => {{
                    return total
                }}
            }}
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            fn f(a: Box<(at x: Int)>) {{
                let b = a
                let c: Int = b
                let d = b.get().at
            }}
            "
        )),
        [
            "cannot assign `Box<(at x: Int)>` to `c`, which has type `Int`",
            "`(at x: Int)` has no field or method `at`",
        ]
    );
}

#[test]
fn parameters_and_option_values_are_written_like_tuple_types() {
    let src = "
        choice Shape {
            circle: Int
            square: Int
            rectangle: (width _: Int, height: Int)
        }

        fn area(of shape: Shape) -> Int {
            match shape {
                Shape.circle.new(let radius) => {
                    return radius * radius * 3
                }
                Shape.square.new(let side) => {
                    return side * side
                }
                Shape.rectangle.new((width: let width, height: let height)) => {
                    return width * height
                }
            }
        }

        fn add(_: Int, to _: Int, _ last: Int) -> Int {
            return last
        }

        fn f() -> Int {
            let a = area(of: Shape.circle.new(2)) + area(of: Shape.square.new(3))
            let b = area(of: Shape.rectangle.new((width: 2, height: 3)))
            let square = Shape.square
            let c = area(of: square.new(4))
            return a + b + c + add(1, to: 2, 3)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(
            "
            choice Shape {
                circle: Int
            }

            fn add(_: Int, to _: Int) -> Int {
                return to
            }

            fn f() {
                let a = Shape.circle.new(radius: 2)
                let b = add(1, 2)
            }
            "
        ),
        [
            "`to` is not declared",
            "argument to `ChoiceOption<Shape, Int>.new` should not have a label, found `radius`",
            "argument to `add` is missing the label `to`",
        ]
    );
}

#[test]
fn tuples_can_be_in_any_type() {
    assert_eq!(
        check_top(
            "
            group Line {
                start: (x: Int, y: Int)
            }
            choice Path {
                line: (from: Line, to: Line)
                none: Unit
            }
            "
        ),
        Ok(())
    );
    assert_eq!(
        messages_top(
            "
            group Node {
                next: (node: Node, _: Int)
            }
            trait Pair {
                fn pair() -> (first: Self, second: Int)
            }
            fn f(x: (y: Missing)) {}
            "
        ),
        ["`Node` contains itself", "unknown type `Missing`",]
    );
}

#[test]
fn matches_bind_and_compare_values() {
    // Bindings can be used in their arm's block, and every value must be
    // matched.
    let src = format!(
        "
        {SHAPE}
        fn f(point: (x: Int, y: Bool), shape: (_: Shape, _: Int)) -> Int {{
            match point {{
                (x: 0, y: true) => {{
                    return 0
                }}
                (x: let x, y: true) => {{
                    return x
                }}
                (x: -1, y: _) => {{
                    return 1
                }}
                _ => {{}}
            }}
            match shape {{
                (Shape.circle.new(0), _) => {{}}
                (Shape.circle.new(let radius), let scale) => {{
                    return radius * scale
                }}
                (Shape.empty.new(()), _) => {{}}
                (Shape.nothing.new(()), 3) => {{}}
                (Shape.nothing.new(()), _) => {{}}
            }}
            match true {{
                true => {{}}
                false => {{}}
            }}
            return 2
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn matches_report_the_values_they_miss() {
    let src = format!(
        "
        {SHAPE}
        choice Switch {{
            set: (isOn: Bool, count: Int)
            unset: Unit
        }}
        fn f(pair: (a: Bool, b: Bool), shape: (_: Shape, _: Int), n: IntU8) {{
            match pair {{
                (a: true, b: true) => {{}}
            }}
            match shape {{
                (Shape.circle.new(1), _) => {{}}
                (_, 0) => {{}}
            }}
            match n {{
                0 => {{}}
            }}
            match pair {{
                (a: true, b: _) => {{}}
            }}
        }}
        fn g(switch: Switch) {{
            match switch {{
                Switch.set.new((isOn: true, count: _)) => {{}}
            }}
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`match` is missing the patterns `(a: true, b: false)` and `(a: false, b: _)`",
            "`match` is missing the patterns `(.circle.new(_), _)`, `(.empty.new(_), _)` and `(.nothing.new(_), _)`",
            "`match` is missing the pattern `_`",
            "`match` is missing the pattern `(a: false, b: _)`",
            "`match` is missing the patterns `.set.new((isOn: false, count: _))` and `.unset.new(_)`",
        ]
    );
}

#[test]
fn matches_reject_unreachable_patterns() {
    let src = format!(
        "
        {SHAPE}
        fn f(pair: (a: Bool, b: Int), shape: Shape) {{
            match pair {{
                (a: true, b: _) => {{}}
                (a: let a, b: 0) => {{}}
                (a: true, b: 1) => {{}}
                _ => {{}}
                (a: false, b: 2) => {{}}
            }}
            match shape {{
                Shape.circle.new(_) => {{}}
                Shape.circle.new(1) => {{}}
                let other => {{}}
            }}
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "pattern `(a: true, b: 1)` can't be reached, since the patterns before it match everything it does",
            "pattern `(a: false, b: 2)` can't be reached, since the patterns before it match everything it does",
            "pattern `Shape.circle.new(1)` can't be reached, since the patterns before it match everything it does",
        ]
    );
}

#[test]
fn patterns_must_match_their_types() {
    let src = format!(
        "
        {SHAPE}
        fn f(pair: (a: Bool, b: IntU8), shape: Shape) {{
            match pair {{
                (a: 1, b: _) => {{}}
                (b: _, a: _) => {{}}
                (a: true, b: 256) => {{}}
                (a: let x, b: let x) => {{}}
                (a: _, b: true) => {{}}
                Shape.empty.new(()) => {{}}
            }}
            match shape {{
                Shape.circle.new(true) => {{}}
                Shape.circle.new((x: _)) => {{}}
                Shape.empty.new(1) => {{}}
                _ => {{
                    let y = missing
                }}
            }}
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "pattern `1` can't match `Bool`",
            "pattern `(b: _, a: _)` can't match `(a: Bool, b: IntU8)`",
            "`256` doesn't fit in `IntU8`, which holds `0` to `255`",
            "`x` is already declared",
            "pattern `true` can't match `IntU8`",
            "`match` is on `(a: Bool, b: IntU8)`, so it can't match an option of `Shape`",
            "pattern `true` can't match `Int`",
            "pattern `(x: _)` can't match `Int`",
            "pattern `1` can't match `Unit`",
            "`missing` is not declared",
        ]
    );
}

#[test]
fn destructuring_declares_constants() {
    // The values can be used after it, and nested patterns can take
    // values apart further.
    let src = "
        fn f(point: (x: Int, y: (z: Bool, w: IntU8))) -> Int {
            let x = 3
            let y = 5
            (let a, let b) = (y, x)
            (x: let px, y: (z: let pz, w: _)) = point
            (_, let c) = (true, a + b)
            let flag: Bool = pz
            return a + b + px + c
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(
            "
            fn f(point: (x: Int, y: Int)) {
                (let a, let b) = (1, 2)
                a = 3
                (let a, let c) = (1, 2)
            }
            "
        ),
        [
            "cannot assign to `a` because it was declared with `let`",
            "`a` is already declared",
        ]
    );
}

#[test]
fn destructuring_must_match_every_value() {
    let src = format!(
        "
        {SHAPE}
        fn f(point: (x: Int, y: Bool), shape: (_: Shape)) {{
            (x: 0, y: let y) = point
            (x: let x, y: true) = point
            (Shape.circle.new(let r)) = shape
            (let a, let b) = point
            (x: let c) = point
            (let d, let e) = missing
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "pattern `(x: 0, y: let y)` doesn't match every value, such as `(x: _, y: _)`, so it can only be used in a `match`",
            "pattern `(x: let x, y: true)` doesn't match every value, such as `(x: _, y: false)`, so it can only be used in a `match`",
            "pattern `(Shape.circle.new(let r))` doesn't match every value, such as `(.empty.new(_))`, so it can only be used in a `match`",
            "pattern `(let a, let b)` can't match `(x: Int, y: Bool)`",
            "pattern `(x: let c)` can't match `(x: Int, y: Bool)`",
            "`missing` is not declared",
        ]
    );
}

/// Types that implement `Call`, for call tests.
const CALLABLES: &str = "
    group Adder {
        base: Int
    }

    impl Adder with Call {
        fn call(input: (a: Int, b: Int)) -> Int {
            return self.base + input.a + input.b
        }
    }

    group Negator {}

    impl Negator with Call {
        fn call(input: (_ value: Int)) -> Int {
            return -input.value
        }
    }

    group Counter {}

    impl Counter with Call {
        fn call(input: ()) -> Bool {
            return true
        }
    }

    group Tools {
        adder: Adder
        negate: Negator
    }
    ";

#[test]
fn values_implementing_call_can_be_called() {
    // By name or as a field, with the input written like a tuple without
    // its brackets, or by calling `call` itself.
    let src = format!(
        "
        {CALLABLES}
        fn f(adder: Adder, negate: Negator, counter: Counter, tools: Tools) -> Int {{
            let sum: Int = adder(a: 3, b: 5)
            let same: Int = adder.call(input: (a: 3, b: 5))
            let negated: Int = negate(sum) + tools.negate(1)
            let counted: Bool = counter()
            let pair = (first: adder, second: 2)
            return tools.adder(a: 1, b: 2) + pair.first(a: negated, b: same)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn calls_need_call_and_its_input() {
    let src = format!(
        "
        {CALLABLES}
        fn f(adder: Adder, negate: Negator, tools: Tools, count: Int) {{
            let a = count(1)
            let b = adder(a: 3)
            let c = adder(b: 3, a: 5)
            let d = negate(true)
            let e = negate()
            let f = tools.adder(a: missing, b: 1)
            let g = unknown(1)
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`count` is `Int`, which doesn't implement `Call`, so it can't be called",
            "`adder` takes 2 arguments, found 1",
            "argument to `adder` should be labelled `a`, found `b`",
            "argument to `adder` should be labelled `b`, found `a`",
            "argument 1 of `negate` expects `Int`, found `Bool`",
            "`negate` takes 1 argument, found 0",
            "`missing` is not declared",
            "`unknown` is not declared",
        ]
    );
}

#[test]
fn call_inputs_implement_tuple() {
    // `Box` and `Wrapper` can only implement `Call` with a `T` that's known
    // to implement `Tuple`, which `Runner`'s `Input` is in `Runner`.
    let src = "
        alias Pair = (a: Int, b: Int)

        group Adder {}

        impl Adder with Call {
            alias Input = Pair

            fn call(input: Pair) -> Int {
                return input.a + input.b
            }
        }

        group Box<T> where T == some Tuple, T == some Copy {
            value: T
        }

        impl Box with Call {
            fn call(input: Self.T) -> Self.T {
                return input
            }
        }

        group Wrapper<T> {
            value: T
        }

        impl Wrapper with Call where Self.T == some Tuple, Self.T == some Copy {
            fn call(input: Self.T) -> Self.T {
                return input
            }
        }

        trait Runner where Input == some Tuple {
            alias Input

            fn function() -> Fn<Input, Int>
        }

        fn add(a: Int, b: Int) -> Int {
            return a + b
        }

        impl Adder with Runner {
            fn function() -> Fn<(a: Int, b: Int), Int> {
                return add
            }
        }

        fn f(adder: Adder) -> Int {
            let function = adder.function()
            return adder(a: 1, b: 2) + function(a: 3, b: 4)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn call_inputs_must_implement_tuple() {
    let src = "
        alias ID = Int

        group Doubler {}

        impl Doubler with Call {
            fn call(input: Int) -> Int {
                return input * 2
            }
        }

        group Named {}

        impl Named with Call {
            alias Input = ID

            fn call(input: ID) -> Int {
                return input
            }
        }

        group Box<T> {
            value: T
        }

        impl Box with Call {
            fn call(input: Self.T) -> Int {
                return 1
            }
        }

        trait Runner {
            alias Input

            fn function() -> Fn<Input, Int>
        }
        ";
    assert_eq!(pointed_at_top(src), ["Call", "Call", "Call", "Fn"]);
    assert_eq!(
        messages_top(src),
        [
            "`Doubler` can only implement `Call` where `Input == some Tuple`, but its `Input` is \
             `Int`",
            "`Named` can only implement `Call` where `Input == some Tuple`, but its `Input` is \
             `ID`",
            "`Box<T>` can only implement `Call` where `Input == some Tuple`, but its `Input` is \
             `T`",
            "`Fn<Input, Int>` can only be used where `Input == some Tuple`, but its `Input` is \
             `Input`",
        ]
    );
}

#[test]
fn trait_constraints_give_aliases_of_their_traits() {
    // `Odd` can only be compared with an `Int`, not with itself.
    let src = "
        trait First where Item == some Equate<Rhs = Item> {
            alias Item

            fn first() -> Item
        }

        group Odd {}

        impl Odd {
            static fn new() -> Self {
                return Self {}
            }
        }

        impl Odd with Equate {
            fn isEqual(to rhs: Int) -> Bool {
                return true
            }
        }

        group Numbers {}

        impl Numbers with First {
            fn first() -> Int {
                return 1
            }
        }

        group Odds {}

        impl Odds with First {
            fn first() -> Odd {
                return Odd.new()
            }
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "`Odds` can only implement `First` where `Item == some Equate<Rhs = Item>`, but its \
             `Item` is `Odd`"
        ]
    );
}

/// Generic types for the tests of implied constraints, one of which can
/// only hold a tuple, and a trait whose alias must be one.
const IMPLIED: &str = "
    group Pair<T, U> {
        first: T
        second: U
    }

    group Tupled<T> where T == some Tuple {
        value: T
    }

    impl Tupled {
        static fn of(_ value: consuming Self.T) -> Self {
            return Self { value: value }
        }
    }

    trait Maker where Made == some Tuple {
        alias Made

        fn make() -> Made
    }
    ";

#[test]
fn constraints_imply_their_traits_constraints() {
    // `T.Made` and `T.Input` are tuples, since `T` implements `Maker` and
    // `Call`, and so is `U`, since it's the `Input` of `T`'s `Call`.
    let src = format!(
        "
        {IMPLIED}
        impl Pair where Self.T == some Maker {{
            fn made() -> Int {{
                let made = Tupled.of(self.first.make())
                return 1
            }}
        }}

        impl Pair where Self.T == some Call {{
            fn calls() -> Int {{
                return 1
            }}
        }}

        impl Pair where Self.T == some Call<Input = Self.U> {{
            consuming fn call(with function: Fn<Self.U, Int>) -> Tupled<Self.U> {{
                let a = function.call(input: self.second)
                let b = self.first.call(input: self.second)
                return Tupled.of(self.second)
            }}
        }}

        group Holder<T, U> where T == some Call<Input = U> {{
            input: Tupled<U>
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn implied_constraints_are_only_on_stand_ins() {
    // `T` can't implement `Maker` with `Made` as `Int`, so `cannot` is
    // never available, but it isn't an error to say so. A tuple holding `U`
    // says nothing about `U` itself.
    let src = format!(
        "
        {IMPLIED}
        impl Pair where Self.T == some Maker<Made = Int> {{
            fn cannot() -> Int {{
                let made = Tupled.of(self.first.make())
                return 1
            }}
        }}

        impl Pair where Self.T == some Maker<Made = (value: Self.U)> {{
            consuming fn wrapped() -> Tupled<Self.U> {{
                return Tupled.of(self.second)
            }}
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`Tupled<Int>` can only be used where `T == some Tuple`, but its `T` is `Int`",
            "`Tupled<U>` can only be used where `T == some Tuple`, but its `T` is `U`",
            "`Tupled<U>` can only be used where `T == some Tuple`, but its `T` is `U`",
        ]
    );
}

#[test]
fn implied_constraints_stop_at_traits_already_implied() {
    // `T.Next` would implement `Node`, so would `T.Next.Next`, and so on
    // forever, so it's only implied for traits not already on the way.
    let src = "
        trait Node where Next == some Node {
            alias Next

            fn next() -> Next
        }

        group Box<T> {
            value: T
        }

        impl Box where Self.T == some Node {
            fn second() -> Int {
                let next = self.value.next()
                let after = next.next()
                return 1
            }
        }
        ";
    assert_eq!(
        messages_top(src),
        ["`T.Next` has no field or method `next`"]
    );
}

#[test]
fn trait_constraints_are_on_their_aliases() {
    assert_eq!(
        messages_top(
            "
            trait A where Self == some Equate {}

            trait B where Missing == some Equate {}

            trait C where Input == Int {
                alias Input
            }

            trait D where Input == some Equate<Missing = Int> {
                alias Input
            }

            trait E where Input == some Missing {
                alias Input
            }
            "
        ),
        [
            "only the aliases of `A` can be constrained, not `Self`",
            "unknown type `Missing`",
            "only an `impl`'s constraints can say exactly what a type is, so this must say \
             which trait it implements, as in `T == some Equate`, not `Input == Int`",
            "`Missing` is not declared by trait `Equate`",
            "unknown trait `Missing`",
        ]
    );
}

#[test]
fn functions_are_values_of_type_fn() {
    // The `Input` is a tuple of the parameters, by their labels.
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

        fn nothing() {}

        fn f() {
            let a: Fn<(a: Int, b: Int), Int> = add
            let b: Fn<(_: Int), Int> = negate
            let c: Fn<(_: Int, by: Int), Int> = scale
            let d: Fn<(to: Int), Int> = same
            let e: Fn<(_: (a: Int, b: Int)), Int> = sum
            let g: Fn<(), Unit> = nothing
            let i: Int = a(a: 1, b: 2) + b(3) + c(4, by: 5) + d(to: 6) + e((a: 7, b: 8))
            let j: Unit = g()
            let k: Int = add.call(input: (a: 1, b: 2))
            let pair = (a: 1, b: 2)
            let l: Int = add.call(input: pair) + sum(pair) + sum.call(input: (pair))
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn functions_as_values_are_checked_like_other_values() {
    let src = "
        fn add(a: Int, b: Int) -> Int {
            return a + b
        }

        fn f() {
            let a: Fn<(_: Int), Int> = add
            let b: Fn<Int> = add
            let c = add.missing
            let g = add
            let h: Bool = g(a: 1, b: 2)
            let i = g(a: 1)
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "cannot assign `Fn<(a: Int, b: Int), Int>` to `a`, which has type `Fn<(_: Int), Int>`",
            "`Fn` has 2 generic parameters, but was given 1",
            "`Fn<(a: Int, b: Int), Int>` has no field or method `missing`",
            "cannot assign `Int` to `h`, which has type `Bool`",
            "`g` takes 2 arguments, found 1",
        ]
    );
}

#[test]
fn function_inputs_implement_tuple() {
    let src = "
        alias Pair = (a: Int, b: Int)

        fn add(a: Int, b: Int) -> Int {
            return a + b
        }

        fn nothing() {}

        group Holder<T> {}

        impl Holder where Self.T == some Tuple {
            fn run(function: Fn<Self.T, Int>) {}
        }

        impl Fn {
            fn same() -> Fn<Self.Input, Self.Output> {
                return self
            }
        }

        fn f() {
            let a: Fn<Pair, Int> = add
            let b: Fn<Unit, Unit> = nothing
            let c: Fn<(), Unit> = nothing.same()
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn function_inputs_must_implement_tuple() {
    assert_eq!(
        messages_top(
            "
            group Point {}
            alias Broken = Fn<Bool, Int>

            group Holder<T> {
                function: Fn<T, Int>
            }

            fn f(function: Fn<Point, Int>) {
                let a: Fn<Int, Int> = 1
                let b: Fn<Fn<(), Int>, Int> = 1
            }
            "
        ),
        [
            "`Fn<Bool, Int>` can only be used where `Input == some Tuple`, but its `Input` is \
             `Bool`",
            "`Fn<T, Int>` can only be used where `Input == some Tuple`, but its `Input` is `T`",
            "`Fn<Point, Int>` can only be used where `Input == some Tuple`, but its `Input` is \
             `Point`",
            "`Fn<Int, Int>` can only be used where `Input == some Tuple`, but its `Input` is \
             `Int`",
            "`Fn<Fn<(), Int>, Int>` can only be used where `Input == some Tuple`, but its \
             `Input` is `Fn<(), Int>`",
        ]
    );
}

#[test]
fn tuple_cannot_be_implemented() {
    let src = "
        alias Pair = (a: Int, b: Int)
        group Point {}
        impl Point with Tuple {}
        impl Pair with Tuple {}
        ";
    assert_eq!(pointed_at_top(src), ["Tuple", "Tuple"]);
    assert_eq!(
        messages_top(src),
        [
            "`Tuple` can't be implemented, since every tuple implements it, and nothing else can",
            "`Tuple` can't be implemented, since every tuple implements it, and nothing else can",
        ]
    );
    // Only the standard library's `Tuple` can't be.
    let src = "
        trait Tuple {}
        group Point {}
        impl Point with Tuple {}
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn function_arguments_are_checked_as_their_parameters() {
    let src = "
        fn small(a: IntU8, b: IntU8) {}

        fn f() {
            small(a: 1, c: 2)
            small(a: 1 + true, c: 2)
            small(a: missing)
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "argument to `small` should be labelled `b`, found `c`",
            "argument `a` of `small` expects `IntU8`, found `Int`",
            "operator `+` expects `Int`, found `Bool`",
            "argument to `small` should be labelled `b`, found `c`",
            "`small` takes 2 arguments, found 1",
            "`missing` is not declared",
        ]
    );
}

#[test]
fn tuples_are_not_unpacked_into_arguments() {
    let src = format!(
        "
        {CALLABLES}
        fn add(x: Int, y: Int) -> Int {{
            return x + y
        }}

        fn f(adder: Adder) {{
            let pair = (x: 3, y: 5)
            let sum = add
            add(pair)
            add((x: 3, y: 5))
            sum(pair)
            adder((a: 3, b: 5))
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`add` takes 2 arguments, found 1",
            "`add` takes 2 arguments, found 1",
            "`sum` takes 2 arguments, found 1",
            "`adder` takes 2 arguments, found 1",
        ]
    );
}

#[test]
fn a_tuple_is_one_argument_to_a_function_taking_a_tuple() {
    let src = "
        fn sum(_ pair: (x: Int, y: Int)) -> Int {
            return pair.x + pair.y
        }

        fn only(_ value: (_ inner: Int)) -> Int {
            return value.inner
        }

        fn f(value: (_ inner: Int)) -> Int {
            let pair = (x: 3, y: 5)
            return sum(pair) + sum((x: 3, y: 5)) + only(value) + only((1))
        }

        fn g() {
            sum(x: 3, y: 5)
        }
        ";
    assert_eq!(messages_top(src), ["`sum` takes 1 argument, found 2"]);
}

#[test]
fn call_takes_a_whole_tuple_as_its_input() {
    let src = format!(
        "
        {CALLABLES}
        fn add(x: Int, y: Int) -> Int {{
            return x + y
        }}

        fn f(adder: Adder) -> Int {{
            let pair = (x: 3, y: 5)
            let input = (a: 3, b: 5)
            return add.call(input: pair) + adder.call(input: input)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn static_functions_are_values_of_type_fn() {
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

        fn f() {
            let at: Fn<(x: Int, y: Int), Point> = Point.at
            let origin: Fn<(), Point> = Point.origin
            let of: Fn<(_: Int), Box<Int>> = Box<Int>.of
            let a: Point = at(x: 1, y: 2)
            let b: Point = origin()
            let c: Box<Int> = of(1)
            let d: Point = Point.at.call(input: (x: 1, y: 2))
            let e: Box<Int> = Box.of(1)
            let pair = (x: 1, y: 2)
            let g: Point = at.call(input: pair)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn static_functions_are_called_like_other_functions() {
    let src = "
        group Point {
            x: Int
            y: Int
        }

        impl Point {
            static fn at(x: Int, y: Int) -> Self {
                return Self { x: x, y: y }
            }
        }

        fn f(point: Point) {
            let pair = (x: 1, y: 2)
            let at = Point.at
            Point.at(pair)
            Point.at(x: true, y: 2)
            Point.at(x: 1, z: 2)
            Point.at(x: 1)
            at(x: 1)
            let a: Fn<(_: Int), Point> = Point.at
            let b = Point.missing
            let c = point.at
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "`Point.at` takes 2 arguments, found 1",
            "argument `x` of `Point.at` expects `Int`, found `Bool`",
            "argument to `Point.at` should be labelled `y`, found `z`",
            "`Point.at` takes 2 arguments, found 1",
            "`at` takes 2 arguments, found 1",
            "cannot assign `Fn<(x: Int, y: Int), Point>` to `a`, which has type `Fn<(_: Int), Point>`",
            "`Point` has no static function `missing`",
            "`Point.at` is a static function, so it must be used on `Point` itself rather than a value",
        ]
    );
}

#[test]
fn static_functions_as_values_do_not_need_their_file_imported() {
    let ints = "
        impl Int {
            static fn one() -> Int {
                return 1
            }
        }
        ";
    let other = "
        fn f() -> Fn<(), Int> {
            return Int.one
        }
        ";
    assert_eq!(check_files(&[("/ints", ints), ("/other", other)]), Ok(()));
}

#[test]
fn functions_that_never_return_end_their_path_as_values_too() {
    let src = "
        fn f() -> Int {
            let stop = exit
            stop()
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn functions_from_other_files_are_values_once_imported() {
    let other = "
        fn one() -> Int {
            return 1
        }
        ";
    assert_eq!(
        check_files(&[
            ("/other", other),
            (
                "/main",
                "use /other\nfn f() -> Fn<(), Int> {\nreturn other::one\n}"
            ),
        ]),
        Ok(())
    );
    assert_eq!(
        file_messages(&[
            ("/other", other),
            ("/main", "fn f() -> Fn<(), Int> {\nreturn other::one\n}"),
        ]),
        ["/main: `other` is not an imported file"]
    );
}

#[test]
fn a_type_called_fn_does_not_change_function_values() {
    let src = "
        group Fn {}

        fn one() -> Int {
            return 1
        }

        fn f(mine: Fn) -> Int {
            let value = one
            return value() + one()
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn rejects_generic_primitives_outside_the_stdlib() {
    assert_eq!(
        messages_top("primitive Pointer<T>"),
        ["`Pointer` can't be a primitive, since only the standard library can declare them"]
    );
}

/// Generic types for generics tests.
const GENERICS: &str = "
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
    }
    ";

#[test]
fn generic_arguments_are_inferred_from_calls() {
    let src = format!(
        "
        {GENERICS}
        choice Shape {{
            empty: Unit
        }}

        group Pair<A, B> where A == some Copy, B == some Copy {{
            first: A
            second: B
        }}

        impl Pair {{
            static fn of(first: Self.A, second: Self.B) -> Self {{
                return Self {{ first: first, second: second }}
            }}

            static fn tupled(pair: (a: Self.A, b: Self.B)) -> Self {{
                return Self {{ first: pair.a, second: pair.b }}
            }}

            static fn copy(of other: Self) -> Self {{
                return other
            }}
        }}

        impl Box {{
            static fn unwrapping(_ boxed: consuming Box<Self.T>) -> Self {{
                return boxed
            }}

            consuming fn again() -> Box<Self.T> {{
                let same = Box.of(self.value)
                return same
            }}
        }}

        choice Nested<T> {{
            boxed: Box<T>
            pair: (a: T, b: Bool)
        }}

        let a: Box<Int> = Box.of(1)
        let b: Bool = Box.of(true).get()
        let c: Optional<Int> = Optional<Int>.none.new(())
        let d: Int = Box.of(Box.of(1)).get().get()
        let e: Optional<Bool> = Optional.some.new(true)
        let f = Optional.some.new(1)
        let g: Optional<Int> = f
        let h: Pair<Int, Bool> = Pair.of(first: 1, second: true)
        let i: Pair<Int, Bool> = Pair.tupled(pair: (a: 1, b: true))
        let j: Box<Int> = Box.unwrapping(Box.of(1))
        let k: Pair<Int, Bool> = Pair.copy(of: h)
        let l: Nested<Int> = Nested.boxed.new(Box.of(1))
        let m: Nested<Int> = Nested.pair.new((a: 1, b: true))
        let n: ChoiceTag<Shape> = ChoiceTag.new(Shape.empty.new(()))
        let o = ChoiceTag.new(Shape.empty.new(())) == Shape.empty.tag()

        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn inferred_arguments_take_types_from_those_already_known() {
    let src = "
        choice Optional<T> {
            none: Unit
            some: T
        }

        group Box<T> {
            value: T
        }

        impl Box {
            static fn with(value: consuming Self.T, fallback: Optional<Self.T>) -> Self {
                return Self { value: value }
            }
        }

        group Pair<A, B> {}

        impl Pair {
            static fn with(first: Self.A, second: Optional<Self.A>, other: Self.B) -> Self {
                return Self {}
            }
        }

        fn f() {
            let small: IntU8 = 1
            let a: Box<IntU8> = Box.with(value: small, fallback: Optional.none.new(()))
            let b: Box<IntU8> = Box.with(value: small, fallback: Optional.some.new(1))
            // Only some of the type's arguments need to be known.
            let c = Pair.with(first: small, second: Optional.none.new(()), other: true)
            let d: Pair<IntU8, Bool> = c
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn rejects_calls_whose_generic_arguments_cannot_be_inferred() {
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            group Pair<A, B> {{}}

            impl Pair {{
                static fn left(_ value: Self.A) -> Self {{
                    return Self {{}}
                }}

                static fn same(first: Self.A, second: Self.A, other: Self.B) -> Self {{
                    return Self {{}}
                }}
            }}

            impl Box {{
                static fn plain(_ value: Int) -> Self {{
                    return Box.plain(value)
                }}
            }}

            choice Shape {{
                empty: Unit
            }}

            fn f() {{
                let a = Optional.none.new(())
                let b = Optional.none.new()
                let c = Box.of()
                let d = Pair.left(1)
                let e = Box.plain(1)
                let g = Box.of(missing)
                let h = Box.of(1, 2)
                let i = Box.of(value: 1)
                let j = Pair.same(first: 1, second: true, other: 1)
                let k: Box<Bool> = Box.of(1)
                let l: Int = Box.of(1)
                let m = Box.of(true) == 1
                let n = ChoiceTag.new(1)
                let o = Box.missing(1)
            }}
            "
        )),
        [
            "the arguments of `Optional` can't be inferred here, so they must be given, as in `Optional<...>`",
            "the arguments of `Optional` can't be inferred here, so they must be given, as in `Optional<...>`",
            "the arguments of `Box` can't be inferred here, so they must be given, as in `Box<...>`",
            "the arguments of `Pair` can't be inferred here, so they must be given, as in `Pair<...>`",
            "the arguments of `Box` can't be inferred here, so they must be given, as in `Box<...>`",
            "`missing` is not declared",
            "`Box<Int>.of` takes 1 argument, found 2",
            "argument to `Box<Int>.of` should not have a label, found `value`",
            "argument `second` of `Pair<Int, Int>.same` expects `Int`, found `Bool`",
            "argument `value` of `Box<Bool>.of` expects `Bool`, found `Int`",
            "cannot assign `Box<Int>` to `l`, which has type `Int`",
            "operator `==` expects a type that implements `Equate`, found `Box<Bool>`",
            "`ChoiceTag<Int>` can only be used where `Base == some Choice`, but its `Base` is \
             `Int`",
            "the arguments of `Box` can't be inferred here, so they must be given, as in `Box<...>`",
        ]
    );
}

#[test]
fn inferred_static_functions_do_not_need_their_file_imported() {
    let checked = check_files(&[
        (
            "/main",
            "
            use /box

            let a = Box.extra(1)
            let b = Box.of(1)
            ",
        ),
        (
            "/box",
            "
            group Box<T> {}

            impl Box {
                static fn of(_ value: Self.T) -> Self {
                    return Self {}
                }
            }
            ",
        ),
        (
            "/extra",
            "
            use /box

            impl Box {
                static fn extra(_ value: Self.T) -> Self {
                    return Self.of(value)
                }
            }
            ",
        ),
    ]);
    assert_eq!(checked, Ok(()));
}

#[test]
fn generic_types_can_be_used_with_any_arguments() {
    let src = format!(
        "
        {GENERICS}
        group Pair<A, B> {{
            first: A
            second: B
        }}

        alias Maybe = Optional<(x: Int, y: Bool)>

        group Holder {{
            boxes: Pair<Box<Int>, Optional<Box<Bool>>>
        }}

        fn f(holder: Holder, maybe: Maybe) -> Int {{
            let first: Box<Int> = holder.boxes.first
            let other: Optional<Box<Bool>> = holder.boxes.second
            match maybe {{
                Optional.some.new((x: let x, y: true)) => {{
                    return x + first.get()
                }}
                Optional<(x: Int, y: Bool)>.some.new(_) => {{}}
                Optional.none.new(()) => {{}}
            }}
            return Box<Int>.of(1).value
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn generic_arguments_are_inferred_where_they_are_known() {
    // From where a value is used, from a pattern's matched value, and in
    // an `impl`, from `Self`.
    let src = format!(
        "
        {GENERICS}
        impl Box {{
            consuming fn rebuilt() -> Self {{
                return Self {{ value: self.value }}
            }}
        }}

        fn none() -> Optional<Int> {{
            return Optional.none.new(())
        }}

        fn f(_ value: Optional<Box<Bool>>) -> Box<Int> {{
            let some: Optional<Int> = Optional.some.new(1)
            let boxed: Box<Int> = Box.of(2)
            match value {{
                Optional.some.new(let found) => {{
                    let flag: Bool = found.get()
                }}
                Optional.none.new(()) => {{}}
            }}
            return Box.of(some == none())
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        // `Box.of(some == none())` is a `Box<Bool>`, inferred from the
        // return type, which `==` can't compare.
        ["operator `==` expects a type that implements `Equate`, found `Optional<Int>`"]
    );
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            fn f() {{
                let a = Optional.none
                let b = Box.of()
                match 1 {{
                    Optional.none.new(()) => {{}}
                    _ => {{}}
                }}
            }}
            "
        )),
        [
            "the arguments of `Optional` can't be inferred here, so they must be given, as in `Optional<...>`",
            "the arguments of `Box` can't be inferred here, so they must be given, as in `Box<...>`",
            "the arguments of `Optional` can't be inferred here, so they must be given, as in `Optional<...>`",
        ]
    );
}

#[test]
fn generic_arguments_are_inferred_for_static_members_used_as_values() {
    // From the type a member is used as, and from a method called on it,
    // like any static function.
    let src = format!(
        "
        {GENERICS}
        fn f() {{
            let none: ChoiceOption<Optional<Int>, Unit> = Optional.none
            let of: Fn<(_: Int), Box<Int>> = Box.of
            let a = Optional.some.new(1)
            let b: Optional<Bool> = Optional.none.new(())
            let c: Optional<Int> = a
            let d: Box<Int> = of(1)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            fn f() {{
                let a = Optional.none.new(())
                let b: Optional<Int> = Optional.some.new(true)
                let c: Fn<(_: Int), Box<Bool>> = Box.of
            }}
            "
        )),
        [
            "the arguments of `Optional` can't be inferred here, so they must be given, as in `Optional<...>`",
            "argument `value` of `ChoiceOption<Optional<Int>, Int>.new` expects `Int`, found `Bool`",
            "cannot assign `Fn<(_: Int), Box<Int>>` to `c`, which has type `Fn<(_: Int), Box<Bool>>`",
        ]
    );
}

#[test]
fn members_without_a_type_are_members_of_the_type_they_are_used_as() {
    // As in Swift, `.none` is a member of the type that the expression it
    // starts is used as, so `.none.new(())` used as an `Option<Int>` is
    // `Option<Int>.none.new(())`. That's also how it gets the types of its
    // arguments, and it can be compared with a value of that type on either
    // side.
    let src = format!(
        "
        {GENERICS}
        impl Optional {{
            static fn empty() -> Self {{
                return .none.new(())
            }}
        }}

        fn pick(_ flag: Bool) -> Option<Int> {{
            if flag {{
                return .some.new(1)
            }}
            return .none.new(())
        }}

        fn f(value: Option<Int>) {{
            let a: Option<Int> = .none.new(())
            let b: Option<IntU8> = .some.new(255)
            let c = pick(false) == .some.new(2)
            let d = .none.new(()) != value
            let e: Box<Int> = .of(1)
            let g: Optional<Bool> = Optional.empty()
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn rejects_members_without_a_type_that_cannot_be_inferred() {
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            fn f() {{
                // After a value, this would be part of the line before it.
                .of(1)
                let a = .none.new(())
                // `.none` is the option itself, which isn't an `Option<Int>`.
                let b: Option<Int> = .none
                // The type is the one the whole expression is used as.
                let c: ChoiceTag<Option<Int>> = .none.tag()
                let d: Option<Int> = .missing.new(())
                let e: Option<Int> = .some.new(true)
                let g: Option<IntU8> = .some.new(256)
                let h = .of(1) == Box.of(1)
            }}
            "
        )),
        [
            "the type of `.of` can't be inferred here, so it must be given, as in `Type.of`",
            "the type of `.none` can't be inferred here, so it must be given, as in `Type.none`",
            "cannot assign `ChoiceOption<Option<Int>, Unit>` to `b`, which has type `Option<Int>`",
            "`ChoiceTag<Option<Int>>` has no static function `none`",
            "`Option<Int>` has no option or static function `missing`",
            "argument `value` of `ChoiceOption<Option<Int>, Int>.new` expects `Int`, found `Bool`",
            "`256` doesn't fit in `IntU8`, which holds `0` to `255`",
            "operator `==` expects a type that implements `Equate`, found `Box<Int>`",
        ]
    );
}

#[test]
fn option_patterns_without_a_type_are_options_of_the_matched_value() {
    // As in `a == .none.new(())`, the type that `.none` is an option of is
    // the matched value's, including within tuples and other options.
    let src = "
        choice Only<T> {
            value: T
        }

        fn f(a: Option<Int>, b: Option<Option<Bool>>, only: Only<Int>) -> Int {
            match (a, b) {
                (.none.new(_), _) => {}
                (.some.new(let x), .some.new(.some.new(true))) => {
                    return x
                }
                (Option.some.new(_), .some.new(.none.new(()))) => {}
                (_, Option<Option<Bool>>.some.new(.some.new(false))) => {}
                (.some.new(_), .none.new(_)) => {}
            }
            (.value.new(let y), _) = (only, 1)
            return 0
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn rejects_option_patterns_without_a_type_that_do_not_match() {
    assert_eq!(
        messages_top(
            "
            fn f(a: Option<Int>) {
                match a {
                    .none.new(_) => {}
                    .none.new(()) => {}
                }
                match 1 {
                    .none.new(_) => {}
                    _ => {}
                }
                match a {
                    .missing.new(_) => {}
                    .some.new(true) => {}
                    _ => {}
                }
                // The matched value's type is unknown, which is the only
                // error.
                match missing {
                    .none.new(let x) => {
                        let y: Int = x
                    }
                }
            }
            "
        ),
        [
            "`match` is missing the pattern `.some.new(_)`",
            "pattern `.none.new(())` can't be reached, since the patterns before it match everything it does",
            "`Int` has no option `none`",
            "`Option<Int>` has no option `missing`",
            "pattern `true` can't match `Int`",
            "`missing` is not declared",
        ]
    );
}

#[test]
fn generic_types_need_the_right_arguments() {
    let src = format!(
        "
        {GENERICS}
        fn f(a: Optional, b: Int<Bool>, c: Box<Int, Bool>, d: Optional<Missing>) {{
            let e = Optional
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`Optional` is generic, so it needs arguments, as in `Optional<...>`",
            "`Int` isn't generic, so it can't be given arguments",
            "`Box` has 1 generic parameter, but was given 2",
            "unknown type `Missing`",
            "`Optional` is a type, not a value",
        ]
    );
}

#[test]
fn generic_impls_use_self_params() {
    let src = format!(
        "
        {GENERICS}
        impl Box {{
            consuming fn other() -> Self.U {{
                let t: T = self.value
            }}
        }}

        impl Int {{
            fn f() -> Self.T {{}}
        }}

        fn g() -> Self.T {{}}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`Box<T>` has no generic parameter `U`",
            "unknown type `T`",
            "`Self.T` can only be used in the `impl` of a generic type",
            "`Self.T` can only be used in the `impl` of a generic type",
        ]
    );
}

#[test]
fn generic_types_are_checked_once() {
    // A generic type's parameters can't be used as anything in particular,
    // and its mistakes are reported once, however many types are made
    // from it.
    let src = "
        group Box<T, T> {
            value: T
            value: Missing
        }

        group Counter<T> {
            value: T
        }

        impl Counter {
            fn next() -> Self.T {
                return self.value + 1
            }
        }

        fn f(a: Counter<Int>, b: Counter<Bool>, c: Counter<IntU8>) {}
        ";
    assert_eq!(
        messages_top(src),
        [
            "`T` is already declared",
            "`Box<T, T>` already has a field `value`",
            "unknown type `Missing`",
            "operator `+` expects a type that implements `Add`, found `T`",
        ]
    );
}

#[test]
fn generic_types_cannot_contain_themselves() {
    let src = "
        group Wrap<T> {
            inner: Wrap<T>
        }

        choice Optional<T> {
            none: Unit
            some: T
        }

        group Grow<T> {
            next: Optional<Grow<(_: T)>>
        }

        fn f() {
            group Local<T> {}
        }
        ";
    let messages = messages_top(src);
    assert_eq!(messages[0], "`Wrap<T>` contains itself");
    assert!(
        messages[1].contains("Grow<(_: (_: ")
            && messages[1].ends_with(
                "nests generic types too deeply, which usually means something generic uses itself with different arguments"
            ),
        "{messages:?}"
    );
    assert_eq!(
        messages[2..],
        ["`Local` can't be generic, since only types at the top level can be"]
    );
}

#[test]
fn generic_functions_cannot_use_themselves_with_larger_arguments() {
    // Each type made from `Box` would need its own `nested`, forever.
    let src = "
        group Box<T> {
            value: T
        }

        impl Box {
            static fn of(_ value: consuming Self.T) -> Self {
                return Self { value: value }
            }

            consuming fn nested() -> Int {
                return Box<Self>.of(self).nested()
            }
        }

        fn f() -> Int {
            return Box<Int>.of(1).nested()
        }
        ";
    let errors = check_files(&[("/main", src)]).expect_err("`nested` never ends");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        matches!(&errors[0].error, CheckError::GenericTooDeep(ty) if ty.starts_with("Box<Box<")),
        "{errors:?}"
    );
    assert_eq!(
        pointed_at(&[("/main", src)], &errors[0]),
        "Box<Self>.of(self)"
    );
}

#[test]
fn generic_impls_can_implement_traits() {
    let src = format!(
        "
        {GENERICS}
        impl Box with Equate {{
            fn isEqual(to rhs: Self) -> Bool {{
                return true
            }}
        }}

        fn f() -> Bool {{
            return Box<Int>.of(1) == Box.of(2) & Box<Bool>.of(true) != Box.of(false)
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn constrained_impls_are_only_for_arguments_that_meet_them() {
    // `Odd` can only be compared with an `Int`, not with itself.
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            group Plain {{}}

            group Odd {{
                value: Int
            }}

            impl Odd with Equate {{
                fn isEqual(to rhs: Int) -> Bool {{
                    return self.value == rhs
                }}
            }}

            impl Box with Equate where Self.T == some Equate<Rhs = Self.T> {{
                fn isEqual(to rhs: Self) -> Bool {{
                    return self.value == rhs.value
                }}
            }}

            fn f(plain: Box<Plain>, odd: Box<Odd>) -> Bool {{
                let a = Box.of(1) == Box.of(2)
                let b = Box.of(Box.of(true)) != Box.of(Box.of(false))
                let c = plain == plain
                let d = odd != odd
                let e = plain.isEqual(to: plain)
                return a & b
            }}
            "
        )),
        [
            "`Box<Plain>` only has `isEqual` where `Self.T == some Equate<Rhs = Self.T>`, but \
             its `T` is `Plain`",
            "`Box<Odd>` only has `isNotEqual` where `Self.T == some Equate<Rhs = Self.T>`, but \
             its `T` is `Odd`",
            "`Box<Plain>` only has `isEqual` where `Self.T == some Equate<Rhs = Self.T>`, but \
             its `T` is `Plain`",
        ]
    );
}

#[test]
fn constrained_parameters_implement_their_traits_only_in_their_impl() {
    // Without `Rhs` given, `T` can be compared with something, but not
    // necessarily another `T`.
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            impl Box {{
                fn isSame(as other: Self) -> Bool {{
                    return self.value == other.value
                }}
            }}

            impl Box where Self.T == some Equate {{
                fn matches(_ other: Self) -> Bool {{
                    return self.value == other.value
                }}
            }}
            "
        )),
        [
            "operator `==` expects a type that implements `Equate`, found `T`",
            "operator `==` expects `T.Rhs`, found `T`",
        ]
    );
}

#[test]
fn aliases_left_out_of_constraints_are_their_arguments_once_made() {
    // `sum` is a `T.Output` when `total` is checked, which is an `Int` in
    // the `total` made for `Box<Int>`.
    let src = format!(
        "
        {GENERICS}
        impl Box where Self.T == some Add<Rhs = Self.T> {{
            fn total(with rhs: Self) -> Int {{
                let sum = self.value + rhs.value
                return 0
            }}
        }}

        fn main() -> Int {{
            return Box.of(1).total(with: Box.of(2))
        }}
        "
    );
    let program =
        check(&parsed_files(&[("/main", &src)]), POINTER_WIDTH).expect("`src` has no errors");
    let total = program
        .functions
        .iter()
        .find(|function| function.name.ends_with("::Box<Int>.total"))
        .expect("`total` is made for `Box<Int>`");
    // After `self` and `rhs`.
    assert!(matches!(
        program.types[total.locals[2]],
        ir::TypeDef::Primitive(ir::Primitive::Int {
            width: ir::IntWidth::Bits64,
            signed: true
        })
    ));
}

/// A generic type whose parameter must implement a trait, for the tests of
/// generic types' own constraints.
const LABELLED: &str = "
    trait Named {
        fn code() -> Int
    }

    group Labelled<T> where T == some Named {
        value: T
    }

    impl Labelled {
        static fn of(_ value: consuming Self.T) -> Self {
            return Self { value: value }
        }
    }
    ";

#[test]
fn generic_type_constraints_hold_in_its_fields_and_impls() {
    // `Labels` is made before `Point` implements `Named`.
    let src = format!(
        "
        {LABELLED}
        alias Labels = Labelled<Point>

        group Pair<T> where T == some Named {{
            first: Labelled<T>
            second: Labelled<T>
        }}

        impl Labelled {{
            fn valueCode() -> Int {{
                return self.value.code()
            }}

            consuming fn relabelled() -> Labelled<Self.T> {{
                return Labelled.of(self.value)
            }}
        }}

        impl Labelled with Named {{
            fn code() -> Int {{
                return self.value.code() + 1
            }}
        }}

        group Point {{}}

        impl Point with Named {{
            fn code() -> Int {{
                return 1
            }}
        }}

        fn f(point: Point, pair: Pair<Labelled<Point>>) -> Int {{
            let labels: Labels = Labelled.of(point)
            return labels.relabelled().code() + pair.first.valueCode()
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn generic_type_constraints_must_be_met() {
    let src = format!(
        "
        {LABELLED}
        alias Broken = Labelled<Int>

        group Holder<T> {{
            labelled: Labelled<T>
        }}

        impl Holder {{
            consuming fn get() -> Labelled<Self.T> {{
                return self.labelled
            }}
        }}

        fn f(labelled: Labelled<Bool>) {{
            let a = Labelled.of(1)
            let b: Labelled<Int> = 1
        }}
        "
    );
    assert_eq!(
        messages_top(&src),
        [
            "`Labelled<Int>` can only be used where `T == some Named`, but its `T` is `Int`",
            "`Labelled<T>` can only be used where `T == some Named`, but its `T` is `T`",
            "`Labelled<T>` can only be used where `T == some Named`, but its `T` is `T`",
            "`Labelled<Bool>` can only be used where `T == some Named`, but its `T` is `Bool`",
            "`Labelled<Int>` can only be used where `T == some Named`, but its `T` is `Int`",
            "`Labelled<Int>` can only be used where `T == some Named`, but its `T` is `Int`",
        ]
    );
}

#[test]
fn generic_type_constraints_are_on_their_parameters() {
    assert_eq!(
        messages_top(
            "
            group A<T> where Int == some Equate {}
            group B<T> where T == Int {}
            group C<T> where T == some Missing {}
            choice D<T> where U == some Equate {
                only: T
            }
            "
        ),
        [
            "only the generic parameters of `A` can be constrained, not `Int`",
            "only an `impl`'s constraints can say exactly what a type is, so this must say \
             which trait it implements, as in `T == some Equate`, not `T == Int`",
            "unknown trait `Missing`",
            "unknown type `U`",
        ]
    );
}

#[test]
fn constraints_must_be_on_generic_parameters() {
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            group Point {{}}
            impl Box where Int == some Equate {{}}
            impl Box where Self.T == some Missing {{}}
            impl Box where Self.T == some Equate<Output = Int, Rhs = Self.T, Rhs = Int> {{}}
            impl Point where Self.T == some Equate {{}}
            impl Box where Self.U == some Equate {{}}
            "
        )),
        [
            "only the generic parameters of the `impl`'s type, such as `Self.T`, can be \
             constrained, not `Int`",
            "unknown trait `Missing`",
            "`Output` is not declared by trait `Equate`",
            "`Rhs` is already declared",
            "`Self.T` can only be used in the `impl` of a generic type",
            "`Box<T>` has no generic parameter `U`",
        ]
    );
}

#[test]
fn type_constraints_make_their_parameter_that_type() {
    assert_eq!(
        check_top(&format!(
            "
            {GENERICS}
            impl Box where Self.T == Int {{
                fn doubled() -> Int {{
                    return self.value * 2
                }}

                static fn zero() -> Self {{
                    return Self {{ value: 0 }}
                }}
            }}

            impl Box where Self.T == Optional<Bool> {{
                fn isEmpty() -> Bool {{
                    match self.value {{
                        .none.new(_) => {{
                            return true
                        }}
                        .some.new(_) => {{
                            return false
                        }}
                    }}
                }}
            }}

            let a: Int = Box.of(2).doubled()
            let b: Box<Int> = Box.zero()
            let c: Int = Box<Int>.zero().doubled()
            let d: Bool = Box.of(Optional<Bool>.some.new(true)).isEmpty()
            "
        )),
        Ok(())
    );
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            impl Box where Self.T == Int {{
                fn doubled() -> Int {{
                    return self.value * 2
                }}
            }}

            impl Box where Self.T == Bool {{
                fn count() -> Int {{
                    return self.value
                }}
            }}

            let a: Int = Box.of(true).doubled()
            let b: Box<Bool> = Box<Bool>.of(true)
            let c = b.doubled()
            "
        )),
        [
            "`count` must return `Int`, found `Bool`",
            "`Box<Bool>` only has `doubled` where `Self.T == Int`, but its `T` is `Bool`",
            "`Box<Bool>` only has `doubled` where `Self.T == Int`, but its `T` is `Bool`",
        ]
    );
}

#[test]
fn type_constraints_must_be_on_generic_parameters_and_types() {
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            impl Box where Int == Bool {{}}
            impl Box where Self.T == Missing {{}}
            impl Box where Self.T == Equate {{}}
            impl Box where Self.U == Int {{}}
            "
        )),
        [
            "only the generic parameters of the `impl`'s type, such as `Self.T`, can be \
             constrained, not `Int`",
            "unknown type `Missing`",
            "`Equate` is not a type",
            "`Box<T>` has no generic parameter `U`",
        ]
    );
}

#[test]
fn options_holding_unit_can_create_their_choice_without_a_value() {
    assert_eq!(
        check_top(&format!(
            "
            {SHAPE}
            {GENERICS}
            let a: Shape = Shape.empty.new()
            let b: Shape = .nothing.new()
            let empty = Shape.empty
            let c: Shape = empty.new()
            let d: Optional<Int> = Optional.none.new()
            let e: Optional<Int> = .none.new()
            let f: Optional<Int> = Optional<Int>.none.new()
            let g: Shape = Shape.empty.new(())
            "
        )),
        Ok(())
    );
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            let a = Shape.circle.new()
            let b: Shape = .circle.new()
            "
        )),
        [
            "`ChoiceOption<Shape, Int>` only has `new` where `Self.Value == Unit`, but its \
             `Value` is `Int`",
            "`ChoiceOption<Shape, Int>` only has `new` where `Self.Value == Unit`, but its \
             `Value` is `Int`",
        ]
    );
    assert_eq!(
        pointed_at_top(&format!(
            "
            {SHAPE}
            let a = Shape.circle.new()
            "
        )),
        ["Shape.circle.new()"]
    );
}

/// A type whose methods share names, told apart by their labels, parameter
/// types and return types.
const PRINTER: &str = "
    group Printer {}
    impl Printer {
        static fn new() -> Printer {
            return Self {}
        }

        fn show(_ value: Int) -> Int {
            return 1
        }

        fn show(_ value: Bool) -> Int {
            return 2
        }

        fn show(value: Int) -> Int {
            return 3
        }

        fn show() -> Int {
            return 4
        }

        fn make() -> Int {
            return 5
        }

        fn make() -> Bool {
            return true
        }
    }
    ";

#[test]
fn methods_sharing_a_name_are_told_apart_by_their_signatures() {
    assert_eq!(
        check_top(&format!(
            "
            {PRINTER}
            let printer = Printer.new()
            let a: Int = printer.show(1)
            let b: Int = printer.show(true)
            let c: Int = printer.show(value: 1)
            let d: Int = printer.show()
            let e: Int = printer.make()
            let f: Bool = printer.make()
            let g: Int = printer.make() + 1
            "
        )),
        Ok(())
    );
    assert_eq!(
        messages_top(&format!(
            "
            {PRINTER}
            let printer = Printer.new()
            let a = printer.make()
            let b = printer.show(printer)
            let c = printer.show(other: 1)
            let d = printer.show(missing)
            "
        )),
        [
            "`Printer.make` is ambiguous here, since it could be `fn make() -> Int` or \
             `fn make() -> Bool`",
            "no `Printer.show` takes these arguments, since it can only be \
             `fn show(_ value: Int) -> Int` or `fn show(_ value: Bool) -> Int`",
            "no `Printer.show` takes these arguments, since it can only be \
             `fn show(_ value: Int) -> Int`, `fn show(_ value: Bool) -> Int`, \
             `fn show(value: Int) -> Int` or `fn show() -> Int`",
            "`missing` is not declared",
        ]
    );
}

#[test]
fn methods_with_the_same_signature_must_be_in_specialised_impls() {
    assert_eq!(
        messages_top(&format!(
            "
            {PRINTER}
            impl Printer {{
                fn show(_ other: Int) -> Int {{
                    return 0
                }}

                fn make() -> Bool {{
                    return false
                }}

                fn make(_ value: Int) -> Bool {{
                    return false
                }}
            }}
            "
        )),
        [
            "`Printer` already has a method `show`",
            "`Printer` already has a method `make`",
        ]
    );
}

#[test]
fn the_most_specialised_method_with_the_same_signature_is_chosen() {
    assert_eq!(
        check_top(&format!(
            "
            {GENERICS}
            impl Box where Self.T == Int {{
                fn get() -> Int {{
                    return self.value + 1
                }}
            }}

            let a: Int = Box.of(1).get()
            let b: Bool = Box.of(true).get()
            "
        )),
        Ok(())
    );
    // Both specialised `describe`s are for `Box<Int>`.
    assert_eq!(
        messages_top(&format!(
            "
            {GENERICS}
            impl Box where Self.T == some Equate<Rhs = Self.T> {{
                fn describe() -> Int {{
                    return 1
                }}
            }}

            impl Box where Self.T == Int {{
                fn describe() -> Int {{
                    return 2
                }}
            }}

            let a = Box.of(true).describe()
            let b = Box.of(1).describe()
            "
        )),
        [
            "`Box<Int>.describe` is ambiguous here, since it could be `fn describe() -> Int` \
             or `fn describe() -> Int`"
        ]
    );
}

#[test]
fn static_functions_sharing_a_name_are_told_apart_by_their_signatures() {
    let maker = "
        group Maker {}
        impl Maker {
            static fn make(from value: Int) -> Int {
                return value
            }

            static fn make(from value: Bool) -> Int {
                return 0
            }
        }
        ";
    assert_eq!(
        check_top(&format!(
            "
            {maker}
            let a: Int = Maker.make(from: 1)
            let b: Int = Maker.make(from: true)
            let c: Fn<(from: Bool), Int> = Maker.make
            let d: Int = c(from: false)
            "
        )),
        Ok(())
    );
    assert_eq!(
        messages_top(&format!(
            "
            {maker}
            let a = Maker.make
            "
        )),
        [
            "`Maker.make` is ambiguous here, since it could be `fn make(from value: Int) -> Int` \
             or `fn make(from value: Bool) -> Int`"
        ]
    );
}

#[test]
fn operators_call_the_method_implementing_their_trait() {
    assert_eq!(
        check_top(
            "
            group Number {
                value: Int
            }

            impl Number with Equate {
                fn isEqual(to rhs: Number) -> Bool {
                    return self.value == rhs.value
                }
            }

            impl Number {
                fn isEqual(to rhs: Int) -> Bool {
                    return self.value == rhs
                }
            }

            fn f(a: Number, b: Number) -> Bool {
                return (a == b) & (a != b) & a.isEqual(to: 1) & a.isEqual(to: b)
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn values_used_while_choosing_a_method_report_their_errors_once() {
    assert_eq!(
        messages_top(&format!(
            "
            {PRINTER}
            let a: Int = Printer.new().show(b)
            let b: Int = true
            "
        )),
        ["cannot assign `Bool` to `b`, which has type `Int`"]
    );
}

#[test]
fn matches_must_cover_every_value() {
    // There are too many integers to list, so they need a `_`.
    assert_eq!(
        check_body("match 1 {}"),
        Err(vec![CheckError::MissingPatterns {
            patterns: vec!["_".to_string()],
            more: false,
        }])
    );
}

#[test]
fn rejects_wrong_options_in_match() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            choice Other {{
                circle: Int
            }}
            fn f(shape: Shape) {{
                match shape {{
                    Other.circle.new(_) => {{}}
                    Shape.square.new(_) => {{}}
                    Missing.circle.new(_) => {{}}
                    Shape.circle.new(_) => {{}}
                    Shape.circle.new(let radius) => {{}}
                    Shape.empty.new(()) => {{}}
                    Shape.nothing.new(()) => {{}}
                }}
            }}
            "
        )),
        // Once patterns have errors, which values the others match isn't
        // checked, since the ones with errors could match anything.
        [
            "`match` is on `Shape`, so it can't match an option of `Other`",
            "`Shape` has no option `square`",
            "unknown type `Missing`",
        ]
    );
}

#[test]
fn match_needs_every_option() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            fn f(shape: Shape) {{
                match shape {{
                    Shape.empty.new(()) => {{}}
                }}
                match shape {{
                    Shape.empty.new(()) => {{}}
                    Shape.circle.new(_) => {{}}
                }}
            }}
            "
        )),
        [
            "`match` is missing the patterns `.circle.new(_)` and `.nothing.new(_)`",
            "`match` is missing the pattern `.nothing.new(_)`",
        ]
    );
}

#[test]
fn match_returns_if_every_option_does() {
    let src = format!(
        "
        {SHAPE}
        fn f(shape: Shape) -> Int {{
            match shape {{
                Shape.circle.new(let radius) => {{
                    return radius
                }}
                Shape.empty.new(()) => {{
                    if true {{
                        return 1
                    }} else {{
                        return 2
                    }}
                }}
                Shape.nothing.new(()) => {{
                    return 3
                }}
            }}
        }}
        fn absurd(_ never: Never) -> Int {{
            match never {{}}
        }}
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            fn f(shape: Shape) -> Int {{
                match shape {{
                    Shape.circle.new(let radius) => {{
                        return radius
                    }}
                    Shape.empty.new(()) => {{}}
                    Shape.nothing.new(()) => {{
                        return 3
                    }}
                }}
            }}
            "
        )),
        ["`f` must return a value of type `Int` on every path"]
    );
}

#[test]
fn match_options_are_checked_when_the_value_has_an_error() {
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            fn f() {{
                match missing {{
                    Shape.circle.new(let radius) => {{
                        let x: Bool = 1
                    }}
                }}
            }}
            "
        )),
        [
            "`missing` is not declared",
            "cannot assign `Int` to `x`, which has type `Bool`",
        ]
    );
}

#[test]
fn never_cannot_be_created() {
    // It's from the standard library, and a `match` on it needs no
    // options, since it doesn't have any.
    let src = "
        fn absurd(_ never: Never) -> Int {
            match never {}
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    assert_eq!(
        messages_top(
            "
            let a = Never.anything
            let b = Never.anything(1)
            impl Never {
                static fn new() -> Never {
                    return Self {}
                }
            }
            "
        ),
        [
            "`Never` has no option or static function `anything`",
            "`Never` has no option or static function `anything`",
            "`Never` is a choice, so it can only be created from one of its options",
        ]
    );
}

#[test]
fn aliases_are_interchangeable_with_their_types() {
    let src = "
        alias ID = Int
        let a: ID = 1
        let b: Int = a
        let c: ID = b + a

        fn next(after id: ID) -> Int {
            return id + 1
        }

        // An `impl` of an alias is an `impl` of its type.
        impl ID {
            static fn first() -> ID {
                return 0
            }

            fn doubled() -> Int {
                return self * 2
            }
        }

        let d: ID = Int.first()
        let e: Int = ID.first().doubled() + next(after: 3)
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn errors_name_types_as_written() {
    // A type found through an alias is named after the alias.
    assert_eq!(
        messages_top("alias ID = Int\nlet a: ID = true\nlet b: IntS64 = true"),
        [
            "cannot assign `Bool` to `a`, which has type `ID`",
            "cannot assign `Bool` to `b`, which has type `IntS64`",
        ]
    );
}

#[test]
fn aliases_can_be_used_in_any_order() {
    assert_eq!(
        check_files(&[
            (
                "/main",
                "
                use /shapes
                let origin: Origin = Spot.at(x: 0)
                alias Origin = Location
                alias Location = shapes::Spot
                ",
            ),
            (
                "/shapes",
                "
                alias Spot = Point
                group Point {
                    x: Int
                }
                impl Spot {
                    static fn at(x: Int) -> Point {
                        return Self { x: x }
                    }
                }
                ",
            ),
        ]),
        Ok(())
    );
}

#[test]
fn aliases_of_choices_have_their_options() {
    let src = format!(
        "
        {SHAPE}
        alias Figure = Shape
        fn size(of figure: Figure) -> Int {{
            match figure {{
                Figure.circle.new(let radius) => {{
                    return radius
                }}
                Shape.empty.new(()) => {{
                    return 0
                }}
                Figure.nothing.new(()) => {{
                    return 0
                }}
            }}
        }}
        let a = size(of: Figure.circle.new(2))
        let b = size(of: Shape.empty.new(()))
        "
    );
    assert_eq!(check_top(&src), Ok(()));
    assert_eq!(
        messages_top(&format!(
            "
            {SHAPE}
            alias Figure = Shape
            fn f(figure: Figure) {{
                match figure {{
                    Figure.circle.new(_) => {{}}
                    Shape.circle.new(_) => {{}}
                    Shape.empty.new(()) => {{}}
                    Shape.nothing.new(()) => {{}}
                }}
            }}
            "
        )),
        [
            "pattern `Shape.circle.new(_)` can't be reached, since the patterns before it match everything it does"
        ]
    );
}

#[test]
fn aliases_inside_functions() {
    let src = "
        fn f() -> Bool {
            alias Flag = Bool
            let flag: Flag = true
            fn invert(_ flag: Flag) -> Flag {
                return !flag
            }
            return invert(flag)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    // Like other names in functions, they're only visible after they're
    // declared, and only in their own block.
    assert_eq!(
        messages_top(
            "
            fn f() {
                let a: Early = 1
                alias Early = Int
                if true {
                    alias Inner = Int
                }
                let b: Inner = 1
            }
            "
        ),
        ["unknown type `Early`", "unknown type `Inner`"]
    );
}

#[test]
fn rejects_cyclic_aliases() {
    assert_eq!(
        check_top("alias A = B\nalias B = C\nalias C = A\nalias D = D\nlet x: A = 1"),
        Err(vec![
            CheckError::CyclicAlias("A".to_string()),
            CheckError::CyclicAlias("D".to_string()),
        ])
    );
    assert_eq!(messages_top("alias A = A"), ["`A` is an alias of itself"]);
}

#[test]
fn aliases_must_be_of_types() {
    // Uses of an alias whose type is unknown don't cause more errors.
    assert_eq!(
        messages_top(
            "
            alias A = Missing
            fn f(a: A) -> A {
                let value = 1
                alias B = value
                let b: B = a
                return A.anything()
            }
            "
        ),
        ["unknown type `Missing`", "`value` is not a type"]
    );
}

#[test]
fn aliases_share_names_with_other_declarations() {
    assert_eq!(
        check_top("group Point {}\nalias Point = Int"),
        Err(vec![CheckError::Redeclared("Point".to_string())])
    );
    // A file's own names come before the standard library's.
    assert_eq!(check_top("alias Int = Bool\nlet flag: Int = true"), Ok(()));
}

#[test]
fn accepts_every_integer_type() {
    let src = "
        let a: IntU8 = 255
        let b: IntU16 = 65535
        let c: IntU32 = 4294967295
        let d: IntU64 = 18446744073709551615
        let e: IntS8 = -128
        let f: IntS16 = 32767
        let g: IntS32 = -2147483648
        let h: IntS64 = -9223372036854775808
        // Pointers are 64 bits wide, so `IntU` and `IntS` are too.
        let i: IntU = 18446744073709551615
        let j: IntS = -9223372036854775808
        // `Int` is `IntS`, so they can be used in place of each other.
        let k: Int = j
        let l: IntS = k
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn pointer_sized_integers_are_their_own_types() {
    // Even where they're as wide as `IntS64` and `IntU64`, they can't be used
    // in place of them, so the same code checks on every computer.
    assert_eq!(
        messages_top(
            "
            let a: IntS64 = 1
            let b: Int = a
            let c: IntU = 1
            let d: IntU64 = c
            "
        ),
        [
            "cannot assign `IntS64` to `b`, which has type `Int`",
            "cannot assign `IntU` to `d`, which has type `IntU64`",
        ]
    );
}

#[test]
fn pointer_sized_integers_are_as_wide_as_pointers() {
    let src = |int: &str, value: &str| format!("let x: {int} = {value}");
    let checks =
        |src: &str, pointer_width| check(&parsed_files(&[("/main", src)]), pointer_width).is_ok();
    for (int, max, too_big) in [
        ("IntU", "4294967295", "4294967296"),
        ("IntS", "2147483647", "2147483648"),
    ] {
        assert!(checks(&src(int, max), ir::IntWidth::Bits32), "{int}");
        assert!(!checks(&src(int, too_big), ir::IntWidth::Bits32), "{int}");
    }
    assert!(checks(
        &src("Int", "9223372036854775807"),
        ir::IntWidth::Bits64
    ));
    assert!(!checks(
        &src("Int", "9223372036854775807"),
        ir::IntWidth::Bits32
    ));
    assert!(checks(
        &src("IntU", "18446744073709551615"),
        ir::IntWidth::Bits64
    ));
}

#[test]
fn literals_take_their_type_from_where_theyre_used() {
    let src = "
        group Pixel {
            red: IntU8
        }

        impl Pixel {
            static fn new(red: IntU8) -> Pixel {
                return Self { red: 200 }
            }

            fn brighter(by amount: IntU8) -> IntU8 {
                return self.red + amount
            }
        }

        choice Level {
            exact: IntU8
            none: Unit
        }

        fn half(of byte: IntU8) -> IntU8 {
            return byte.idiv(2)
        }

        fn f() -> IntU8 {
            var byte: IntU8 = 250
            byte = 255
            let level = Level.exact.new(255)
            let pixel = Pixel.new(red: 255)
            let sum: IntU8 = half(of: 255) + pixel.brighter(by: 1)
            // The other operand gives the type, even when it's second,
            // and even through other literals.
            let a = byte + 1
            let b = 1 + byte
            let c = (1 + 2) * byte
            let d: Bool = 255 == byte
            let small: IntS8 = -(1 + 2) * -4
            return a + b + c
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn literals_without_a_type_are_ints() {
    assert_eq!(
        messages_top("let a = 5\nlet b: IntU8 = a\nlet c: Bool = 1"),
        [
            "cannot assign `Int` to `b`, which has type `IntU8`",
            "cannot assign `Int` to `c`, which has type `Bool`",
        ]
    );
}

#[test]
fn rejects_literals_that_dont_fit() {
    assert_eq!(
        messages_top(
            "
            fn byte(_ value: IntU8) {}
            fn f() {
                let a: IntU8 = 256
                let b: IntU8 = -1
                let c: IntS8 = 128
                let d: IntS8 = -129
                let e = 9223372036854775808
                let g: IntU64 = 18446744073709551615
                byte(300)
            }
            "
        ),
        [
            "`256` doesn't fit in `IntU8`, which holds `0` to `255`",
            "`-1` doesn't fit in `IntU8`, which holds `0` to `255`",
            "`128` doesn't fit in `IntS8`, which holds `-128` to `127`",
            "`-129` doesn't fit in `IntS8`, which holds `-128` to `127`",
            "`9223372036854775808` doesn't fit in `Int`, which holds `-9223372036854775808` to `9223372036854775807`",
            "`300` doesn't fit in `IntU8`, which holds `0` to `255`",
        ]
    );
}

#[test]
fn rejects_mixing_integer_types() {
    assert_eq!(
        messages_top(
            "
            fn f(small: IntU8, big: IntS64) {
                let a = small + big
                let b = big * small
                let c = small == big
                let d: IntU16 = small
                let e: Int = small + 1
                let f = big >= small
            }
            "
        ),
        [
            "operator `+` expects `IntU8`, found `IntS64`",
            "operator `*` expects `IntS64`, found `IntU8`",
            "operator `==` expects `IntU8`, found `IntS64`",
            "cannot assign `IntU8` to `d`, which has type `IntU16`",
            "cannot assign `IntU8` to `e`, which has type `Int`",
            "operator `>=` expects `IntS64`, found `IntU8`",
        ]
    );
}

#[test]
fn only_signed_integers_can_be_negated() {
    assert_eq!(
        messages_top(
            "
            fn f(byte: IntU8, small: IntS8) {
                let a = -small
                let b = 0 - byte
                let c = -byte
            }
            "
        ),
        ["operator `-` expects a type that implements `Negate`, found `IntU8`"]
    );
}

/// Atom source declaring `Token`, a group that isn't `Copy`, along with
/// `Slot`, a choice that isn't `Copy` because it can hold one, and `take`,
/// which consumes one.
const TOKENS: &str = "
    group Token {
        id: Int
    }

    impl Token with ~Copy {}

    impl Token {
        static fn new() -> Self {
            return Self { id: 1 }
        }

        consuming fn spend() -> Int {
            return self.id
        }
    }

    choice Slot {
        full: Token
        empty
    }

    fn take(_ token: consuming Token) {}
";

/// Checks `src` as the body of a function, after `TOKENS`.
fn check_tokens(src: &str) -> Result<(), Vec<CheckError>> {
    check_top(&format!("{TOKENS}\nfn body() {{\n{src}\n}}"))
}

/// The messages of the errors from checking `src` as the body of a
/// function, after `TOKENS`.
fn messages_tokens(src: &str) -> Vec<String> {
    messages_top(&format!("{TOKENS}\nfn body() {{\n{src}\n}}"))
}

/// The source that each error from checking `src` as the body of a function,
/// after `TOKENS`, points at.
fn pointed_at_tokens(src: &str) -> Vec<String> {
    let src = format!("{TOKENS}\nfn body() {{\n{src}\n}}");
    pointed_at_top(&src)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// The error for using `name` after `by` consumed it, `when` it did.
fn used_after_consumed(name: &str, by: &str, when: Consumption) -> CheckError {
    CheckError::UsedAfterConsumed {
        name: name.to_string(),
        by: by.to_string(),
        when,
    }
}

#[test]
fn consuming_fns_consume_what_they_are_called_on() {
    let src = "
        let a = List<Int>.new()
        let b = a.clone().append(3)
        let c = a.isEmpty()
        let d = a.append(3)
        let e = a.isEmpty()
        ";
    assert_eq!(
        check_body(src),
        Err(vec![used_after_consumed(
            "a",
            "`List<Int>.append`",
            Consumption::Always
        )])
    );
    assert_eq!(pointed_at_body(src), ["a"]);
    assert_eq!(
        messages(src),
        ["cannot use `a` because it was consumed by `List<Int>.append`"]
    );
}

#[test]
fn values_that_are_not_copy_are_consumed_by_anything_that_takes_them() {
    let used = |by| Err(vec![used_after_consumed("a", by, Consumption::Always)]);
    let consumed_by = |taken: &str| format!("let a = Token.new()\n{taken}\nlet again = a.id");
    assert_eq!(check_tokens(&consumed_by("let b = a")), used("`let b`"));
    assert_eq!(check_tokens(&consumed_by("var b = a")), used("`var b`"));
    assert_eq!(
        check_tokens(&consumed_by("var b = Token.new()\nb = a")),
        used("assigning to `b`")
    );
    assert_eq!(check_tokens(&consumed_by("take(a)")), used("`take`"));
    assert_eq!(
        check_tokens(&consumed_by("a.spend()")),
        used("`Token.spend`")
    );
    assert_eq!(
        check_tokens(&consumed_by("let pair = (a, 1)")),
        used("building a tuple")
    );
    assert_eq!(
        check_tokens(&consumed_by("let slot = Slot.full.new(a)")),
        used("`ChoiceOption<Slot, Token>.new`")
    );
    // Only a function's code can construct its group, and `return` ends it.
    let src = "
        group Holder {
            token: Token
        }

        impl Holder {
            static fn holding(_ token: consuming Token) -> Self {
                let holder = Self { token: token }
                let again = token.id
                return holder
            }

            consuming fn release() -> Token {
                let token = self.token
                return token
                let again = token.id
            }
        }
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![
            used_after_consumed("token", "constructing `Holder`", Consumption::Always),
            used_after_consumed("token", "`return`", Consumption::Always),
        ])
    );
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}"))[0],
        "cannot use `token` because it was consumed by constructing `Holder`"
    );
}

#[test]
fn copyable_values_are_copied_rather_than_consumed() {
    let src = "
        group Point {
            x: Int
        }

        impl Point {
            static fn new() -> Self {
                return Self { x: 1 }
            }

            consuming fn spend() -> Int {
                return self.x
            }
        }

        fn keep(_ point: consuming Point) {}

        fn body(point: Point) -> Point {
            let p = Point.new()
            let a = p.spend()
            keep(p)
            let b = p
            let c = (p, p)
            keep(point)
            return point
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn borrowed_values_cannot_be_consumed() {
    let borrowed = |name: &str, borrowed| CheckError::ConsumedBorrowed {
        name: name.to_string(),
        borrowed,
    };
    // A parameter is borrowed unless it's `consuming`, but can still be
    // used.
    let src = "
        fn keep(_ token: Token) {
            let id = token.id
            take(token)
        }

        fn keepConsumed(_ token: consuming Token) -> Token {
            return token
        }
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![borrowed("token", Borrowed::Parameter)])
    );
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        [
            "cannot consume `token` because it's a parameter, which is borrowed unless it's \
          declared `consuming`"
        ]
    );
    // So is `self`, unless the method is a `consuming fn`.
    let src = "
        group Wallet {
            token: Token
        }

        impl Wallet {
            fn borrowed() {
                let id = self.spend()
            }

            consuming fn spend() -> Int {
                return self.token.id
            }

            consuming fn given() -> Self {
                return self
            }
        }
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![borrowed("self", Borrowed::SelfValue)])
    );
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        ["cannot consume `self` because it's borrowed in a method that isn't a `consuming fn`"]
    );
    // A pattern's bindings from a borrowed value are borrowed too.
    let src = "
        fn first(of slot: Slot) -> Int {
            match slot {
                .full.new(let token) => {
                    take(token)
                    return token.id
                }
                .empty.new(_) => {
                    return 0
                }
            }
        }
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![borrowed("token", Borrowed::Part)])
    );
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        ["cannot consume `token` because it's part of a borrowed value"]
    );
    // Top-level values can be used in any order, so they're only borrowed.
    let src = "
        let shared = Token.new()
        let id = shared.id
        let taken = shared
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![borrowed("shared", Borrowed::TopLevel)])
    );
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        ["cannot consume the top-level value `shared`, since top-level values are only borrowed"]
    );
}

#[test]
fn consuming_part_of_a_value_takes_only_that_part() {
    let pair = "
        group Pair {
            left: Token
            right: Token
        }

        impl Pair {
            static fn new() -> Self {
                return Self { left: Token.new(), right: Token.new() }
            }
        }
        ";
    let src = |body: &str| {
        format!("{TOKENS}{pair}\nfn look(at pair: Pair) {{}}\nfn body() {{\n{body}\n}}")
    };
    // Reading a field that's `Copy` only borrows it, and taking one field
    // leaves the other.
    let body = "
        let pair = Pair.new()
        let id = pair.left.id + pair.right.id
        take(pair.left)
        let other = pair.right.id
        take(pair.right)
        ";
    assert_eq!(check_top(&src(body)), Ok(()));
    // But neither all of it nor what was taken can be used afterwards.
    let body = "
        let pair = Pair.new()
        take(pair.left)
        look(at: pair)
        take(pair.left)
        let id = pair.left.id
        ";
    assert_eq!(
        pointed_at_top(&src(body)),
        ["pair", "pair.left", "pair.left.id"]
    );
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `pair` because `pair.left`, which is part of it, was consumed by `take`",
            "cannot use `pair.left` because it was consumed by `take`",
            "cannot use `pair.left.id` because it's part of `pair.left`, which was consumed by \
             `take`",
        ]
    );
}

#[test]
fn lets_borrow_what_their_values_are_part_of_until_they_are_consumed() {
    let pair = "
        group Pair {
            left: Token
            right: Token
        }

        impl Pair {
            static fn new() -> Self {
                return Self { left: Token.new(), right: Token.new() }
            }
        }
        ";
    let src = |body: &str| {
        format!("{TOKENS}{pair}\nfn look(at token: Token) {{}}\nfn body() {{\n{body}\n}}")
    };
    // Each is part of `pair`, which can still be used, so they only borrow it.
    let body = "
        let pair = Pair.new()
        let left = pair.left
        let right = pair.right
        let id = left.id + right.id + pair.left.id
        let again = pair
        ";
    assert_eq!(check_top(&src(body)), Ok(()));
    // Consuming one takes it out of `pair`, leaving the other, but not all
    // of `pair`.
    let body = "
        let pair = Pair.new()
        let left = pair.left
        let right = pair.right
        take(left)
        let id = right.id
        look(at: right)
        take(right)
        ";
    assert_eq!(check_top(&src(body)), Ok(()));
    let body = "
        let pair = Pair.new()
        let left = pair.left
        take(left)
        look(at: left)
        look(at: pair.left)
        let again = pair
        ";
    assert_eq!(
        check_top(&src(body)),
        Err(vec![
            used_after_consumed("left", "`take`", Consumption::Always),
            CheckError::UsedAfterPartConsumed {
                name: "pair.left".to_string(),
                part: "left".to_string(),
                by: "`take`".to_string(),
                when: Consumption::Always,
                overlap: Overlap::Same,
            },
            CheckError::UsedAfterPartConsumed {
                name: "pair".to_string(),
                part: "left".to_string(),
                by: "`take`".to_string(),
                when: Consumption::Always,
                overlap: Overlap::Holds,
            },
        ])
    );
    assert_eq!(
        messages_top(&src(body))[2],
        "cannot use `pair` because `left`, which is part of it, was consumed by `take`"
    );
    // Nor can they once `pair` is consumed, or given a new value.
    let body = "
        var pair = Pair.new()
        let left = pair.left
        let right = pair.right
        let ready = true
        if ready {
            take(pair.left)
        }
        look(at: left)
        pair = Pair.new()
        look(at: right)
        let id = left.id + right.id
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `left` because `pair.left`, which is the same value, might have been \
             consumed by `take`",
            "cannot use `right` because it's part of `pair`, which was given a new value",
        ]
    );
    // A `var` can be changed, so it takes what it's given. So does a `let`
    // of a whole local.
    let body = "
        let pair = Pair.new()
        var left = pair.left
        let right = pair.right
        let again = pair.left
        ";
    assert_eq!(
        check_top(&src(body)),
        Err(vec![used_after_consumed(
            "pair.left",
            "`var left`",
            Consumption::Always
        )])
    );
    let body = "
        let pair = Pair.new()
        let left = pair.left
        let owned = left
        let id = pair.right.id
        let other = pair.left.id
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `pair.left.id` because it's part of `left`, which was consumed by \
             `let owned`"
        ]
    );
    // A call can't consume part of what it borrows, but it can consume a
    // part of it that doesn't overlap.
    let body = "
        let pair = Pair.new()
        let left = pair.left
        both(left, and: pair.left)
        ";
    let both = "fn both(_ token: Token, and other: consuming Token) {}";
    assert_eq!(
        check_top(&format!("{}\n{both}", src(body))),
        Err(vec![CheckError::ConsumedWhileLent("pair.left".to_string())])
    );
    let body = "
        let pair = Pair.new()
        both(pair.left, and: pair.right)
        ";
    assert_eq!(check_top(&format!("{}\n{both}", src(body))), Ok(()));
    // Using one in a loop after a run consumed what it's part of uses it
    // after that, unless it only copies what it holds out of it.
    let body = "
        let pair = Pair.new()
        let left = pair.left
        loop {
            let id = left.id
            look(at: left)
            take(pair.left)
        }
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `left` because `pair.left`, which is the same value, was consumed by \
             `take` in an earlier run of the loop"
        ]
    );
    assert_eq!(pointed_at_top(&src(body)), ["left"]);
}

#[test]
fn parts_keep_copies_of_their_fields_once_their_whole_is_gone() {
    let src = |body: &str| {
        format!(
            "
            {TOKENS}
            group Pair {{
                left: Token
                right: Token
            }}

            impl Pair {{
                static fn new() -> Self {{
                    return Self {{ left: Token.new(), right: Token.new() }}
                }}
            }}

            group Pairs {{
                first: Pair
                second: Pair
            }}

            impl Pairs {{
                static fn new() -> Self {{
                    return Self {{ first: Pair.new(), second: Pair.new() }}
                }}
            }}

            fn body() {{
                {body}
            }}
            "
        )
    };
    // A part holds its fields itself, so reading the `Copy` ones only reads
    // the part, even through fields that aren't `Copy`, and in a loop.
    let body = "
        var pairs = Pairs.new()
        let first = pairs.first
        take(pairs.second.left)
        let id = first.left.id + (first).right.id
        pairs = Pairs.new()
        loop {
            let again = first.left.id
            take(pairs.second.right)
            pairs = Pairs.new()
        }
        ";
    assert_eq!(check_top(&src(body)), Ok(()));
    // But not once the part itself has been consumed, or the part of it
    // read.
    let body = "
        let pairs = Pairs.new()
        let first = pairs.first
        take(first.left)
        let id = first.right.id
        let gone = first.left.id
        let pair = pairs.second
        let owned = pair
        let other = pair.left.id
        ";
    assert_eq!(
        check_top(&src(body)),
        Err(vec![
            CheckError::UsedAfterWholeConsumed {
                name: "first.left.id".to_string(),
                whole: "first.left".to_string(),
                by: Some("`take`".to_string()),
                when: Consumption::Always,
            },
            used_after_consumed("pair", "`let owned`", Consumption::Always),
        ])
    );
    let body = "
        let pairs = Pairs.new()
        let first = pairs.first
        loop {
            let id = first.right.id
            take(first.left)
        }
        ";
    assert_eq!(
        messages_top(&src(body)),
        ["cannot use `first.left` because it was consumed by `take` in an earlier run of the loop"]
    );
    assert_eq!(pointed_at_top(&src(body)), ["first.left"]);
    // Nor a local that was consumed itself.
    let body = "
        let pair = Pair.new()
        let owned = pair
        let id = pair.right.id
        ";
    assert_eq!(
        check_top(&src(body)),
        Err(vec![used_after_consumed(
            "pair",
            "`let owned`",
            Consumption::Always
        )])
    );
}

#[test]
fn patterns_bind_parts_of_what_they_match() {
    // Binding part of a value only borrows it, until what's bound is
    // consumed.
    let src = "
        let slot = Slot.full.new(Token.new())
        match slot {
            .full.new(let token) => {
                let id = token.id
            }
            .empty.new(_) => {}
        }
        let again = slot
        ";
    assert_eq!(check_tokens(src), Ok(()));
    let src = "
        let slot = Slot.full.new(Token.new())
        match slot {
            .full.new(let token) => {
                take(token)
            }
            .empty.new(_) => {}
        }
        let again = slot
        ";
    assert_eq!(
        messages_tokens(src),
        [
            "cannot use `slot` because `token`, which is part of it, might have been consumed by \
          `take`"
        ]
    );
    // Patterns that only bind `Copy` values only borrow it.
    let src = "
        let slot = Slot.full.new(Token.new())
        match slot {
            .full.new(_) => {}
            .empty.new(_) => {}
        }
        if slot => .full.new(_) {}
        let again = slot
        ";
    assert_eq!(check_tokens(src), Ok(()));
    // An `if`'s pattern only matched in its first block.
    let src = "
        let slot = Slot.full.new(Token.new())
        if slot => .full.new(let token) {
            take(token)
        } else {
            let fine = slot
        }
        ";
    assert_eq!(check_tokens(src), Ok(()));
    // A `require`'s pattern matched after it.
    let src = "
        let slot = Slot.full.new(Token.new())
        require slot => .full.new(let token) else {
            let fine = slot
            return
        }
        take(token)
        let again = slot
        ";
    assert_eq!(
        messages_tokens(src),
        ["cannot use `slot` because `token`, which is part of it, was consumed by `take`"]
    );
    // A pattern's bindings don't overlap, so consuming one leaves the others,
    // even while a call borrows them, and the rest of what they're part of.
    let src = "
        let pair = (left: Token.new(), right: Token.new())
        (left: let left, right: let right) = pair
        let id = pair.left.id
        both(left, and: right)
        let other = pair.left.id
        take(left)
        let again = pair.left
        ";
    let src = &format!("{src}\n}}\nfn both(_ token: Token, and other: consuming Token) {{");
    assert_eq!(
        messages_tokens(src),
        ["cannot use `pair.left` because `left`, which is the same value, was consumed by `take`"]
    );
}

#[test]
fn var_patterns_take_what_they_bind() {
    // A `var` can be given a new value, so it takes what it binds out of
    // what it matches, rather than borrowing it like a `let`.
    let src = "
        let slot = Slot.full.new(Token.new())
        match slot {
            .full.new(var token) => {
                token = Token.new()
                take(token)
            }
            .empty.new(_) => {}
        }
        let again = slot
        ";
    assert_eq!(
        messages_tokens(src),
        [
            "cannot use `slot` because `token`, which is part of it, might have been consumed by \
          `var token`"
        ]
    );
    let src = "
        let pair = (left: Token.new(), right: Token.new())
        (left: var left, right: let right) = pair
        left = Token.new()
        let id = pair.right.id
        let again = pair.left
        ";
    assert_eq!(
        messages_tokens(src),
        [
            "cannot use `pair.left` because `left`, which is the same value, was consumed by `var left`"
        ]
    );
    // Binding all of a local consumes it.
    let src = "
        let token = Token.new()
        match token {
            var held => {}
        }
        let again = token
        ";
    assert_eq!(
        messages_tokens(src),
        ["cannot use `token` because it was consumed by `var held`"]
    );
    // What's borrowed can't be taken, so it's only borrowed.
    let src = "
        fn f(slot: Slot) {
            if slot => .full.new(var token) {
                let id = token.id
                take(token)
            }
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        ["cannot consume `token` because it's part of a borrowed value"]
    );
    // A `Copy` value is copied, and a new value is the `var`'s already.
    let src = "
        let slot = Slot.full.new(Token.new())
        if slot => .full.new(var token) {
            take(token)
        }
        require Slot.full.new(Token.new()) => .full.new(var token) else {
            return
        }
        token = Token.new()
        let point = (x: 1, y: 2)
        (x: var x, y: _) = point
        x = 3
        let again = point
        ";
    assert_eq!(messages_tokens(src), Vec::<String>::new());
}

#[test]
fn values_consumed_on_some_paths_might_have_been_consumed() {
    let src = "
        let a = Token.new()
        let ready = true
        if ready {
            take(a)
        }
        let again = a
        ";
    assert_eq!(
        check_tokens(src),
        Err(vec![used_after_consumed(
            "a",
            "`take`",
            Consumption::Sometimes
        )])
    );
    assert_eq!(pointed_at_tokens(src), ["a"]);
    assert_eq!(
        check_top(&format!("{TOKENS}\nfn body() {{\n{src}\n}}"))
            .unwrap_err()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["cannot use `a` because it might have been consumed by `take`"]
    );
    // Paths that never finish don't reach the code after them, and a `var`
    // can be used again once it's given a new value on every path.
    let src = "
        var a = Token.new()
        let ready = true
        if ready {
            take(a)
            return
        }
        let b = a
        if ready {
            a = Token.new()
        } else {
            a = Token.new()
        }
        if ready {
            take(a)
        } else {
            a.spend()
        }
        a = Token.new()
        let c = a
        ";
    assert_eq!(check_tokens(src), Ok(()));
}

#[test]
fn loops_cannot_consume_values_from_outside_them_without_replacing_them() {
    let earlier = |by| Err(vec![used_after_consumed("a", by, Consumption::EarlierRun)]);
    let src = "
        let a = Token.new()
        loop {
            take(a)
        }
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
    assert_eq!(pointed_at_tokens(src), ["a"]);
    assert_eq!(
        check_top(&format!("{TOKENS}\nfn body() {{\n{src}\n}}"))
            .unwrap_err()
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["cannot use `a` because it was consumed by `take` in an earlier run of the loop"]
    );
    // A run that consumes it can't be followed by another.
    let src = "
        let a = Token.new()
        let ready = true
        loop {
            take(a)
            if ready {
                break
            }
        }
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
    let src = "
        let a = Token.new()
        loop {
            take(a)
            continue
        }
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
    // An outer loop runs inner loops again.
    let src = "
        let a = Token.new()
        loop {
            inner: loop {
                take(a)
                break inner
            }
        }
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
    // A `var` needs a new value on every path before the loop runs again.
    let src = "
        var a = Token.new()
        let ready = true
        loop {
            take(a)
            if ready {
                a = Token.new()
            }
        }
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
    // Values declared in the loop, and ones given new values before the
    // next run or not used again, are fine.
    let src = "
        var a = Token.new()
        let b = Token.new()
        loop {
            take(a)
            a = Token.new()
            let c = Token.new()
            take(c)
        }
        loop {
            take(b)
            break
        }
        ";
    assert_eq!(check_tokens(src), Ok(()));
    // A `break` before a value is given a new value can leave the loop
    // after a run that consumed it, even when it leaves a loop around it.
    let src = "
        var a = Token.new()
        let ready = true
        loop {
            require ready else {
                break
            }
            a = Token.new()
            take(a)
        }
        let again = a
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
    let src = "
        var a = Token.new()
        let ready = true
        outer: loop {
            inner: loop {
                require ready else {
                    break outer
                }
                a = Token.new()
                take(a)
            }
        }
        let again = a
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
    // And so can a `continue` that starts a loop around it again.
    let src = "
        var a = Token.new()
        let ready = true
        outer: loop {
            let b = a
            a = Token.new()
            inner: loop {
                require ready else {
                    continue outer
                }
                a = Token.new()
                take(a)
            }
        }
        ";
    assert_eq!(check_tokens(src), earlier("`take`"));
}

#[test]
fn consuming_fns_consume_their_receiver_after_their_arguments() {
    assert_eq!(
        check_body("let a = List<IntU>.new()\nlet b = a.append(a.count)"),
        Ok(())
    );
    // The receiver must still be there when it's called.
    let src = "
        let a = List<IntU>.new()
        let b = a.append(a.append(1).count)
        ";
    assert_eq!(
        check_body(src),
        Err(vec![used_after_consumed(
            "a",
            "`List<IntU>.append`",
            Consumption::Always
        )])
    );
    assert_eq!(pointed_at_body(src), ["a"]);
    // Other values are consumed as soon as they're evaluated.
    let src = "
        fn both(_ token: consuming Token, and id: Int) {}

        fn body() {
            let a = Token.new()
            both(a, and: a.id)
        }
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![used_after_consumed(
            "a",
            "`both`",
            Consumption::Always
        )])
    );
}

#[test]
fn trying_overloads_consumes_nothing() {
    let src = "
        group Bank {
            total: Int
        }

        impl Bank {
            static fn new() -> Self {
                return Self { total: 0 }
            }

            fn deposit(_ token: consuming Token) -> Int {
                return token.id
            }

            fn deposit(_ amount: Int) -> Int {
                return amount
            }
        }

        fn body() {
            let bank = Bank.new()
            let a = Token.new()
            let id = bank.deposit(a)
            let again = a
        }
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![used_after_consumed(
            "a",
            "`Bank.deposit`",
            Consumption::Always
        )])
    );
}

#[test]
fn generic_arguments_need_not_be_copy() {
    // Generic code can't copy its parameters' values unless it constrains
    // them to `Copy`, so any type can be an argument, including ones worked
    // out from a call, and types holding them.
    let src = "
        group Early {
            lists: Option<Later>
        }

        group Later {
            numbers: List<Int>
        }

        fn body() {
            let lists = List<List<Int>>.new()
            let some = Option.some.new(List<Int>.new())
            let none: Option<List<Int>> = .none.new()
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    // A function that only returns one can be used as a value, but not one
    // that takes one, since an `Fn` only borrows its arguments.
    assert_eq!(check_tokens("let make = Token.new"), Ok(()));
    assert_eq!(pointed_at_tokens("let eat = take"), ["take"]);
    assert_eq!(
        messages_top(&format!("{TOKENS}\nlet eat = take")),
        [
            "a function used as a value can only have `Copy` parameters, since an `Fn`'s `call` \
             borrows its arguments, but its parameters are `(_: Token)`"
        ]
    );
}

#[test]
fn trait_fns_must_consume_what_their_trait_declares() {
    let src = "
        trait Spend {
            consuming fn spend(_ other: consuming Token)
        }

        group Coin {
            value: Int
        }

        impl Coin with ~Copy {}

        impl Coin with Spend {
            fn spend(_ other: consuming Token) {}
        }

        group Note {
            value: Int
        }

        impl Note with ~Copy {}

        impl Note with Spend {
            consuming fn spend(_ other: Token) {}
        }

        group Purse {
            value: Int
        }

        impl Purse with ~Copy {}

        impl Purse with Spend {
            consuming fn spend(_ other: consuming Token) {}
        }
        ";
    let mismatch = CheckError::TraitFnMismatch {
        trait_name: "Spend".to_string(),
        expected: "consuming fn spend(_ other: consuming Token)".to_string(),
    };
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![mismatch.clone(), mismatch])
    );
}

#[test]
fn calls_cannot_consume_what_they_borrow() {
    let lent = |name: &str| Err(vec![CheckError::ConsumedWhileLent(name.to_string())]);
    let src = |body: &str| {
        format!(
            "
            {TOKENS}
            fn both(_ token: Token, and other: consuming Token) {{}}

            fn give(_ token: consuming Token) -> Token {{
                return token
            }}

            impl Token {{
                fn absorb(_ other: consuming Token) {{}}

                consuming fn peek(at other: Token) {{}}
            }}

            // A type that isn't `Copy` can give a trait's alias its own type.
            impl Token with Equate {{
                fn isEqual(to rhs: Token) -> Bool {{
                    return self.id == rhs.id
                }}
            }}

            fn body() {{
                let a = Token.new()
                {body}
            }}
            "
        )
    };
    // The call would be given a borrowed value that it had also consumed.
    assert_eq!(check_top(&src("both(a, and: a)")), lent("a"));
    assert_eq!(pointed_at_top(&src("both(a, and: a)")), ["a"]);
    assert_eq!(
        messages_top(&src("both(a, and: a)")),
        ["cannot consume `a` because the call or tuple it's in also borrows it"]
    );
    assert_eq!(check_top(&src("both(a, and: give(a))")), lent("a"));
    assert_eq!(check_top(&src("a.absorb(a)")), lent("a"));
    assert_eq!(check_top(&src("a.peek(at: a)")), lent("a"));
    assert_eq!(check_top(&src("let same = a == give(a)")), lent("a"));
    // Once a call is made, it no longer borrows anything.
    let src = src("
        let other = Token.new()
        both(a, and: give(other))
        let same = a == a
        a.peek(at: Token.new())
    ");
    assert_eq!(check_top(&src), Ok(()));

    // A value called with `Call` is borrowed by its `call`, and so are its
    // arguments, since they're the elements of `input`.
    let src = "
        group Machine {
            id: Int
        }

        impl Machine with ~Copy {}

        impl Machine {
            static fn new() -> Self {
                return Self { id: 1 }
            }
        }

        impl Machine with Call {
            alias Input = (machine: Machine)

            fn call(input: Input) -> Int {
                return 1
            }
        }

        fn body() {
            let machine = Machine.new()
            let id = machine(machine: machine)
            let again = machine(machine: machine)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn generic_primitives_treat_their_parameters_as_not_copy() {
    // They can be given types that aren't `Copy`, so their `impl`s can't
    // copy values of their parameters' types.
    let src = "
        impl ChoiceOption {
            fn take(_ value: Self.Value) {
                value.drop()
            }
        }

        impl ChoiceTag {
            static fn twice(_ value: consuming Self.Base) -> (first: Self.Base, second: Self.Base) {
                return (first: value, second: value)
            }
        }
        ";
    assert_eq!(
        check_top(src),
        Err(vec![
            CheckError::ConsumedBorrowed {
                name: "value".to_string(),
                borrowed: Borrowed::Parameter,
            },
            used_after_consumed("value", "building a tuple", Consumption::Always),
        ])
    );
}

#[test]
fn aliases_are_only_copy_where_their_trait_constrains_them_to_be() {
    // Any type can give `Maker`'s `Item` a type that isn't `Copy`, so code
    // constrained to `Maker` can't copy its `Item`s, but code constrained to
    // `Stamper` can, since its `Item` must be `Copy`.
    let src = "
        trait Maker {
            alias Item

            fn make() -> Item

            fn spend(_ item: consuming Item) -> Int
        }

        trait Stamper where Item == some Copy {
            alias Item

            fn stamp() -> Item

            fn redeem(_ item: consuming Item) -> Int
        }

        group Factory {
            size: Int
        }

        impl Factory with Maker {
            alias Item = List<Int>

            fn make() -> List<Int> {
                return List<Int>.new()
            }

            fn spend(_ item: consuming List<Int>) -> Int {
                item.drop()
                return 1
            }
        }

        impl Factory with Stamper {
            fn stamp() -> List<Int> {
                return List<Int>.new()
            }

            fn redeem(_ item: consuming List<Int>) -> Int {
                return 1
            }
        }

        group Shelf<T> {
            maker: T
        }

        impl Shelf where Self.T == some Maker {
            fn twice() -> Int {
                let item = self.maker.make()
                return self.maker.spend(item) + self.maker.spend(item)
            }
        }

        impl Shelf where Self.T == some Stamper {
            fn stampTwice() -> Int {
                let item = self.maker.stamp()
                return self.maker.redeem(item) + self.maker.redeem(item)
            }
        }
        ";
    assert_eq!(pointed_at_top(src), ["Stamper", "item"]);
    assert_eq!(
        messages_top(src),
        [
            "`Factory` can only implement `Stamper` where `Item == some Copy`, but its `Item` is \
             `List<Int>`",
            "cannot use `item` because it was consumed by `T.spend`",
        ]
    );
}

#[test]
fn types_opt_out_of_copy_with_an_impl() {
    // Opting out can come before the type, and a generic type opts out every
    // type made from it.
    let src = "
        impl Stack with ~Copy {}

        group Stack<Element> {
            top: Element
        }

        impl Stack {
            static fn of(_ top: consuming Self.Element) -> Self {
                return Self { top: top }
            }
        }

        fn body() {
            let a = Stack.of(1)
            let b = a
            let c = a.top
        }
        ";
    assert_eq!(
        check_top(src),
        Err(vec![used_after_consumed(
            "a",
            "`let b`",
            Consumption::Always
        )])
    );
    // Whether a type is `Copy` is known before any `impl` is declared, even
    // one written before the type opts out.
    let src = "
        trait Maker where Item == some Copy {
            alias Item

            fn make() -> Item
        }

        group Factory {
            size: Int
        }

        impl Factory with Maker {
            alias Item = Coin

            fn make() -> Coin {
                return Coin.new()
            }
        }

        group Coin {
            value: Int
        }

        impl Coin {
            static fn new() -> Self {
                return Self { value: 1 }
            }
        }

        impl Coin with ~Copy {}
        ";
    assert_eq!(
        messages_top(src),
        [
            "`Factory` can only implement `Maker` where `Item == some Copy`, but its `Item` is \
             `Coin`"
        ]
    );
}

#[test]
fn only_copy_can_be_opted_out_of_and_not_implemented() {
    let src = "
        group Coin {
            value: Int
        }

        impl Coin with Copy {}

        impl Coin with ~Equate {}
        ";
    assert_eq!(
        check_top(src),
        Err(vec![
            CheckError::ImplementedCopy,
            CheckError::OptedOutOfTrait("Equate".to_string()),
        ])
    );
    assert_eq!(pointed_at_top(src), ["Copy", "Equate"]);
    assert_eq!(
        messages_top(src),
        [
            "`Copy` can't be implemented, since every type implements it unless it opts out, as \
             in `impl Name with ~Copy {}`",
            "only `Copy` can be opted out of, not `Equate`",
        ]
    );
}

#[test]
fn only_the_file_declaring_a_type_can_opt_it_out_of_copy() {
    // Otherwise, whether it's `Copy` would depend on which files are
    // checked, and the standard library couldn't copy its own types.
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use /other

                alias Money = other::Coin

                impl other::Coin with ~Copy {}

                impl Bool with ~Copy {}

                impl Money with ~Copy {}

                impl Unknown with ~Copy {}
                ",
            ),
            ("/other", "group Coin {}"),
        ]),
        [
            "/main: `other::Coin` can only opt out of `Copy` in the file declaring it",
            "/main: `Bool` can only opt out of `Copy` in the file declaring it",
            "/main: `Money` is an alias, so it can't opt out of `Copy`, but the type it's for \
             can, in the file declaring it",
            "/main: unknown type `Unknown`",
        ]
    );
}

#[test]
fn types_constrained_to_copy_can_be_copied() {
    // A generic type's parameters aren't `Copy` unless it or an `impl`
    // constrains them to it, in which case it's only for `Copy` arguments.
    let src = format!(
        "
        {TOKENS}
        choice Amount {{
            exact: Int
            unknown
        }}

        group Pair<T> where T == some Copy {{
            first: T
            second: T
        }}

        impl Pair {{
            static fn of(_ value: Self.T) -> Self {{
                return Self {{ first: value, second: value }}
            }}
        }}

        impl ChoiceOption where Self.Value == some Copy {{
            fn twice(_ value: Self.Value) -> (first: Self.Value, second: Self.Value) {{
                return (first: value, second: value)
            }}
        }}

        trait Maker {{
            alias Item

            fn make(from value: Item) -> Item
        }}

        impl ChoiceOption with Maker where Self.Value == some Copy {{
            fn make(from value: Self.Value) -> Self.Value {{
                return value
            }}
        }}

        impl ChoiceTag with Maker {{
            fn make(from value: Self.Base) -> Self.Base {{
                return value
            }}
        }}

        fn body() {{
            let numbers = Amount.exact.twice(1)
            let tokens = Slot.full.twice(Token.new())
            let pair = Pair.of(1)
            let tokenPair = Pair.of(Token.new())
        }}
        "
    );
    assert_eq!(
        pointed_at_top(&src),
        ["value", "Slot.full.twice(Token.new())", "Pair"]
    );
    assert_eq!(
        messages_top(&src),
        [
            "cannot return `value` because it's borrowed, and the trait this function \
             implements doesn't say that what it returns is",
            "`ChoiceOption<Slot, Token>` only has `twice` where `Self.Value == some Copy`, but \
             its `Value` is `Token`",
            "`Pair<Token>` can only be used where `T == some Copy`, but its `T` is `Token`",
        ]
    );
}

#[test]
fn arrays_take_their_type_from_their_elements() {
    let src = "
        let numbers = [1, 2, 3]
        let same: Array<Int, 3> = numbers
        let bytes: Array<IntU8, 2> = [1, 255]
        let byte: IntU8 = 4
        let more: Array<IntU8, 2> = [byte, 5]
        let options: Array<Option<Int>, 2> = [.none.new(), .some.new(1)]
        let nested: Array<Array<IntU8, 1>, 2> = [[1], [2]]
        let empty: Array<Bool, 0> = []
        let count: IntU = [true, false].count
        let first: Option<Int> = numbers.first()
        let changed: Array<Int, 3> = numbers.replace(at: 0, with: 4)!!
        ";
    assert_eq!(check_body(src), Ok(()));
    // They're types like any other, so they can be used anywhere.
    let src = "
        alias Row = Array<Int, 2>

        let origin: Row = [0, 0]

        group Point {
            position: Row
        }

        fn first(of row: Row) -> Int {
            return row.first()!!
        }

        impl Array where Self.Element == Int {
            fn isLong() -> Bool {
                return self.count > 10
            }
        }

        fn check(_ point: Point) -> Bool {
            return point.position.isLong() & [1].isLong() & first(of: [1, 2]) == 1
        }
        ";
    assert_eq!(check_top(src), Ok(()));
}

#[test]
fn array_elements_must_match_their_type() {
    let src = "
        let short: Array<Int, 3> = [1, 2]
        let wrong: Array<Int, 1> = [true]
        let mixed = [1, true, 2]
        let empty = []
        let list: List<Int> = [1]
        let big: Array<IntU8, 1> = [256]
        let unknown = [missing, 1]
        let element: Int = [1].first()
        ";
    assert_eq!(
        messages(src),
        [
            "cannot assign `Array<Int, 2>` to `short`, which has type `Array<Int, 3>`",
            "cannot assign `Array<Bool, 1>` to `wrong`, which has type `Array<Int, 1>`",
            "every element of an array must have the same type, but this is `Bool` and the first \
             is `Int`",
            "the type of the elements of `[]` can't be inferred here, so it must be given, as in \
             `let name: Array<Int, 0> = []`",
            "cannot assign `Array<Int, 1>` to `list`, which has type `List<Int>`",
            "`256` doesn't fit in `IntU8`, which holds `0` to `255`",
            "`missing` is not declared",
            "cannot assign `Option<Int>` to `element`, which has type `Int`",
        ]
    );
    assert_eq!(pointed_at_body("let mixed = [1, true, 2]"), ["true"]);
}

#[test]
fn array_elements_can_take_their_type_from_later_ones() {
    let functions = "
        fn last<T, let count: IntU>(of values: Array<Option<T>, count>) -> Option<T> {
            return .none.new()
        }

        fn take<T>(_ value: consuming T) {}
        ";
    let check = |body: &str| messages_top(&format!("{functions}\nfn f() {{\n{body}\n}}"));
    let src = "
        let byte: IntU8 = 1
        let some = Option.some.new(true)
        let bytes: Array<IntU8, 3> = [1, 255, byte]
        let taken = [2, 3 + 4, byte]
        let same: Array<IntU8, 3> = taken
        let options = [.none.new(), .some.new(false), some]
        let sameOptions: Array<Option<Bool>, 3> = options
        let nested = [[1, 2], [byte, 3]]
        let sameNested: Array<Array<IntU8, 2>, 2> = nested
        let pairs = [(1, .none.new()), (2, some)]
        // What's expected of them can say part of it.
        let given: Option<Int> = last(of: [.none.new(), .some.new(1)])
        let list: List<Option<List<Int>>> = List.new([.none.new(), .some.new(List.new([1]))])
        let inferred = List.new([.none.new(), some])
        let sameList: List<Option<Bool>> = inferred
        ";
    assert_eq!(check(src), [""; 0]);
    // They're still evaluated in order.
    let src = "
        let list = List.new([1])
        let lists = [.none.new(), Option.some.new(list)]
        let count = list.count
        let other = List.new([1])
        take(other)
        let more = [.none.new(), Option.some.new(other)]
        let mixed = [1, true]
        let unknown = [.none.new(), .some.new(1)]
        let missing = [1, missingName]
        ";
    let cannot_infer = |member: &str| {
        format!(
            "the type of `.{member}` can't be inferred here, so it must be given, as in \
             `Type.{member}`"
        )
    };
    assert_eq!(
        check(src),
        [
            "cannot use `list` because it was consumed by `Option.some.new`".to_string(),
            "cannot use `other` because it was consumed by `take`".to_string(),
            "every element of an array must have the same type, but this is `Bool` and the first \
             is `Int`"
                .to_string(),
            cannot_infer("none"),
            cannot_infer("some"),
            "`missingName` is not declared".to_string(),
        ]
    );
}

#[test]
fn arrays_can_only_be_written_with_square_brackets() {
    let src = "
        impl Array {
            static fn new() -> Self {
                return Self {}
            }
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "`Array<Element, count>` is a primitive, so it can only be created by the compiler, \
             such as with a literal"
        ]
    );
}

#[test]
fn array_lengths_are_limited() {
    let src = "
        group Row {
            cells: Array<Int, 512>
            flags: Array<Bool, 1>
        }

        group Rows<let count: IntU> {
            rows: Array<Array<Int, 100>, count>
        }

        fn fits(a: Array<Int, 1024>, b: Array<Row, 1>, c: Rows<10>, d: Array<Option<Row>, 1>) {}
        ";
    assert_eq!(check_top(src), Ok(()));
    let too_long = |count: &str| {
        format!(
            "an `Array` can have at most 1024 elements, including those of arrays inside it, not \
             {count}, but a `List` can have more"
        )
    };
    for (ty, count) in [
        ("Array<Int, 1025>", "1025"),
        ("Array<Int, 18446744073709551615>", "18446744073709551615"),
        ("Array<Row, 2>", "1026"),
        ("Array<Option<Row>, 2>", "1026"),
        ("Rows<11>", "1100"),
    ] {
        let src = format!("{src}\nfn f(_ value: {ty}) {{}}");
        assert_eq!(messages_top(&src), [too_long(count)]);
    }
    // One that's only made for a generic function's arguments is found too.
    let src = "
        impl Array {
            fn pairs() -> Int {
                let pairs: Option<Array<(_: Self, _: Self), 2>> = .none.new()
                return 1
            }
        }

        fn f(_ long: Array<Int, 300>) -> Int {
            return long.pairs()
        }
        ";
    assert_eq!(messages_top(src), [too_long("1200")]);
}

#[test]
fn array_elements_are_part_of_the_array() {
    // Like a list's, using an element only borrows the array, and replacing
    // one only ends its parts if it changes.
    let src = "
        let lists = [List<Int>.new(), List<Int>.new()]
        let inner = lists.first()!!
        let count = inner.count + lists.last()!!.count + lists.count
        match lists.replace(at: 0, with: List<Int>.new()) {
            .same.new((array: let same, replacing: _)) => {
                let first = inner.first()
            }
            .changed.new((array: let changed, replaced: let replaced)) => {
                let longer = replaced.append(1)
                let first = inner.first()
            }
        }
        ";
    assert_eq!(
        messages(src),
        [
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `Array<List<Int>, 2>.replace`"
        ]
    );
    let src = "
        let lists = [List<Int>.new()]
        let taken = lists.first()!!.append(1)
        ";
    assert_eq!(
        messages(src),
        [
            "cannot consume `lists.first()!!` because `Array<List<Int>, 1>.first` doesn't say \
             where in `lists` it is, so what's left of `lists` couldn't be dropped"
        ]
    );
}

#[test]
fn arrays_consume_their_elements() {
    let src = "
        let list = List<Int>.new()
        let lists = [list, List<Int>.new()]
        let count = list.count
        let moved = lists
        let more = lists.count
        ";
    assert_eq!(
        messages(src),
        [
            "cannot use `list` because it was consumed by building an array",
            "cannot use `lists` because it was consumed by `let moved`",
        ]
    );
    // One of `Copy` elements is `Copy`.
    let src = "
        let numbers = [1, 2]
        let copy = numbers
        let changed = numbers.replace(at: 0, with: 3)
        let count = numbers.count
        ";
    assert_eq!(check_body(src), Ok(()));
}

#[test]
fn arrays_only_borrow_what_cannot_be_consumed() {
    let src = "
        fn take(_ lists: consuming Array<List<Int>, 2>) {}

        fn both(a: List<Int>, b: List<Int>) -> Array<List<Int>, 2> {
            return [a, b]
        }

        fn f(a: List<Int>, b: consuming List<Int>) {
            let lists = both(a: a, b: b)
            let count = lists.first()!!.count + b.count
            take([a, b])
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "cannot consume `a` because it's a parameter, which is borrowed unless it's declared \
             `consuming`"
        ]
    );
}

#[test]
fn integer_generic_parameters_are_read_like_fields() {
    let src = "
        group Grid<let width: IntU, let height: IntU> {
            cells: Array<Array<Int, width>, height>
        }

        impl Grid {
            fn area() -> IntU {
                return self.width * self.height
            }
        }

        fn area(of grid: Grid<3, 2>) -> IntU {
            let widths: Array<IntU, 2> = [grid.width, grid.cells.first()!!.count]
            return grid.area() + widths.first()!!
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    // They can still be read once part of the value has been taken, but not
    // once all of it has.
    let src = "
        group Pair<let size: IntU> {
            left: Array<List<Int>, size>
            right: List<Int>
        }

        fn take(_ list: consuming List<Int>) {}
        fn takeAll(_ pair: consuming Pair<1>) {}

        fn f(_ pair: consuming Pair<1>) {
            take(pair.right)
            let size = pair.size
        }

        fn g(_ pair: consuming Pair<1>) {
            takeAll(pair)
            let size = pair.size
        }
        ";
    assert_eq!(
        messages_top(src),
        ["cannot use `pair` because it was consumed by `takeAll`"]
    );
}

#[test]
fn integer_generic_parameters_are_not_types() {
    let src = "
        group Sized<let size: IntU> {
            value: size
        }

        impl Sized {
            fn f() -> Self.size {
                return 1
            }
        }

        impl Sized where Self.size == some Copy {}
        ";
    let error = |name: &str| {
        format!(
            "`{name}` is an integer rather than a type, so it can only be given to a generic \
             type, as in `Array<Int, {name}>`"
        )
    };
    assert_eq!(
        messages_top(src),
        [error("size"), error("Self.size"), error("Self.size")]
    );
    let src = "
        group Sized<let size: Int> {}
        group Clash<let size: IntU> {
            size: Int
        }
        group Method<let size: IntU> {}
        impl Method {
            fn size() -> Int {
                return 1
            }
        }
        fn f(a: Array<Int, Int>, b: Array<3, 3>, c: List<3>) {}
        ";
    assert_eq!(
        messages_top(src),
        [
            "generic parameters that are integers can only be `IntU`, so `size` can't be `Int`",
            "`Clash<size>` already has a field `size`",
            "`Method<size>` already has a field `size`",
            "`Array` needs an integer for `count`, not `Int`",
            "`Array` needs a type for `Element`, not `3`",
            "`List` needs a type for `Element`, not `3`",
        ]
    );
}

#[test]
fn lists_can_be_made_from_arrays() {
    let src = "
        let numbers: List<Int> = List.new([1, 2, 3])
        let bytes: List<IntU8> = List.new([1, 255])
        let more = List<IntU8>.new([1, 255])
        let same: List<IntU8> = more
        let nested: List<List<IntU8>> = List.new([List.new([1]), List.new([2, 3])])
        let options = List<Option<Int>>.new([.none.new(), .some.new(1)])
        let grid: List<Array<IntU8, 2>> = List.new([[1, 2], [3, 4]])
        let empty: List<Bool> = List.new([])
        // Without an array, there are none.
        let none: List<Int> = List.new()
        let make = List<Int>.new
        let made: List<Int> = make()
        let from: Fn<(_: Array<Int, 2>), List<Int>> = List<Int>.new
        ";
    assert_eq!(check_body(src), Ok(()));
    let src = "
        let list = List<Int>.new()
        let lists = List.new([list])
        let count = list.count
        let array = [List<Int>.new()]
        let moved = List.new(array)
        let more = array.count
        let wrong: List<Int> = List.new([true])
        let big = List<IntU8>.new([256])
        let unknown = List.new([])
        let single = List.new(3)
        ";
    assert_eq!(
        messages(src),
        [
            "cannot use `list` because it was consumed by building an array",
            "cannot use `array` because it was consumed by `List.new`",
            "argument `array` of `List<Int>.new` expects `Array<Int, 1>`, found `Array<Bool, 1>`",
            "`256` doesn't fit in `IntU8`, which holds `0` to `255`",
            "the type of the elements of `[]` can't be inferred here, so it must be given, as in \
             `let name: Array<Int, 0> = []`",
            "the arguments of `List` can't be inferred here, so they must be given, as in \
             `List<...>`",
        ]
    );
}

#[test]
fn generic_parameters_of_functions_are_inferred_from_calls() {
    let src = "
        fn id<T>(_ value: consuming T) -> T {
            return value
        }

        fn swap<A, B>(_ pair: consuming (_: A, _: B)) -> (_: B, _: A) {
            (let a, let b) = pair
            return (b, a)
        }

        fn none<T>() -> Option<T> {
            return .none.new()
        }

        fn length<T, let count: IntU>(of array: Array<T, count>) -> IntU {
            return count
        }

        fn apply<T, U>(_ function: Fn<(_: T), U>, to value: T) -> U {
            return function(value)
        }

        fn isBig(_ value: IntU8) -> Bool {
            return value > 100
        }

        fn f() {
            let int: Int = id(1)
            let byte: IntU8 = id(id(1))
            let swapped: (_: Bool, _: Int) = swap((1, true))
            let missing: Option<Bool> = none()
            let count: IntU = length(of: [1, 2])
            let big: Bool = apply(isBig, to: 200)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    let src = "
        fn same<T>(_ a: T, _ b: T) {}
        fn none<T>() -> Option<T> {
            return .none.new()
        }
        fn unused<T, let count: IntU>(_ value: Int) {}

        fn f() {
            same(1, true)
            same(1)
            let missing = none()
            unused(1)
            unused(missingName)
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "argument `b` of `same` expects `Int`, found `Bool`",
            "`same` takes 2 arguments, found 1",
            "`T` of `none` can't be inferred here, from what it's given or what it's used as",
            "`T` and `count` of `unused` can't be inferred here, from what it's given or what \
             it's used as",
            "`missingName` is not declared",
        ]
    );
}

#[test]
fn members_without_a_type_can_be_given_for_generic_parameters() {
    let functions = "
        fn map<T, U>(_ value: Option<T>, by function: Fn<(_: T), U>) -> Option<U> {
            return .none.new()
        }

        fn or<T>(_ value: Option<T>, _ other: Option<T>) -> Option<T> {
            return .none.new()
        }

        fn unwrap<T>(_ value: Option<T>, or other: T) -> T {
            return other
        }

        fn length<T>(of list: List<T>) -> IntU {
            return list.count
        }

        fn value<K, V>(of pair: (key: K, small: IntU8, value: Option<V>)) -> Option<V> {
            return pair.value
        }

        fn take<T>(_ value: consuming T) {}

        fn double(_ value: Int) -> Int {
            return value * 2
        }

        group Both<A, B> {
            a: Option<A>
            b: B
        }

        impl Both {
            static fn new(_ a: consuming Option<Self.A>, _ b: consuming Self.B) -> Self {
                return Self { a: a, b: b }
            }

            static fn same(_ a: Option<Self.A>, _ b: Self.A, _ c: Self.B) {}
        }
        ";
    let check = |body: &str| messages_top(&format!("{functions}\nfn f() {{\n{body}\n}}"));
    let src = "
        let some: Option<Int> = map(.some.new(4), by: double)
        let length: IntU = length(of: .new([1, 2])) + length(of: .new([1]).append(2))
        let pair: Option<Bool> = value(of: (key: 1, small: 200, value: .some.new(true)))
        let both: Both<Int, Bool> = Both.new(.some.new(1), true)
        // What isn't known from it is known from the arguments after it.
        let none: Option<Int> = map(.none.new(), by: double)
        let other: Option<Bool> = or(.none.new(), .some.new(true))
        let list: List<Int> = unwrap(.none.new(), or: List.new([1]))
        let byte: IntU8 = 1
        let bytes: Option<IntU8> = or(.some.new(255), .some.new(byte))
        Both.same(.none.new(), 1, true)
        ";
    assert_eq!(check(src), Vec::<String>::new());
    // Those are only tried early, so they're still evaluated in order.
    let src = "
        let list = List<Int>.new()
        let kept = unwrap(.none.new(), or: list)
        let count = list.count
        take(list)
        let again = unwrap(.none.new(), or: list)
        let missing = unwrap(.none.new(), or: missingName)
        ";
    assert_eq!(
        check(src),
        [
            "cannot use `list` because it was consumed by `take`",
            "the type of `.none` can't be inferred here, so it must be given, as in `Type.none`",
            "`missingName` is not declared",
        ]
    );
    let src = "
        let none = or(.none.new(), .none.new())
        let unknown = or(.other.new(1), .none.new())
        take(.some.new(1))
        take((1, [.none.new()]))
        let wrong = map(.some.new(true), by: double)
        let empty = length(of: .new([]))
        ";
    let cannot_infer = |member: &str| {
        format!(
            "the type of `.{member}` can't be inferred here, so it must be given, as in \
             `Type.{member}`"
        )
    };
    assert_eq!(
        check(src),
        [
            cannot_infer("none"),
            cannot_infer("none"),
            "`Option<_>` has no option or static function `other`".to_string(),
            cannot_infer("none"),
            cannot_infer("some"),
            cannot_infer("none"),
            "argument `value` of `ChoiceOption<Option<Int>, Int>.new` expects `Int`, found `Bool`"
                .to_string(),
            "the type of the elements of `[]` can't be inferred here, so it must be given, as in \
             `let name: Array<Int, 0> = []`"
                .to_string(),
        ]
    );
}

#[test]
fn types_that_double_in_size_are_too_large() {
    // They get too large to work with long before they're nested too deeply.
    for src in [
        "
        fn grow<T>(_ value: T) {
            grow((value, value))
        }

        fn f() {
            grow(1)
        }
        ",
        "
        group Box<T> {}

        impl Box {
            static fn grow() {
                Box<(_: Self.T, _: Self.T)>.grow()
            }
        }

        fn f() {
            Box<Int>.grow()
        }
        ",
        "
        choice Tree<T> {
            leaf
            next: Option<Tree<(_: T, _: T)>>
        }
        ",
    ] {
        let messages = messages_top(src);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(
            messages[0].contains("...` nests generic types too deeply"),
            "{messages:?}"
        );
    }
}

#[test]
fn generic_functions_are_checked_for_any_arguments() {
    let src = "
        fn add<T>(_ a: T, _ b: T) -> T {
            return a + b
        }

        fn take<T>(_ value: consuming T) {}

        fn twice<T>(_ value: consuming T) {
            take(value)
            take(value)
        }

        fn borrows<T>(_ value: T) {
            take(value)
        }

        fn wrong<T>(_ value: T) -> T {
            return 1
        }

        fn repeated<T, T>(_ value: T) {}

        fn signed<let count: Int>() {}

        fn sized<let count: IntU>(_ value: count) {}

        fn changes<let count: IntU>(_ value: Array<Int, count>) {
            let copy: IntU = count
            let count = 3
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "operator `+` expects a type that implements `Add`, found `T`",
            "cannot use `value` because it was consumed by `take`",
            "cannot consume `value` because it's a parameter, which is borrowed unless it's \
             declared `consuming`",
            "`wrong` must return `T`, found `Int`",
            "`T` is already declared",
            "generic parameters that are integers can only be `IntU`, so `count` can't be `Int`",
            "`count` is an integer rather than a type, so it can only be given to a generic \
             type, as in `Array<Int, count>`",
            "`count` is already declared",
        ]
    );
}

#[test]
fn generic_functions_lend_what_they_return() {
    // Whether what it returns is part of what it's given is worked out like
    // for any other function.
    let src = "
        fn pick<T>(_ a: T, _ b: T, first: Bool) -> T {
            if first {
                return a
            }
            return b
        }

        fn take<T>(_ value: consuming T) {}

        fn f() {
            let a = List.new([1])
            let b = List.new([2])
            let picked = pick(a, b, first: true)
            let count = a.count + b.count
            take(picked)
            let after = a.count
            // `Copy` values are copied out.
            let number = pick(1, 2, first: true)
            take(number)
            let same = number
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "cannot use `a.count` because it's part of `picked`, which might have been consumed \
             by `take`"
        ]
    );
}

#[test]
fn generic_functions_can_call_themselves_with_other_arguments() {
    let src = "
        fn depth<T>(_ value: consuming T, left: Int) -> Int {
            if left == 0 {
                return 0
            }
            let wrapped: Int = depth(true, left: left - 1)
            return depth(value, left: left - 1)
        }

        // Its own parameters stand for each other in the call.
        fn last<A, B>(a: consuming A, b: consuming B, turns: Int) -> Int {
            if turns == 0 {
                return 0
            }
            return last(a: b, b: a, turns: turns - 1)
        }

        fn f() {
            let count = depth(1, left: 2) + last(a: 1, b: true, turns: 3)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    // Arguments that are ever larger would never end.
    let src = "
        fn grow<T>(_ value: consuming T) {
            grow((value: value))
        }

        fn f() {
            grow(1)
        }
        ";
    let messages = messages_top(src);
    assert_eq!(messages.len(), 1);
    assert!(
        messages[0].contains("nests generic types too deeply"),
        "{messages:?}"
    );
}

#[test]
fn functions_in_generic_functions_can_use_their_parameters() {
    let src = "
        fn outer<T, let count: IntU>(_ values: Array<T, count>) -> IntU {
            alias Value = Option<T>
            fn inner<U>(_ value: Value, _ other: U) -> IntU {
                return count
            }
            fn plain(_ value: Value) {}
            plain(.none.new())
            return inner(values.first(), 1) + inner(.none.new(), true)
        }

        fn f() -> IntU {
            return outer([1, 2])
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    // A type is only one type, so it can't use them.
    let src = "
        fn f<T, let count: IntU>(_ values: Array<T, count>) {
            group Pair {
                value: Option<T>
            }
            choice Values {
                none
                some: Array<Int, count>
            }
            group Fine {
                value: Int
            }
        }

        group Box<T> {}

        impl Box {
            fn f() {
                choice Inner {
                    value: Self.T
                }
            }
        }
        ";
    let error = |ty: &str, param: &str| {
        format!(
            "`{ty}` can't use the generic parameter `{param}`, since it's declared inside a \
             function, and only types at the top level can be generic"
        )
    };
    assert_eq!(
        messages_top(src),
        [
            error("Pair", "T"),
            error("Values", "count"),
            error("Inner", "T")
        ]
    );
}

#[test]
fn generic_functions_can_share_a_name() {
    let src = "
        group Shape {}

        impl Shape {
            static fn of<T>(_ value: T) -> Int {
                return 1
            }

            static fn of<T>(value: T) -> Int {
                return 2
            }

            static fn of(_ value: List<Int>, twice: Bool) -> Int {
                return 3
            }

            static fn of<T>(_ value: Option<T>, twice: Bool) -> Int {
                return 4
            }
        }

        fn f() {
            let a = Shape.of(1) + Shape.of(value: 1)
            let b = Shape.of(List<Int>.new(), twice: true)
            let c = Shape.of(Option.some.new(1), twice: true)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    let src = "
        group Shape {}

        impl Shape {
            static fn of<T>(_ value: T) {}

            static fn of<U>(_ value: U) {}

            static fn new<T>(_ value: T) {}

            static fn new<T>(_ value: Option<T>) {}
        }

        fn f() {
            Shape.new(1)
            Shape.new(Option.some.new(1))
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "`Shape` already has a static function `of`",
            "`Shape.new` is ambiguous here, since it could be `fn new<T>(_ value: T)` or `fn \
             new<T>(_ value: Option<T>)`",
        ]
    );
}

#[test]
fn generic_functions_as_values_take_their_arguments_from_their_type() {
    let src = "
        fn id<T>(_ value: T) -> T {
            return value
        }

        fn f() {
            let int: Fn<(_: Int), Int> = id
            let bool: Fn<(_: Bool), Bool> = id
            let unknown = id
            let wrong: Fn<(_: Int), Bool> = id
            let list: Fn<(_: List<Int>), List<Int>> = id
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "`T` of `id` can't be inferred here, from what it's given or what it's used as",
            "cannot assign `Fn<(_: Int), Int>` to `wrong`, which has type `Fn<(_: Int), Bool>`",
            "a function used as a value can only have `Copy` parameters, since an `Fn`'s `call` \
             borrows its arguments, but its parameters are `(_: List<Int>)`",
        ]
    );
}

#[test]
fn traits_can_have_generic_functions() {
    let src = "
        trait Visit {
            alias Item

            fn visit<T, let count: IntU>(_ values: Array<T, count>, with item: Item) -> T

            fn wrap<T>(_ value: consuming T) -> Option<T> {
                return .some.new(value)
            }
        }

        impl Int with Visit {
            fn visit<U, let size: IntU>(_ values: Array<U, size>, with item: Bool) -> U {
                exit()
            }
        }

        group Holder<V> where V == some Visit {
            visitor: V
        }

        impl Holder where Self.V == some Visit<Item = Bool> {
            fn go() -> Int {
                let wrapped: Option<Bool> = self.visitor.wrap(true)
                return self.visitor.visit([1, 2], with: true)
            }
        }

        fn f() {
            let wrapped: Option<Bool> = 1.wrap(true)
            let visited: IntU8 = 1.visit([1], with: true)
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    let src = "
        trait Visit {
            fn visit<T>(_ value: T)

            fn size<let count: IntU>(_ values: Array<Int, count>)
        }

        impl Int with Visit {
            fn visit(_ value: Int) {}

            fn size<T>(_ values: Array<Int, 3>) {}
        }

        trait Give {
            alias Given

            fn give<T>(_ value: T) -> Given
        }

        impl Int with Give {
            fn give<T>(_ value: T) -> Option<T> {
                return .none.new()
            }
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "trait `Visit` declares this function as `fn visit<T>(_ value: T)`",
            "trait `Visit` declares this function as `fn size<let count: IntU>(_ values: \
             Array<Int, count>)`",
            "`impl Int with Give` must give `alias Given`, since it can't be inferred from the \
             `impl`'s functions",
        ]
    );
}

#[test]
fn list_elements_are_part_of_the_list() {
    // Using an element only borrows the list, so the list can still be used
    // afterwards, whether or not its elements are `Copy`.
    let src = "
        var lists = List<List<Int>>.new()
        lists = lists.append(List<Int>.new().append(3))
        let value = lists.element(at: 0)!!.element(at: 0)!!
        let count = lists.first()!!.count + lists.last()!!.count
        lists = lists.append(List<Int>.new().append(5))
        let numbers = List<Int>.new().append(1)
        let first = numbers.first()
        let last = numbers.last()!!
        let copy = numbers.clone()
        let longer = numbers.append(2)
        ";
    assert_eq!(check_body(src), Ok(()));
    // So does giving it a name, until the list gives it away, after which
    // only what it holds itself can be copied out of it.
    let src = "
        let lists = List<List<Int>>.new().append(List<Int>.new())
        let inner = lists.first()!!
        let count = lists.count + inner.count
        require lists.remove(at: 0) => .changed.new((list: let rest, removed: _)) else {
            return
        }
        let again = inner.count
        let first = inner.first()
        ";
    assert_eq!(
        messages(src),
        [
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `List<List<Int>>.remove`"
        ]
    );
    // But an element can't be consumed, since `first` doesn't say where in
    // the list it is, so the rest of the list couldn't be dropped. `remove`
    // takes one out instead.
    let src = "
        let lists = List<List<Int>>.new()
        let inner = lists.first()!!
        let longer = inner.append(1)
        let more = lists.append(lists.last()!!)
        ";
    assert_eq!(
        check_body(src),
        Err(vec![
            CheckError::ConsumedUnplaced {
                name: "inner".to_string(),
                whole: "lists".to_string(),
                by: "`List<List<Int>>.first`".to_string(),
            },
            CheckError::ConsumedUnplaced {
                name: "lists.last()!!".to_string(),
                whole: "lists".to_string(),
                by: "`List<List<Int>>.last`".to_string(),
            },
        ])
    );
    assert_eq!(pointed_at_body(src), ["inner", "lists.last()!!"]);
    assert_eq!(
        messages(src)[0],
        "cannot consume `inner` because `List<List<Int>>.first` doesn't say where in `lists` it \
         is, so what's left of `lists` couldn't be dropped"
    );
    // A borrowed list's elements are borrowed too.
    let src = "
        fn count(of lists: List<List<Int>>) -> IntU {
            let inner = lists.first()!!
            return inner.count
        }

        fn taken(from lists: List<List<Int>>) {
            lists.first()!!.drop()
        }

        fn named(from lists: List<List<Int>>) {
            var inner = lists.first()!!
            inner.drop()
        }
        ";
    assert_eq!(pointed_at_top(src), ["lists.first()!!", "inner"]);
    assert_eq!(
        messages_top(src),
        [
            "cannot consume `lists` because it's a parameter, which is borrowed unless it's \
             declared `consuming`",
            "cannot consume `inner` because it's part of a borrowed value",
        ]
    );
    // Copying a list would copy its elements.
    assert_eq!(
        messages("let lists = List<List<Int>>.new()\nlet copy = lists.clone()"),
        [
            "`List<List<Int>>` only has `clone` where `Self.Element == some Copy`, but its \
             `Element` is `List<Int>`"
        ]
    );
}

#[test]
fn unwrapping_an_option_borrows_it_until_its_value_is_consumed() {
    let src = "
        let option = Option<Token>.some.new(Token.new())
        let id = option!!.id
        take(Option<Token>.some.new(Token.new())!!)
        take(option!!)
        let again = option!!.id
        ";
    assert_eq!(
        messages_tokens(src),
        [
            "cannot use `option` because `option!!`, which is part of it, was consumed by \
          `take`"
        ]
    );
}

#[test]
fn methods_return_part_of_self_with_borrowing() {
    // Generic code doesn't know whether its elements are `Copy`, so it can
    // only give one away as part of `self`, whether or not it says so.
    // Consuming `self` doesn't help, since `last` doesn't say where in the
    // list it is.
    let src = "
        group Shelf<T> {
            items: List<T>
        }

        impl Shelf {
            fn top() -> borrowing Option<Self.T> {
                return self.items.last()
            }

            fn copied() -> Option<Self.T> {
                return self.items.last()
            }

            consuming fn taken() -> Option<Self.T> {
                return self.items.last()
            }
        }

        impl Shelf where Self.T == some Copy {
            fn peek() -> Option<Self.T> {
                return self.items.last()
            }
        }
        ";
    assert_eq!(pointed_at_top(src), ["self.items.last()"]);
    assert_eq!(
        messages_top(src),
        [
            "cannot consume `self.items.last()` because `List<T>.last` doesn't say where in \
             `self` it is, so what's left of `self` couldn't be dropped",
        ]
    );
    // What's returned can be part of `self`, including what a pattern binds
    // from it, or a value of its own, but not part of something else.
    let src = &format!(
        "
        {TOKENS}
        group Wallet {{
            token: Token
            spare: Slot
        }}

        impl Wallet {{
            fn held() -> borrowing Token {{
                return self.token
            }}

            fn spareToken() -> borrowing Token {{
                match self.spare {{
                    .full.new(let token) => {{
                        return token
                    }}
                    .empty.new(_) => {{
                        return Token.new()
                    }}
                }}
            }}

            fn whole() -> borrowing Self {{
                return self
            }}

            fn named() -> borrowing Token {{
                let token = self.token
                return token
            }}

            fn other(_ wallet: Wallet) -> borrowing Token {{
                return wallet.token
            }}

            fn otherSpare(_ wallet: Wallet) -> borrowing Token {{
                match wallet.spare {{
                    .full.new(let token) => {{
                        return token
                    }}
                    .empty.new(_) => {{
                        return Token.new()
                    }}
                }}
            }}
        }}
        "
    );
    assert_eq!(
        check_top(src),
        Err(vec![
            CheckError::ReturnedBorrowed("wallet".to_string()),
            CheckError::ReturnedBorrowed("token".to_string()),
        ])
    );
    assert_eq!(pointed_at_top(src), ["wallet.token", "token"]);
    assert_eq!(
        messages_top(src)[0],
        "a method that returns `borrowing` can only return part of `self`, which its callers \
         borrow it from, but `wallet` is borrowed from somewhere else"
    );
}

#[test]
fn traits_say_whether_methods_return_borrowing() {
    let src = &format!(
        "
        {TOKENS}
        trait Peek {{
            fn peek() -> borrowing Token
        }}

        group Box {{
            token: Token
        }}

        impl Box with Peek {{
            fn peek() -> Token {{
                return Token.new()
            }}
        }}

        group Holder<T> where T == some Peek {{
            value: T
        }}

        impl Holder {{
            fn peeked() -> borrowing Token {{
                return self.value.peek()
            }}

            fn lent() -> Token {{
                return self.value.peek()
            }}

            fn taken() -> Token {{
                var token = self.value.peek()
                take(token)
                return Token.new()
            }}
        }}
        "
    );
    assert_eq!(
        check_top(src),
        Err(vec![
            CheckError::TraitFnMismatch {
                trait_name: "Peek".to_string(),
                expected: "fn peek() -> borrowing Token".to_string(),
            },
            CheckError::ConsumedBorrowed {
                name: "token".to_string(),
                borrowed: Borrowed::Part,
            },
        ])
    );
}

#[test]
fn values_that_keep_what_they_consume_keep_its_parts() {
    let src = |body: &str| {
        format!(
            "
            fn takeLists(_ lists: consuming List<List<Int>>) {{}}

            fn body() {{
                var lists = List<List<Int>>.new().append(List<Int>.new().append(3))
                let inner = lists.first()!!
                {body}
            }}
            "
        )
    };
    // `append` and `insert` keep the list's elements, so what's part of the
    // list is part of what they give, whichever list `insert` gives, and
    // moving it keeps it too.
    let body = "
        lists = lists.append(List<Int>.new())
        require lists.insert(List<Int>.new(), at: 0) => .changed.new(let inserted) else {
            return
        }
        let longer = inserted.append(List<Int>.new())
        match longer.insert(List<Int>.new(), at: 9) {
            .same.new((list: let same, inserting: let inserting)) => {
                let first = inner.first()
                let owned = inserting
                let again = inner.first()
            }
            .changed.new(let longest) => {
                var moved = longest
                let first = inner.first()
                moved = moved.append(List<Int>.new())
                let again = inner.first()
            }
        }
        ";
    assert_eq!(check_top(&src(body)), Ok(()));
    let body = "
        let result = lists.insert(List<Int>.new(), at: 0)
        let first = inner.first()
        ";
    assert_eq!(check_top(&src(body)), Ok(()));
    let body = "
        loop {
            let first = inner.first()
            lists = lists.append(List<Int>.new())
        }
        ";
    assert_eq!(check_top(&src(body)), Ok(()));
    // Until what holds it consumes it without keeping it.
    let body = "
        let longer = lists.append(List<Int>.new())
        let first = inner.first()
        longer.drop()
        let again = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it's part of `longer`, which was consumed by \
             `List<List<Int>>.drop`"
        ]
    );
    // It can't be consumed, since what holds it doesn't say where in it it
    // is, so what's left couldn't be dropped.
    let body = "
        let longer = lists.append(List<Int>.new())
        let owned = inner
        let count = longer.count
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot consume `inner` because `List<List<Int>>.append` doesn't say where in \
             `longer` it is, so what's left of `longer` couldn't be dropped"
        ]
    );
    // What's kept is only held by a local, so it ends if it's used another
    // way, or where nothing binds what holds it.
    let body = "takeLists(lists.append(List<Int>.new()))\nlet first = inner.first()";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `List<List<Int>>.append`"
        ]
    );
    let body = "
        if lists.insert(List<Int>.new(), at: 0) => .changed.new(let longer) {
            let first = inner.first()
        }
        let first = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `List<List<Int>>.insert`"
        ]
    );
    // A part of different locals on each path can't be used where they
    // meet.
    let body = "
        var other = List<List<Int>>.new()
        let ready = true
        if ready {
            other = lists.append(List<Int>.new())
        }
        let first = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it's part of `lists`, which might have been consumed by \
             `List<List<Int>>.append`"
        ]
    );
    let body = "
        var other = List<List<Int>>.new()
        let ready = true
        if ready {
            other = lists.append(List<Int>.new())
        } else {
            takeLists(lists)
        }
        let first = inner.first()
        ";
    assert_eq!(messages_top(&src(body)).len(), 1);
}

#[test]
fn any_consuming_fn_can_promise_to_keep_what_it_consumes() {
    let src = "
        group Shelf {
            items: List<List<Int>>
        }

        impl Shelf {
            static fn new() -> Self {
                return Self { items: List<List<Int>>.new() }
            }

            consuming fn kept() -> keeping Self {
                let shelf = self
                return shelf
            }

            consuming fn given() -> Self {
                let shelf = self
                return shelf
            }
        }

        fn body() {
            var shelf = Shelf.new()
            let items = shelf.items
            shelf = shelf.kept()
            let count = items.count
            let first = items.first()
            shelf = shelf.given()
            let again = items.first()
        }
        ";
    assert_eq!(
        messages_top(src),
        ["cannot use `items` because it's part of `shelf`, which was consumed by `Shelf.given`"]
    );
    // Whether it keeps what it consumes is part of what a trait says.
    let src = "
        trait Grow {
            consuming fn grown() -> keeping Self
        }

        group Shelf {
            items: List<Int>
        }

        impl Shelf with Grow {
            consuming fn grown() -> Self {
                return self
            }
        }
        ";
    assert_eq!(
        check_top(src),
        Err(vec![CheckError::TraitFnMismatch {
            trait_name: "Grow".to_string(),
            expected: "consuming fn grown() -> keeping Self".to_string(),
        }])
    );
}

#[test]
fn only_mutable_pointers_change_memory_and_there_is_one_of_each() {
    // A pointer that can't change memory is `Copy`, so it's copied freely.
    let src = "
        let numbers = MutablePointer<Int>.allocate(count: 2)
        numbers.write(1)
        let read = Pointer.new(numbers)
        let again = read
        let total = read.read() + again.offset(by: 1).read()
        read.copy(count: 1, to: numbers.offset(by: 1))
        RawPointer.new(numbers.raw).copy(bytes: 8, to: numbers.raw.offset(by: 8))
        numbers.deallocate()
        ";
    assert_eq!(check_body(src), Ok(()));
    // One that can isn't, so it can't be freed twice, or used once its
    // memory is resized or freed, including through an address offset from
    // it, which can't be freed itself.
    let src = "
        var numbers = MutablePointer<Int>.allocate(count: 2)
        let second = numbers.offset(by: 1)
        numbers = numbers.reallocate(count: 4)
        second.write(2)
        let copied = numbers
        numbers.write(1)
        copied.offset(by: 1).deallocate()
        copied.deallocate()
        ";
    assert_eq!(
        messages(src),
        [
            "cannot use `second` because it's part of `numbers`, which was consumed by \
             `MutablePointer<Int>.reallocate`",
            "cannot use `numbers` because it was consumed by `let copied`",
            "cannot consume `copied.offset(...)` because `MutablePointer<Int>.offset` doesn't \
             say where in `copied` it is, so what's left of `copied` couldn't be dropped",
        ]
    );
    // Nor can one that can't change memory change it.
    let src = "
        let numbers = MutablePointer<Int>.allocate(count: 1)
        Pointer.new(numbers).write(1)
        let raw = RawPointer.allocate(bytes: 1)
        ";
    assert_eq!(
        messages(src),
        [
            "`Pointer<Int>` has no field or method `write`",
            "`RawPointer` has no static function `allocate`",
        ]
    );
}

/// Atom source declaring functions that return what they borrow, for using
/// after `TOKENS`.
const LENDING: &str = "
    group Pair {
        left: Token
        right: Token
    }

    impl Pair {
        static fn new() -> Self {
            return Self { left: Token.new(), right: Token.new() }
        }

        fn first() -> Token {
            return self.left
        }
    }

    fn same(_ token: Token) -> Token {
        return token
    }

    fn pick(_ a: Token, _ b: Token, first: Bool) -> Token {
        if first {
            return a
        } else {
            let other = b
            return same(other)
        }
    }

    fn orNew(_ token: Token, new: Bool) -> Token {
        if new {
            return Token.new()
        }
        return token
    }

    fn look(at token: Token) {}
";

/// The messages of the errors from checking `src` as the body of a function
/// with a parameter `borrowed: Token` and another `ready: Bool`, which
/// returns a `Token`, after `TOKENS` and `LENDING`.
fn messages_lending(src: &str) -> Vec<String> {
    messages_top(&format!(
        "{TOKENS}{LENDING}\nfn body(borrowed: Token, ready: Bool) -> Token {{\n{src}\n}}"
    ))
}

#[test]
fn returning_what_is_borrowed_needs_no_annotations() {
    // The value can still be used by the name it had before.
    let src = "
        fn main() -> Int {
            let l1 = List<Int>.new()
            let l2 = foo(l: l1)
            let count = l1.count + l2.count
            return 0
        }

        fn foo(l: List<Int>) -> List<Int> {
            return l
        }
        ";
    assert_eq!(check_top(src), Ok(()));
    let src = "
        let a = Token.new()
        let b = same(a)
        let c = pick(a, b, first: ready)
        look(at: a)
        look(at: c)
        // It's always `a`, so taking it takes `a`.
        take(b)
        return borrowed
        ";
    assert_eq!(messages_lending(src), [""; 0]);
    // Until what it's part of is gone.
    let src = "
        let a = Token.new()
        let b = same(a)
        take(a)
        look(at: b)
        let c = Token.new()
        take(same(c))
        look(at: c)
        let pair = Pair.new()
        take(pair.first())
        look(at: pair.right)
        look(at: pair.left)
        return borrowed
        ";
    assert_eq!(
        messages_lending(src),
        [
            "cannot use `b` because it's part of `a`, which was consumed by `take`",
            "cannot use `c` because it was consumed by `take`",
            "cannot use `pair.left` because `pair.first()`, which is the same value, was \
             consumed by `take`",
        ]
    );
}

#[test]
fn what_is_returned_can_be_part_of_different_parameters_on_each_path() {
    // Ending either ends it, on whichever paths that happens.
    let src = "
        let a = Token.new()
        var b = Token.new()
        let first = pick(a, b, first: ready)
        b = Token.new()
        look(at: first)
        let second = pick(a, b, first: ready)
        look(at: second)
        if ready {
            take(a)
        }
        look(at: second)
        var c = Token.new()
        let third = pick(b, c, first: ready)
        loop {
            look(at: third)
            c = Token.new()
        }
        ";
    assert_eq!(
        messages_lending(src),
        [
            "cannot use `first` because it's part of `b`, which was given a new value",
            "cannot use `second` because it's part of `a`, which might have been consumed by \
             `take`",
            "cannot use `third` because it's part of `c`, which was given a new value in an \
             earlier run of the loop",
        ]
    );
    // Taking it takes whichever it is, so neither can be used afterwards.
    let src = "
        let a = Token.new()
        let b = Token.new()
        let picked = pick(a, b, first: ready)
        take(picked)
        look(at: b)
        let pair = Pair.new()
        take(pick(pair.left, pair.right, first: ready))
        look(at: pair.left)
        let c = Token.new()
        take(orNew(c, new: ready))
        look(at: c)
        let d = Token.new()
        take(pick(d, d, first: ready))
        look(at: d)
        return borrowed
        ";
    assert_eq!(
        messages_lending(src),
        [
            "cannot use `b` because `picked`, which is the same value, might have been consumed \
             by `take`",
            "cannot use `pair.left` because `pick(...)`, which is the same value, might have \
             been consumed by `take`",
            "cannot use `c` because `orNew(...)`, which is the same value, might have been \
             consumed by `take`",
            "cannot use `d` because it was consumed by `take`",
        ]
    );
    // A call that borrows it borrows both.
    let src = "
        fn both(_ a: Token, _ b: consuming Token) {}

        fn body(ready: Bool) {
            let a = Token.new()
            let b = Token.new()
            both(pick(a, b, first: ready), b)
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{LENDING}{src}")),
        ["cannot consume `b` because the call or tuple it's in also borrows it"]
    );
}

#[test]
fn functions_cannot_return_part_of_what_they_drop() {
    let returning = |value: &str| {
        messages_lending(&format!(
            "let own = Token.new()\nlet found = {value}\nreturn found"
        ))
    };
    for value in [
        "borrowed",
        "same(borrowed)",
        "same(own)",
        "orNew(borrowed, new: ready)",
        "pick(borrowed, same(borrowed), first: ready)",
        "pick(borrowed, own, first: ready)",
        "pick(orNew(borrowed, new: ready), orNew(own, new: ready), first: ready)",
        "orNew(orNew(borrowed, new: ready), new: ready)",
    ] {
        assert_eq!(returning(value), [""; 0], "{value}");
    }
    // Nor what's only somewhere in one of them, or, if it says what it
    // returns is `borrowing`, something new.
    let src = "
        fn pair(borrowed: Token) -> (a: Token, b: Token) {
            let own = List<Token>.new()
            return (a: borrowed, b: own.first()!!)
        }

        impl Pair {
            fn either(new: Bool) -> borrowing Token {
                return orNew(self.left, new: new)
            }
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{LENDING}{src}")),
        [
            "cannot return `(...)` because it might borrow from `own`, which is dropped when the \
             function returns",
            "cannot return `orNew(...)` because it might be a value of its own, which is dropped \
             when the function returns",
        ]
    );
    // What a trait's function returns is only borrowed if the trait says so.
    let src = "
        trait Find {
            fn find(_ token: Token) -> Token
        }

        impl Int with Find {
            fn find(_ token: Token) -> Token {
                return token
            }
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        [
            "cannot return `token` because it's borrowed, and the trait this function implements \
             doesn't say that what it returns is"
        ]
    );
}

#[test]
fn values_built_around_what_is_borrowed_only_borrow_it() {
    let src = "
        fn wrap(_ token: Token) -> Option<Token> {
            return .some.new(token)
        }

        fn both(_ a: Token, _ b: Token) -> (a: Token, b: Token) {
            return (a: a, b: b)
        }

        impl Pair {
            fn swapped() -> Self {
                return Self { left: self.right, right: self.left }
            }

            static fn of(_ token: Token) -> Self {
                return Self { left: token, right: token }
            }
        }
        ";
    let messages = |body: &str| {
        messages_top(&format!(
            "{TOKENS}{LENDING}{src}\nfn body(borrowed: Token) {{\n{body}\n}}"
        ))
    };
    // They can be used like any other value, along with what they're built
    // around, even if they also hold values of their own.
    let body = "
        let token = Token.new()
        let wrapped = wrap(token)
        let tuple = (first: borrowed, second: wrap(borrowed), third: Token.new())
        look(at: tuple.second!!)
        look(at: tuple.third)
        look(at: wrapped!!)
        look(at: both(token, borrowed).b)
        look(at: Pair.of(borrowed).swapped().left)
        match Option.some.new(borrowed) {
            .some.new(let inner) => {
                look(at: inner)
            }
            .none.new(_) => {}
        }
        look(at: token)
        ";
    assert_eq!(messages(body), [""; 0]);
    // Until that's gone.
    let body = "
        let token = Token.new()
        let wrapped = wrap(token)
        let pair = both(token, borrowed)
        take(token)
        look(at: wrapped!!)
        look(at: pair.a)
        look(at: pair.b)
        ";
    assert_eq!(
        messages(body),
        [
            "cannot use `wrapped` because `token`, which is part of it, was consumed by `take`",
            "cannot use `pair.a` because it's part of `token`, which was consumed by `take`",
        ]
    );
    // And what they hold can only be given away if it isn't borrowed, and
    // where it is is known.
    let body = "
        let lists = List<Token>.new()
        let first = lists.first()!!
        let tuple = (first, 1)
        var taken = tuple
        take(wrap(Token.new())!!)
        take((first: borrowed, second: 1).first)
        ";
    assert_eq!(
        messages(body),
        [
            "cannot consume `tuple` because `List<Token>.first` doesn't say where in `lists` it \
             is, so what's left of `lists` couldn't be dropped",
            "cannot consume `borrowed` because it's a parameter, which is borrowed unless it's \
             declared `consuming`",
        ]
    );
    // Nothing can take what's being held while it's being built.
    let src = "
        fn taken(_ token: consuming Token) -> Int {
            return 1
        }

        fn body() {
            let lists = List<List<Token>>.new()
            let tuple = (lists.first()!!, eaten(lists))
        }

        fn eaten(_ lists: consuming List<List<Token>>) -> Int {
            return 1
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        ["cannot consume `lists` because the call or tuple it's in also borrows it"]
    );
}

/// Atom source declaring functions that return some of what they borrow along
/// with something new, for using after `TOKENS` and `LENDING`.
const HALVES: &str = "
    fn half(_ token: Token) -> (old: Token, new: Token) {
        return (old: token, new: Token.new())
    }

    fn either(_ token: Token, first: Bool) -> (old: Token, new: Token) {
        if first {
            return half(token)
        }
        return (old: Token.new(), new: token)
    }

    fn both(_ a: Token, _ b: Token) -> (old: Token, new: Token) {
        return (old: a, new: b)
    }

    impl Pair {
        fn renewed() -> Self {
            return Self { left: self.left, right: Token.new() }
        }
    }

    fn takeBoth(_ both: consuming (old: Token, new: Token)) {}
";

/// The messages of the errors from checking `src` as the body of a function,
/// like `messages_lending`, after `HALVES` too.
fn messages_halves(src: &str) -> Vec<String> {
    messages_top(&format!(
        "{TOKENS}{LENDING}{HALVES}\nfn body(borrowed: Token, ready: Bool) {{\n{src}\n}}"
    ))
}

#[test]
fn functions_can_return_what_they_borrow_along_with_something_new() {
    // Each part is only part of what it's from, so the new one is theirs to
    // give away, and can still be used once the other is gone.
    let src = "
        let token = Token.new()
        let halves = half(token)
        take(halves.new)
        look(at: halves.old)
        look(at: token)
        let more = half(token)
        take(token)
        look(at: more.new)
        take(more.new)
        (old: let old, new: var new) = half(borrowed)
        look(at: old)
        new = Token.new()
        let pair = Pair.new()
        let renewed = pair.renewed()
        take(pair.right)
        look(at: renewed.left)
        take(renewed.right)
        let wrapped = Option.some.new((half(borrowed), 1))
        ";
    assert_eq!(messages_halves(src), [""; 0]);
    // All of it can be too, if everything it's part of can.
    let src = "
        let token = Token.new()
        takeBoth(half(token))
        look(at: token)
        let other = Token.new()
        takeBoth(either(other, first: ready))
        look(at: other)
        takeBoth(half(borrowed))
        let same = Token.new()
        takeBoth(both(same, same))
        ";
    assert_eq!(
        messages_halves(src),
        [
            "cannot use `token` because it's part of `half(...)`, which was consumed by `takeBoth`",
            "cannot use `other` because it's part of `either(...)`, which might have been \
             consumed by `takeBoth`",
            "cannot consume `borrowed` because it's a parameter, which is borrowed unless it's \
             declared `consuming`",
            "cannot consume `both(...)` because it holds the same part of `same` more than once",
        ]
    );
    // What's borrowed ends with what it's from, and so does what holds it.
    let src = "
        let token = Token.new()
        let halves = half(token)
        let mixed = either(token, first: ready)
        take(token)
        look(at: halves.old)
        takeBoth(halves)
        look(at: mixed.new)
        let more = half(borrowed)
        take(more.new)
        let gone = more.new.id
        takeBoth(more)
        ";
    assert_eq!(
        messages_halves(src),
        [
            "cannot use `halves.old` because it's part of `token`, which was consumed by `take`",
            "cannot use `halves` because `token`, which is part of it, was consumed by `take`",
            "cannot use `mixed.new` because it's part of `token`, which was consumed by `take`",
            "cannot use `more` because `more.new`, which is part of it, was consumed by `take`",
            "cannot consume `more` because it's part of a borrowed value",
        ]
    );
}

#[test]
fn elements_of_what_methods_return_can_be_borrowing() {
    // A trait can say which parts of what its functions return are.
    let src = "
        trait Split {
            fn split() -> (first: borrowing Token, rest: Token)
        }

        impl Pair with Split {
            fn split() -> (first: borrowing Token, rest: Token) {
                return (first: self.left, rest: Token.new())
            }
        }

        impl Token with Split {
            fn split() -> (first: Token, rest: Token) {
                return (first: Token.new(), rest: Token.new())
            }
        }

        group Holder<T> where T == some Split {
            value: T
        }

        impl Holder {
            fn rest() -> Token {
                return self.value.split().rest
            }

            fn first() -> Token {
                return self.value.split().first
            }

            consuming fn taken() -> Token {
                return self.value.split().first
            }
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{LENDING}{src}")),
        [
            "trait `Split` declares this function as `fn split() -> (first: borrowing Token, \
             rest: Token)`",
            "cannot consume `self.value.split().first` because `T.split` doesn't say where in \
             `self` it is, so what's left of `self` couldn't be dropped",
        ]
    );
    // Those are the only parts that can be borrowed, and only from `self`.
    let src = "
        impl Pair {
            fn swapped() -> (a: Token, b: borrowing Token) {
                return (a: self.right, b: self.left)
            }

            fn other(_ token: Token) -> (a: Token, b: borrowing Token) {
                return (a: Token.new(), b: token)
            }

            fn read(_ lists: List<Token>) -> (a: Token, b: borrowing Token) {
                return (a: Token.new(), b: Token.new())
            }

            fn sometimes(new: Bool) -> (a: Token, b: borrowing Token) {
                return (a: Token.new(), b: orNew(self.left, new: new))
            }

            fn taken() -> (a: Token, b: borrowing Token) {
                let pair = Pair.new()
                return (a: pick(pair.left, pair.right, first: true), b: self.left)
            }
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{LENDING}{src}")),
        [
            "cannot return `(...)` because it's borrowed in an element that the return type \
             doesn't say is `borrowing`",
            "a method that returns `borrowing` can only return part of `self`, which its callers \
             borrow it from, but `token` is borrowed from somewhere else",
            "cannot return `(...)` because it might be a value of its own, which is dropped when \
             the function returns",
        ]
    );
}

#[test]
fn what_is_returned_cannot_be_from_too_many_things() {
    let elements = |count: usize, show: &dyn Fn(usize) -> String| {
        let shown: Vec<_> = (0..count).map(show).collect();
        shown.join(", ")
    };
    let src = |count| {
        let types = elements(count, &|index| format!("e{index}: Token"));
        let values = elements(count, &|index| {
            format!("e{index}: orNew(token, new: ready)")
        });
        format!(
            "{TOKENS}{LENDING}
            fn many(_ token: Token, ready: Bool) -> ({types}) {{
                return ({values})
            }}"
        )
    };
    assert_eq!(messages_top(&src(6)), [""; 0]);
    assert_eq!(
        messages_top(&src(9)),
        [
            "cannot return `(...)` because what it's built from could be borrowed or new in too \
             many different ways"
        ]
    );
}

#[test]
fn vars_given_what_is_borrowed_only_borrow() {
    let src = "
        var longest = borrowed
        let other = Token.new()
        longest = pick(longest, other, first: ready)
        look(at: longest)
        look(at: other)
        longest = Token.new()
        loop {
            look(at: longest)
            if ready {
                break
            }
            longest = pick(longest, borrowed, first: ready)
        }
        longest = borrowed
        return longest
        ";
    assert_eq!(messages_lending(src), [""; 0]);
    // Each run of a loop can give it something from inside the loop, which
    // is gone by the next.
    let src = "
        var current = borrowed
        var halves = half(borrowed)
        loop {
            look(at: borrowed)
            current = Token.new()
            look(at: current)
            let inner = Token.new()
            halves = half(inner)
            look(at: halves.old)
        }
        ";
    assert_eq!(messages_halves(src), [""; 0]);
    let messages = |value: &str, made: &str| {
        messages_halves(&format!(
            "var current = {value}
            loop {{
                look(at: current{made})
                current = {}
            }}",
            value.replace("borrowed", "Token.new()")
        ))
    };
    assert_eq!(
        messages("same(borrowed)", ""),
        [
            "cannot use `current` because it's part of `Token.new()`, which was dropped in an \
             earlier run of the loop"
        ]
    );
    assert_eq!(
        messages("half(borrowed)", ".old"),
        [
            "cannot use `current.old` because it's part of `Token.new()`, which was dropped in \
             an earlier run of the loop"
        ]
    );
    let src = "
        var longest = borrowed
        if ready {
            let inner = Token.new()
            longest = inner
            look(at: longest)
        }
        look(at: longest)
        longest = borrowed
        look(at: longest)
        take(longest)
        let own = Token.new()
        longest = own
        return longest
        ";
    assert_eq!(
        messages_lending(src),
        [
            "cannot use `longest` because it's part of `inner`, which might have been dropped",
            "cannot consume `longest` because it's part of a borrowed value",
            "cannot return `longest` because it might borrow from `own`, which is dropped when \
             the function returns",
        ]
    );
}

#[test]
fn parts_of_several_locals_are_kept_only_while_all_of_them_are() {
    let src = |body: &str| {
        format!(
            "
            fn lists() -> List<List<Int>> {{
                return List<List<Int>>.new().append(List<Int>.new())
            }}

            fn pick(
                _ a: List<List<Int>>,
                _ b: List<List<Int>>,
                first: Bool,
            ) -> List<List<Int>> {{
                if first {{
                    return a
                }}
                return b
            }}

            fn body(ready: Bool) {{
                var a = lists()
                var b = lists()
                let part = pick(a, b, first: ready)
                {body}
            }}
            "
        )
    };
    let body = "
        a = a.append(List<Int>.new())
        let c = b
        let first = part.first()
        ";
    assert_eq!(messages_top(&src(body)), [""; 0]);
    let body = "
        b = a
        let first = part.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        ["cannot use `part` because it's part of `a`, which was consumed by assigning to `b`"]
    );
    // Paths can move what it's part of to different locals.
    let body = "
        let inner = a.first()!!
        var c = lists()
        if ready {
            b = a
        } else {
            c = a
        }
        let first = inner.first()
        c = lists()
        let again = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        ["cannot use `inner` because it's part of `c`, which was given a new value"]
    );
}

#[test]
fn parts_moved_by_one_run_of_a_loop_are_moved_in_the_next() {
    // `inner` is part of `other` once the loop's block has run, so the next
    // run would drop it before using it.
    let src = "
        var other = List<List<Int>>.new()
        var lists = List<List<Int>>.new().append(List<Int>.new())
        let inner = lists.first()!!
        loop {
            other = List<List<Int>>.new()
            let first = inner.first()
            other = lists.append(List<Int>.new())
            lists = List<List<Int>>.new()
        }
        ";
    assert_eq!(
        messages(src),
        ["cannot use `inner` because it's part of `other`, which was given a new value"]
    );
}

#[test]
fn borrowing_methods_can_build_what_they_return_from_part_of_self() {
    let src = &format!(
        "
        {TOKENS}
        group Wallet {{
            token: Token
            spare: Token
        }}

        impl Wallet {{
            fn same() -> borrowing Self {{
                return Self {{ token: self.token, spare: Token.new() }}
            }}

            fn renewed() -> Self {{
                return Self {{ token: self.token, spare: Token.new() }}
            }}

            fn swapped() -> borrowing Self {{
                return Self {{ token: self.spare, spare: self.token }}
            }}
        }}
        "
    );
    // All of what's `borrowing` is part of `self`, so callers wouldn't drop a
    // new token, but they can tell when it doesn't say that.
    assert_eq!(
        messages_top(src),
        [
            "cannot return `Self { ... }` because it might borrow from `Token.new()`, which is \
             dropped when the function returns"
        ]
    );
}

#[test]
fn consuming_fns_that_only_return_what_keeps_self_keep_it() {
    // Found in any order, through calls that keep, including through the
    // element of a tuple that keeps. Anything else has to say so.
    let src = |then: &str| {
        format!(
            "
            group Shelf {{
                items: List<List<Int>>
            }}

            impl Shelf {{
                static fn new() -> Self {{
                    return Self {{ items: List<List<Int>>.new() }}
                }}

                consuming fn twice() -> Self {{
                    return self.grown().same()
                }}

                consuming fn grown() -> Self {{
                    return (self.same()).paired().shelf
                }}

                consuming fn paired() -> (shelf: keeping Self, count: IntU) {{
                    return (shelf: self, count: 0)
                }}

                consuming fn same() -> Self {{
                    return self
                }}

                consuming fn renamed() -> Self {{
                    let shelf = self
                    return shelf
                }}

                consuming fn emptied() -> Self {{
                    return Self {{ items: List<List<Int>>.new() }}
                }}
            }}

            fn body() {{
                var shelf = Shelf.new()
                let items = shelf.items
                shelf = shelf.twice()
                let first = items.first()
                shelf = shelf.{then}()
                let again = items.first()
            }}
            "
        )
    };
    for then in ["renamed", "emptied"] {
        assert_eq!(
            messages_top(&src(then)),
            [format!(
                "cannot use `items` because it's part of `shelf`, which was consumed by \
                 `Shelf.{then}`"
            )]
        );
    }
}

#[test]
fn removing_from_a_list_only_ends_its_parts_if_it_changes() {
    let src = |body: &str| {
        format!(
            "
            fn body() {{
                let lists = List<List<Int>>.new().append(List<Int>.new().append(3))
                let inner = lists.first()!!
                {body}
            }}
            "
        )
    };
    // `same` is the list it was called on, so what was part of that is part
    // of `same`, until `same` is dropped at the end of its arm. `changed`
    // gave an element away, which could have been anything that was part of
    // it.
    let body = "
        match lists.remove(at: 5) {
            .same.new(let same) => {
                let first = inner.first()
            }
            .changed.new((list: let rest, removed: let removed)) => {
                let first = inner.first()
            }
        }
        let first = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `List<List<Int>>.remove`",
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `List<List<Int>>.remove`",
        ]
    );
    // Likewise for `require` and `if`, and `removeLast`, which gives what
    // `remove` does.
    let body = "
        require lists.remove(at: 5) => .same.new(let same) else {
            return
        }
        let first = inner.first()
        if same.removeLast() => .same.new(let still) {
            let again = inner.first()
        } else {
            let again = inner.first()
        }
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it's part of `same`, which was consumed by \
             `List<List<Int>>.removeLast`"
        ]
    );
}

#[test]
fn options_only_keep_self_when_every_return_giving_them_keeps_it() {
    let src = |method: &str| {
        format!(
            "
            group Shelf {{
                items: List<List<Int>>
            }}

            choice Taken {{
                kept: Shelf
                emptied: Shelf
            }}

            impl Shelf {{
                static fn new() -> Self {{
                    return Self {{ items: List<List<Int>>.new() }}
                }}

                // Nothing changes it before it's returned.
                consuming fn early(_ ready: Bool) -> Taken {{
                    if ready {{
                        return .kept.new(self)
                    }}
                    return .emptied.new(Self.new())
                }}

                // Anything else could have changed it.
                consuming fn late() -> Taken {{
                    let shelf = self
                    return .kept.new(shelf)
                }}

                // Another way of giving `kept` doesn't keep it.
                consuming fn mixed(_ ready: Bool) -> Taken {{
                    if ready {{
                        return .kept.new(self)
                    }}
                    return .kept.new(Self.new())
                }}
            }}

            fn body() {{
                let shelf = Shelf.new()
                let items = shelf.items
                require shelf.{method} => .kept.new(let kept) else {{
                    return
                }}
                let first = items.first()
            }}
            "
        )
    };
    assert_eq!(check_top(&src("early(true)")), Ok(()));
    for (method, name) in [("late()", "late"), ("mixed(true)", "mixed")] {
        assert_eq!(
            messages_top(&src(method)),
            [format!(
                "cannot use `items` because it's part of `shelf`, which was consumed by \
                 `Shelf.{name}`"
            )]
        );
    }
}

#[test]
fn what_holds_everything_can_be_part_of_an_option() {
    // `insert`'s `same` holds the list as its `list`, and `changed` all of
    // its value, so what was part of the list is part of those.
    let src = |arm: &str| {
        format!(
            "
            fn body() {{
                let lists = List<List<Int>>.new().append(List<Int>.new().append(3))
                let inner = lists.first()!!
                match lists.insert(List<Int>.new(), at: 5) {{
                    .same.new((list: let same, inserting: let inserting)) => {{
                        {arm}
                    }}
                    .changed.new(let longer) => {{}}
                }}
            }}
            "
        )
    };
    assert_eq!(check_top(&src("let first = inner.first()")), Ok(()));
    // So consuming the list consumes what's part of it, but the element it
    // was inserting isn't.
    let arm = "
        inserting.drop()
        let first = inner.first()
        same.drop()
        let again = inner.first()
        ";
    assert_eq!(
        messages_top(&src(arm)),
        [
            "cannot use `inner` because it's part of `same`, which was consumed by \
             `List<List<Int>>.drop`"
        ]
    );
    // Where in an option is also found without saying it returns `keeping`.
    let src_inferred = "
        group Shelf {
            items: List<List<Int>>
        }

        choice Taken {
            kept: (shelf: Shelf, count: IntU)
            emptied: Shelf
        }

        impl Shelf {
            static fn new() -> Self {
                return Self { items: List<List<Int>>.new() }
            }

            consuming fn taken(_ ready: Bool) -> Taken {
                if ready {
                    return .kept.new((shelf: self, count: 0))
                }
                return .emptied.new(Self.new())
            }
        }

        fn body() {
            let shelf = Shelf.new()
            let items = shelf.items
            require shelf.taken(true) => .kept.new((shelf: let kept, count: _)) else {
                return
            }
            let first = items.first()
        }
        ";
    assert_eq!(check_top(src_inferred), Ok(()));
    // A whole tuple holds what's in its element.
    let arm = "
        let first = inner.first()
        ";
    let src = src(arm).replace(
        ".same.new((list: let same, inserting: let inserting))",
        ".same.new(let same)",
    );
    assert_eq!(check_top(&src), Ok(()));
}

#[test]
fn replacing_in_a_list_only_ends_its_parts_if_it_changes() {
    // `same` holds the list as its `list`, while `changed` gave away the
    // element replaced, which could have been anything that was part of it.
    let src = "
        fn body() {
            let lists = List<List<Int>>.new().append(List<Int>.new().append(3))
            let inner = lists.first()!!
            match lists.replace(at: 5, with: List<Int>.new()) {
                .same.new((list: let same, replacing: let replacing)) => {
                    replacing.drop()
                    let first = inner.first()
                }
                .changed.new((list: let changed, replaced: let replaced)) => {
                    let first = inner.first()
                }
            }
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `List<List<Int>>.replace`"
        ]
    );
}

#[test]
fn list_changes_assumed_to_happen_only_keep_parts_if_the_change_does() {
    let src = |body: &str| {
        format!(
            "
            fn body() {{
                var lists = List<List<Int>>.new().append(List<Int>.new().append(3))
                let inner = lists.first()!!
                {body}
            }}
            "
        )
    };
    // `!!` gives the list that `insert` keeps everything in, whether it's
    // used on what `insert` gives or on a local holding it.
    let body = "
        lists = lists.insert(List<Int>.new(), at: 0)!!
        let first = inner.first()
        let inserted = lists.insert(List<Int>.new(), at: 0)
        let longer = inserted!!
        let again = inner.first()
        longer.drop()
        let last = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it might overlap `longer`, which was consumed by \
             `List<List<Int>>.drop`"
        ]
    );
    // Naming its function does the same, as does a function that returns
    // what it gives, and what it gives can be bound or passed on.
    let body = "
        lists = lists.insert(List<Int>.new(), at: 0).assumeOk().prepend(List<Int>.new())
        let first = inner.first()
        let longer = (lists.insert(List<Int>.new(), at: 0))!!
        let again = inner.first()
        let longest = longer.append(List<Int>.new())
        let last = inner.first()
        longest.drop()
        let gone = inner.first()
        ";
    let prepend = "
        impl List {
            consuming fn prepend(_ element: consuming Self.Element) -> Self {
                return self.insert(element, at: 0)!!
            }
        }
        ";
    assert_eq!(
        messages_top(&format!("{}{prepend}", src(body))),
        [
            "cannot use `inner` because it's part of `longest`, which was consumed by \
             `List<List<Int>>.drop`"
        ]
    );
    // Taking the list out of a local holding what `insert` gives keeps them
    // too, however it's taken, unless it might not be what holds them.
    let body = "
        let inserted = lists.insert(List<Int>.new(), at: 0)
        lists = inserted!!
        let first = inner.first()
        let another = lists.insert(List<Int>.new(), at: 0)
        let longer = another!!.append(List<Int>.new())
        let second = inner.first()
        let more = longer.insert(List<Int>.new(), at: 0)
        match more {
            .same.new((list: let same, inserting: _)) => {
                lists = same
            }
            .changed.new(let changed) => {
                lists = changed
            }
        }
        let third = inner.first()
        let removed = lists.remove(at: 0)
        lists = removed!!
        let gone = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it's part of `lists`, which was consumed by \
             `List<List<Int>>.remove`"
        ]
    );
    let body = "
        let inserted = lists.insert(List<Int>.new(), at: 0)
        let longer = inserted!!
        let before = inner.first()
        longer.drop()
        lists = List<List<Int>>.new()
        let gone = inner.first()
        ";
    assert_eq!(
        messages_top(&src(body)),
        [
            "cannot use `inner` because it might overlap `longer`, which was consumed by \
             `List<List<Int>>.drop`"
        ]
    );
    // What `remove` and `replace` give is a list that gave an element away,
    // which could have been anything that was part of it.
    for (change, name) in [
        ("remove(at: 0)!!", "remove"),
        ("replace(at: 0, with: List<Int>.new())!!", "replace"),
    ] {
        let body = format!("let changed = lists.{change}\nlet first = inner.first()");
        assert_eq!(
            messages_top(&src(&body)),
            [format!(
                "cannot use `inner` because it's part of `lists`, which was consumed by \
                 `List<List<Int>>.{name}`"
            )]
        );
    }
}

#[test]
fn assuming_needs_a_type_that_implements_assume() {
    let src = "
        group Fake {}

        impl Fake {
            static fn new() -> Self {
                return Self {}
            }

            fn assumeOk() -> Int {
                return 1
            }
        }

        fn f(option: Option<Int>) -> Int {
            let a = 1!!
            let b = Fake.new()!!
            let c = Option!!
            let d = option!!!!
            let e: Bool = option!!
            return option!!
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "operator `!!` expects a type that implements `Assume`, found `Int`",
            "operator `!!` expects a type that implements `Assume`, found `Fake`",
            "`Option` is a type, not a value",
            "operator `!!` expects a type that implements `Assume`, found `Int`",
            "cannot assign `Int` to `e`, which has type `Bool`",
        ]
    );
    assert_eq!(
        pointed_at_top(src),
        ["1", "Fake.new()", "Option", "option!!", "option!!"]
    );
}

#[test]
fn only_the_file_declaring_a_type_can_say_how_it_is_dropped() {
    // Otherwise, how its values are dropped would depend on which files are
    // checked, and the same for any arguments of a generic type.
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use /other

                group Note {}

                alias Money = Note

                group Box<T> {
                    value: T
                }

                impl other::Coin with Drop {
                    consuming fn drop() {}
                }

                impl Money with Drop {
                    consuming fn drop() {}
                }

                impl Box with Drop where Self.T == some Copy {
                    consuming fn drop() {}
                }

                impl Box {
                    fn drop() {}

                    fn drop(at index: Int) {}
                }
                ",
            ),
            ("/other", "group Coin {}"),
        ]),
        [
            "/main: `other::Coin` can only implement `Drop` in the file declaring it",
            "/main: `Money` is an alias, so it can't implement `Drop`, but the type it's for \
             can, in the file declaring it",
            "/main: `impl Box with Drop` can't have a `where`, since every value of a type is \
             dropped the same way",
            "/main: `fn drop()` is `Drop`'s, so it can only be declared in `impl Box<T> with \
             Drop`",
        ]
    );
}

#[test]
fn types_that_say_how_they_are_dropped_are_not_copy() {
    // Each copy would drop what they share.
    let src = "
        group Handle {
            id: Int
        }

        impl Handle {
            static fn new() -> Self {
                return Self { id: 1 }
            }
        }

        impl Handle with Drop {
            consuming fn drop() {}
        }

        fn take(_ handle: consuming Handle) {}

        fn body() {
            let handle = Handle.new()
            take(handle)
            take(handle)
        }
        ";
    assert_eq!(
        check_top(src),
        Err(vec![used_after_consumed(
            "handle",
            "`take`",
            Consumption::Always
        )])
    );
}

#[test]
fn dropping_a_value_consumes_it() {
    // Every type has `drop`, including generic types' parameters, which
    // drops it straight away.
    let src = "
        group Box<T> {
            value: T
        }

        impl Box {
            consuming fn emptied() {
                self.value.drop()
            }
        }

        fn body() {
            let list = List<Int>.new()
            let count = 3
            count.drop()
            list.drop()
            let again = list.isEmpty()
        }
        ";
    assert_eq!(
        check_top(src),
        Err(vec![used_after_consumed(
            "list",
            "`List<Int>.drop`",
            Consumption::Always
        )])
    );
}

#[test]
fn parts_end_when_what_holds_them_is_dropped() {
    // What's kept in a value declared in a block is dropped along with it
    // when the block ends, but what's copied out of it is still there.
    let src = |body: &str| {
        format!(
            "
            fn body() {{
                let lists = List<List<Int>>.new().append(List<Int>.new().append(3))
                let inner = lists.first()!!
                let ready = true
                if ready {{
                    let longer = lists.append(List<Int>.new())
                    let first = inner.first()
                }} else {{
                    let other = lists.append(List<Int>.new())
                }}
                {body}
            }}
            "
        )
    };
    assert_eq!(check_top(&src("let count = inner.count")), Ok(()));
    assert_eq!(
        messages_top(&src("let first = inner.first()")),
        ["cannot use `inner` because it's part of `other`, which was dropped"]
    );
    // Likewise once a loop's run ends.
    let src = "
        fn body() {
            var lists = List<List<Int>>.new().append(List<Int>.new().append(3))
            let inner = lists.first()!!
            loop {
                let first = inner.first()
                let longer = lists.append(List<Int>.new())
                lists = List<List<Int>>.new()
            }
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "cannot use `inner` because it's part of `longer`, which was dropped in an earlier \
             run of the loop"
        ]
    );
}

#[test]
fn only_the_file_declaring_a_type_that_says_how_it_is_dropped_takes_it_apart() {
    // Taking part of one out stops it being dropped as its type says, which
    // only the code written with it in mind can rely on.
    assert_eq!(
        file_messages(&[
            (
                "/main",
                "
                use /other

                fn spend(_ memory: consuming MutableRawPointer) {
                    memory.deallocate()
                }

                fn body() {
                    let wallet = other::Wallet.new()
                    let size = wallet.size
                    spend(wallet.memory)
                    let numbers = List<Int>.new()
                    numbers.elements.deallocate()
                    let pair = (wallet: other::Wallet.new(), memory: MutableRawPointer.allocate(bytes: 1))
                    spend(pair.memory)
                    spend(pair.wallet.memory)
                    let emptied = other::Wallet.new().emptied()
                }
                ",
            ),
            (
                "/other",
                "
                group Wallet {
                    memory: MutableRawPointer
                    size: IntU
                }

                impl Wallet {
                    static fn new() -> Self {
                        return Self { memory: MutableRawPointer.allocate(bytes: 8), size: 8 }
                    }

                    consuming fn emptied() -> MutableRawPointer {
                        return self.memory
                    }
                }

                impl Wallet with Drop {
                    consuming fn drop() {
                        self.memory.deallocate()
                    }
                }
                ",
            ),
        ]),
        [
            "/main: cannot consume `wallet.memory` because it's part of a `Wallet`, which \
             implements `Drop` itself, so it can only be taken apart in the file declaring it",
            "/main: cannot consume `numbers.elements` because it's part of a `List<Int>`, which \
             implements `Drop` itself, so it can only be taken apart in the file declaring it",
            "/main: cannot consume `pair.wallet.memory` because it's part of a `Wallet`, which \
             implements `Drop` itself, so it can only be taken apart in the file declaring it",
        ]
    );
}

#[test]
fn what_methods_return_borrowing_can_be_taken_out_where_their_bodies_say_it_is() {
    // Where every `return` gives the same field, or what a pattern binds
    // from one, taking it leaves the rest, as taking that would, though a
    // method can't be called on what's left. Otherwise, what's left
    // couldn't be dropped, and what's part of it could overlap anything
    // taken.
    let src = "
        group Wallet {
            token: Token
            spare: Slot
            tokens: List<Token>
        }

        impl Wallet {
            static fn new() -> Self {
                return Self {
                    token: Token.new(),
                    spare: Slot.full.new(Token.new()),
                    tokens: List<Token>.new(),
                }
            }

            fn held() -> borrowing Token {
                return self.token
            }

            fn spareToken() -> borrowing Token {
                match self.spare {
                    .full.new(let token) => {
                        return token
                    }
                    .empty.new(_) => {
                        exit()
                    }
                }
            }

            fn top() -> borrowing Option<Token> {
                return self.tokens.last()
            }

            fn either(_ first: Bool) -> borrowing Token {
                if first {
                    return self.token
                }
                return self.spareToken()
            }
        }

        fn body() {
            let wallet = Wallet.new()
            let top = wallet.top()
            take(wallet.spareToken())
            take(wallet.token)
            let count = wallet.tokens.count
            let other = Wallet.new()
            take(other.either(true))
            let id = top!!.id
            let spare = wallet.spare
            let more = Wallet.new()
            take(more.held())
            let again = more.token.id
            let token = more.spareToken()
        }
        ";
    assert_eq!(
        messages_top(&format!("{TOKENS}{src}")),
        [
            "cannot consume `other.either(...)` because `Wallet.either` doesn't say where in \
             `other` it is, so what's left of `other` couldn't be dropped",
            "cannot use `top` because it might overlap `wallet.spareToken()`, which was consumed \
             by `take`",
            "cannot use `wallet.spare` because `wallet.spareToken()`, which is part of it, was \
             consumed by `take`",
            "cannot use `more.token.id` because it's part of `more.held()`, which was consumed \
             by `take`",
            "cannot use `more` because `more.held()`, which is part of it, was consumed by \
             `take`",
        ]
    );
}

#[test]
fn tuples_that_are_matched_only_borrow_what_they_are_built_from() {
    // Matching one is like matching each element on its own, so what's
    // bound from a borrowed value is borrowed too.
    let src = "
        fn same(_ a: Slot, as b: Slot) -> Bool {
            match (a, b) {
                (.full.new(let x), .full.new(let y)) => {
                    return x.id == y.id
                }
                _ => {
                    return false
                }
            }
        }

        fn taken(_ a: Slot) {
            match (a, 1) {
                (.full.new(let x), _) => {
                    take(x)
                }
                _ => {}
            }
        }
        ";
    assert_eq!(
        check_top(&format!("{TOKENS}{src}")),
        Err(vec![CheckError::ConsumedBorrowed {
            name: "x".to_string(),
            borrowed: Borrowed::Part,
        }])
    );
    // What's bound from an element is part of what that element is, so
    // consuming it only takes it out of that.
    let src = "
        let a = Slot.full.new(Token.new())
        let b = Slot.full.new(Token.new())
        match (a, b) {
            (.full.new(let x), _) => {
                take(x)
            }
            _ => {}
        }
        let again = b
        let more = a
        ";
    assert_eq!(
        messages_tokens(src),
        ["cannot use `a` because `x`, which is part of it, might have been consumed by `take`"]
    );
    // One element can't consume another, which is only borrowed.
    let src = "
        let a = Token.new()
        match (a, a.spend()) {
            (let same, _) => {
                let id = same.id
            }
        }
        ";
    assert_eq!(
        messages_tokens(src),
        ["cannot consume `a` because the call or tuple it's in also borrows it"]
    );
    // Binding all of it takes everything it's built from.
    let src = "
        let a = Slot.full.new(Token.new())
        match (a, 1) {
            let pair => {}
        }
        let again = a
        ";
    assert_eq!(
        check_tokens(src),
        Err(vec![used_after_consumed(
            "a",
            "the pattern `let pair`",
            Consumption::Always
        )])
    );
}

#[test]
fn control_flow_gives_values() {
    assert_eq!(
        check_top(
            "
            fn pick(_ first: Bool) -> Int {
                if first { 1 } else { 2 }
            }

            fn name(_ n: Int) -> Bool {
                match n {
                    0 => { false }
                    1 => { true }
                    _ => {
                        let isTwo = n == 2
                        return isTwo
                    }
                }
            }

            fn main() -> Int {
                var x = 0
                let set: Unit = x = 1
                let looped: Unit = loop { break }
                let empty: Unit = if x == 1 {}
                let y = if name(x) { pick(true) } else if x == 2 { 3 } else { 4 } * 2
                return x + y
            }
            "
        ),
        Ok(())
    );
    // Every block must give the same type.
    assert_eq!(
        check_body("let x = if true { 1 } else { false }"),
        Err(vec![CheckError::BranchTypeMismatch {
            keyword: "if",
            expected: ty("Int"),
            found: ty("Bool"),
        }])
    );
    // One that gives what's expected says which is wrong.
    assert_eq!(
        pointed_at_body("let x: Bool = if true { 1 } else { false }"),
        ["1"]
    );
    assert_eq!(
        check_body("let x = if true { 1 }"),
        Err(vec![CheckError::IfWithoutElse(ty("Int"))])
    );
    assert_eq!(
        messages("let x = if true { 1 }"),
        [
            "this `if` gives `Int`, so it needs an `else` to give a value when its condition isn't met"
        ]
    );
    assert_eq!(
        messages_top("fn f() -> Int { if true { 1 } else { false } }"),
        ["`f` must return `Int`, found `Bool`"]
    );
    assert_eq!(
        check_top("fn f() -> Int { if true { 1 } }"),
        Err(vec![CheckError::MissingReturn {
            function: "f".to_string(),
            expected: ty("Int"),
        }])
    );
    assert_eq!(
        check_top("fn f() -> Int { return if true { 1 } }"),
        Err(vec![CheckError::MissingReturnValue {
            function: "f".to_string(),
            expected: ty("Int"),
        }])
    );
}

#[test]
fn only_single_expressions_give_their_values() {
    let returned = "this needs a `return`, since a value is only returned without one if it's all \
                    there is in the function or block";
    let given = "this isn't the block's value, since only a block that's a single expression \
                 gives one";
    for (src, pointed, message) in [
        ("fn f() -> Int {\nlet a = 1\na\n}", "a", returned),
        ("fn f() -> Int {\nf()\nf()\n}", "f()", returned),
        // It's enough to return the whole of an `if`.
        (
            "fn f(_ c: Bool) -> Int {\nlet a = 1\nif c { a } else { 2 }\n}",
            "if c",
            returned,
        ),
        (
            "fn f(_ c: Bool) -> Int {\nif c {\nlet a = 1\na\n} else { 2 }\n}",
            "a",
            returned,
        ),
        (
            "fn f(_ c: Bool) -> Option<Int> {\nif c { return .some.new(1) }\n.none.new()\n}",
            ".none.new()",
            returned,
        ),
        (
            "fn f(_ c: Bool) {\nlet b = if c {\nlet a = 1\na\n} else { 2 }\n}",
            "a",
            given,
        ),
        (
            "fn g() -> Int { 1 }\nfn f(_ c: Bool) {\nlet b = if c {\nf(c)\ng()\n} else { 2 }\n}",
            "g()",
            given,
        ),
        (
            "fn f(_ n: Int) {\nlet b: Int = match n {\n_ => {\nlet a = 1\na\n}\n}\n}",
            "a",
            given,
        ),
    ] {
        assert_eq!(messages_top(src), [message], "{src}");
        assert_eq!(pointed_at_top(src), [pointed], "{src}");
    }
    // Anything else is wrong for its own reasons.
    assert_eq!(
        check_top("fn g() {}\nfn f() -> Int {\ng()\ng()\n}"),
        Err(vec![CheckError::MissingReturn {
            function: "f".to_string(),
            expected: ty("Int"),
        }])
    );
    // A block with more in it can still never finish, or give `Unit`.
    assert_eq!(
        check_top(
            "
            fn f(_ option: Option<Int>) -> Int {
                let value = match option {
                    .some.new(let value) => { value }
                    .none.new(_) => {
                        let other = 1
                        return other
                    }
                }
                let done: Unit = if value == 1 {
                    f(option)
                    f(option)
                } else {}
                if value == 2 {
                    return 1
                } else {
                    f(option)
                    exit()
                }
            }

            fn g(_ c: Bool) -> Option<Int> {
                if c { .some.new(1) } else { .none.new() }
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn blocks_take_their_types_from_each_other() {
    assert_eq!(
        check_top(
            "
            fn f(_ byte: IntU8) -> IntU8 {
                let a = if byte == 1 { 0 } else { byte }
                let b = match byte {
                    0 => { return 1 }
                    1 => { 2 }
                    2 => { if a == 1 { 3 } else { 4 } }
                    _ => { byte }
                }
                let c = if a == b { .none.new() } else { Option.some.new(byte) }
                let d = if a == b { 1 } else { 2 } + byte
                let e: Option<IntU8> = if a == b { .none.new() } else { .some.new(1) }
                return d
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn what_never_finishes_can_be_any_type() {
    assert_eq!(
        check_top(
            "
            fn take(_ n: Int, _ list: consuming List<Int>) -> Int { n }

            fn f(_ option: Option<Int>) -> Int {
                let stopped: Int = exit()
                let a: Bool = return 1
                let value = match option {
                    .none.new(_) => { return 0 }
                    .some.new(let value) => { value }
                }
                let forever: List<Int> = loop {}
                loop {
                    take(break, continue)
                }
                return if return 2 { 1 } else { value }
            }
            "
        ),
        Ok(())
    );
    // Without anything to say what it is, it's a `Never`, which can still be
    // used as anything.
    assert_eq!(check_body("let a = exit()\nlet b: Int = a"), Ok(()));
    assert_eq!(
        check_body("var a = exit()\na = 1"),
        Err(vec![CheckError::AssignTypeMismatch {
            name: "a".to_string(),
            expected: ty("Never"),
            found: ty("Int"),
        }])
    );
}

#[test]
fn values_must_be_used() {
    for src in [
        "1",
        "1 + 2",
        "if true { 1 } else { f() }",
        "let a = 1\na",
        "(1)",
    ] {
        let src = format!("fn f() -> Int {{ 1 }}\nfn body() {{\n{src}\n}}");
        assert_eq!(check_top(&src), Err(vec![CheckError::UnusedValue]), "{src}");
    }
    assert_eq!(
        messages("1 + 2"),
        ["this value isn't used, so it does nothing, and only a call's can be left unused"]
    );
    // A call's can be left unused, and its type doesn't matter then.
    assert_eq!(
        check_top(
            "
            fn f() -> Int { 1 }
            fn g() -> Bool { true }

            fn body(_ first: Bool) {
                if first { f() } else { g() }
                match first {
                    true => { f() }
                    false => {}
                }
                (f())
                ()
                f()
            }
            "
        ),
        Ok(())
    );
}

#[test]
fn top_level_values_can_have_control_flow() {
    assert_eq!(
        check_top(
            "
            let total = if limit == 3 { limit * 2 } else { 0 }
            let limit = 3
            let list = if total == 6 { List.new([total]) } else { List<Int>.new() }
            "
        ),
        Ok(())
    );
    assert_eq!(
        check_top("let a = if true { return 1 } else { 2 }"),
        Err(vec![CheckError::ReturnOutsideFunction])
    );
    let src = "
        let a = 1
        let b = if true { a = 2 } else {}
        ";
    assert_eq!(
        check_top(src),
        Err(vec![CheckError::AssignToConstant("a".to_string())])
    );
    assert_eq!(
        check_top("let a = if true { a } else { 2 }"),
        Err(vec![CheckError::CyclicValue("a".to_string())])
    );
}

#[test]
fn values_of_blocks_are_part_of_what_they_give() {
    // What uses the value decides whether it's consumed.
    let src = "
        let a = Token.new()
        let b = Token.new()
        let id = (if true { a } else { b }).id
        let same = a.id + b.id
        ";
    assert_eq!(check_tokens(src), Ok(()));
    let src = "
        let a = Token.new()
        let b = if true { a } else { Token.new() }
        let id = a.id
        ";
    assert_eq!(check_tokens(src).map_err(|errs| errs.len()), Err(1));
    // It's consumed if another block consumes it.
    let src = "
        let a = List.new([1])
        let b = if true { a } else { a.append(1) }
        let count = b.count
        ";
    assert_eq!(check_body(src), Ok(()));
    // What's borrowed can only be given if nothing has to consume it.
    let src = "
        fn f(_ list: List<Int>, _ first: Bool) -> IntU {
            let a = if first { list } else { List.new([1]) }
            let b = if first { list } else { list.append(1) }
            return a.count + b.count
        }
        ";
    assert_eq!(
        messages_top(src),
        [
            "cannot consume `list` because it's a parameter, which is borrowed unless it's declared `consuming`"
        ]
    );
}

#[test]
fn vars_in_use_can_not_be_given_new_values() {
    let src = "
        fn count(_ list: List<Int>, _ n: Int) -> IntU { list.count }

        fn one(_ done: Unit) -> Int { 1 }

        fn f() {
            var a = List.new([1])
            count(a, one(a = List.new([2])))
            a.append(one(a = List.new([2])))
        }
        ";
    let message = "cannot assign to `a` because the call or tuple it's in uses the value it \
                   already has";
    assert_eq!(messages_top(src), [message, message]);
}

#[test]
fn values_returned_anywhere_can_stop_a_function_keeping_self() {
    let src = |body: &str| {
        format!(
            "
            group Box {{
                lists: List<List<Int>>
            }}

            impl Box {{
                static fn new() -> Self {{ Self {{ lists: List.new([List.new([1])]) }} }}
                consuming fn change(_ c: Bool) -> Self {{
                    {body}
                }}
            }}

            fn f() {{
                let box = Box.new()
                let first = box.lists.first()!!
                let changed = box.change(true)
                first.first()
            }}
            "
        )
    };
    for body in [
        "self",
        "if c { return self }\nreturn self",
        "if c { self } else { exit() }",
    ] {
        assert_eq!(check_top(&src(body)), Ok(()), "{body}");
    }
    let empty = "Self { lists: self.lists.removeAll() }";
    for body in [
        format!("let n = if c {{ return {empty} }} else {{ 1 }}\nreturn self"),
        format!("if if c {{ return {empty} }} else {{ true }} {{ return self }}\nreturn self"),
        format!("if c {{ self }} else {{ {empty} }}"),
    ] {
        assert_eq!(
            messages_top(&src(&body)),
            ["cannot use `first` because it's part of `box`, which was consumed by `Box.change`"],
            "{body}"
        );
    }
}
