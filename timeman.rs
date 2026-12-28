use crate::misc::{now, TimePoint};
use crate::search::{self, LimitsType};
use crate::thread::THREADS;
use crate::types::Color;
use crate::ucioption;

const HORIZON_MOVES: i32 = 50;
const UPPER_BOUND_RATIO: f64 = 7.3;
const BORROW_FRACTION: f64 = 0.34;

#[inline]
fn ply_weight(ply: i32) -> f64 {
    const SCALE: f64 = 6.85;
    const CENTER: f64 = 64.5;
    const EXP: f64 = 0.171;
    (1.0 + ((ply as f64 - CENTER) / SCALE).exp()).powf(-EXP) + f64::MIN_POSITIVE
}

fn allocate_slice(
    target_opt: bool,
    clock_ms: TimePoint,
    horizon: i32,
    ply: i32,
    pacing: TimePoint,
) -> TimePoint {
    let cap_mult = if target_opt { 1.0 } else { UPPER_BOUND_RATIO };
    let steal = if target_opt { 0.0 } else { BORROW_FRACTION };

    let current_w = (ply_weight(ply) * pacing as f64) / 100.0;
    let future_w: f64 = (1..horizon).map(|step| ply_weight(ply + 2 * step)).sum();

    let r_cap = (cap_mult * current_w) / (cap_mult * current_w + future_w);
    let r_steal = (current_w + steal * future_w) / (current_w + future_w);

    (clock_ms as f64 * r_cap.min(r_steal)) as TimePoint
}

pub struct TimeManagement {
    pub available_nodes: i64,
    started_at: TimePoint,
    soft_limit: TimePoint,
    hard_limit: TimePoint,
}

impl TimeManagement {
    pub const fn new() -> Self {
        Self {
            available_nodes: 0,
            started_at: 0,
            soft_limit: 0,
            hard_limit: 0,
        }
    }

    #[inline(always)]
    pub fn optimum(&self) -> TimePoint {
        self.soft_limit
    }

    #[inline(always)]
    pub fn maximum(&self) -> TimePoint {
        self.hard_limit
    }

    #[inline(always)]
    pub fn elapsed(&self) -> TimePoint {
        unsafe {
            if search::LIMITS.npmsec != 0 {
                THREADS.nodes_searched() as TimePoint
            } else {
                now() - self.started_at
            }
        }
    }

    pub fn init(&mut self, limits: &mut LimitsType, side: Color, ply: i32) {
        let min_think = ucioption::get_int("Minimum Thinking Time") as TimePoint;
        let overhead = ucioption::get_int("Move Overhead") as TimePoint;
        let pacing = ucioption::get_int("Slow Mover") as TimePoint;
        let nodes_per_ms = ucioption::get_int("nodestime") as TimePoint;

        if nodes_per_ms != 0 {
            if self.available_nodes == 0 {
                self.available_nodes = nodes_per_ms * limits.time[side];
            }
            limits.time[side] = self.available_nodes;
            limits.inc[side] *= nodes_per_ms;
            limits.npmsec = nodes_per_ms;
        }

        self.started_at = limits.start_time;
        self.soft_limit = limits.time[side].max(min_think);
        self.hard_limit = self.soft_limit;

        let max_horizon = if limits.movestogo != 0 {
            limits.movestogo.min(HORIZON_MOVES)
        } else {
            HORIZON_MOVES
        };

        for moves_left in 1..=max_horizon {
            let effective_clock = (limits.time[side]
                + limits.inc[side] * (moves_left - 1) as TimePoint
                - overhead * (2 + moves_left.min(40)) as TimePoint)
                .max(0);

            let soft = min_think + allocate_slice(true, effective_clock, moves_left, ply, pacing);
            let hard = min_think + allocate_slice(false, effective_clock, moves_left, ply, pacing);

            self.soft_limit = self.soft_limit.min(soft);
            self.hard_limit = self.hard_limit.min(hard);
        }

        if ucioption::get_bool("Ponder") {
            self.soft_limit += self.soft_limit / 4;
        }
    }
}

pub static mut TIME: TimeManagement = TimeManagement::new();
