//! cargo run --release --example bench -- <vault>   (read-only; prints timings, never note text)
use mdview::{render, vault::{LinkCache, Vault, read_text}};
use std::{sync::atomic::AtomicU64, time::Instant};
fn main() {
    let root = std::env::args().nth(1).expect("vault path");
    let t = Instant::now();
    let v = Vault::open(root.as_ref());
    println!("index      {:>9.1?}  {} files, {} notes", t.elapsed(), v.files.len(), v.notes().count());
    let cache = LinkCache::default();
    let t = Instant::now();
    let b = v.backlinks(&cache);
    println!("backlinks  {:>9.1?}  {} linked notes", t.elapsed(), b.len());
    for q in ["function", "한국어", "zzzqqq"] {
        let t = Instant::now();
        let n = v.search(q, &AtomicU64::new(0), 0).len();
        println!("search     {:>9.1?}  {n} hits", t.elapsed());
    }
    let (mut times, mut bad_math, mut lost, mut missing) = (vec![], 0, 0, 0);
    for f in v.notes() {
        let Ok(s) = read_text(&v.abs(f)) else { continue };
        let t = Instant::now();
        let d = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render::render(&v, f, &s))) {
            Ok(d) => d,
            Err(_) => { println!("PANIC on a note of {} bytes", s.len()); continue }
        };
        times.push((t.elapsed(), s.len(), d.chunks.len()));
        for c in &d.chunks {
            bad_math += c.matches("class=badmath").count();
            lost += c.matches("class=mv-lost").count();
            missing += c.matches("is-unresolved").count();
        }
    }
    times.sort();
    let p = |q: f64| times[((times.len() - 1) as f64 * q) as usize].0;
    println!("render     p50 {:.2?}  p95 {:.2?}  p99 {:.2?}", p(0.5), p(0.95), p(0.99));
    for (t, n, c) in times.iter().rev().take(3) {
        println!("  slowest  {t:>9.1?}  {} KB, {c} chunks", n / 1024);
    }
    println!("unsupported formulas {bad_math}, missing embeds {lost}, unresolved links {missing}");
}
