//! Evidence for a math action, before the document and typesetter checks.
//! TeX commands and their text arguments are not ordinary prose.
use regex::Regex;
use std::sync::LazyLock;

pub(in crate::standalone) fn looks_like_math(text: &str) -> bool {
    static TEX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\(?:begin|end|text\w*|operatorname|mathrm)\s*\{[^{}]*\}|\\[a-zA-Z]{2,}")
            .unwrap()
    });
    const EXCLUDE: &[&str] = &[
        "://", ":\\", "[[", "](", "==", "=>", "!=", ":=", "+=", "::", "--", "++",
    ];
    let text = text.trim();
    if !text.contains(char::is_alphanumeric)
        || text.contains(['$', '`', '"', '#'])
        || EXCLUDE.iter().any(|token| text.contains(token))
        || text.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with("- ") || line.starts_with("* ") || line.starts_with("> ")
        })
    {
        return false;
    }

    let plain = TEX.replace_all(text, " ");
    let tex = plain != text;
    if !tex && text.contains([':', ';', '\\']) {
        return false;
    }
    // A whole environment or an expression with several operators can
    // contain descriptive indices, units and TeX labels of arbitrary length.
    // The full expression still has to parse and render before it is offered.
    if tex
        && (text.starts_with("\\begin{") && text.contains("\\end{")
            || (text.starts_with('\\') || text.contains('=') || text.contains("_{"))
                && TEX.find_iter(text).take(2).count() == 2
                && plain
                    .split_whitespace()
                    .filter(|s| s.chars().all(char::is_alphabetic) && s.chars().count() > 2)
                    .take(2)
                    .count()
                    < 2)
    {
        return true;
    }
    // A sentence that mentions a symbol must not turn into a display equation.
    const FUNCTIONS: &[&str] = &[
        "sin", "cos", "tan", "cot", "exp", "log", "lim", "min", "max", "det", "arg", "mod", "sup",
        "inf", "sqrt", "frac",
    ];
    if plain
        .split(|c: char| !c.is_alphabetic())
        .any(|word| word.chars().count() > 2 && !FUNCTIONS.contains(&word))
    {
        return false;
    }
    if tex {
        return true;
    }

    let grouped = text.contains("_{") || text.contains("^{");
    if text.contains(['{', '}']) && !grouped {
        return false;
    }
    if let Some((lhs, rhs)) = text.split_once('=') {
        // A compact key=value assignment needs an additional math signal
        // unless the left side is a single variable.
        if lhs.len() > 1
            && lhs.bytes().all(|c| c.is_ascii_alphabetic())
            && rhs.chars().all(char::is_alphanumeric)
        {
            return false;
        }
        return !lhs.trim().is_empty() && !rhs.trim().is_empty();
    }
    if text.contains([
        '∫', '∑', '∏', '≈', '≤', '≥', '√', '±', '≠', '×', '÷', '∂', '∈', '∉', '∞', '∇', '∪', '∩',
        '∀', '∃', '⊗', '⊕', '⇔', '⇒', '∝',
    ]) {
        return true;
    }
    // A lone hyphen, slash or underscore is as likely to be part of a name.
    static EXPRESSION: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"[\p{L}\d)\]](?:[⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻₀-₉]|_[a-zA-Z0-9]|\s*[\^+<>−]\s*[-+({\p{L}\d]|\s+[-*/]\s+[\p{L}\d(])",
        )
        .unwrap()
    });
    grouped || EXPRESSION.is_match(text)
}

