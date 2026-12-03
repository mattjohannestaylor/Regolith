"""Regenerate the three generated REQ-PDF-1 corpus files in this folder.

Math: real vector equations through matplotlib's mathtext (DejaVu fonts, Type 42).
CJK: Chinese and Japanese paragraphs with Droid Sans Fallback embedded as a subset.
Large: a 400-page document with text and a drawn figure on every page.

Not part of the build or the gate: matplotlib and the two system fonts are needed only to
regenerate the committed PDFs. See SOURCES.md and FONT-NOTICES.txt.

Run: python3 fixtures/pdf-corpus/generate-content-fixtures.py
"""

from __future__ import annotations

import pathlib

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib import font_manager
from matplotlib.backends.backend_pdf import PdfPages

OUT = pathlib.Path(__file__).resolve().parent
OUT.mkdir(parents=True, exist_ok=True)

# Type 42 embeds the TrueType font itself instead of Type 3 glyph procedures; PDFium and Poppler
# both render it, so the Poppler comparison is meaningful.
matplotlib.rcParams["pdf.fonttype"] = 42
matplotlib.rcParams["ps.fonttype"] = 42


def math_page() -> None:
    fig = plt.figure(figsize=(8.27, 11.69))  # A4
    fig.patch.set_facecolor("white")
    fig.text(0.08, 0.93, "Mathematical formulae", fontsize=18)
    equations = [
        r"$e^{i\pi} + 1 = 0$",
        r"$\int_{-\infty}^{\infty} e^{-x^2} dx = \sqrt{\pi}$",
        r"$\sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}$",
        r"$\nabla \cdot \mathbf{E} = \frac{\rho}{\varepsilon_0}$",
        r"$\nabla \times \mathbf{B} = \mu_0 \mathbf{J} + \mu_0 \varepsilon_0"
        r" \frac{\partial \mathbf{E}}{\partial t}$",
        r"$x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}$",
        r"$\lim_{n \to \infty} \left(1 + \frac{1}{n}\right)^n = e$",
        r"$\det(A) = ad - bc$",
        r"$\int_0^1 x^n dx = \frac{1}{n+1}$",
    ]
    for i, eq in enumerate(equations):
        fig.text(0.12, 0.84 - i * 0.085, eq, fontsize=20)
    fig.text(
        0.08,
        0.06,
        "Typeset with matplotlib mathtext; DejaVu fonts subsetted and embedded (Bitstream Vera licence).",
        fontsize=9,
    )
    fig.savefig(OUT / "math-formulae.pdf")
    plt.close(fig)


def find_cjk_font() -> str:
    # Droid Sans Fallback is a static TrueType face (Apache-2.0), unlike the variable Noto CJK
    # collection, whose subset matplotlib embeds with an invalid font-file warning.
    for path in ("/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",):
        if pathlib.Path(path).exists():
            return path
    raise SystemExit("no static CJK font found")


def cjk_page(font_path: str) -> None:
    font_manager.fontManager.addfont(font_path)
    name = font_manager.FontProperties(fname=font_path).get_name()
    # A family list, not just the CJK face: the page mixes CJK with its Latin footnote, and a
    # single-face FontProperties would warn about every Latin glyph it cannot map.
    prop = font_manager.FontProperties(family=[name, "DejaVu Sans"])
    matplotlib.rcParams["font.family"] = "DejaVu Sans"
    fig = plt.figure(figsize=(8.27, 11.69))
    fig.patch.set_facecolor("white")
    fig.text(0.08, 0.93, "中文与日本語のテキスト", fontproperties=prop, fontsize=22)
    fig.text(
        0.08,
        0.84,
        "这是一个用于验证中日文字形渲染的测试文档。",
        fontproperties=prop,
        fontsize=15,
    )
    fig.text(
        0.08,
        0.76,
        "日本語の文章もここに表示されます。文字化けがないことを確認します。",
        fontproperties=prop,
        fontsize=15,
    )
    fig.text(
        0.08,
        0.68,
        "漢字とかなとカタカナ、句読点「」を含みます。",
        fontproperties=prop,
        fontsize=15,
    )
    fig.text(
        0.08,
        0.06,
        "Droid Sans Fallback subset, embedded as Type 42 (Apache-2.0).",
        fontsize=9,
    )
    fig.savefig(OUT / "cjk.pdf")
    plt.close(fig)


def large_document() -> None:
    matplotlib.rcParams["font.family"] = "DejaVu Sans"
    with PdfPages(OUT / "large-400-pages.pdf") as pdf:
        for page in range(1, 401):
            fig = plt.figure(figsize=(8.27, 11.69))
            fig.text(0.08, 0.93, f"Large corpus document — page {page} of 400", fontsize=16)
            body = "\n".join(
                f"Line {line}: the quick brown fox jumps over the lazy dog, "
                f"page {page}, line {line}."
                for line in range(1, 9 if page == 1 else 36)
            )
            fig.text(0.08, 0.86, body, fontsize=9, va="top", family="DejaVu Sans")
            # Page 1 is the reference-compared page; keep it text-only so the Poppler comparison
            # measures glyph placement, not two rasterisers' axes and antialiasing.
            if page > 1:
                ax = fig.add_axes((0.15, 0.08, 0.7, 0.22))
                ax.plot([0, 1, 2, 3, 4], [0, 1, 4, 9, 16], marker="o")
                ax.set_title(f"Figure {page}: y = x^2")
                ax.grid(True)
            pdf.savefig(fig)
            plt.close(fig)


def main() -> None:
    math_page()
    cjk_page(find_cjk_font())
    large_document()
    for name in ("math-formulae.pdf", "cjk.pdf", "large-400-pages.pdf"):
        size = (OUT / name).stat().st_size
        print(f"{name}\t{size} bytes")


if __name__ == "__main__":
    main()
