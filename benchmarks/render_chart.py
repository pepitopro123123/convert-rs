#!/usr/bin/env python3
"""Render the README benchmark charts from a recorded benchmark results JSON.

Usage:
    python benchmarks/render_chart.py [RESULTS_JSON]

When RESULTS_JSON is omitted, the newest benchmarks/results/*.json file is used.
Writes benchmarks-light.png and benchmarks-dark.png into docs/assets/.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib import font_manager

ROOT = Path(__file__).resolve().parent.parent
RESULTS_DIR = ROOT / "benchmarks" / "results"
OUT_DIR = ROOT / "docs" / "assets"

FIG_W, FIG_H = 10.4, 7.4
DPI = 180
REFERENCE = 1.0

THEMES = {
    "light": {
        "bg": "#FFFFFF",
        "text": "#111827",
        "muted": "#6B7280",
        "faint": "#9CA3AF",
        "grid": "#E5E7EB",
        "track": "#F1F5F9",
        "accent": "#F27524",
        "edge": "#D95F14",
        "green": "#15803D",
        "ref": "#6B7280",
    },
    "dark": {
        "bg": "#0D1117",
        "text": "#F0F6FC",
        "muted": "#8B949E",
        "faint": "#6E7681",
        "grid": "#21262D",
        "track": "#161B22",
        "accent": "#F27524",
        "edge": "#FF9A57",
        "green": "#3FB950",
        "ref": "#8B949E",
    },
}


def find_font(candidates: list[str], fallback: str) -> str:
    for candidate in candidates:
        path = Path(candidate)
        if path.exists():
            return str(path)
    return font_manager.findfont(fallback, fallback_to_default=True)


def font_roles() -> dict[str, str]:
    regular = find_font(
        ["C:/Windows/Fonts/segoeui.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"],
        "DejaVu Sans",
    )
    semibold = find_font(
        ["C:/Windows/Fonts/seguisb.ttf", "C:/Windows/Fonts/segoeuib.ttf"],
        "DejaVu Sans",
    )
    bold = find_font(
        ["C:/Windows/Fonts/segoeuib.ttf"],
        "DejaVu Sans",
    )
    mono = find_font(
        ["C:/Windows/Fonts/consola.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"],
        "DejaVu Sans Mono",
    )
    return {"regular": regular, "semibold": semibold, "bold": bold, "mono": mono}


def prop(role_path: str, size: float, weight: str = "normal") -> font_manager.FontProperties:
    return font_manager.FontProperties(fname=role_path, size=size, weight=weight)


def fmt_ms(value: float) -> str:
    return f"{value:,.2f}"


def render(results_path: Path, theme_name: str, fonts: dict[str, str]) -> Path:
    data = json.loads(results_path.read_text(encoding="utf-8"))
    scenarios = sorted(data["scenarios"], key=lambda item: item["speedup"], reverse=True)
    colors = THEMES[theme_name]
    n = len(scenarios)

    regular = fonts["regular"]
    semibold = fonts["semibold"]
    bold = fonts["bold"]
    mono = fonts["mono"]

    plt.rcParams["axes.unicode_minus"] = False
    fig = plt.figure(figsize=(FIG_W, FIG_H), dpi=DPI, facecolor=colors["bg"])

    speedups = [item["speedup"] for item in scenarios]
    n = len(scenarios)
    bar_max = max(6.3, round(max(speedups) + 0.3, 1))
    faster_count = sum(1 for value in speedups if value > 1.0)
    title = (
        f"Faster in all {n} scenarios"
        if faster_count == n
        else f"Faster in {faster_count} of {n} scenarios"
    )
    run_date = "-".join(results_path.stem.split("-")[:3])
    bun_version = data.get("environment", {}).get("bun")
    runtime = f"Bun {bun_version}" if bun_version else "Bun"
    subtitle = f"Median handler-only speedup over the original TypeScript handlers under {runtime}"
    identical = sum(1 for item in scenarios if item.get("outputsMatch"))

    # Main plot area: leaves room for labels on the left and raw timings on the right.
    ax = fig.add_axes((0.255, 0.088, 0.600, 0.738), facecolor=colors["bg"])
    ax.set_xlim(0, bar_max)
    ax.set_ylim(n - 1 + 0.6, -0.6)  # first row (fastest) on top
    ax.set_yticks([])
    ax.set_xticks(range(0, int(bar_max) + 1))
    ax.set_xticklabels([f"{tick}×" for tick in range(0, int(bar_max) + 1)])
    ax.tick_params(axis="x", length=0, pad=7, colors=colors["muted"], labelsize=8.8)
    for label in ax.get_xticklabels():
        label.set_fontproperties(prop(regular, 8.8))
    for spine in ax.spines.values():
        spine.set_visible(False)

    ax.set_axisbelow(True)
    ax.xaxis.grid(True, color=colors["grid"], linewidth=0.9)
    ax.yaxis.grid(False)

    ys = list(range(n))
    heights = 0.62

    # Background tracks make every row readable without heavy horizontal rules.
    ax.barh(
        ys,
        [bar_max] * n,
        height=heights,
        color=colors["track"],
        edgecolor="none",
        zorder=1,
    )

    # Parity reference line (original TypeScript = 1x).
    ax.axvline(REFERENCE, color=colors["ref"], linestyle=(0, (3, 3)), linewidth=1.1, alpha=0.75, zorder=2)

    bars = ax.barh(
        ys,
        speedups,
        height=heights,
        color=colors["accent"],
        edgecolor=colors["edge"],
        linewidth=0.55,
        zorder=3,
    )
    for bar in bars:
        bar.set_capstyle("round")

    # Header block.
    fig.text(
        0.028,
        0.967,
        f"CONVERTRS  ·  HANDLER BENCHMARKS  ·  {run_date}",
        color=colors["accent"],
        fontproperties=prop(semibold, 8.6),
        va="center",
    )
    fig.text(
        0.028,
        0.931,
        title,
        color=colors["text"],
        fontproperties=prop(bold, 24),
        va="center",
    )
    fig.text(
        0.028,
        0.889,
        subtitle,
        color=colors["muted"],
        fontproperties=prop(regular, 10.3),
        va="center",
    )

    # Right-side correctness highlight.
    fig.text(
        0.985,
        0.943,
        f"{identical} / {n}",
        color=colors["green"],
        fontproperties=prop(bold, 19),
        ha="right",
        va="center",
    )
    fig.text(
        0.985,
        0.906,
        "outputs byte-identical (SHA-256)",
        color=colors["muted"],
        fontproperties=prop(regular, 8.8),
        ha="right",
        va="center",
    )

    # Column headers.
    header_y = 0.853
    fig.text(
        0.028,
        header_y,
        "CONVERSION  /  HANDLER",
        color=colors["muted"],
        fontproperties=prop(semibold, 7.6),
        va="center",
    )
    fig.text(
        0.255,
        header_y,
        "SPEEDUP VS ORIGINAL TYPESCRIPT",
        color=colors["muted"],
        fontproperties=prop(semibold, 7.6),
        va="center",
    )
    fig.text(
        0.985,
        header_y,
        "ORIGINAL → CONVERTRS (MS)",
        color=colors["muted"],
        fontproperties=prop(semibold, 7.6),
        ha="right",
        va="center",
    )

    # Row labels, speedup values and raw timings.
    fig_inv = fig.transFigure.inverted()
    for y, item in zip(ys, scenarios):
        fig_y = fig_inv.transform(ax.transData.transform((0, y)))[1]

        fig.text(
            0.028,
            fig_y + 0.012,
            item["title"],
            color=colors["text"],
            fontproperties=prop(semibold, 10.6),
            va="center",
        )
        fig.text(
            0.028,
            fig_y - 0.017,
            item["handler"],
            color=colors["muted"],
            fontproperties=prop(mono, 7.9),
            va="center",
        )

        # Speedup immediately after the bar.
        ax.text(
            item["speedup"] + 0.10,
            y,
            f"{item['speedup']:.2f}×",
            color=colors["text"],
            fontproperties=prop(bold, 11.3),
            va="center",
            ha="left",
            clip_on=False,
            zorder=4,
        )

        # Raw medians on the right (original TS -> ConvertRS).
        raw = f"{fmt_ms(item['upstream']['medianMs'])} → {fmt_ms(item['convertRs']['medianMs'])}"
        fig.text(
            0.985,
            fig_y,
            raw,
            color=colors["muted"],
            fontproperties=prop(regular, 8.7),
            ha="right",
            va="center",
        )

    # Footer.
    fig.text(
        0.028,
        0.027,
        "Handler-only medians (excludes startup, graph search, I/O and GUI)  ·  1× = original TypeScript",
        color=colors["muted"],
        fontproperties=prop(regular, 7.9),
        va="center",
    )
    fig.text(
        0.985,
        0.027,
        f"Source: benchmarks/results/{results_path.name}",
        color=colors["muted"],
        fontproperties=prop(regular, 7.9),
        ha="right",
        va="center",
    )

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    out_path = OUT_DIR / f"benchmarks-{theme_name}.png"
    fig.savefig(out_path, dpi=DPI, facecolor=colors["bg"])
    plt.close(fig)
    return out_path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "results",
        nargs="?",
        type=Path,
        help="benchmark results JSON (default: newest benchmarks/results/*.json)",
    )
    args = parser.parse_args()

    results_path = args.results
    if results_path is None:
        candidates = sorted(RESULTS_DIR.glob("*.json"))
        if not candidates:
            parser.error(f"no results JSON found in {RESULTS_DIR}")
        results_path = candidates[-1]
    if not results_path.is_absolute():
        results_path = (Path.cwd() / results_path).resolve()
    if not results_path.exists():
        parser.error(f"results JSON not found: {results_path}")

    fonts = font_roles()
    for theme in THEMES:
        out = render(results_path, theme, fonts)
        print(f"wrote {out.relative_to(ROOT)} ({out.stat().st_size:,} bytes)")


if __name__ == "__main__":
    main()
