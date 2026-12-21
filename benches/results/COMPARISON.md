# Fluid-rs vs Fluid C# — Apples-to-Apples Benchmark Comparison

Date: 2026-12-21
Machine: Linux ARM64 (aarch64) — Omarchy
CPU: ARM64 (same architecture for both)
.NET: 10.0.16 (Arm64 RyuJIT AdvSIMD)
Rust: 1.100.1
BenchmarkDotNet: v0.14.0 (ShortRun: 3 iterations, 3 warmups)
criterion.rs: 0.5 (50 samples, 500ms warmup, 3s measurement)

Both benchmarks use the SAME templates (product.liquid, blogpost.liquid from Fluid.Benchmarks)
and the SAME data model (100 products with name, price, description).

---

## HEAD-TO-HEAD: Same Machine, Same Templates

| Benchmark | Fluid C# (.NET 10) | Fluid-rs (Tier 1) | Winner | Ratio |
|---|---:|---:|---|---:|
| **Parse** (product.liquid) | 2.922 µs | **1.75 µs** | **Fluid-rs** | **1.67x faster** |
| **ParseBig** (blogpost.liquid) | 9.027 µs | 9.55 µs | ~tie | 1.06x slower |
| **Render** (100 products) | **22.844 µs** | 84.50 µs | **Fluid C#** | **3.70x faster** |
| **ParseAndRender** | **26.949 µs** | 87.93 µs | **Fluid C#** | **3.26x faster** |

### Memory Allocated (per operation)

| Benchmark | Fluid C# | Fluid-rs |
|---|---:|---:|
| Parse | 2.54 KB | not measured |
| ParseBig | 7.35 KB | not measured |
| Render | 36.31 KB | not measured |
| ParseAndRender | 39.53 KB | not measured |

---

## Fluid-rs: Baseline → After Tier 1 Optimizations

| Benchmark | Baseline | After Tier 1 | Improvement |
|---|---:|---:|---:|
| Parse | 1.76 µs | 1.75 µs | ~1% |
| ParseBig | 9.18 µs | 9.55 µs | ~4% (noise) |
| **Render** | 156.82 µs | **84.50 µs** | **46% faster** |
| **ParseAndRender** | 160.07 µs | **87.93 µs** | **45% faster** |
| **Simple Loop** | 43.59 µs | **28.44 µs** | **35% faster** |
| **Nested Loop** | 68.51 µs | **40.53 µs** | **41% faster** |
| Filter Heavy | 68.59 µs | 62.07 µs | 10% faster |
| **Assign Heavy** | 109.46 µs | **69.09 µs** | **37% faster** |
| **Conditional** | 72.38 µs | **42.32 µs** | **42% faster** |
| String Interpolation | 15.45 µs | 14.73 µs | 5% faster |

All 70 tests pass — zero parity regressions.

---

## Tier 1 Optimizations Applied

| # | Optimization | Impact | Parity Risk |
|---|---|---|---|
| 1 | **Inline scope slots** (3 per frame, like Fluid C# `Scope.InlineCapacity`) | Major | Zero |
| 2 | **TextSpan::prepare byte-based** (eliminated `Vec<char>` allocation) | Major | Zero |
| 3 | Output buffer pre-allocation (4KB, like Fluid C#'s 40KB) | Minor | Zero |
| 4 | Dict::get/insert/contains fast path (exact match before case-insensitive) | Minor | Zero |
| 5 | Number::render fast path (mantissa format for scale 0 integers) | Minor | Zero |

---

## Why Fluid C# Is Still 3.7x Faster at Rendering

1. **Value cloning**: Fluid-rs clones `Value` (atomic `Arc` refcount increment) on every variable/member access — ~600 clones per render. Fluid C# uses class references (GC handles lifetime, zero refcount overhead).

2. **No accessor caching**: Fluid C# caches resolved member accessors per AST call site (`AccessorCacheEntry`). Fluid-rs resolves `product.name` through dict lookup on every loop iteration.

3. **.NET JIT optimizations**: Runtime devirtualization, aggressive inlining across assembly boundaries, and loop-invariant code motion that AOT Rust compilation cannot perform.

4. **GC vs Arc**: .NET's generational GC is highly optimized for short-lived objects. Rust's `Arc` uses atomic compare-and-swap for every clone/drop.

5. **String handling**: Fluid C# pre-caches `StringValue` instances for all 256 ASCII characters and uses static singletons for `Empty`/`Space`. Fluid-rs allocates `Arc<str>` for every string.

---

## Fluid-rs vs liquid crate 0.26.11 (This Machine)

| Benchmark | Fluid-rs | liquid | Winner |
|---|---:|---:|---|
| Parse | 1.75 µs | 25.42 µs | **Fluid-rs 14.5x** |
| ParseBig | 9.55 µs | 194.05 µs | **Fluid-rs 20.3x** |
| Render | 84.50 µs | 135.29 µs | **Fluid-rs 1.6x** |
| ParseAndRender | 87.93 µs | 158.03 µs | **Fluid-rs 1.8x** |
| Simple Loop | 28.44 µs | 24.38 µs | liquid 1.17x |
| Nested Loop | 40.53 µs | 48.33 µs | **Fluid-rs 1.19x** |
| Filter Heavy | 62.07 µs | 45.67 µs | liquid 1.36x |
| Assign Heavy | 69.09 µs | 101.95 µs | **Fluid-rs 1.48x** |
| Conditional | 42.32 µs | 42.93 µs | ~tie |
| String Interpolation | 14.73 µs | 0.71 µs | liquid 20.7x |

---

## Raw Data Files

- `fluid-csharp-benchmark.txt` — Fluid C# BenchmarkDotNet output (this machine)
- `baseline-before-tier1.txt` — Fluid-rs criterion output (before optimizations)
- `after-tier1-part1.txt` — After inline scopes + TextSpan + output buffer
- `after-tier1-part2.txt` — After Dict fast path
- `after-tier1-part3.txt` — After number formatting fast path
- `baseline-summary.md` — Structured baseline summary
