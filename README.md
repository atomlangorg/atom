# Atom

## About

Atom is a programming language focused on having a great type system, consistent syntax, and being easy to use.

Atom focuses on being a modern alternative to other general purpose programming languages. The language's design is strongly inspired by [Swift](https://www.swift.org) and [Rust](https://rust-lang.org).

The compiler is written in [Rust](https://rust-lang.org) and generates native machine code with [LLVM](https://llvm.org).

> [!CAUTION]
> This project is in early development and is unstable. It is not currently suitable for production use.

## Usage

A program is a directory with a `main.atom` file declaring `fn main() -> Int`. Building needs LLVM and a C compiler, `cc`, for linking.

```sh
cargo install --path .

atom run path/to/program    # Builds the program and runs it
atom build path/to/program  # Builds `path/to/program/output/program`
atom build -o app           # Builds the program in the current directory into `./app`
atom check path/to/program  # Reports errors without building
```

The directory defaults to the current one. `atom run` exits with the program's exit code.

### Without LLVM

Generating machine code is behind the `llvm` feature, and the `atom` command is behind `cli`. Both are on by default. Without them, the library has everything that doesn't need LLVM: the front end, which parses and checks programs and renders their errors, and `wasm`, which compiles checked programs to WebAssembly modules. That's enough to build the compiler itself for WebAssembly, so it can compile and run programs in a browser:

```sh
cargo build --lib --no-default-features --target wasm32-unknown-unknown
```

## License

Atom uses the [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0.txt) license. See [LICENSE](LICENSE) for details.
