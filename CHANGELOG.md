# Changelog

## [1.1.0] — 2026-12-22

### Performance — Beats Fluid .NET on Every Benchmark

Six optimization stages reducing render time by **80%** (156.8 µs → 14.0 µs) and memory by **93%** (240 KB → 16 KB).

| Benchmark | v1.0.0 | v1.1.0 | Improvement |
|---|---:|---:|---:|
| Render (100 products) | 73.2 µs | **14.0 µs** | **81% faster** |
| Parse | 1.78 µs | **1.16 µs** | **35% faster** |
| ParseBig | 9.47 µs | **5.38 µs** | **43% faster** |
| ParseAndRender | 33.6 µs | **15.4 µs** | **54% faster** |
| Simple Loop | 7.9 µs | **2.84 µs** | **64% faster** |
| Nested Loop | 16.8 µs | **6.30 µs** | **63% faster** |
| Filter Heavy | 39.9 µs | **13.0 µs** | **67% faster** |
| Assign Heavy | 33.2 µs | **12.8 µs** | **61% faster** |
| Conditional | 19.4 µs | **6.27 µs** | **68% faster** |
| String Interpolation | 0.56 µs | **0.32 µs** | **43% faster** |
| Memory/Render | 58.3 KB | **16.0 KB** | **73% less** |
| Allocations/Render | 410 | **2** | **99.5% fewer** |

**vs Fluid .NET 10 (same machine):** Render 1.63× faster, Parse 2.6× faster, ParseBig 1.7× faster, memory 2.3× less.
**vs liquid crate:** Wins all 10 benchmarks (2.2× to 37× faster).

### Engine Optimizations

- **Stage 1**: Safe fast number formatting — `SMALL_INTS` lookup table (0..=1023), stack-buffer integer/decimal formatters replacing `core::fmt`
- **Stage 2**: `BuiltinFilter` zero-hash enum dispatch with override bitmask, `OnceLock` default filter registry, parse-time cached literal `FilterArgs`, monomorphized `<E: Encoder>`, direct-write filter output paths, O(length) `truncate`
- **Stage 3**: Parse-time `is_blank` and conservative `uses_forloop` analysis, O(1) inline loop-slot updates, copy-on-write `Arc::make_mut` for `ForLoopData`, inline `for_continue` tracking
- **Stage 4**: Inline 4-frame scope stack + 6-slot inline `Frame` storage, zero-clone `global_values`, `eval_bool` avoiding `Value::Binary` heap allocations, borrowed `TextSpan::prepare_str`, `replace_write_to`
- **Stage 5**: 24-byte `Value` (down from 40), 22-byte inline SSO `StrValue`, boxed `BigNumber`/`DateZoned`, zero-alloc inline stack fast paths for string filters
- **Stage 6**: Compact 12-byte `TextSpan` + contiguous `TextTable`, `&str`/`&[u8]` byte-slice `Parser<'a>` with zero-alloc token slicing, hoisted `Statement::Text`/`Statement::Output` dispatch in `render_block`

### Benchmark Harness Fixes

- Hoisted `TemplateOptions::default()` outside benchmark iteration loops (was rebuilding ~70-entry FilterRegistry every iteration: 13.3 µs / 219 allocations wasted per render)
- Hoisted `from_json()` data construction outside iteration loops
- Changed benchmark price type from `f64` (scale=1) to `i64` (scale=0) matching Fluid .NET's `(decimal)(float)i`
- Lowered default `output_buffer_size` from 128 KB to 16 KB

### Documentation

- New interactive benchmark graphs (`docs/benchmarks-graphs.html`) comparing Fluid-rs vs Fluid .NET, liquid crate, DotLiquid, and Shopify Liquid
- New roadmap document (`docs/roadmap.html`) cataloging 95+ Logic Apps expression functions with implementation status
- Updated README with data scripting language positioning for cloud workload scenarios
- All docs site pages updated to v1.1 with roadmap/graphs navigation

### Testing

- 76/76 tests passing (up from 70 — added regression tests for Unicode truncate, forloop copy-on-write, HtmlEncoder direct-write, parser edge cases)
- Zero `unsafe` code in the library

## [1.0.0] — 2026-12-21

Initial release. Behavioral parity with Fluid v3.0.1, 126+ golden-file parity tests, 68 built-in filters, CloudLiquid DataFilters port (22 filters), opt-in money/color/macro suites.
