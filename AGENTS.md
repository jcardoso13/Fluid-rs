# AGENTS.md — Fluid-rs

## Project Overview

**Fluid-rs** is a Rust port of [Fluid](https://github.com/sebastienros/fluid), the .NET
implementation of the **Liquid Template Language**. The goal is *behavioral parity*
with Fluid v3.0.1 — including its quirks — covering the core language: parser, AST,
values, scopes, all standard tags and the standard filter sets.

- **Crate name:** `fluid-rs` (lib name: `fluid_rs`)
- **Version:** 1.0.0
- **License:** MIT
- **Repository:** https://github.com/jcardoso13/Fluid-rs
- **Lines of code:** ~14,200 (src/) + tests
- **Unsafe code:** None — zero `unsafe` blocks

## Build & Test Commands

```sh
cargo build              # Debug build
cargo build --release    # Release build
cargo test               # Full test suite (unit + doctest + parity + extra filters)
cargo test --test parity # Golden-file parity tests only (126 cases)
cargo test --test fluid_v3 # Fluid v3 specific behavior tests
cargo bench              # Run criterion.rs benchmarks vs liquid crate
cargo doc --open         # Generate and open API docs
```

### Benchmarks

```sh
cargo bench              # Run all benchmarks (parse, render, loops, filters, etc.)
cargo bench -- parse     # Run only parsing benchmarks
cargo bench -- render    # Run only rendering benchmarks
```

Benchmark source: `benches/liquid_comparison.rs`
Templates: `benches/templates/` (copied from Fluid .NET `Fluid.Benchmarks/`)
Results: `benches/results/`

Benchmarks compare Fluid-rs against the `liquid` crate (0.26.11) using the same
templates and data model as the Fluid (.NET) BenchmarkDotNet suite.

### Regenerating Parity Goldens

```sh
tests/gen_expected.sh    # Requires .NET SDK + the fluid/Fluid reference project
```

The parity suite compares against checked-in goldens in `tests/cases/`. Regenerating
them requires the oracle harness (a small .NET program referencing the `fluid/Fluid`
project). Do not manually edit `.expected` files — regenerate from the oracle.

## Project Structure

```
src/
├── lib.rs              # Public API re-exports
├── parser.rs           # Recursive-descent parser (2,360 lines) — port of FluidParser.cs
├── ast.rs              # Statement/expression AST nodes (245 lines)
├── render.rs           # Statement/expression evaluation (1,475 lines)
├── value.rs            # Value model: truthiness, coercion, equality (1,094 lines)
├── context.rs          # TemplateOptions, TemplateContext, scopes, loaders (545 lines)
├── number.rs           # Decimal numbers with Ruby/Fluid v3 formatting (448 lines)
├── bigint.rs           # Arbitrary-precision BigInt/BigNumber (805 lines)
├── unicode.rs          # LiquidWhiteSpace, Ruby integer parsing (788 lines)
├── template.rs         # Template type (127 lines)
├── output.rs           # Output encoders (131 lines)
├── error.rs            # Error types (69 lines)
├── extra_tags.rs       # capture_json / capture_xml block tags (84 lines)
└── filters/
    ├── mod.rs          # FilterRegistry (185 lines)
    ├── string.rs       # 24 string filters (585 lines)
    ├── array.rs        # 18 array filters (802 lines)
    ├── number.rs       # 12 math filters (388 lines)
    ├── date.rs         # strftime date filters (676 lines)
    ├── misc.rs         # 14 utility filters (867 lines)
    ├── money.rs        # Opt-in Shopify money filters (386 lines)
    ├── color.rs        # Opt-in color filters (647 lines)
    └── extra_filters/  # CloudLiquid DataFilters port (~1,450 lines)
        ├── mod.rs
        ├── data.rs
        ├── locale.rs
        └── xml.rs

tests/
├── cases/              # 126 .liquid/.expected golden file pairs
├── parity.rs           # Golden-file parity test runner
├── fluid_v3.rs         # Fluid v3 specific behavior tests
├── extra_filters.rs    # DataFilters port tests
└── extra_tags.rs       # capture_json / capture_xml tests

docs/                   # Static documentation website (HTML/CSS/JS)
```

## Code Conventions

- **Edition:** 2021
- **No unsafe code** — this is a hard requirement
- **Error handling:** Use `LiquidError` / `Result<T>` from `error.rs`, not `anyhow` or `unwrap()` in library code
- **Dependencies:** Minimal — `serde_json`, `serde`, `rust_decimal`, `chrono`, `chrono-tz`, `md-5`, `sha1`, `sha2`, `hmac`
- **Formatting:** Standard `rustfmt` (default settings)
- **Naming:** Mirror the .NET Fluid naming where it aids parity (e.g., `TemplateOptions`, `FluidParserOptions` → `ParserOptions`)

## Behavioral Parity Rules

When modifying behavior, always check against the .NET Fluid reference. Key semantics
that must be preserved:

1. **Truthiness:** Only `nil`, `undefined`, and `false` are falsy. `0`, `""`, `empty`,
   `blank` are all truthy.
2. **Equality asymmetry:** `[] == nil` is true, `nil == []` is false. `1 == "1"` is
   false. `1.0 == 1` is true.
3. **Binary expressions render as left operand:** `{{ 2 == 3 }}` prints `2`, not `false`.
4. **Number formatting:** Ruby/Fluid v3 decimal semantics — `2.50` → `2.5`, `1.00` → `1.0`,
   small floats `< 0.0001` → scientific notation.
5. **Ruby floor division/modulo:** `-7 | modulo: 2 == 1`, `-7 | divided_by: 2 == -4`.
6. **Away-from-zero rounding:** `2.5 | round == 3`, `-2.5 | round == -3`.
7. **Whitespace control:** `{%-`/`-%}` matches `TextSpanStatement.PrepareBuffer` exactly.
8. **Right-to-left `and`/`or`:** Logical operators fold right-to-left and short-circuit.

See `docs/parity.html` for the full list and `tests/cases/` for golden-file validation.

## Key APIs

```rust
use fluid_rs::{Template, TemplateContext, TemplateOptions, Value};

// Parse and render
let template = Template::parse("Hello {{ name }}!")?;
let options = TemplateOptions::default();
let mut ctx = TemplateContext::new(&options);
ctx.set("name", Value::str("world"));
let output = template.render(&mut ctx)?;

// JSON interop
let value = fluid_rs::from_json(&serde_json::json!({"key": "value"}));

// Opt-in features
let options = TemplateOptions::default()
    .with_money_filters()
    .with_color_filters()
    .with_random_filter();

// CloudLiquid DataFilters
fluid_rs::extra_filters::register_filters(&mut options);

// CloudLiquid Extra Tags (capture_json, capture_xml)
fluid_rs::extra_tags::register_tags(&mut options.parser_options);
```

## Documentation

- `README.md` — Commercial landing page
- `docs/index.html` — Documentation site entry point
- `docs/language-reference.html` — Complete tag/filter reference
- `docs/api-reference.html` — Rust API documentation
- `docs/architecture.html` — Internal architecture deep-dive
- `docs/parity.html` — Behavioral parity details
- `docs/examples.html` — Examples cookbook
- https://docs.rs/fluid-rs — Auto-generated API docs

## Related Projects

- [LiquidGUI](https://github.com/jcardoso13/LiquidGUI) — Desktop workbench powered by Fluid-rs
- [LiquidConsole](https://github.com/jcardoso13/LiquidConsole-rs) — CLI for testing/diffing
- [RustCloudLiquid](https://github.com/jcardoso13/RustCloudLiquid) — Transform service
- [logicforge](https://github.com/jcardoso13/logicforge) — Workflow engine using Fluid-rs for Liquid activities
