#!/usr/bin/env python3
"""Play a color-balanced VeloCT vs Stockfish rating match."""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import math
import os
import random
import time
from pathlib import Path

import chess
import chess.engine
import chess.pgn

BASE_TIME = 5.0
INCREMENT = 0.05
OPENING_PLIES = 12
MAX_PLIES = 300
SCORE_TO_ELO = 400 / math.log(10)


def available_cpu_cores() -> int:
    try:
        return max(1, len(os.sched_getaffinity(0)))
    except (AttributeError, OSError):
        return max(1, os.cpu_count() or 1)


CPU_CORES = available_cpu_cores()
WORKERS = max(1, CPU_CORES // 2)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--stockfish", type=Path, required=True)
    parser.add_argument("--games", type=int, required=True)
    parser.add_argument("--opponent-name", default="Stockfish 19")
    parser.add_argument("--stockfish-elo", type=float, required=True)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--summary", type=Path)
    args = parser.parse_args()
    if not 1 <= args.games <= 2500:
        parser.error("games must be between 1 and 2500")
    if not 2500 <= args.stockfish_elo <= 4000:
        parser.error("stockfish-elo must be between 2500 and 4000")
    if not args.engine.is_file() or not os.access(args.engine, os.X_OK):
        parser.error(f"bot executable not found or not executable: {args.engine}")
    if not args.stockfish.is_file() or not os.access(args.stockfish, os.X_OK):
        parser.error(f"Stockfish executable not found or not executable: {args.stockfish}")
    return args


def launch_engine(path: Path) -> chess.engine.SimpleEngine:
    engine = chess.engine.SimpleEngine.popen_uci(str(path), timeout=10)
    engine.configure({"Threads": 1, "Hash": 64})
    return engine


def play_game(
    index: int,
    bot_path: Path,
    stockfish_path: Path,
    opponent_name: str,
    seed: int,
) -> tuple[int, chess.pgn.Game, str, float]:
    rng = random.Random(seed + index)
    game = chess.pgn.Game()
    game.headers["Event"] = f"VeloCT vs {opponent_name}"
    game.headers["Site"] = "GitHub Actions"
    game.headers["Round"] = str(index + 1)
    game.headers["TimeControl"] = "300+0.05"

    bot_is_white = index % 2 == 0
    bot_color = chess.WHITE if bot_is_white else chess.BLACK
    game.headers["White"] = "VeloCT" if bot_is_white else opponent_name
    game.headers["Black"] = opponent_name if bot_is_white else "VeloCT"

    board = game.board()
    node = game
    for _ in range(OPENING_PLIES):
        if board.outcome(claim_draw=True):
            break
        move = rng.choice(list(board.legal_moves))
        node = node.add_variation(move)
        board.push(move)

    bot: chess.engine.SimpleEngine | None = None
    stockfish: chess.engine.SimpleEngine | None = None
    clocks = {chess.WHITE: BASE_TIME, chess.BLACK: BASE_TIME}
    termination = "normal"
    try:
        bot = launch_engine(bot_path)
        stockfish = launch_engine(stockfish_path)
        for _ in range(MAX_PLIES - OPENING_PLIES):
            outcome = board.outcome(claim_draw=True)
            if outcome:
                termination = outcome.termination.name.lower().replace("_", " ")
                break

            mover = board.turn
            active_engine = bot if mover == bot_color else stockfish
            limit = chess.engine.Limit(
                white_clock=clocks[chess.WHITE],
                black_clock=clocks[chess.BLACK],
                white_inc=INCREMENT,
                black_inc=INCREMENT,
            )
            started = time.monotonic()
            result = active_engine.play(board, limit, game=game)
            elapsed = time.monotonic() - started

            if result.move is None or result.move not in board.legal_moves:
                winner = not mover
                game.headers["Result"] = "1-0" if winner else "0-1"
                termination = "illegal or missing move"
                break
            if elapsed >= clocks[mover]:
                winner = not mover
                game.headers["Result"] = "1-0" if winner else "0-1"
                termination = "time forfeit"
                break

            clocks[mover] = clocks[mover] - elapsed + INCREMENT
            node = node.add_variation(result.move)
            board.push(result.move)
        else:
            termination = "move limit"

        if game.headers["Result"] == "*":
            outcome = board.outcome(claim_draw=True)
            result_text = outcome.result() if outcome else "1/2-1/2"
            game.headers["Result"] = result_text
        game.headers["Termination"] = termination

        score = 0.5
        if game.headers["Result"] == "1-0":
            score = 1.0 if bot_color == chess.WHITE else 0.0
        elif game.headers["Result"] == "0-1":
            score = 1.0 if bot_color == chess.BLACK else 0.0
        return index, game, termination, score
    finally:
        if bot is not None:
            bot.quit()
        if stockfish is not None:
            stockfish.quit()


def rating_estimate(scores: list[float], stockfish_elo: float) -> dict[str, float]:
    count = len(scores)
    score = sum(scores)
    fraction = score / count
    adjusted_fraction = (score + 0.5) / (count + 1)
    difference = SCORE_TO_ELO * math.log(adjusted_fraction / (1 - adjusted_fraction))

    standard_error = SCORE_TO_ELO / math.sqrt(
        count * adjusted_fraction * (1 - adjusted_fraction)
    )
    return {
        "score_fraction": fraction,
        "elo_difference_vs_stockfish": difference,
        "estimated_elo": stockfish_elo + difference,
        "estimated_elo_ci95_low": stockfish_elo + difference - 1.96 * standard_error,
        "estimated_elo_ci95_high": stockfish_elo + difference + 1.96 * standard_error,
    }


def main() -> None:
    args = parse_args()
    args.output_dir.mkdir(parents=True, exist_ok=True)
    print(
        f"Running {WORKERS} games concurrently across {CPU_CORES} available CPU cores "
        "(one search thread per engine)",
        flush=True,
    )

    games: list[tuple[int, chess.pgn.Game, str, float]] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=WORKERS) as pool:
        futures = [
            pool.submit(
                play_game,
                i,
                args.engine,
                args.stockfish,
                args.opponent_name,
                args.seed,
            )
            for i in range(args.games)
        ]
        for future in concurrent.futures.as_completed(futures):
            item = future.result()
            games.append(item)
            index, game, termination, score = item
            print(
                f"Game {index + 1}/{args.games}: {game.headers['Result']} "
                f"({termination}), VeloCT score {score:g}",
                flush=True,
            )

    games.sort(key=lambda item: item[0])
    scores = [item[3] for item in games]
    wins = sum(score == 1 for score in scores)
    draws = sum(score == 0.5 for score in scores)
    losses = sum(score == 0 for score in scores)
    rating = rating_estimate(scores, args.stockfish_elo)

    pgn_path = args.output_dir / "games.pgn"
    with pgn_path.open("w", encoding="utf-8") as pgn_file:
        for _, game, _, _ in games:
            pgn_file.write(str(game))
            pgn_file.write("\n\n")

    report = {
        "bot": "VeloCT",
        "opponent": args.opponent_name,
        "run_url": (
            f"{os.environ['GITHUB_SERVER_URL']}/{os.environ['GITHUB_REPOSITORY']}"
            f"/actions/runs/{os.environ['GITHUB_RUN_ID']}"
            if all(
                os.environ.get(key)
                for key in ("GITHUB_SERVER_URL", "GITHUB_REPOSITORY", "GITHUB_RUN_ID")
            )
            else None
        ),
        "games": len(games),
        "time_control": "5 seconds + 0.05 seconds per move",
        "wins": wins,
        "draws": draws,
        "losses": losses,
        "score_fraction": rating["score_fraction"],
        "stockfish_reference_elo": args.stockfish_elo,
        "elo_difference_vs_stockfish": rating["elo_difference_vs_stockfish"],
        "estimated_elo": rating["estimated_elo"],
        "estimated_elo_ci95": [
            rating["estimated_elo_ci95_low"],
            rating["estimated_elo_ci95_high"],
        ],
        "opening_plies": OPENING_PLIES,
        "seed": args.seed,
    }
    (args.output_dir / "rating.json").write_text(
        json.dumps(report, indent=2) + "\n", encoding="utf-8"
    )

    markdown = (
        "## VeloCT rating match\n\n"
        f"- **Games:** {len(games)} ({wins} wins, {draws} draws, {losses} losses)\n"
        "- **Time control:** 5s + 0.05s increment\n"
        f"- **Score:** {rating['score_fraction']:.1%}\n"
        f"- **Elo difference vs {args.opponent_name}:** {rating['elo_difference_vs_stockfish']:+.0f}\n"
        f"- **Estimated Elo:** {rating['estimated_elo']:.0f} "
        f"(95% approximate interval {rating['estimated_elo_ci95_low']:.0f}–"
        f"{rating['estimated_elo_ci95_high']:.0f})\n\n"
        f"Absolute Elo assumes {args.opponent_name} is **{args.stockfish_elo:.0f} Elo**; "
        "change the workflow input to use a different reference. The score and Elo "
        "difference are the direct match result. Openings use 12 randomized legal plies. "
        "PGN and JSON results are attached as workflow artifacts.\n"
    )
    report_path = args.output_dir / "rating.md"
    report_path.write_text(markdown, encoding="utf-8")
    if args.summary:
        args.summary.parent.mkdir(parents=True, exist_ok=True)
        with args.summary.open("a", encoding="utf-8") as summary_file:
            summary_file.write(markdown)


if __name__ == "__main__":
    main()
