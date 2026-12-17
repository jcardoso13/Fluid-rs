# fluid-rs

A Rust port of [Fluid](https://github.com/sebastienros/fluid), the .NET
implementation of the **Liquid Template Language**.

The port aims for *behavioral parity* with the reference implementation —
including its quirks — covering the core language: parser, AST, values, scopes,
all standard tags and the standard filter sets. The .NET-specific integration
layers (MVC view engine, source generators, emit/reflection member access) are
out of scope.

## Usage

```rust
use fluid_rs::{Template, TemplateContext, TemplateOptions, Value};

let template = Template::parse("Hello {{ name }}!").unwrap();
let options = TemplateOptions::default();
let mut context = TemplateContext::new(&options);
context.set("name", Value::str("world"));

assert_eq!(template.render(&mut context).unwrap(), "Hello world!");
```

JSON can be turned into the value model directly:

```rust
let value = fluid_rs::from_json(&serde_json::json!({"items": [1, 2, 3]}));
```

`include`/`render` resolve templates through a `TemplateLoader`
(`FileSystemLoader` or `MemoryLoader`).

## Fidelity

Behavior targets **Fluid v3.0.1** (and its Shopify Liquid parity semantics)
and is validated by unit tests, 126 fixture cases in `tests/cases`, and the
dedicated Fluid v3 suite in `tests/fluid_v3.rs`. Key semantics preserved
deliberately include:

* only `nil`, `undefined` and `false` are falsy — `0`, `""`, `blank` and
  `empty` are truthy
* `==` is asymmetric for empty collections (`[] == nil` is true, `nil == []`
  is false); `1 == "1"` is false; `1.0 == 1` is true; `nil <= nil` is false
* binary expressions *render* as their left operand (`{{ 2 == 3 }}` prints `2`)
  but stringify to `"true"`/`"false"` for filters; `and`/`or` fold
  right-to-left and short-circuit
* comparison errors use the reference's asymmetric messages (`<` on mixed types
  raises `comparison of Integer with String failed`, `>` raises
  `comparison of Integer with other type failed`)
* numbers use `decimal` with Fluid v3 / Ruby formatting (`2.50` renders `2.5`,
  `1.00` renders `1.0`, small floats `< 0.0001` render `1.0e-06`), Ruby floor
  `divided_by` and `modulo` (`-7 | modulo: 2 == 1`), away-from-zero `round`
  (including negative digits), and automatic promotion to unbounded `BigNumber`
  integers and floats (with Ruby `Integer#size`, `Integer#[]` bit indexing, and
  JSON string quoting outside `i64`)
* first-class `Range` values (`assign r = (1..3)`), `self` (`Liquid::SelfDrop`)
  variable access across scopes and `render` partials, and `Empty`/`Blank`
  literals
* whitespace control (`{%-`/`-%}`) matches `TextSpanStatement.PrepareBuffer`
  with ASCII `LiquidWhiteSpace` (including NUL trimming and non-greedy mode);
  whitespace inside `{% capture %}` is preserved while blank enclosing blocks
  suppress their whitespace
* `cycle` counters are shared between literal-only unnamed cycles with the same
  shape; `forloop`/`parentloop`/`tablerowloop` expose the reference member set
  (`render ... for` binds `forloop`, `include ... for` does not); `{% include %}`
  is disallowed inside `{% render %}`
* `for` treats empty strings as empty collections, strings as single-item
  collections and hashes as `[key, value]` pairs; `offset: continue` cursors
  are shared per source/identifier; negative/zero limits and out-of-range
  offsets match Fluid v3
* `increment` echoes the pre-increment value, `decrement` the post-decrement
  one, both in a `$$incdec$$$` shadow namespace
* standard filters include `squish` and `h` (HTML escape alias with
  `Encode = false` to avoid double-encoding), Ruby `strftime` flags and time
  zone names (`TemplateOptions::time_zone` / `now`), exact-fit `truncatewords`,
  and `System.Text.Json`-compatible `json` escaping
* parser options match `FluidParserOptions` defaults: `allow_liquid_tag`,
  `allow_parentheses`, `allow_functions`, `allow_trailing_question_mark`, and
  `allow_string_escape_sequences` are all `false` by default, and
  `max_parser_recursion_depth` defaults to `200`

Known, intentional differences:

* strings are indexed by Unicode scalar values rather than UTF-16 code units
* culture is fixed to invariant (the reference's culture-sensitive number/date
  output has no equivalent here)
* `format_number` / `format_string` / `format_date` support the common .NET
  format specifiers, not the full grammar

## Fluid v3 Opt-in Features

### Macros, `from`, and Function Calls

Enable `allow_functions` on `TemplateOptions` / `ParserOptions` to use
`{% macro %}`, `{% from '...' import ... %}`, and host `Value::native_function`:

