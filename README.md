# AraraLang

A statically typed compiled programming language written in Rust with Python-inspired readability, reference-counted value semantics, and fast native compilation via Cranelift.

## Design Goals

| Area | Choice | Why |
| --- | --- | --- |
| Typing | Static, inferred inside functions | Fast native binaries with minimal type annotations |
| Memory | Value semantics with reference counting & copy-on-write | No GC pauses and no borrow checker to learn |
| Errors | `Result` and `?` (planned) | Explicit, lightweight error handling |
| Absence | `Option` instead of `null` (planned) | Eliminates null-reference bugs |
| Backend | Cranelift first, LLVM later for release builds | Fast compile times early, peak optimization later |
| Syntax | Braces `{}` and newline-delimited statements | Familiar and clean without semicolons |

## Compiler Pipeline

```text
Source -> Lexer (logos) -> Parser (RD + Pratt) -> AST -> Type Checker -> AraraIR -> Cranelift -> Object File -> Linker -> Native Binary
```

## Workspace Layout

```text
araralang/
  crates/
    arara_syntax/    # Span, ariadne diagnostics, logos lexer, recursive-descent + Pratt parser, AST
    arara_types/     # Name resolution, type checking, local type inference, mutability checks
    arara_ir/        # Typed SSA/CFG intermediate representation (AraraIR)
    arara_codegen/   # Cranelift native object file backend
    arara_runtime/   # Native static runtime library
    arara_cli/       # `arara` CLI driver and system linker integration
  examples/          # Sample .arara programs
  tests/             # End-to-end compile-and-execute test suite
```

## Quick Start

Build and test the workspace:

```bash
cargo build --workspace
cargo test --workspace
```

Run an AraraLang program:

```bash
cargo run -p arara_cli -- run examples/fib.arara
```

Compile to a native executable:

```bash
cargo run -p arara_cli -- build examples/calc.arara -o calc.exe
```

Inspect lowered `AraraIR`:

```bash
cargo run -p arara_cli -- run examples/calc.arara --emit-ir
```

## Example (Milestone 2)

```text
fn fib(n: int) -> int {
    if n <= 1 {
        return n
    }
    fib(n - 1) + fib(n - 2)
}

fn main() {
    var i = 0
    while i < 8 {
        print(fib(i))
        i += 1
    }
}
```

## Example (Milestone 3)

```text
struct User {
    name: str
    age: int
}

fn greet(u: User) -> str {
    "Hello, {u.name}!"
}

fn main() {
    let users = [User("Ana", 30), User("Leo", 15)]

    for u in users {
        if u.age >= 18 {
            print(greet(u))
        }
    }

    let names = ["Ana", "Leo"]
    var more = names
    more.push("Mia")
    print("Names: {more.len()}, original: {names.len()}")
}
```

Strings, lists and structs are reference-counted and copy-on-write, so mutating
an alias never changes the original value. Set `ARARA_CHECK_LEAKS=1` when running
a compiled program to report any reference-counted allocations that outlive
`main`.

## Roadmap

- [x] **Milestone 1 — Calculator**: Integer arithmetic and `print` compiled to a native binary.
- [x] **Milestone 2 — Basics**: `let`/`var` variables, `bool`, comparisons, logical operators, `if`/`else`, `while`/`break`/`continue`, `return`, user-defined functions, and type checking.
- [x] **Milestone 3 — Data**: `struct`, `str` (with interpolation), `List`, `for .. in`, and reference-counting / copy-on-write runtime.
- [ ] **Milestone 4 — Expressiveness**: `enum`, `match`, `Option`, `Result`, `?`, and generics.
- [ ] **Milestone 5 — Usability**: Modules, standard library, and `arara fmt`.
- [ ] **Milestone 6 — Speed**: RC elision, inlining, and LLVM release backend.

## License

MIT — see [LICENSE](LICENSE).
