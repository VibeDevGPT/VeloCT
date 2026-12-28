use std::sync::atomic::{AtomicI16, AtomicU16, AtomicU8, Ordering};

use crate::types::*;

const AGE_BITS: u8 = 5;
const AGE_MASK: u8 = (1 << AGE_BITS) - 1;
const FLAG_SHIFT: u8 = AGE_BITS;
const FLAG_MASK: u8 = 0b11 << FLAG_SHIFT;
const PV_FLAG: u8 = 1 << (FLAG_SHIFT + 2);

pub const BUCKET_SLOTS: usize = 3;

pub struct Slot {
    tag: AtomicU16,
    depth_raw: AtomicU8,
    meta: AtomicU8,
    best_move: AtomicU16,
    score: AtomicI16,
    static_eval: AtomicI16,
}

impl Slot {
    fn empty() -> Self {
        Self {
            tag: AtomicU16::new(0),
            depth_raw: AtomicU8::new(0),
            meta: AtomicU8::new(0),
            best_move: AtomicU16::new(0),
            score: AtomicI16::new(0),
            static_eval: AtomicI16::new(0),
        }
    }

    #[inline(always)]
    fn clear(&self) {
        self.tag.store(0, Ordering::Relaxed);
        self.depth_raw.store(0, Ordering::Relaxed);
        self.meta.store(0, Ordering::Relaxed);
        self.best_move.store(0, Ordering::Relaxed);
        self.score.store(0, Ordering::Relaxed);
        self.static_eval.store(0, Ordering::Relaxed);
    }

    #[inline(always)]
    fn is_live(&self) -> bool {
        self.meta.load(Ordering::Relaxed) != 0
    }

    #[inline(always)]
    fn age_delta(&self, current_epoch: u8) -> u8 {
        current_epoch.wrapping_sub(self.meta.load(Ordering::Relaxed)) & AGE_MASK
    }

    #[inline(always)]
    fn priority(&self, current_epoch: u8) -> i32 {
        self.depth_raw.load(Ordering::Relaxed) as i32 - 8 * self.age_delta(current_epoch) as i32
    }

    #[inline(always)]
    fn unpack(&self) -> TTData {
        let m = self.meta.load(Ordering::Relaxed);
        TTData {
            mv: self.best_move.load(Ordering::Relaxed) as Move,
            value: self.score.load(Ordering::Relaxed) as Value,
            eval: self.static_eval.load(Ordering::Relaxed) as Value,
            depth: DEPTH_NONE + self.depth_raw.load(Ordering::Relaxed) as Depth,
            bound: ((m & FLAG_MASK) >> FLAG_SHIFT) as Bound,
            is_pv: (m & PV_FLAG) != 0,
        }
    }

    #[inline(always)]
    fn store(
        &self,
        key: Key,
        val: Value,
        pv: bool,
        bound: Bound,
        depth: Depth,
        mv: Move,
        eval: Value,
        epoch: u8,
    ) {
        let tag = key as u16;
        let prev_tag = self.tag.load(Ordering::Relaxed);

        if mv != MOVE_NONE || tag != prev_tag {
            self.best_move.store(mv as u16, Ordering::Relaxed);
        }

        let prev_depth = self.depth_raw.load(Ordering::Relaxed) as i32;
        let new_depth = depth - DEPTH_NONE;

        if bound == BOUND_EXACT
            || tag != prev_tag
            || (new_depth + 2 * (pv as i32)) > prev_depth - 4
            || self.age_delta(epoch) != 0
        {
            self.tag.store(tag, Ordering::Relaxed);
            self.depth_raw.store(new_depth as u8, Ordering::Relaxed);
            let packed_meta = epoch | ((bound as u8) << FLAG_SHIFT) | if pv { PV_FLAG } else { 0 };
            self.meta.store(packed_meta, Ordering::Relaxed);
            self.score.store(val as i16, Ordering::Relaxed);
            self.static_eval.store(eval as i16, Ordering::Relaxed);
        } else if prev_depth + DEPTH_NONE >= 5
            && ((self.meta.load(Ordering::Relaxed) & FLAG_MASK) >> FLAG_SHIFT) as Bound != BOUND_EXACT
        {
            let prev_val = self.score.load(Ordering::Relaxed) as i32;
            if prev_val.abs() < VALUE_INFINITE && prev_val.abs() >= VALUE_TB_WIN_IN_MAX_PLY {
                self.depth_raw.store((prev_depth - 1).max(0) as u8, Ordering::Relaxed);
            }
        }
    }
}

