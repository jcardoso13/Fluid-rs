# Fluid-rs Benchmark Results

Run on: 2026-12-21 19:53
Machine: Linux aarch64
Rust: rustc 1.100.1 (20ddd0171 2026-11-25)

## Methodology

Benchmarks mirror the Fluid (.NET) BenchmarkDotNet suite in `Fluid.Benchmarks`.
Templates are copied verbatim from `fluid/Fluid.Benchmarks/`.
Data model: 100 products with name, price, description (Lorem ipsum).

Tool: criterion.rs 0.5 (50 samples, 500ms warmup, 3s measurement)

Run with: `cargo bench`

## Results Summary

| Benchmark | Fluid-rs | liquid 0.26.11 | Winner | Ratio |
|---|---:|---:|---|---:|
| Parse (product.liquid) | 1.78 µs | 25.53 µs | **Fluid-rs** | **14.4x faster** |
| ParseBig (blogpost.liquid) | 9.56 µs | 198.30 µs | **Fluid-rs** | **20.7x faster** |
| Render (100 products) | 157.95 µs | 135.50 µs | liquid | 1.17x slower |
| ParseAndRender (100 products) | 159.94 µs | 161.00 µs | ~tie | 0.99x |
| Simple Loop (100 items) | 43.34 µs | 24.06 µs | liquid | 1.80x slower |
| Nested Loop (10x10) | 68.46 µs | 48.08 µs | liquid | 1.42x slower |
| Filter Heavy (50 items, 4 filters) | 69.12 µs | 46.04 µs | liquid | 1.50x slower |
| Assign Heavy (100 items, 5 assigns) | 108.43 µs | 101.32 µs | liquid | 1.07x slower |
| Conditional (100 items, if/else) | 72.49 µs | 42.62 µs | liquid | 1.70x slower |
| String Interpolation (4 vars) | 15.52 µs | 0.71 µs | liquid | 21.9x slower |

## Fluid (.NET) Reference Results

From Fluid's published benchmarks (Apple M4 Pro, .NET 10, BenchmarkDotNet v0.15.8):

| Method | Mean | Allocated |
|---|---:|---:|
| Fluid_Parse | 1.411 µs | 2.45 KB |
| Fluid_ParseBig | 5.933 µs | 9.3 KB |
| Fluid_Render | 13.454 µs | 36.28 KB |

Source: https://github.com/sebastienros/fluid/blob/main/docs/_content/fluid/benchmarks.md

## Analysis

### Parsing — Fluid-rs dominates
- **14-20x faster** than the `liquid` crate at parsing
- Comparable to Fluid (.NET) itself (1.78 µs vs 1.41 µs on different hardware)
- The `liquid` crate uses pest (PEG parser generator) which has higher parsing overhead
- Fluid-rs uses a hand-written recursive descent parser optimized for Liquid

### Rendering — liquid crate is faster
- The `liquid` crate is 1.1-1.8x faster at rendering in most scenarios
- This is expected: Fluid-rs prioritizes **behavioral parity** with Fluid (.NET) over raw speed
- Fluid-rs uses `Arc` for shared values and maintains Fluid's exact value semantics
- The `liquid` crate uses a simpler value model with fewer allocations

### String interpolation — significant gap
- The `liquid` crate is ~22x faster at simple variable interpolation
- Fluid-rs has more overhead per variable lookup due to its scope chain model
- This is the cost of Fluid's flexible scoping semantics (include/render isolation, etc.)

### ParseAndRender — competitive
- When parsing + rendering are combined, Fluid-rs is competitive (0.99x)
- Fluid-rs's fast parsing offsets its slower rendering for one-shot templates
