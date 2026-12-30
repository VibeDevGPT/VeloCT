use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::thread::JoinHandle;

use crate::material;
use crate::movegen::MoveList;
use crate::movepick::*;
use crate::pawns;
use crate::position::{Position, StateList};
use crate::search::{self, LimitsType, RootMove, RootMoves, COUNTER_MOVE_PRUNE_THRESHOLD};
use crate::tt::TT;
use crate::types::*;
use crate::ucioption;

struct SyncState {
    exit: bool,
    searching: bool,
}

pub struct Thread {
    sync: Mutex<SyncState>,
    cv: Condvar,
    idx: usize,
    is_main: bool,
    handle: Option<JoinHandle<()>>,

    pub pawns_table: pawns::Table,
    pub material_table: material::Table,
    pub pv_idx: usize,
    pub pv_last: usize,
    pub tt_hit_average: u64,
    pub sel_depth: i32,
    pub nmp_min_ply: i32,
    pub nmp_color: Color,
    pub nodes: AtomicU64,
    pub tb_hits: AtomicU64,
    pub best_move_changes: AtomicU64,

    pub root_pos: Position,
    pub root_moves: RootMoves,
    pub root_depth: Depth,
    pub completed_depth: Depth,
    pub counter_moves: CounterMoveHistory,
    pub main_history: ButterflyHistory,
    pub capture_history: CapturePieceToHistory,
    pub continuation_history: Box<[[ContinuationHistory; 2]; 2]>,
    pub contempt: Score,

    // MainThread fields
    pub previous_time_reduction: f64,
    pub previous_score: Value,
    pub iter_value: [Value; 4],
    pub calls_cnt: i32,
    pub stop_on_ponderhit: bool,
    pub ponder: AtomicBool,
}

impl Thread {
    pub fn new(idx: usize, is_main: bool) -> Box<Self> {
        let mut th = Box::new(Self {
            sync: Mutex::new(SyncState { exit: false, searching: true }),
            cv: Condvar::new(),
            idx,
            is_main,
            handle: None,
            pawns_table: pawns::Table::new(),
            material_table: material::Table::new(),
            pv_idx: 0,
            pv_last: 0,
            tt_hit_average: 0,
            sel_depth: 0,
            nmp_min_ply: 0,
            nmp_color: WHITE,
            nodes: AtomicU64::new(0),
            tb_hits: AtomicU64::new(0),
            best_move_changes: AtomicU64::new(0),
            root_pos: Position::default(),
            root_moves: Vec::new(),
            root_depth: 0,
            completed_depth: 0,
            counter_moves: [[MOVE_NONE; SQUARE_NB]; PIECE_NB],
            main_history: [[0; SQUARE_NB * SQUARE_NB]; COLOR_NB],
            capture_history: [[[0; PIECE_TYPE_NB]; SQUARE_NB]; PIECE_NB],
            continuation_history: unsafe { let l = std::alloc::Layout::new::<[[ContinuationHistory; 2]; 2]>(); Box::from_raw(std::alloc::alloc_zeroed(l) as *mut _) },
            contempt: SCORE_ZERO,
            previous_time_reduction: 1.0,
            previous_score: VALUE_INFINITE,
            iter_value: [VALUE_ZERO; 4],
            calls_cnt: 0,
            stop_on_ponderhit: false,
            ponder: AtomicBool::new(false),
        });

        #[cfg(not(target_arch = "wasm32"))]
        {
        let ptr = (&mut *th as *mut Thread) as usize;
        let handle = std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let t = unsafe { &mut *(ptr as *mut Thread) };
                t.idle_loop();
            })
            .unwrap();
        th.handle = Some(handle);
        th.wait_for_search_finished();
        }
        th
    }

    pub fn shutdown(&mut self) {
        {
            let mut st = self.sync.lock().unwrap();
            st.exit = true;
            st.searching = true;
            self.cv.notify_one();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }

    pub fn best_move_count(&self, mv: Move) -> i32 {
        self.root_moves[self.pv_idx..self.pv_last]
            .iter()
            .find(|rm| rm.pv[0] == mv)
            .map_or(0, |rm| rm.best_move_count)
    }

    pub fn clear(&mut self) {
        self.counter_moves = [[MOVE_NONE; SQUARE_NB]; PIECE_NB];
        self.main_history = [[0; SQUARE_NB * SQUARE_NB]; COLOR_NB];
        self.capture_history = [[[0; PIECE_TYPE_NB]; SQUARE_NB]; PIECE_NB];

        for in_check in 0..2 {
            for c in 0..2 {
                for pc in 0..PIECE_NB {
                    for sq in 0..SQUARE_NB {
                        self.continuation_history[in_check][c][pc][sq] = [[0; SQUARE_NB]; PIECE_NB];
                    }
                }
                let val = (COUNTER_MOVE_PRUNE_THRESHOLD - 1) as i16;
                self.continuation_history[in_check][c][NO_PIECE][0] = [[val; SQUARE_NB]; PIECE_NB];
            }
        }
    }

    pub fn start_searching(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            search::main_thread_search(self);
            return;
        }

        #[cfg(not(target_arch = "wasm32"))]
        {
        let mut st = self.sync.lock().unwrap();
        st.searching = true;
        self.cv.notify_one();
        }
    }

    pub fn wait_for_search_finished(&self) {
        #[cfg(target_arch = "wasm32")]
        return;

        #[cfg(not(target_arch = "wasm32"))]
        {
        let mut st = self.sync.lock().unwrap();
        while st.searching {
            st = self.cv.wait(st).unwrap();
        }
        }
    }

    fn idle_loop(&mut self) {
        loop {
            {
                let mut st = self.sync.lock().unwrap();
                st.searching = false;
                self.cv.notify_one();
                while !st.searching {
                    st = self.cv.wait(st).unwrap();
                }
                if st.exit {
                    return;
                }
            }
            if self.is_main {
                search::main_thread_search(self);
            } else {
                search::thread_search(self);
            }
        }
    }
}