// Only rewrite unambiguous plain notation. Mixing in an extra script can
// change the scope of an existing exponent, escape or TeX text argument.
pub(in crate::standalone) fn normalize(text: &str) -> String {
    if text.contains(['\\', '{', '}']) {
        return text.to_owned();
    }
    // TeX normally treats newlines as spaces. Keep separate plain equations
    // on distinct rows so x=1 and y=2 never render as x=1y=2.
    if text.contains('\n') && !text.contains('&') && text.lines().all(looks_like_math) {
        let align_equals = text.lines().all(|line| line.matches('=').count() == 1);
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let rows = text
            .lines()
            .map(|line| {
                let row = normalize(line);
                if align_equals {
                    row.replacen('=', "&=", 1)
                } else {
                    format!("&{row}")
                }
            })
            .collect::<Vec<_>>()
            .join(&format!(" \\\\{eol}"));
        return format!("\\begin{{aligned}}{eol}{rows}{eol}\\end{{aligned}}");
    }
    if text.contains(['^', '_']) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some((marker, digit)) = script(c)
            && out.ends_with(|ch: char| ch.is_alphanumeric() || matches!(ch, ')' | ']' | '}'))
        {
            out.push(marker);
            out.push('{');
            out.push(digit);
            while let Some((next_marker, next_digit)) = chars.peek().and_then(|&ch| script(ch))
                && marker == next_marker
            {
                out.push(next_digit);
                chars.next();
            }
            out.push('}');
            continue;
        }
        let operator = match c {
            '%' => r"\%",
            '×' => r"\times",
            '÷' => r"\div",
            '≤' => r"\leq",
            '≥' => r"\geq",
            '≠' => r"\neq",
            '≈' => r"\approx",
            '±' => r"\pm",
            _ => {
                out.push(if c == '−' { '-' } else { c });
                continue;
            }
        };
        out.push_str(operator);
        if chars.peek().is_some_and(char::is_ascii_alphabetic) {
            out.push(' ');
        }
    }
    out
}

fn script(c: char) -> Option<(char, char)> {
    const PLAIN: &[u8] = b"0123456789+-";
    for (marker, digits) in [('^', "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻"), ('_', "₀₁₂₃₄₅₆₇₈₉₊₋")]
    {
        if let Some(i) = digits.chars().position(|d| d == c) {
            return Some((marker, PLAIN[i] as char));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognize_expressions_before_treating_the_lines_as_a_list() {
        for input in [
            "x² + y²",
            "x_{k+1} = x_k + Δ",
            "v₀t + ½at²",
            "f'(x) = lim_{h → 0} (f(x + h) − f(x)) / h",
            "P(A | B) = P(B | A) P(A) / P(B)",
            "x + y",
            "x^2",
            "t⁻²",
            "x_i",
            "x / y",
            "α ≤ β",
            "x = 2\ny = 3",
            r"\int_0^1 x^2 \,dx",
            r"\begin{aligned}
a &= \frac{b}{c} \\
d &= e \quad \text{for all real values}
\end{aligned}",
        ] {
            assert!(looks_like_math(input), "{input}");
        }
    }

    #[test]
    fn prose_markdown_and_code_are_not_equations() {
        for input in [
            "Send the report\nCheck the results",
            "Buy 3 × apples",
            r"Remember to revise \frac{1}{2} later.",
            "size=42",
            "id=42",
            "let a = b",
            "x = { y: 1 }",
            "x == y",
            "x => y",
            "f(x) = 2;",
            "C++",
            "https://a.b/?q=x^2",
            "x = ",
            "$x^2$",
            "- x²\n- y²",
        ] {
            assert!(!looks_like_math(input), "{input}");
        }
    }

    #[test]
    fn convert_plain_scripts_and_operators_only() {
        assert_eq!(
            normalize("x=1\ny≥2"),
            "\\begin{aligned}\n&x=1 \\\\\n&y\\geq2\n\\end{aligned}"
        );
        assert_eq!(normalize("x = 25%"), r"x = 25\%");
        assert_eq!(
            normalize("x^2=a\r\ny_i=b"),
            "\\begin{aligned}\r\nx^2&=a \\\\\r\ny_i&=b\r\n\\end{aligned}"
        );
        assert_eq!(normalize("v₁₂²−3×x≤y"), r"v_{12}^{2}-3\times x\leq y");
        assert_eq!(normalize("x⁻² ≥ 0 ≠ y"), r"x^{-2} \geq 0 \neq y");
        for input in [r"\text{m²}", r"\×", "x^2²", "x_{1}²", "²x"] {
            assert_eq!(normalize(input), input);
        }
    }
}