```rust
use fluid_rs::{Template, TemplateContext, TemplateOptions};

let mut options = TemplateOptions::default();
options.allow_functions = true;
let tpl = Template::parse_with(
    "{% macro greet(name, greeting='Hello') %}{{ greeting }} {{ name }}!{% endmacro %}{{ greet('world') }}",
    options.parser_options(),
).unwrap();
let mut ctx = TemplateContext::new(&options);
assert_eq!(tpl.render(&mut ctx).unwrap(), "Hello world!");
```

### Opt-in Standard Filter Suites (`money`, `color`, `random`)

Matching Fluid v3, Shopify money filters, color filters, and `random` are
opt-in via `TemplateOptions` builders:

```rust
use fluid_rs::{MoneyCurrency, MoneyOptions, TemplateOptions};

let mut options = TemplateOptions::default()
    .with_money_filters()   // money, money_with_currency, money_without_currency, money_without_trailing_zeros
    .with_color_filters()   // color_to_rgb, color_to_hex, color_to_hsl, color_extract, color_modify,
                            // color_brightness, color_saturate, color_desaturate, color_lighten,
                            // color_darken, color_difference, brightness_difference, color_contrast
    .with_random_filter();  // random (requires min, max)

options.money = MoneyOptions::default()
    .with_currency(MoneyCurrency::new("XYZ", "Ξ", 4));
```

## Layout

| Module | Role |
| --- | --- |
| `parser` | recursive-descent port of `FluidParser.cs` with `MaxRecursionDepth` guard |
| `ast` | statement/expression nodes mirroring `Fluid/Ast/*` |
| `value` | `Value` model: truthiness, coercion, equality, ordering, `Range`, `SelfRef`, `Function` |
| `number` | `decimal` numbers with Fluid v3 / Ruby formatting & rounding rules |
| `bigint` | unbounded `BigInt` / `BigNumber` arithmetic, Ruby `size`, and float formatting |
| `unicode` | `LiquidWhiteSpace`, Ruby integer parsing, and Unicode casing/comparison helpers |
| `context` | `TemplateOptions`, `TemplateContext`, `time_zone`/`now`, scope & render isolation |
| `render` | statement/expression evaluation, `Completion` & interrupt propagation |
| `filters` | string / array / number / misc / date standard filters + opt-in `money`, `color`, `random` |
| `filters::extra_filters` | CloudLiquid's `DataFilters` filter set (register explicitly) |
| `extra_tags` | CloudLiquid's `capture_json` / `capture_xml` block tags |

Two extension points back the CloudLiquid port: `FilterRegistry::register` for
filters, and `ParserOptions::custom_blocks` for identifier block tags (the
`FluidParser.RegisterIdentifierBlock` equivalent).

## Extra filters (`DataFilters` port)

`src/filters/extra_filters/` ports CloudLiquid's `DataFilters.cs` — 22
data-manipulation filters that sit *outside* the core Liquid set. They are
opt-in, exactly like the reference `DataFilters.RegisterFilters(options)`:

```rust
let mut options = TemplateOptions::default();
fluid_rs::extra_filters::register_filters(&mut options);
```

| | | |
| --- | --- | --- |
| `padleft` / `padright` | `json_no_brackets` | `xml` |
| `secret` | `is_null_or_empty` | `liquidcontains` |
| `datatype` | `convert_to_number` | `string` |
| `is_loop` | `clear_nulls` | `create_object` |
| `create_list` | `add_to_list` | `remove_from_list` |
| `log` | `remove_property` | `add_property` / `set_property` |
| `coalesce` | `format_date_time` | |

Behavioral parity with the reference was verified against the actual .NET
implementation (including its quirks): `xml` reproduces the WCF
`JsonReaderWriterFactory` mapping with `type="…"` attributes, its
`Encoding.ASCII` non-ASCII mangling and its invalid-name form; `string` keeps
`Convert.ToString` output (`True`, `System.Object[]`, …); `json_no_brackets`
keeps the `Substring` quirks (`nil` → `ul`) and its errors; `format_date_time`
follows `DateTime.ToString(format, culture)` for `en-US`, `pt-PT`, `pt-BR`,
`es-ES`, `fr-FR`, `de-DE` and `it-IT` (month/day names, standard patterns and
separators are verbatim `CultureInfo` data). See the module docs
(`src/filters/extra_filters/mod.rs`) for the full semantics, quirks and known
differences.

## Tests

```shell
cargo test                  # unit tests + doctest + parity suite + extra filters
tests/gen_expected.sh       # regenerate goldens from the .NET oracle
```

The parity suite compares against checked-in goldens; regenerating them
requires the oracle harness (a small .NET program referencing the `fluid/Fluid`
project — see `tests/gen_expected.sh`).