pub struct ThreadPool {
    threads: Vec<Box<Thread>>,
    pub stop: AtomicBool,
    pub increase_depth: AtomicBool,
    setup_states: Option<StateList>,
}

impl ThreadPool {
    pub const fn new() -> Self {
        Self {
            threads: Vec::new(),
            stop: AtomicBool::new(false),
            increase_depth: AtomicBool::new(true),
            setup_states: None,
        }
    }

    pub fn len(&self) -> usize { self.threads.len() }
    pub fn is_empty(&self) -> bool { self.threads.is_empty() }
    pub fn main(&mut self) -> *mut Thread { &mut *self.threads[0] }
    pub fn get(&mut self, i: usize) -> *mut Thread { &mut *self.threads[i] }

    pub fn nodes_searched(&self) -> u64 {
        self.threads.iter().map(|t| t.nodes.load(Ordering::Relaxed)).sum()
    }

    pub fn tb_hits(&self) -> u64 {
        self.threads.iter().map(|t| t.tb_hits.load(Ordering::Relaxed)).sum()
    }

    pub fn set(&mut self, requested: usize) {
        if !self.threads.is_empty() {
            self.threads[0].wait_for_search_finished();
            for t in &mut self.threads {
                t.shutdown();
            }
            self.threads.clear();
        }

        #[cfg(target_arch = "wasm32")]
        let requested = requested.min(1);

        if requested > 0 {
            self.threads.push(Thread::new(0, true));
            while self.threads.len() < requested {
                let id = self.threads.len();
                self.threads.push(Thread::new(id, false));
            }
            self.clear();
            unsafe {
                TT.resize(ucioption::get_int("Hash") as usize);
            }
            search::init();
        }
    }

    pub fn clear(&mut self) {
        for t in &mut self.threads {
            t.clear();
        }
        if !self.threads.is_empty() {
            self.threads[0].calls_cnt = 0;
            self.threads[0].previous_score = VALUE_INFINITE;
            self.threads[0].previous_time_reduction = 1.0;
        }
    }

    pub fn start_thinking(&mut self, pos: &Position, states: Option<StateList>, limits: LimitsType, ponder_mode: bool) {
        self.threads[0].wait_for_search_finished();

        self.threads[0].stop_on_ponderhit = false;
        self.stop.store(false, Ordering::Relaxed);
        self.increase_depth.store(true, Ordering::Relaxed);
        self.threads[0].ponder.store(ponder_mode, Ordering::Relaxed);
        unsafe {
            search::LIMITS = limits.clone();
        }

        let mut root_moves = Vec::new();
        for m in MoveList::legal(pos).as_slice() {
            if limits.searchmoves.is_empty() || limits.searchmoves.contains(&m.mv) {
                root_moves.push(RootMove::new(m.mv));
            }
        }

        if let Some(s) = states {
            self.setup_states = Some(s);
        }

        let back_ptr = &mut **self.setup_states.as_mut().unwrap().back_mut().unwrap() as *mut crate::position::StateInfo;
        let tmp = unsafe { *back_ptr };
        let fen = pos.fen();
        let c960 = pos.is_chess960();

        for i in 0..self.threads.len() {
            let th_ptr = &mut *self.threads[i] as *mut Thread;
            unsafe {
                (*th_ptr).nodes.store(0, Ordering::Relaxed);
                (*th_ptr).tb_hits.store(0, Ordering::Relaxed);
                (*th_ptr).nmp_min_ply = 0;
                (*th_ptr).root_depth = 0;
                (*th_ptr).completed_depth = 0;
                (*th_ptr).root_moves = root_moves.clone();
                (*th_ptr).root_pos.set(&fen, c960, back_ptr, th_ptr);
            }
        }

        unsafe {
            *back_ptr = tmp;
        }

        self.threads[0].start_searching();
    }
}

pub static mut THREADS: ThreadPool = ThreadPool::new();

pub fn set_threads(n: usize) {
    unsafe {
        THREADS.set(n);
    }
}
