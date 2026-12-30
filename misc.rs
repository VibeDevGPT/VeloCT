use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use crate::types::*;

const VERSION: &str = "1.0";

pub type TimePoint = i64;

#[cfg(not(target_arch = "wasm32"))]
static START_TIME: OnceLock<Instant> = OnceLock::new();

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = Date, js_name = now)]
    fn js_date_now() -> f64;
}

#[inline]
pub fn now() -> TimePoint {
    #[cfg(target_arch = "wasm32")]
    {
        return js_date_now() as TimePoint;
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
    let start = START_TIME.get_or_init(Instant::now);
    start.elapsed().as_millis() as TimePoint
    }
}

pub fn engine_info(to_uci: bool) -> String {
    let mut s = format!("VeloCT {}", VERSION);
    if IS_64BIT {
        s.push_str(" 64");
    }
    if HAS_PEXT {
        s.push_str(" BMI2");
    } else if HAS_POPCNT {
        s.push_str(" POPCNT");
    }
    if to_uci {
        s.push_str("\nid author ");
    } else {
        s.push_str(" by ");
    }
    s.push_str("Tejdeep Vasireddy");
    s
}

pub fn compiler_info() -> String {
    format!(
        "\nCompiled by rustc on {}\n",
        std::env::consts::OS
    )
}

static HITS: [AtomicI64; 2] = [AtomicI64::new(0), AtomicI64::new(0)];
static MEANS: [AtomicI64; 2] = [AtomicI64::new(0), AtomicI64::new(0)];

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen]
extern "C" {
    #[wasm_bindgen::prelude::wasm_bindgen(js_namespace = globalThis, js_name = __veloct_output)]
    fn wasm_engine_output(line: &str);
}

pub fn dbg_hit_on(b: bool) {
    HITS[0].fetch_add(1, Ordering::Relaxed);
    if b {
        HITS[1].fetch_add(1, Ordering::Relaxed);
    }
}

pub fn dbg_hit_on_cond(c: bool, b: bool) {
    if c {
        dbg_hit_on(b);
    }
}

pub fn dbg_mean_of(v: i32) {
    MEANS[0].fetch_add(1, Ordering::Relaxed);
    MEANS[1].fetch_add(v as i64, Ordering::Relaxed);
}

pub fn dbg_print() {
    let h0 = HITS[0].load(Ordering::Relaxed);
    let h1 = HITS[1].load(Ordering::Relaxed);
    if h0 != 0 {
        eprintln!("Total {} Hits {} hit rate (%) {}", h0, h1, 100 * h1 / h0);
    }
    let m0 = MEANS[0].load(Ordering::Relaxed);
    let m1 = MEANS[1].load(Ordering::Relaxed);
    if m0 != 0 {
        eprintln!("Total {} Mean {}", m0, (m1 as f64) / (m0 as f64));
    }
}

static IO_MUTEX: Mutex<()> = Mutex::new(());

pub fn sync_println(s: &str) {
    let _guard = IO_MUTEX.lock().unwrap();
    #[cfg(target_arch = "wasm32")]
    {
        wasm_engine_output(s);
    }
    #[cfg(not(target_arch = "wasm32"))]
    println!("{}", s);
}

pub fn start_logger(_fname: &str) {}

#[inline]
pub fn prefetch<T>(_addr: *const T) {}

pub struct HashTable<Entry, const SIZE: usize> {
    table: Vec<Entry>,
}

impl<Entry: Default + Clone, const SIZE: usize> HashTable<Entry, SIZE> {
    pub fn new() -> Self {
        Self {
            table: vec![Entry::default(); SIZE],
        }
    }

    #[inline]
    pub fn get_mut(&mut self, key: Key) -> &mut Entry {
        &mut self.table[(key as u32 as usize) & (SIZE - 1)]
    }
}

pub struct PRNG {
    s: u64,
}

impl PRNG {
    pub fn new(seed: u64) -> Self {
        debug_assert!(seed != 0);
        Self { s: seed }
    }

    #[inline]
    pub fn rand64(&mut self) -> u64 {
        self.s ^= self.s >> 12;
        self.s ^= self.s << 25;
        self.s ^= self.s >> 27;
        self.s.wrapping_mul(2685821657736338717u64)
    }

    #[inline]
    pub fn sparse_rand(&mut self) -> u64 {
        self.rand64() & self.rand64() & self.rand64()
    }
}

pub fn bind_this_thread(_idx: usize) {}