#[repr(align(32))]
struct Bucket {
    slots: [Slot; BUCKET_SLOTS],
}

impl Bucket {
    fn empty() -> Self {
        Self {
            slots: [Slot::empty(), Slot::empty(), Slot::empty()],
        }
    }
}

#[derive(Copy, Clone)]
pub struct TTData {
    pub mv: Move,
    pub value: Value,
    pub eval: Value,
    pub depth: Depth,
    pub bound: Bound,
    pub is_pv: bool,
}

pub struct TTWriter {
    slot: *const Slot,
}

impl TTWriter {
    #[inline(always)]
    pub fn write(
        &self,
        key: Key,
        val: Value,
        pv: bool,
        bound: Bound,
        depth: Depth,
        mv: Move,
        eval: Value,
        epoch: u8,
    ) {
        unsafe { (*self.slot).store(key, val, pv, bound, depth, mv, eval, epoch) };
    }

    #[inline(always)]
    pub fn penalize(&self, penalty: i32) {
        unsafe {
            let s = &*self.slot;
            let d = s.depth_raw.load(Ordering::Relaxed) as i32;
            s.depth_raw.store((d - penalty).max(0) as u8, Ordering::Relaxed);
        }
    }
}

pub struct TranspositionTable {
    buckets: Vec<Bucket>,
    epoch: u8,
}

unsafe impl Sync for TranspositionTable {}
unsafe impl Send for TranspositionTable {}

impl TranspositionTable {
    pub const fn new() -> Self {
        Self {
            buckets: Vec::new(),
            epoch: 1,
        }
    }

    pub fn resize(&mut self, mb: usize) {
        let count = (mb * 1024 * 1024 / std::mem::size_of::<Bucket>()).max(1);
        self.buckets = (0..count).map(|_| Bucket::empty()).collect();
        self.epoch = 1;
    }

    pub fn clear(&mut self) {
        self.epoch = 1;
        for bucket in &self.buckets {
            for slot in &bucket.slots {
                slot.clear();
            }
        }
    }

    #[inline(always)]
    pub fn new_search(&mut self) {
        self.epoch = (self.epoch + 1) & AGE_MASK;
        if self.epoch == 0 {
            self.epoch = 1;
        }
    }

    #[inline(always)]
    pub fn generation(&self) -> u8 {
        self.epoch
    }

    #[inline(always)]
    fn bucket_index(&self, key: Key) -> usize {
        (((key as u128) * (self.buckets.len() as u128)) >> 64) as usize
    }

    #[inline(always)]
    pub fn first_entry(&self, key: Key) -> *const Slot {
        let idx = self.bucket_index(key);
        unsafe { self.buckets.get_unchecked(idx).slots.as_ptr() }
    }

    #[inline(always)]
    pub fn probe(&self, key: Key) -> (bool, TTData, TTWriter) {
        let bucket = unsafe { self.buckets.get_unchecked(self.bucket_index(key)) };
        let tag = key as u16;

        for slot in &bucket.slots {
            if slot.tag.load(Ordering::Relaxed) == tag {
                return (slot.is_live(), slot.unpack(), TTWriter { slot });
            }
        }

        let mut victim = &bucket.slots[0];
        let mut best_prio = victim.priority(self.epoch);
        for slot in &bucket.slots[1..] {
            let prio = slot.priority(self.epoch);
            if prio < best_prio {
                victim = slot;
                best_prio = prio;
            }
        }

        (
            false,
            TTData {
                mv: MOVE_NONE,
                value: VALUE_NONE,
                eval: VALUE_NONE,
                depth: DEPTH_NONE,
                bound: BOUND_NONE,
                is_pv: false,
            },
            TTWriter { slot: victim },
        )
    }

    pub fn hashfull(&self) -> i32 {
        let sample = self.buckets.len().min(1000);
        let used: i32 = self.buckets[..sample]
            .iter()
            .flat_map(|b| b.slots.iter())
            .filter(|s| s.is_live() && s.age_delta(self.epoch) == 0)
            .count() as i32;
        used / BUCKET_SLOTS as i32
    }
}

pub static mut TT: TranspositionTable = TranspositionTable::new();
