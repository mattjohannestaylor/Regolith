//! REQ-DGM-4 with the real backend (D360): formulas are typeset, sit on the text's baseline, follow the theme's
//! color, and a formula that cannot be drawn is an error with its place.
#![cfg(feature = "math")]

use std::time::{Duration, Instant};

use regolith_markdown_render_diagrams::{
    ErrorKind, MATH_EM, MathBackend, Renderer, Theme, rasterize_for_display,
};

fn theme(foreground: &str) -> Theme {
    Theme {
        id: "test".into(),
        foreground: foreground.into(),
        background: "#000000".into(),
    }
}

/// How much of the picture is inked, 0 to 1, and the topmost and lowest inked row.
fn ink(tex: &str, display: bool) -> (f32, u32, u32) {
    let rendered = MathBackend
        .render_math(tex, display, &theme("#ffffff"))
        .unwrap_or_else(|e| panic!("{tex}: {e:?}"));
    let raster = rasterize_for_display(&rendered, 4.0).expect("raster");
    let (w, h) = (raster.width, raster.height);
    let inked = |x: u32, y: u32| raster.rgba[((y * w + x) * 4 + 3) as usize] > 128;
    let rows: Vec<u32> = (0..h).filter(|&y| (0..w).any(|x| inked(x, y))).collect();
    let count = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| inked(x, y))
        .count();
    (
        count as f32 / (w * h) as f32,
        *rows.first().expect("ink"),
        *rows.last().expect("ink"),
    )
}

#[test]
fn req_dgm_4_b_the_formulas_people_write_are_typeset() {
    for tex in [
        r"E = mc^2",
        r"\frac{a}{b} + \sqrt[3]{x^2 + y^2}",
        r"\int_0^1 x^2 \, dx = \tfrac{1}{3}",
        r"\sum_{n=1}^{\infty} \frac{1}{n^2} = \frac{\pi^2}{6}",
        r"\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}",
        "\\begin{aligned} a &= b + c \\\\ &= d \\end{aligned}",
        r"f(x) = \begin{cases} 1 & x > 0 \\ 0 & \text{otherwise} \end{cases}",
        r"\forall \epsilon > 0 \; \exists \delta \in \mathbb{R} : |x| \leq \delta \implies \mathcal{F}(x) \neq \emptyset",
        r"\vec{v} \cdot \hat{n} \times \bar{x} \to \infty",
        r"\left( \frac{\partial f}{\partial x} \right)^{\!2} \approx \lim_{h \to 0} \nabla g",
        r"\color{red}{x} + \boxed{y}",
        r"\ce{2H2 + O2 -> 2H2O}",
        r"\mathfrak{g} \oplus \mathsf{A} \otimes \mathtt{b} \pm \aleph_0",
    ] {
        for display in [true, false] {
            let (part, _, _) = ink(tex, display);
            assert!(part > 0.01, "{tex} is nearly empty: {part}");
        }
    }
}

#[test]
fn req_dgm_4_c_inline_math_stands_on_the_line_and_display_math_is_larger() {
    let backend = MathBackend;
    let inline = backend.render_math("x", false, &theme("#ffffff")).unwrap();
    let base = inline.baseline.expect("inline math has a baseline");
    // An x stands on its baseline: its lowest ink is there, to a pixel of the four-fold picture.
    let (_, _, lowest) = ink("x", false);
    assert!(
        (lowest as f32 / 4.0 - base).abs() < 0.6,
        "lowest ink {} against baseline {base}",
        lowest as f32 / 4.0
    );
    let fraction = backend
        .render_math(r"\frac{a}{b}", false, &theme("#ffffff"))
        .unwrap();
    let block = backend
        .render_math(r"\frac{a}{b}", true, &theme("#ffffff"))
        .unwrap();
    assert_eq!(block.baseline, None);
    assert!(block.height > fraction.height, "a block has room");
    assert!(
        fraction.baseline.unwrap() < fraction.height,
        "b hangs below"
    );
    assert!(inline.height < 1.2 * MATH_EM);
}

#[test]
fn req_dgm_4_d_the_color_follows_the_theme_and_the_picture_needs_no_font() {
    let light = MathBackend
        .render_math("x", true, &theme("#112233"))
        .unwrap();
    assert!(light.svg.contains("#112233"));
    assert!(!light.svg.contains("<text"), "letters are outlines");
    assert!(!light.svg.contains("href"), "nothing is loaded");
    let red = MathBackend
        .render_math(r"\textcolor{#ff0000}{x} y", true, &theme("#112233"))
        .unwrap();
    assert!(red.svg.contains("#ff0000") && red.svg.contains("#112233"));
}

#[test]
fn req_dgm_4_e_what_cannot_be_drawn_is_an_error_with_its_place() {
    let fails = |tex: &str| {
        MathBackend
            .render_math(tex, true, &theme("#ffffff"))
            .expect_err(tex)
    };
    let unknown = fails("a +\n  \\nosuchthing");
    assert_eq!(unknown.kind, ErrorKind::Syntax);
    assert_eq!(
        (unknown.line, unknown.column),
        (Some(2), Some(3)),
        "{unknown:?}"
    );
    assert_eq!(fails(r"\frac{a}").kind, ErrorKind::Syntax);
    assert_eq!(fails("  ").kind, ErrorKind::Syntax);
    let letter = fails(r"\text{日本}");
    assert_eq!(letter.kind, ErrorKind::Unsupported);
    assert!(letter.message.contains('日'), "{letter:?}");
}

/// A note from somebody else must not stop the app: nesting, macros that double and long sources end quickly.
#[test]
fn req_dgm_4_f_hostile_formulas_end_quickly() {
    let doubling = {
        let mut s = String::from(r"\def\a{xx}");
        for (from, to) in "abcdefghijklmnopqrstuvw"
            .chars()
            .zip("bcdefghijklmnopqrstuvwx".chars())
        {
            s.push_str(&format!(r"\def\{to}{{\{from}\{from}}}"));
        }
        s + r"\x"
    };
    for tex in [
        "{".repeat(9_000),
        format!("{}x{}", "{".repeat(5_000), "}".repeat(5_000)),
        r"\frac{1}{".repeat(1_500),
        r"\def\a{\a\a}\a".to_string(),
        doubling,
        "x^".repeat(9_000),
        r"\sqrt{".repeat(3_000),
        format!(r"\rule{{1000000em}}{{1000000em}}{}", "x"),
        "x".repeat(20_001),
    ] {
        let started = Instant::now();
        let result = MathBackend.render_math(&tex, true, &theme("#ffffff"));
        let shown: String = tex.chars().take(40).collect();
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{shown}: {:?}",
            started.elapsed()
        );
        if let Ok(rendered) = result {
            assert!(
                rasterize_for_display(&rendered, 1.0).is_err() || rendered.width < 8192.0,
                "{shown}"
            );
        }
    }
}
