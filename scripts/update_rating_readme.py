#!/usr/bin/env python3
"""Update the README Elo table from one completed rating report."""

from __future__ import annotations

import json
import sys
from pathlib import Path

HEADER = (
    "| Time control | Bot | Opponent | Games (W-D-L) | Score | "
    "Elo difference (±95%) | Estimated Elo (±95%; SF reference) |"
)


def main() -> None:
    if len(sys.argv) != 3:
        raise SystemExit("usage: update_rating_readme.py RATING_JSON README")

    report_path, readme_path = map(Path, sys.argv[1:])
    report = json.loads(report_path.read_text(encoding="utf-8"))
    opponent = report["opponent"]
    if opponent not in {"Stockfish 11", "Stockfish 19"}:
        raise SystemExit(f"unsupported rating opponent: {opponent}")

    games = int(report["games"])
    wins = int(report["wins"])
    draws = int(report["draws"])
    losses = int(report["losses"])
    if games != wins + draws + losses or games <= 0:
        raise SystemExit("rating report game counts are inconsistent")

    difference = round(float(report["elo_difference_vs_stockfish"]))
    difference_text = f"+{difference}" if difference > 0 else f"−{abs(difference)}"
    interval = report["estimated_elo_ci95"]
    error = round((float(interval[1]) - float(interval[0])) / 2)
    estimated_elo = round(float(report["estimated_elo"]))
    reference_elo = round(float(report["stockfish_reference_elo"]))
    opponent_cell = (
        f"[{opponent}]({report['run_url']})"
        if report.get("run_url")
        else opponent
    )
    row = (
        f"| 5s + 0.05s | VeloCT | {opponent_cell} | "
        f"{games} ({wins}-{draws}-{losses}) | "
        f"{float(report['score_fraction']):.2%} | "
        f"**{difference_text} ±{error}** | "
        f"**{estimated_elo} ±{error}** ({reference_elo}) |"
    )

    lines = readme_path.read_text(encoding="utf-8").splitlines()
    try:
        header_index = lines.index(HEADER)
    except ValueError as exc:
        raise SystemExit("README Elo table header was not found") from exc

    table_end = header_index + 2
    while table_end < len(lines) and lines[table_end].startswith("|"):
        table_end += 1

    existing_index = next(
        (
            index
            for index in range(header_index + 2, table_end)
            if opponent in lines[index].split("|")[3]
        ),
        None,
    )
    if existing_index is None:
        lines.insert(table_end, row)
    else:
        lines[existing_index] = row

    readme_path.write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
