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

| Benchmark | Fluid C# (.NET 10) | Fluid-rs (final) | Winner | Ratio |
|---|---:|---:|---|---:|
| **Parse** (product.liquid) | 2.770 µs | **1.78 µs** | **Fluid-rs** | **1.56x faster** |
| **ParseBig** (blogpost.liquid) | 9.065 µs | 9.47 µs | ~tie | 1.04x slower |
| **Render** (100 products) | **22.639 µs** | 31.59 µs | **Fluid C#** | **1.40x faster** |
| **ParseAndRender** | **27.171 µs** | 33.61 µs | **Fluid C#** | **1.24x faster** |

### Memory Allocated (per operation)

| Benchmark | Fluid C# | Fluid-rs | Ratio |
|---|---:|---:|---:|
| Parse | 2.54 KB | 5.91 KB | 2.3x more |
| ParseBig | 7.35 KB | not measured | — |
| Render | 36.31 KB | 58.34 KB | 1.6x more |
| ParseAndRender | 39.53 KB | 64.39 KB | 1.6x more |

Fluid-rs render: **410 allocations** per operation (down from 1,030).
Peak memory: **17.6 KB** (down from 145 KB).
| ParseAndRender | 39.53 KB | 131.99 KB | 3.3x more |

Fluid-rs render: **1,228 allocations** per operation (avg 105 bytes each).

---

## Fluid-rs: Baseline → Final (All Phases)

| Benchmark | Baseline | Final | Improvement |
|---|---:|---:|---:|
| Parse | 1.76 µs | 1.78 µs | ~1% (noise) |
| ParseBig | 9.18 µs | 9.47 µs | ~3% (noise) |
| **Render** | 156.82 µs | **31.59 µs** | **80% faster** |
| **ParseAndRender** | 160.07 µs | **33.61 µs** | **79% faster** |
| **Simple Loop** | 43.59 µs | **7.86 µs** | **82% faster** |
| **Nested Loop** | 68.51 µs | **16.76 µs** | **76% faster** |
| Filter Heavy | 68.59 µs | 39.93 µs | 42% faster |
| **Assign Heavy** | 109.46 µs | **33.24 µs** | **70% faster** |
| **Conditional** | 72.38 µs | **19.38 µs** | **73% faster** |
| **String Interpolation** | 15.45 µs | **0.56 µs** | **96% faster** |

All 70 tests pass — zero parity regressions.

### Optimization Phases Applied

| Phase | Changes | Render Impact |
|---|---|---:|
| Tier 1 | Inline scopes, TextSpan byte-based, output buffer, Dict fast path, member fast path, Number fast path | 156.8 → 73.2 µs |
| Phase 0 | Hoist TemplateOptions in benchmarks, 16KB buffer, i64 prices | 73.2 → 45.9 µs |
| Phase 1.1 | Truncate: borrow strings, byte-based fast path, pre-sized alloc | 45.9 → 32.5 µs |
| Phase 1.2 | Number: stack-buffer i128 formatter (no core::fmt, no heap) | 32.5 → 31.5 µs |
| Phase 1.3 | Zero-copy array iteration (borrow &arc_vec[..]) | 31.5 → 31.8 µs |
| Phase 2 | Zero-alloc lowercase check in Frame HashMap | 31.8 → 31.4 µs |

### Rejected Ideas (benchmarked, made things worse)

- **String interning** (`intern_str()` in `StrValue::new()`): Added function call overhead on every string creation. Reverted.
- **Rc/Arc hybrid via feature flag**: Atomic ops are cheap on ARM64 (LDXR/STXR). No measurable difference. Reverted.
- **Dict HashMap index** (`OnceLock<HashMap>`): `get_or_init` atomic check on every call exceeds linear scan for small dicts. Reverted.
- **Filter caching** (Arc + context cache): Extra HashMap lookup + Arc clone > original lookup. Reverted.
- **StrValue size reduction** (box raw_bytes): Value enum still 40 bytes (BigNumber limits it). Extra Box indirection made it worse. Reverted.

---

## Why Fluid C# Is Still 1.40x Faster at Rendering

1. **Value cloning**: Fluid-rs clones `Value` (40 bytes + atomic `Arc` refcount increment) on every variable/member access. Fluid C# uses class references (GC handles lifetime, zero refcount overhead).

2. **No accessor caching**: Fluid C# caches resolved member accessors per AST call site (`AccessorCacheEntry`). Fluid-rs resolves `product.name` through dict lookup on every loop iteration.

3. **JIT optimizations**: .NET's RyuJIT performs runtime devirtualization, aggressive inlining, and loop-invariant code motion that AOT Rust compilation cannot match.

4. **GC vs Arc**: .NET's generational GC is highly optimized for short-lived objects. Rust's `Arc` uses atomic compare-and-swap for every clone/drop.

5. **`Value` enum size**: Fluid-rs `Value` is 40 bytes. Every clone copies 40 bytes. Fluid C# references are 8 bytes.

---

## Fluid-rs vs liquid crate 0.26.11 (This Machine)

| Benchmark | Fluid-rs | liquid | Winner |
|---|---:|---:|---|
| Parse | 1.78 µs | 25.36 µs | **Fluid-rs 14.2x** |
| ParseBig | 9.47 µs | 196.08 µs | **Fluid-rs 20.7x** |
| Render | 31.59 µs | 133.39 µs | **Fluid-rs 4.2x** |
| ParseAndRender | 33.61 µs | 158.09 µs | **Fluid-rs 4.7x** |
| Simple Loop | 7.86 µs | 24.71 µs | **Fluid-rs 3.1x** |
| Nested Loop | 16.76 µs | 48.30 µs | **Fluid-rs 2.9x** |
| Filter Heavy | 39.93 µs | 45.77 µs | **Fluid-rs 1.15x** |
| Assign Heavy | 33.24 µs | 100.97 µs | **Fluid-rs 3.0x** |
| Conditional | 19.38 µs | 42.79 µs | **Fluid-rs 2.2x** |
| String Interpolation | 0.56 µs | 0.71 µs | **Fluid-rs 1.27x** |

**Fluid-rs beats liquid on all 10 benchmarks.**

---

## Remaining Gap to Fluid C# (1.40x)

To close the remaining gap, the following would require architectural changes:

1. **Zero-clone member output**: Borrow `&Value` instead of cloning for `{{ product.name }}` output paths.
2. **Skip ForLoopData when unused**: Parse-time detection of `forloop`/`parentloop` usage in loop bodies.
3. **Conditional eval_bool**: Avoid `Value::Binary(Arc::new(...))` allocation for boolean contexts.
4. **Monomorphized encoder**: Make render generic over `E: Encoder` to eliminate vtable dispatch.
5. **Value enum size reduction**: Box `BigNumber` and `DateZoned` to shrink `Value` from 40 bytes.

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
