<div align="center">

# Fluid-rs

### The Liquid Template Language for Rust — with .NET Fluid parity

**A production-grade, behaviorally-accurate Rust implementation of the [Liquid](https://shopify.github.io/liquid/) template language, ported from [Fluid](https://github.com/sebastienros/fluid) v3.0.1.**

[![crates.io](https://img.shields.io/crates/v/fluid-rs.svg?style=flat-square&color=0574BF)](https://crates.io/crates/fluid-rs)
[![docs.rs](https://img.shields.io/docsrs/fluid-rs?style=flat-square&color=0574BF)](https://docs.rs/fluid-rs)
[![License: MIT](https://img.shields.io/badge/License-MIT-FFC400.svg?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.70%2B-070F26.svg?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Tests](https://img.shields.io/badge/tests-126%2B%20parity%20cases-38BDF8.svg?style=flat-square)](tests/)

[📖 **Full Documentation**](docs/index.html) · [🚀 Quick Start](#-quick-start) · [📦 Installation](#-installation) · [🏗️ Architecture](#-architecture) · [📚 Language Reference](docs/language-reference.html)

---

</div>

## 💧 Why Fluid-rs?

Liquid is the template language powering **Shopify themes**, **Jekyll**, and countless CMS platforms. If you're building in Rust and need Liquid rendering, you shouldn't have to choose between correctness and performance.

**Fluid-rs gives you both.** It's a meticulous port of the .NET [Fluid](https://github.com/sebastienros/fluid) engine — the most complete Liquid implementation outside of Ruby — preserving not just the documented behavior, but the *quirks* that real-world templates depend on.

```rust
use fluid_rs::{Template, TemplateContext, TemplateOptions, Value};

let template = Template::parse("Hello {{ name | capitalize }}!").unwrap();
let options = TemplateOptions::default();
let mut context = TemplateContext::new(&options);
context.set("name", Value::str("world"));

assert_eq!(template.render(&mut context).unwrap(), "Hello World!");
```

---

## ✨ What Makes It Different

| | Fluid-rs | Other Rust Liquid crates |
|---|:---:|:---:|
| **Behavioral parity with Fluid v3.0.1** | ✅ Full | ❌ Partial |
| **Ruby/Shopify semantic quirks preserved** | ✅ Yes | ❌ No |
| **126+ golden-file parity tests** | ✅ Yes | ❌ No |
| **BigNumber arbitrary precision** | ✅ Yes | ❌ No |
| **Decimal number formatting (Ruby-style)** | ✅ Yes | ❌ No |
| **Whitespace control (`{%-` `-%}`)** | ✅ Exact | ⚠️ Approximate |
| **Opt-in Fluid v3 features** (macros, money, color) | ✅ Yes | ❌ No |
| **CloudLiquid DataFilters port** | ✅ 22 filters | ❌ No |
| **Zero unsafe code** | ✅ Yes | ⚠️ Varies |

---

## 🎯 Feature Highlights

### Core Language — Complete

```mermaid
mindmap
  root((Fluid-rs))
    Parser
      Recursive descent
      MaxRecursionDepth guard
      FluidParserOptions parity
    AST
      Statement nodes
      Expression nodes
      Fluid/Ast mirror
    Values
      Truthiness rules
      Coercion semantics
      Range / SelfRef / Function
    Numbers
      Decimal precision
      Ruby formatting
      BigNumber promotion
    Tags
      assign capture if case
      for tablerow cycle
      include render liquid
      comment raw
    Filters
      String array number
      Date misc math
      68 built-in filters
```

### Behavioral Fidelity — The Quirks Matter

Fluid-rs doesn't just implement the Liquid *specification* — it implements Fluid's *interpretation* of it, including edge cases that production templates rely on:

<details>
<summary><b>Truthiness</b> — only <code>nil</code>, <code>undefined</code>, and <code>false</code> are falsy</summary>

```liquid
{% if 0 %}truthy{% endif %}        ← renders "truthy"
{% if "" %}truthy{% endif %}       ← renders "truthy"  
{% if empty %}truthy{% endif %}    ← renders "truthy"
{% if blank %}truthy{% endif %}    ← renders "truthy"
```
</details>

<details>
<summary><b>Equality asymmetry</b> — <code>[] == nil</code> is true, but <code>nil == []</code> is false</summary>

```liquid
{{ [] == nil }}   ← true
{{ nil == [] }}   ← false
{{ 1 == "1" }}    ← false
{{ 1.0 == 1 }}    ← true
{{ nil <= nil }}  ← false
```
</details>

<details>
<summary><b>Number formatting</b> — Ruby/Fluid v3 decimal semantics</summary>

```liquid
{{ 2.50 }}           ← "2.5"
{{ 1.00 }}           ← "1.0"
{{ 0.000001 }}       ← "1.0e-06"
{{ -7 | modulo: 2 }} ← "1"  (Ruby floor modulo)
{{ 2.5 | round }}    ← "3"  (away from zero)
```
</details>

<details>
<summary><b>Binary expressions render as left operand</b></summary>

```liquid
{{ 2 == 3 }}                    ← renders "2" (not "false"!)
{{ 2 == 3 | json }}             ← renders "false" (stringified for filters)
```
</details>

<details>
<summary><b>Whitespace control</b> — exact <code>TextSpanStatement.PrepareBuffer</code> port</summary>

```liquid
Hello {{- "world" -}} !         ← "Helloworld!"
{% capture x %}  hi  {% endcapture %}  ← preserves inner whitespace
```
</details>

---

## 🚀 Quick Start

### Installation

Add to your `Cargo.toml`:

```toml
[dependencies]
fluid-rs = "1.0"
serde_json = "1"  # optional, for JSON interop
```

### Your First Template

```rust
use fluid_rs::{Template, TemplateContext, TemplateOptions, Value};

fn main() -> fluid_rs::Result<()> {
    // Parse a template
    let template = Template::parse(
        "Hello {{ user.name | capitalize }}! You have {{ orders.size }} orders."
    )?;

    // Build a context
    let options = TemplateOptions::default();
    let mut context = TemplateContext::new(&options);
    
    // Set variables (from JSON, or programmatically)
    let data = fluid_rs::from_json(&serde_json::json!({
        "user": { "name": "ada" },
        "orders": [1, 2, 3]
    }));
    context.set("user", data.get("user").unwrap());
    context.set("orders", data.get("orders").unwrap());

    // Render
    let output = template.render(&mut context)?;
    println!("{output}");  // "Hello Ada! You have 3 orders."
    
    Ok(())
}
```

### JSON Interop

```rust
// Convert any serde_json::Value into the Liquid value model
let value = fluid_rs::from_json(&serde_json::json!({
    "items": [1, 2, 3],
    "nested": { "key": "value" }
}));

// The whole document is also accessible as `data` in templates
// {{ data.items.size }} → 3
```

### Template Loading (include/render)

```rust
use fluid_rs::{FileSystemLoader, MemoryLoader, TemplateContext, TemplateOptions};

// Load templates from the filesystem
let loader = FileSystemLoader::new("./templates");
let mut options = TemplateOptions::default();
options.loader = Some(Box::new(loader));

// Or from memory
let loader = MemoryLoader::new()
    .with_template("header", "<h1>{{ title }}</h1>")
    .with_template("footer", "<p>&copy; 2024</p>");
```

---

## 🏗️ Architecture

```mermaid
flowchart TB
    subgraph Input["Template Source"]
        T["{{ user.name }}<br/>{% for item in items %}"]
    end

    subgraph Parser["parser.rs (2,360 lines)"]
        LEX["Lexer<br/>tokens + spans"]
        PARSE["Recursive Descent<br/>MaxRecursionDepth=200"]
        AST["AST Nodes<br/>Statement · Expression"]
        LEX --> PARSE --> AST
    end

    subgraph Render["render.rs (1,475 lines)"]
        EVAL["Expression Eval"]
        STMT["Statement Exec"]
        COMP["Completion<br/>& Interrupt"]
        EVAL --- STMT --- COMP
    end

    subgraph Values["value.rs (1,094 lines)"]
        V["Value enum"]
        TRUTH["Truthiness"]
        COERCE["Coercion"]
        EQ["Equality/Ordering"]
        RANGE["Range · SelfRef<br/>Function · DateTime"]
        V --- TRUTH --- COERCE --- EQ --- RANGE
    end

    subgraph Numbers["number.rs + bigint.rs"]
        DEC["Decimal<br/>(rust_decimal)"]
        BIG["BigNumber<br/>arbitrary precision"]
        RUBY["Ruby formatting<br/>& rounding"]
        DEC --- BIG --- RUBY
    end

    subgraph Filters["filters/ (4,200+ lines)"]
        STR["string.rs<br/>24 filters"]
        ARR["array.rs<br/>18 filters"]
        NUM["number.rs<br/>12 filters"]
        DATE["date.rs<br/>strftime"]
        MISC["misc.rs<br/>14 filters"]
        MONEY["money.rs (opt-in)"]
        COLOR["color.rs (opt-in)"]
        EXTRA["extra_filters/<br/>22 DataFilters"]
    end

    subgraph Context["context.rs"]
        OPTS["TemplateOptions"]
        CTX["TemplateContext"]
        SCOPE["Scope chain"]
        TZ["time_zone / now"]
        LOADER["TemplateLoader"]
    end

    T --> LEX
    AST --> EVAL
    EVAL --> V
    STMT --> CTX
    EVAL --> Filters
    V --> Numbers
    CTX --> SCOPE
    CTX --> LOADER
```

### Module Overview

| Module | Lines | Role |
|---|---:|---|
| `parser` | 2,360 | Recursive-descent port of `FluidParser.cs` with recursion guard |
| `render` | 1,475 | Statement/expression evaluation, `Completion` & interrupt propagation |
| `value` | 1,094 | `Value` model: truthiness, coercion, equality, ordering, `Range`, `SelfRef` |
| `unicode` | 788 | `LiquidWhiteSpace`, Ruby integer parsing, Unicode casing helpers |
| `bigint` | 805 | Unbounded `BigInt`/`BigNumber` arithmetic, Ruby `size`, float formatting |
| `context` | 545 | `TemplateOptions`, `TemplateContext`, scopes, loaders, time zones |
| `number` | 448 | `decimal` numbers with Fluid v3/Ruby formatting & rounding |
| `ast` | 245 | Statement/expression nodes mirroring `Fluid/Ast/*` |
| `filters/` | ~4,200 | String, array, number, date, misc + opt-in money/color/random |
| `filters/extra_filters/` | ~1,450 | CloudLiquid's `DataFilters` — 22 data-manipulation filters |

---

## 🎛️ Opt-In Feature Suites

### Fluid v3 Macros & Functions

Enable `allow_functions` to use `{% macro %}`, `{% from %}`, and host functions:

```rust
let mut options = TemplateOptions::default();
options.allow_functions = true;

let tpl = Template::parse_with(
    r#"{% macro greet(name, greeting='Hello') %}{{ greeting }} {{ name }}!{% endmacro %}
       {{ greet('world') }}"#,
    options.parser_options(),
)?;
// → "Hello world!"
```

### Money Filters (Shopify)

```rust
use fluid_rs::{MoneyCurrency, MoneyOptions, TemplateOptions};

let mut options = TemplateOptions::default()
    .with_money_filters();

options.money = MoneyOptions::default()
    .with_currency(MoneyCurrency::new("EUR", "€", 2));

// {{ 1234.5 | money }} → "€1,234.50"
// {{ 1234.5 | money_with_currency }} → "€1,234.50 EUR"
```

### Color Filters

```rust
let options = TemplateOptions::default()
    .with_color_filters();

// {{ '#ff0000' | color_to_rgb }} → "rgb(255, 0, 0)"
// {{ '#ff0000' | color_brightness }} → "128"
// {{ '#ff0000' | color_lighten: 20 }} → "#ff6666"
```

### CloudLiquid DataFilters (22 extra filters)

```rust
let mut options = TemplateOptions::default();
fluid_rs::extra_filters::register_filters(&mut options);

// padleft, padright, secret, xml, json_no_brackets, datatype,
// create_object, create_list, add_to_list, coalesce,
// format_date_time (culture-aware), and more...
```

| | | |
|---|---|---|
| `padleft` / `padright` | `json_no_brackets` | `xml` |
| `secret` | `is_null_or_empty` | `liquidcontains` |
| `datatype` | `convert_to_number` | `string` |
| `is_loop` | `clear_nulls` | `create_object` |
| `create_list` | `add_to_list` | `remove_from_list` |
| `log` | `remove_property` | `add_property` / `set_property` |
| `coalesce` | `format_date_time` | |

### CloudLiquid Extra Tags (`capture_json` / `capture_xml`)

Two block tags ported from CloudLiquid's `Fluid/Filters/Tags`. Opt-in via:

```rust
let mut options = TemplateOptions::default();
fluid_rs::extra_tags::register_tags(&mut options.parser_options);
```

**`{% capture_json identifier %} ... {% endcapture_json %}`** — renders the body, parses it as a JSON object, stores under `identifier`. ISO-8601 strings become date values.

```liquid
{% capture_json config %}{"name":"app","created":"2024-01-15T00:00:00Z"}{% endcapture_json %}
{{ config.name }}     ← "app"
{{ config.created }}  ← date value
```

**`{% capture_xml identifier %} ... {% endcapture_xml %}`** — renders the body, parses it as XML, stores under `identifier`. Root element name is the top-level key; repeated siblings collapse to arrays. Attributes, comments, and mixed text are dropped (reference quirk).

```liquid
{% capture_xml doc %}<order><item>Widget</item><item>Gadget</item></order>{% endcapture_xml %}
{{ doc.order.item }}  ← ["Widget", "Gadget"]
```

---

## 📚 Language Reference

### Tags

| Tag | Description |
|---|---|
| `{% assign %}` | Assign a value to a variable |
| `{% capture %}` | Capture output into a variable |
| `{% if %}` / `{% elsif %}` / `{% else %}` | Conditional logic |
| `{% case %}` / `{% when %}` | Multi-way branching |
| `{% for %}` | Loop over collections (with `forloop` object) |
| `{% tablerow %}` | HTML table generation (with `tablerowloop`) |
| `{% cycle %}` | Cycle through values |
| `{% include %}` | Include a template (shared scope) |
| `{% render %}` | Render a template (isolated scope) |
| `{% liquid %}` | Compact tag syntax |
| `{% comment %}` | Block comment |
| `{% raw %}` | Unprocessed output |
| `{% increment %}` / `{% decrement %}` | Counter variables |
| `{% macro %}` / `{% from %}` | *Opt-in:* reusable macros |
| `{% capture_json %}` / `{% capture_xml %}` | *Opt-in:* CloudLiquid data capture tags |

### Filters (68 built-in)

<details>
<summary><b>String filters (24)</b></summary>

`append` `capitalize` `downcase` `upcase` `strip` `lstrip` `rstrip` `strip_newlines` `newlines_to_br` `replace` `replace_first` `remove` `remove_first` `split` `truncate` `truncatewords` `upcase` `capitalize` `escape` `escape_once` `url_encode` `url_decode` `slice` `squish` `h`

</details>

<details>
<summary><b>Array filters (18)</b></summary>

`join` `first` `last` `size` `reverse` `sort` `sort_natural` `uniq` `compact` `concat` `map` `where` `sum` `find` `find_index` `reject` `group_by` `sample`

</details>

<details>
<summary><b>Number/Math filters (12)</b></summary>

`abs` `ceil` `floor` `round` `divided_by` `minus` `plus` `times` `modulo` `at_least` `at_most` `default`

</details>

<details>
<summary><b>Date filters</b></summary>

`date` — full Ruby `strftime` support with Fluid v3 flags and IANA time zone names

</details>

<details>
<summary><b>Type/Utility filters (14)</b></summary>

`json` `json_no_brackets` `inspect` `size` `empty` `blank` `nil` `hash` `md5` `sha1` `sha256` `hmac_sha1` `hmac_sha256` `base64_encode` `base64_decode`

</details>

📖 **[Complete language reference →](docs/language-reference.html)**

---

## 🧪 Testing & Parity

```shell
cargo test                  # unit tests + doctests + parity suite + extra filters
tests/gen_expected.sh       # regenerate goldens from the .NET oracle
```

The parity suite validates against **126 golden-file test cases** in `tests/cases/`, plus the dedicated Fluid v3 suite in `tests/fluid_v3.rs`. Goldens are generated from the actual .NET Fluid implementation — when Fluid-rs and Fluid disagree, the test fails.

```
tests/
├── cases/           # 126 .liquid/.expected golden file pairs
├── parity.rs        # Golden-file parity test runner
├── fluid_v3.rs      # Fluid v3 specific behavior tests
├── extra_filters.rs # DataFilters port tests
└── extra_tags.rs    # capture_json / capture_xml tests
```

---

## 🔧 Parser Options

Matching `FluidParserOptions` defaults:

```rust
let mut options = TemplateOptions::default();

options.parser_options.allow_liquid_tag = false;              // {% liquid %}
options.parser_options.allow_parentheses = false;             // (expr)
options.parser_options.allow_functions = false;               // macros, from
options.parser_options.allow_trailing_question_mark = false;  // foo?
options.parser_options.allow_string_escape_sequences = false; // \n in strings
options.parser_options.max_parser_recursion_depth = 200;
```

---

## 📊 Benchmarks

Fluid-rs includes a [criterion.rs](https://github.com/bheisler/criterion.rs) benchmark suite that mirrors the [Fluid (.NET) BenchmarkDotNet benchmarks](https://github.com/sebastienros/fluid/tree/main/Fluid.Benchmarks), using the same templates and data model.

```shell
cargo bench    # run all benchmarks
```

### Results vs `liquid` crate (0.26.11)

| Benchmark | Fluid-rs | liquid | Winner |
|---|---:|---:|---|
| **Parse** (product.liquid) | **1.78 µs** | 25.53 µs | **Fluid-rs 14.4× faster** |
| **ParseBig** (blogpost.liquid) | **9.56 µs** | 198.30 µs | **Fluid-rs 20.7× faster** |
| Render (100 products) | 157.95 µs | 135.50 µs | liquid 1.17× faster |
| ParseAndRender | 159.94 µs | 161.00 µs | ~tie |
| Simple Loop (100 items) | 43.34 µs | 24.06 µs | liquid 1.80× faster |
| Nested Loop (10×10) | 68.46 µs | 48.08 µs | liquid 1.42× faster |
| Filter Heavy (4 filters) | 69.12 µs | 46.04 µs | liquid 1.50× faster |
| Conditional (if/else) | 72.49 µs | 42.62 µs | liquid 1.70× faster |
| String Interpolation | 15.52 µs | 0.71 µs | liquid 21.9× faster |

### vs Fluid (.NET) — published results

| Method | Fluid (.NET) | Fluid-rs |
|---|---:|---:|
| Parse | 1.411 µs | 1.78 µs |
| ParseBig | 5.933 µs | 9.56 µs |
| Render | 13.454 µs | 157.95 µs |

*Different hardware/runtimes — approximate comparison only.*

### Why the tradeoff?

- **Parsing**: Fluid-rs uses a hand-written recursive descent parser (14–20× faster than `liquid`'s pest-based parser)
- **Rendering**: Fluid-rs prioritizes **behavioral parity** — `Arc`-based values, full scope chain model, exact Fluid quirks. The `liquid` crate trades parity for speed with a simpler value model.

📊 **[Full benchmark documentation →](docs/benchmarks.html)** · [Source →](benches/liquid_comparison.rs) · [Raw results →](benches/results/)

---

## 🌐 Ecosystem

Fluid-rs is the engine powering a family of Liquid tools:

```mermaid
flowchart LR
    FR["Fluid-rs<br/>core engine"] --> LG["LiquidGUI<br/>desktop workbench"]
    FR --> LFC["LiquidConsole<br/>CLI tool"]
    FR --> RCL["RustCloudLiquid<br/>transform service"]
    RCL --> AZ["AzureLiquid<br/>Azure Functions"]
    RCL --> OS["OpenshiftLiquid<br/>OpenShift"]
    FR --> LFCORE["logicforge-core<br/>Liquid activity"]
```

| Project | Description |
|---|---|
| [LiquidGUI](https://github.com/jcardoso13/LiquidGUI) | GPU-accelerated desktop workbench for Liquid |
| [LiquidConsole](https://github.com/jcardoso13/LiquidConsole-rs) | CLI for exercising and diffing Liquid implementations |
| [RustCloudLiquid](https://github.com/jcardoso13/RustCloudLiquid) | JSON/CSV/XML → Liquid transform service |
| [logicforge](https://github.com/jcardoso13/logicforge) | Workflow engine with Liquid template activity |

---

## 📖 Documentation

| Resource | Link |
|---|---|
| 📘 Full documentation site | [docs/index.html](docs/index.html) |
| 🚀 Getting started guide | [docs/getting-started.html](docs/getting-started.html) |
| 📚 Language reference | [docs/language-reference.html](docs/language-reference.html) |
| 🔌 API reference | [docs/api-reference.html](docs/api-reference.html) |
| 🏗️ Architecture deep-dive | [docs/architecture.html](docs/architecture.html) |
| 📊 Benchmarks | [docs/benchmarks.html](docs/benchmarks.html) |
| 🎯 Parity & fidelity details | [docs/parity.html](docs/parity.html) |
| 📦 Examples cookbook | [docs/examples.html](docs/examples.html) |
| 📋 crates.io | [crates.io/crates/fluid-rs](https://crates.io/crates/fluid-rs) |
| 📖 docs.rs | [docs.rs/fluid-rs](https://docs.rs/fluid-rs) |

---

## ⚖️ Known Differences from .NET Fluid

These are intentional and documented:

| Difference | Reason |
|---|---|
| Strings indexed by Unicode scalar values, not UTF-16 | Rust `char` semantics |
| Culture fixed to invariant | .NET culture-sensitive formatting has no Rust equivalent |
| `format_number`/`format_string`/`format_date` support common .NET specifiers | Full .NET format grammar is impractical |

---

## 📄 License

MIT — see [LICENSE](LICENSE) for details.

---

<div align="center">

**Built with 💙 in Rust**

[Report an issue](https://github.com/jcardoso13/Fluid-rs/issues) · [Contribute](https://github.com/jcardoso13/Fluid-rs/pulls) · [Star on GitHub](https://github.com/jcardoso13/Fluid-rs)

</div>
