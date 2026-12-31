# VeloCT

VeloCT is a UCI-compatible chess engine written in Rust. It implements legal chess move generation, iterative-deepening search, a rich evaluation function, endgame knowledge, and configurable multi-threaded search.

**Author:** Tejdeep Vasireddy

**Version:** 1.0
**License:** GNU GPLv3

## Elo Rating

| Time control | Bot | Opponent | Games (W-D-L) | Score | Elo difference (±95%) | Estimated Elo (±95%; SF reference) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| 5s + 0.05s | VeloCT | [Stockfish 19](https://github.com/VibeDevGPT/VeloCT/actions/runs/52770834121) | 2500 (439-378-1683) | 25.12% | **−190 ±16** | **3410 ±16** (3600) |
| 5s + 0.05s | VeloCT | [Stockfish 11](https://github.com/VibeDevGPT/VeloCT/actions/runs/52770223981) | 2500 (666-629-1205) | 39.22% | **−76 ±14** | **3424 ±14** (3500) |

Absolute Elo estimates use the Stockfish reference ratings shown; Elo differences
and scores are the direct 2500-game match results.

## Features

- **UCI protocol support** with standard position, move, search-limit, option, and stop commands.
- **Standard chess and Chess960** support through the `UCI_Chess960` option.
- **Iterative-deepening alpha-beta search** with principal variation reporting.
- **Transposition table** with 16 MB of hash memory by default, configurable from 1 MB to 128 GB on 64-bit systems.
- **Multi-threaded search** for up to 512 worker threads.
- **Move ordering** based on hash moves, captures, killers, history, continuation history, and counter-moves.
- **Search extensions and pruning**, including quiescence search, futility pruning, razoring, null-move search, late move reductions, and check extensions.
- **PVS and MultiPV** search, including strength and skill-level controls.
- **Midgame/endgame evaluation** with separate middlegame and endgame scores.
- **Pawn structure evaluation** for passed pawns, pawn advances, blocked pawns, doubled pawns, and pawn attacks.
- **Material and piece-square evaluation** with phase-dependent piece values and board-square tables.
- **King safety and tactical evaluation**, including mobility, attacks, threats, pinned pieces, outposts, protected pieces, and piece pressure.
- **Specialized endgame tables** for common material configurations and a 32-man endgame bitbase used by applicable king-pawn positions.
- **Time management** for fixed clock, increment, moves-to-go, move-time, fixed-depth, fixed-node, and infinite searches.
- **Ponder support** and configurable move-overhead and slow-mover settings.
- **Built-in benchmark mode** with standard positions, Chess960 positions, 5-man through 7-man positions, and mate/stalemate examples.
- **Perft support** for move-generation validation.

## Building

VeloCT requires a Rust toolchain with Cargo.

```bash
git clone https://github.com/VibeDevGPT/VeloCT.git
cd VeloCT
cargo build --release
```

The optimized executable is written to `target/release/veloct`.

The release profile enables level-3 optimization, fat link-time optimization, and single-unit code generation. A faster incremental build is also available:

```bash
cargo build --profile fast
```

The `fast` profile uses level-3 optimization with thinner parallel build settings.

## WebAssembly

Build the browser package with:

```bash
wasm-pack build --target web --release
```

The package exports `engine_info()`, `analyze(fen, moves, limit_type, limit_value)`, and `position_fen(fen, moves)`. `fen` is either `startpos` or a FEN string, and `moves` is a space-separated UCI move history. Set `limit_type` to `depth` (1–32) or `time` (milliseconds) for analysis. `analyze` returns JSON containing the best move, score, principal variation, nodes, NPS, completed depth, selective depth, and static evaluation. WASM searches use one thread; call the synchronous search from a Web Worker to keep the browser UI responsive. In browser builds, UCI output is streamed to `globalThis.__veloct_output` when that callback is present, allowing the console to display live iterative-search information.

## Running

Start VeloCT:

```bash
./target/release/veloct
```

Use an engine GUI or type UCI commands over standard input:

```text
uci
isready
ucinewgame
position startpos
go depth 15
stop
quit
```

VeloCT prints UCI identification and supported options when it receives `uci`.

## UCI Usage

Set a position:

```text
position startpos
position startpos moves e2e4 e7e5 g1f3 b8c6
position fen 8/8/8/8/8/8/1Q6/K6k w - - 0 1
```

Start a search:

```text
go depth 20
go nodes 1000000
go movetime 1000
go wtime 300000 btime 300000 winc 2000 binc 2000 movestogo 40
go infinite
```

Useful control commands:

```text
isready
stop
ponderhit
ucinewgame
setoption name Threads value 4
setoption name Hash value 256
d
eval
compiler
```

`d` prints the current position, and `eval` prints the detailed evaluation breakdown.

## UCI Options

| Option | Default | Range / values | Description |
| --- | --- | --- | --- |
| `Threads` | `1` | `1-512` | Number of search threads. |
| `Hash` | `16` MB | `1-131072` MB on 64-bit systems | Transposition-table size. |
| `Clear Hash` | Action | — | Clears search history and cached transposition entries. |
| `Ponder` | `false` | Boolean | Enables pondering when the GUI reports a potential opponent move. |
| `MultiPV` | `1` | `1-500` | Number of principal variations to evaluate and report. |
| `Skill Level` | `20` | `0-20` | Limits or weakens move selection for lower-strength play. |
| `UCI_LimitStrength` | `false` | Boolean | Enables Elo-based strength limiting. |
| `UCI_Elo` | `1350` | `1350-2850` | Elo target used with strength limiting. |
| `UCI_Chess960` | `false` | Boolean | Enables Chess960/FRC position and castling behavior. |
| `UCI_AnalyseMode` | `false` | Boolean | Requests UCI analysis behavior. |
| `Contempt` | `24` | `-100-100` | Adjusts the engine's draw/contempt bias. |
| `Analysis Contempt` | `Both` | `Off`, `White`, `Black`, `Both` | Selects which side contempt analysis applies to. |
| `Move Overhead` | `30` ms | `0-5000` ms | Reserved time allowance for communication and GUI overhead. |
| `Minimum Thinking Time` | `20` ms | `0-5000` ms | Minimum allocated thinking time. |
| `Slow Mover` | `84` | `10-1000` | Adjusts time allocation pacing. |
| `nodestime` | `0` | `0-10000` | When nonzero, uses node pace instead of wall-clock pace. |
| `Debug Log File` | Empty | String | Requests debug logging through the option hook. |
| `SyzygyPath` | `<empty>` | String | Declared Syzygy tablebase path option. |
| `SyzygyProbeDepth` | `1` | `1-100` | Declared minimum probing depth option. |
| `Syzygy50MoveRule` | `true` | Boolean | Declared tablebase 50-move-rule option. |
| `SyzygyProbeLimit` | `7` | `0-7` | Declared tablebase piece limit option. |

The Syzygy names are currently exposed as UCI options; no Syzygy `.rtbw`/`.rtbz` probing implementation is present in the engine source.

## Benchmarking

Run the built-in benchmark with default settings:

```text
bench
```

The benchmark command accepts hash size, thread count, search limit, FEN source, and limit type:

```text
bench 128 4 13 default depth
bench 256 8 1000 default nodes
bench 64 1 1 current eval
bench 64 1 12 positions.fen depth
```

The benchmark output reports elapsed time, searched nodes, and nodes per second.

## Perft

VeloCT accepts `go perft <depth>` through the UCI command parser. This validates move generation and position updates on the active position.

```text
position startpos
go perft 5
```

## Architecture

The engine is organized as one Rust binary with focused modules:

| Module | Responsibility |
| --- | --- |
| `main.rs` | Binary entry point and engine initialization |
| `uci.rs` | UCI command parsing and output |
| `ucioption.rs` | UCI option definitions and configuration hooks |
| `position.rs` | Board state, FEN parsing, move application, repetitions, and position display |
| `bitboard.rs` | Bitboard operations and attack bitboards |
| `movegen.rs` | Pseudo-legal and legal move generation |
| `movepick.rs` | Move ordering and staged move selection |
| `search.rs` | Alpha-beta/PVS search, quiescence search, pruning, and principal variations |
| `evaluate.rs` | Midgame/endgame evaluation and position features |
| `thread.rs` | Thread pool and shared search coordination |
| `tt.rs` | Transposition table storage and replacement |
| `timeman.rs` | Soft/hard time limits and clock pacing |
| `pawns.rs` | Pawn structure cache |
| `material.rs` | Material and specialized endgame lookup |
| `psqt.rs` | Piece-square tables and piece values |
| `endgame.rs` | Specialized endgame evaluation and scaling |
| `bitbase.rs` | King-pawn bitbase probing |
| `benchmark.rs` | Built-in benchmark position set |
| `misc.rs` | Engine identity, timing, logging hooks, and common utilities |
| `types.rs` | Core chess types and constants |

## Development

Format and build the engine:

```bash
cargo fmt -- --check
cargo build
```

Check for compiler and lint issues:

```bash
cargo check
```

Run VeloCT directly from Cargo:

```bash
cargo run --release
```

## Elo Rating Match

The **Estimate engine Elo** workflow can be started manually from the repository's
Actions tab. Choose Stockfish 11 or 19 and 200–2500 games; matches use 5 seconds
plus 0.05 seconds per move, alternate colors, and start from randomized 12-ply
openings. The job has a six-hour limit. The workflow summary reports score, Elo
difference versus the selected Stockfish version, and an approximate 95% interval.
It also uploads the PGN and JSON results as artifacts. Games run concurrently
based on the runner's available CPU cores, with one search thread per engine.

The absolute Elo estimate uses a configurable reference rating for the selected
Stockfish version (default 3600). The score and Elo difference are the direct
match result; absolute Elo depends on the selected reference and rating pool.

## Compatibility

VeloCT communicates through stdin/stdout using the Universal Chess Interface protocol and can be loaded by UCI-compatible chess GUIs and tournament runners. GUI-specific configuration is not included.

The engine identifies itself as `VeloCT 1.0`. CPU feature reporting recognizes 64-bit builds and, where available, POPCNT/BMI2 flags.

## License

VeloCT is licensed under the [GNU General Public License v3.0](LICENSE).
