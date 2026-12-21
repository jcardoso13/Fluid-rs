//! Memory measurement binary for Fluid-rs.
//! Uses a custom global allocator to track allocations during rendering.
//!
//! Run with: cargo run --release --bin mem_bench

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

// Custom allocator that tracks total bytes allocated and peak usage
struct TrackingAllocator;

static ALLOCATED: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static CURRENT: AtomicUsize = AtomicUsize::new(0);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            let size = layout.size();
            let prev = CURRENT.fetch_add(size, Ordering::SeqCst);
            let new_current = prev + size;
            ALLOCATED.fetch_add(size, Ordering::SeqCst);
            ALLOC_COUNT.fetch_add(1, Ordering::SeqCst);
            // Update peak
            let mut peak = PEAK.load(Ordering::SeqCst);
            while new_current > peak {
                match PEAK.compare_exchange_weak(peak, new_current, Ordering::SeqCst, Ordering::SeqCst) {
                    Ok(_) => break,
                    Err(p) => peak = p,
                }
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CURRENT.fetch_sub(layout.size(), Ordering::SeqCst);
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let old_size = layout.size();
        let new_ptr = System.realloc(ptr, layout, new_size);
        if !new_ptr.is_null() {
            if new_size > old_size {
                let diff = new_size - old_size;
                let prev = CURRENT.fetch_add(diff, Ordering::SeqCst);
                let new_current = prev + diff;
                ALLOCATED.fetch_add(diff, Ordering::SeqCst);
                let mut peak = PEAK.load(Ordering::SeqCst);
                while new_current > peak {
                    match PEAK.compare_exchange_weak(peak, new_current, Ordering::SeqCst, Ordering::SeqCst) {
                        Ok(_) => break,
                        Err(p) => peak = p,
                    }
                }
            } else {
                CURRENT.fetch_sub(old_size - new_size, Ordering::SeqCst);
            }
        }
        new_ptr
    }
}

#[global_allocator]
static GLOBAL: TrackingAllocator = TrackingAllocator;

const PRODUCT_TEMPLATE: &str = include_str!("../../benches/templates/product.liquid");
const PRODUCT_COUNT: usize = 100;
const LOREM: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum";

fn build_products_json() -> serde_json::Value {
    let products: Vec<serde_json::Value> = (0..PRODUCT_COUNT)
        .map(|i| {
            serde_json::json!({
                "name": format!("Name{}", i),
                "price": i as f64,
                "description": LOREM,
            })
        })
        .collect();
    serde_json::json!({ "products": products })
}

fn reset_counters() {
    ALLOCATED.store(0, Ordering::SeqCst);
    PEAK.store(0, Ordering::SeqCst);
    CURRENT.store(0, Ordering::SeqCst);
    ALLOC_COUNT.store(0, Ordering::SeqCst);
}

fn report(label: &str) {
    let allocated = ALLOCATED.load(Ordering::SeqCst);
    let peak = PEAK.load(Ordering::SeqCst);
    let count = ALLOC_COUNT.load(Ordering::SeqCst);
    println!("{}:", label);
    println!("  Total allocated:  {} bytes ({:.2} KB)", allocated, allocated as f64 / 1024.0);
    println!("  Peak memory:      {} bytes ({:.2} KB)", peak, peak as f64 / 1024.0);
    println!("  Allocation count: {}", count);
    println!("  Avg alloc size:   {:.1} bytes", allocated as f64 / count as f64);
}

fn main() {
    let data = build_products_json();
    let fluid_value = fluid_rs::from_json(&data);

    // Warm up
    let template = fluid_rs::Template::parse(PRODUCT_TEMPLATE).unwrap();
    let options = fluid_rs::TemplateOptions::default();
    let mut ctx = fluid_rs::TemplateContext::new(&options);
    if let fluid_rs::Value::Dict(d) = &fluid_value {
        for (k, v) in d.iter() {
            ctx.set(k, v.clone());
        }
    }
    let _ = template.render(&mut ctx);

    // Measure: Parse only
    reset_counters();
    for _ in 0..1000 {
        let _ = fluid_rs::Template::parse(PRODUCT_TEMPLATE);
    }
    report("Parse x1000 (per-op)");
    println!("  Per operation: {:.2} bytes", ALLOCATED.load(Ordering::SeqCst) as f64 / 1000.0);
    println!();

    // Measure: Render only (pre-parsed template)
    let template = fluid_rs::Template::parse(PRODUCT_TEMPLATE).unwrap();
    reset_counters();
    for _ in 0..1000 {
        let options = fluid_rs::TemplateOptions::default();
        let mut ctx = fluid_rs::TemplateContext::new(&options);
        if let fluid_rs::Value::Dict(d) = &fluid_value {
            for (k, v) in d.iter() {
                ctx.set(k, v.clone());
            }
        }
        let _ = template.render(&mut ctx);
    }
    report("Render x1000 (per-op)");
    println!("  Per operation: {:.2} bytes", ALLOCATED.load(Ordering::SeqCst) as f64 / 1000.0);
    println!("  Per operation allocations: {:.1}", ALLOC_COUNT.load(Ordering::SeqCst) as f64 / 1000.0);
    println!();

    // Measure: ParseAndRender
    reset_counters();
    for _ in 0..1000 {
        let template = fluid_rs::Template::parse(PRODUCT_TEMPLATE).unwrap();
        let options = fluid_rs::TemplateOptions::default();
        let mut ctx = fluid_rs::TemplateContext::new(&options);
        if let fluid_rs::Value::Dict(d) = &fluid_value {
            for (k, v) in d.iter() {
                ctx.set(k, v.clone());
            }
        }
        let _ = template.render(&mut ctx);
    }
    report("ParseAndRender x1000 (per-op)");
    println!("  Per operation: {:.2} bytes", ALLOCATED.load(Ordering::SeqCst) as f64 / 1000.0);
    println!();

    // Measure: Single render (detailed)
    reset_counters();
    let options = fluid_rs::TemplateOptions::default();
    let mut ctx = fluid_rs::TemplateContext::new(&options);
    if let fluid_rs::Value::Dict(d) = &fluid_value {
        for (k, v) in d.iter() {
            ctx.set(k, v.clone());
        }
    }
    let _ = template.render(&mut ctx);
    report("Single Render (detailed)");
}
