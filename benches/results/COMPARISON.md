# Fluid-rs vs Fluid C# — Apples-to-Apples Benchmark Comparison

Date: 2026-12-21
Machine: Linux ARM64 (aarch64) — Omarchy
CPU: ARM64 (same architecture for both)
.NET: 10.0.16 (Arm64 RyuJIT AdvSIMD)
Rust: 1.100.1
BenchmarkDotNet: v0.14.0 (ShortRun: 3 iterations, 3 warmups)
criterion.rs: 0.5 (100 samples, 500ms warmup, 3s measurement)

Both benchmarks use the SAME templates (product.liquid, blogpost.liquid from Fluid.Benchmarks)
and the SAME data model (100 products with name, price, description).

---

## HEAD-TO-HEAD: Same Machine, Same Templates

| Benchmark | Fluid C# (.NET 10) | Fluid-rs (Tier 1 final) | Winner | Ratio |
|---|---:|---:|---|---:|
| **Parse** (product.liquid) | 2.959 µs | **1.78 µs** | **Fluid-rs** | **1.66x faster** |
| **ParseBig** (blogpost.liquid) | 9.411 µs | 9.32 µs | **Fluid-rs** | **1.01x faster** |
| **Render** (100 products) | **23.099 µs** | 75.52 µs | **Fluid C#** | **3.27x faster** |
| **ParseAndRender** | **27.040 µs** | 77.80 µs | **Fluid C#** | **2.88x faster** |

### Memory Allocated (per operation)

| Benchmark | Fluid C# | Fluid-rs | Ratio |
|---|---:|---:|---:|
| Parse | 2.54 KB | 5.91 KB | 2.3x more |
| ParseBig | 7.35 KB | not measured | — |
| Render | 36.31 KB | 126.08 KB | 3.5x more |
| ParseAndRender | 39.53 KB | 131.99 KB | 3.3x more |

Fluid-rs render: **1,228 allocations** per operation (avg 105 bytes each).

---

## Fluid-rs: Baseline → After All Tier 1 Optimizations

| Benchmark | Baseline | After Tier 1 | Improvement |
|---|---:|---:|---:|
| Parse | 1.76 µs | 1.78 µs | ~1% (noise) |
| ParseBig | 9.18 µs | 9.32 µs | ~2% (noise) |
| **Render** | 156.82 µs | **75.52 µs** | **52% faster** |
| **ParseAndRender** | 160.07 µs | **77.80 µs** | **51% faster** |
| **Simple Loop** | 43.59 µs | **27.09 µs** | **38% faster** |
| **Nested Loop** | 68.51 µs | **35.55 µs** | **48% faster** |
| Filter Heavy | 68.59 µs | 64.23 µs | 6% faster |
| **Assign Heavy** | 109.46 µs | **61.85 µs** | **43% faster** |
| **Conditional** | 72.38 µs | **39.72 µs** | **45% faster** |
| String Interpolation | 15.45 µs | 15.00 µs | 3% faster |

All 70 tests pass — zero parity regressions.

---

## Tier 1 Optimizations Applied

| # | Optimization | Impact | Parity Risk |
|---|---|---|---|
| 1 | **Inline scope slots** (3 per frame, like Fluid C# `Scope.InlineCapacity`) | Major | Zero |
| 2 | **TextSpan::prepare byte-based** (eliminated `Vec<char>` allocation) | Major | Zero |
| 3 | **Output buffer pre-allocation** (16KB configurable via `output_buffer_size`) | Minor | Zero |
| 4 | **Dict::get/insert/contains fast path** (exact match before case-insensitive) | Minor | Zero |
| 5 | **Number::render fast path** (mantissa format for scale 0 integers) | Minor | Zero |
| 6 | **Member access fast path** (2-3 segment `{{ id.member }}` via `get_ref()`) | Major | Zero |
| 7 | **Zero-alloc number write** (`Output::write_fmt` + `Number::write_to`) | Minor | Zero |
| 8 | **Frame::new()** constructor (eliminates struct literal overhead) | Minor | Zero |
| 9 | **get_ref() / has_counters()** (avoid Arc clone on first segment lookup) | Major | Zero |

### Rejected Tier 1 Ideas (benchmarked, made things worse)

- **String interning** (`intern_str()` in `StrValue::new()`): Added function call overhead on every string creation. Render went from 74.9 → 76.5 µs. Reverted.

---

## Why Fluid C# Is Still 3.27x Faster at Rendering

1. **Value cloning**: Fluid-rs clones `Value` (40 bytes + atomic `Arc` refcount increment) on every variable/member access — ~600 clones per render. Fluid C# uses class references (GC handles lifetime, zero refcount overhead).

2. **No accessor caching**: Fluid C# caches resolved member accessors per AST call site (`AccessorCacheEntry`). Fluid-rs resolves `product.name` through dict lookup on every loop iteration.

3. **.NET JIT optimizations**: Runtime devirtualization, aggressive inlining across assembly boundaries, and loop-invariant code motion that AOT Rust compilation cannot perform.

4. **GC vs Arc**: .NET's generational GC is highly optimized for short-lived objects. Rust's `Arc` uses atomic compare-and-swap for every clone/drop.

5. **`Value` enum size**: Fluid-rs `Value` is 40 bytes (largest variant: `Str(StrValue)` at 40 bytes). Every clone copies 40 bytes. Fluid C# references are 8 bytes.

---

## Fluid-rs vs liquid crate 0.26.11 (This Machine)

| Benchmark | Fluid-rs | liquid | Winner |
|---|---:|---:|---|
| Parse | 1.78 µs | 25.70 µs | **Fluid-rs 14.4x** |
| ParseBig | 9.32 µs | 197.72 µs | **Fluid-rs 21.2x** |
| Render | 75.52 µs | 135.70 µs | **Fluid-rs 1.8x** |
| ParseAndRender | 77.80 µs | 162.82 µs | **Fluid-rs 2.1x** |
| Simple Loop | 27.09 µs | 24.66 µs | liquid 1.10x |
| Nested Loop | 35.55 µs | 48.38 µs | **Fluid-rs 1.36x** |
| Filter Heavy | 64.23 µs | 48.19 µs | liquid 1.33x |
| Assign Heavy | 61.85 µs | 102.84 µs | **Fluid-rs 1.66x** |
| Conditional | 39.72 µs | 43.13 µs | **Fluid-rs 1.09x** |
| String Interpolation | 15.00 µs | 0.70 µs | liquid 21.4x |

---

## Next Steps (Tier 2 — Breaking Changes)

To close the remaining 3.27x gap, the following would require breaking API changes:

1. **`Rc` instead of `Arc`** for single-threaded rendering — eliminates atomic operations (~30-50% faster clones). Requires removing `Send + Sync` bounds.
2. **Reduce `Value` enum size** — box `StrValue`'s `raw_bytes` field to shrink `Value` from 40 → 24 bytes.
3. **Accessor caching** — cache resolved member accessors per AST call site, like Fluid C# `AccessorCacheEntry`.
4. **Filter function pointer caching** — resolve filter function at parse time, store in AST node.

---

## Raw Data Files

- `fluid-csharp-benchmark.txt` — Fluid C# BenchmarkDotNet output (this machine)
- `baseline-before-tier1.txt` — Fluid-rs criterion output (before optimizations)
- `after-tier1-part1.txt` — After inline scopes + TextSpan + output buffer
- `after-tier1-part2.txt` — After Dict fast path
- `after-tier1-part3.txt` — After number formatting fast path
- `baseline-summary.md` — Structured baseline summary
- `memory-after-tier1-part1.txt` — Memory profile after Tier 1
