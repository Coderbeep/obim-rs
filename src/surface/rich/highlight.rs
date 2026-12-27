//! Syntax highlighting is a decoration over unchanged source. Parse a fence
//! only on first use and keep multiline lexer state across its lines.
use crate::markdown::{Block, Markdown};
use std::{collections::VecDeque, ops::Range, sync::LazyLock};
use syntect::{
    easy::HighlightLines,
    highlighting::{Color, StyleModifier, Theme, ThemeItem, ThemeSettings},
    parsing::SyntaxSet,
};

static SYNTAX: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static LIGHT_THEME: LazyLock<Theme> = LazyLock::new(|| syntax_theme(super::LIGHT));
static DARK_THEME: LazyLock<Theme> = LazyLock::new(|| syntax_theme(super::DARK));

/// Keep Syntect's language grammars and scope nesting, but use the same
/// semantic roles as @obim/editor's basic-light highlighter in both themes.
fn syntax_theme(p: super::Palette) -> Theme {
    let color = |value: u32| {
        let [_, r, g, b] = value.to_be_bytes();
        Color { r, g, b, a: 255 }
    };
    let scopes = [
        ("comment, punctuation, meta.annotation", p.muted),
        ("variable, entity.other.attribute-name, string.regexp", p.danger),
        ("constant.numeric, constant.language, storage.type.primitive, entity.name.type, support.type, support.class, entity.name.class", p.warning),
        ("string, constant.character.escape", p.success),
        ("keyword, storage.type, storage.modifier", p.primary),
        ("keyword.operator, support.function, entity.name.function, variable.function", p.link),
        ("punctuation.definition.string, punctuation.definition.string.begin, punctuation.definition.string.end", p.success),
    ].into_iter().map(|(selectors, value)| ThemeItem {
        scope: selectors.parse().expect("static syntax scopes"),
        style: StyleModifier { foreground: Some(color(value)), ..Default::default() },
    }).collect();
    Theme {
        settings: ThemeSettings {
            foreground: Some(color(p.ink)),
            ..Default::default()
        },
        scopes,
        ..Default::default()
    }
}

pub(super) type Tokens = Vec<(Range<usize>, u32)>;

/// Paint expressions and control tags without interpreting them. Unclosed
/// tokens stay literal while typing. The renderer owns diagnostics.
pub(super) fn template(line: &str, p: super::Palette) -> Tokens {
    let mut tokens = Vec::new();
    if line.len() > 8192 {
        return tokens;
    }
    let mut cursor = 0;
    while let Some(next) = line[cursor..].find('{') {
        let start = cursor + next;
        let (end, color) = match line.as_bytes().get(start + 1) {
            Some(b'{') => ("}}", p.link),
            Some(b'%') => ("%}", p.math),
            _ => {
                cursor = start + 1;
                continue;
            }
        };
        let Some(close) = line[start + 2..].find(end) else {
            break;
        };
        cursor = start + close + 4;
        tokens.push((start..cursor, color));
    }
    tokens
}

#[cfg(test)]
#[test]
fn template_syntax_tracks_multibyte_text_and_incomplete_tags() {
    let line = "星 { {% if ok %}☀ {{ name }}{% endif %} {{";
    let parts = template(line, super::LIGHT)
        .into_iter()
        .map(|(range, _)| &line[range])
        .collect::<Vec<_>>();
    assert_eq!(parts, ["{% if ok %}", "{{ name }}", "{% endif %}"]);
}

#[derive(Default)]
pub(super) struct Highlighter {
    dark: bool,
    blocks: VecDeque<(String, String, Vec<Tokens>)>,
}
impl Highlighter {
    pub fn set_dark(&mut self, dark: bool) {
        self.blocks.clear();
        self.dark = dark;
    }
    pub fn tokens(&mut self, doc: &Markdown, line: usize) -> Tokens {
        let (language, range) = match doc.lines[line].block {
            Block::Code(id) => {
                let code = &doc.code[id];
                let first = code.lines.start + usize::from(code.fenced);
                (
                    code.language.as_str(),
                    first..code.lines.end - usize::from(code.closed),
                )
            }
            Block::Metadata => (
                "yaml",
                0..doc.line_at(doc.frontmatter.as_ref().unwrap().end.saturating_sub(1)) + 1,
            ),
            _ => return vec![],
        };
        if !range.contains(&line) || language.is_empty() {
            return vec![];
        }
        if language.eq_ignore_ascii_case("mermaid") {
            return mermaid(doc.text(line), self.dark);
        }
        if range.len() > 500 {
            return vec![];
        }
        let source =
            &doc.source[doc.lines[range.start].range.start..doc.lines[range.end - 1].range.end];
        if source.len() > 48 * 1024 {
            return vec![];
        }
        if let Some((_, _, lines)) = self
            .blocks
            .iter()
            .find(|(lang, text, _)| lang == language && text == source)
        {
            return lines[line - range.start].clone();
        }
        let lang = match language {
            "rs" => "rust",
            "py" => "python",
            "ts" | "tsx" | "jsx" => "js",
            "sh" | "zsh" => "bash",
            "yml" => "yaml",
            "md" => "markdown",
            _ => language,
        };
        let Some(syntax) = SYNTAX.find_syntax_by_token(lang) else {
            return vec![];
        };
        let theme = if self.dark {
            &*DARK_THEME
        } else {
            &*LIGHT_THEME
        };
        let mut highlighter = HighlightLines::new(syntax, theme);
        let mut result = Vec::new();
        for index in range.clone() {
            let raw = doc.text(index);
            let mut colors = vec![];
            if raw.len() <= 2048 {
                let input = format!("{raw}\n");
                if let Ok(parts) = highlighter.highlight_line(&input, &SYNTAX) {
                    let mut at = 0;
                    for (style, text) in parts {
                        let c = style.foreground;
                        let rgb = (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b);
                        let end = (at + text.len()).min(raw.len());
                        if at < end {
                            colors.push((at..end, rgb))
                        }
                        at = end;
                    }
                }
            }
            result.push(colors);
        }
        let current = result[line - range.start].clone();
        if self.blocks.len() >= 12 {
            self.blocks.pop_front();
        }
        self.blocks
            .push_back((language.into(), source.into(), result));
        current
    }
}
// Syntect's bundled grammars do not include Mermaid. Highlight structural
// tokens without parsing partial graphs or mistaking comments inside labels.
fn mermaid(text: &str, dark: bool) -> Tokens {
    static TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
            r#"%%[^\r\n]*|"(?:[^"\\]|\\.)*"?|\$\$[^$]*\$\$|"#,
            r"[<ox]?[-=.~]{2,}[>ox]+|[-=.~]{2,}|",
            r"\b(?:graph|flowchart|subgraph|end|direction|LR|RL|BT|TB|TD|",
            r"sequenceDiagram|participant|actor|activate|deactivate|Note|loop|alt|else|opt|par|",
            r"classDiagram|class|stateDiagram(?:-v2)?|state|erDiagram|pie|title|section|",
            r"gantt|journey|mindmap|timeline|gitGraph|quadrantChart|xychart(?:-beta)?|",
            r"style|classDef|linkStyle|click|as|commit|branch|checkout|merge)\b"
        ))
        .unwrap()
    });
    let colors = if dark { super::DARK } else { super::LIGHT };
    let mut tokens = Vec::new();
    if text.len() <= 8192 {
        for token in TOKENS.find_iter(text) {
            let code = token.as_str();
            let color = if code.starts_with("%%") {
                colors.muted
            } else if code.starts_with('"') || code.starts_with('$') {
                if code.trim_matches('"').starts_with("$$") {
                    tokens.extend(math(code, token.start(), colors));
                    continue;
                }
                colors.italic
            } else if code.contains(['-', '=', '.', '~'])
                && !code.contains("Diagram")
                && !code.starts_with("xychart")
            {
                colors.link
            } else {
                colors.bold
            };
            tokens.push((token.range(), color));
        }
    }
    tokens
}

/// Math in Markdown starts in TeX math mode. Color a small vocabulary
/// directly over the projected bytes so a hidden prefix cannot shift runs.
pub(super) fn math(text: &str, start: usize, colors: super::Palette) -> Tokens {
    let mut at = 0;
    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    if bytes.len() > 8192 {
        return tokens;
    }
    while at < bytes.len() {
        let from = at;
        at += 1;
        let color = match bytes[from] {
            b'\\' => {
                if bytes.get(at).is_some_and(u8::is_ascii_alphabetic) {
                    while bytes.get(at).is_some_and(u8::is_ascii_alphabetic) {
                        at += 1;
                    }
                } else if let Some(ch) = text[at..].chars().next() {
                    at += ch.len_utf8();
                }
                colors.link
            }
            b'%' => {
                at = bytes.len();
                colors.muted
            }
            b'0'..=b'9' => {
                while bytes.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
                colors.italic
            }
            b'$' => colors.marker,
            b'{' | b'}' | b'^' | b'_' | b'&' => colors.bold,
            _ => continue,
        };
        tokens.push((start + from..start + at, color));
    }
    tokens
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mermaid_keeps_quotes_comments_and_unicode_labels_separate() {
        let text = r#"flowchart LR; A["🪐 %% earth"] --> B["$$\sqrt{π}$$"] %% note"#;
        for dark in [false, true] {
            let colors = if dark {
                super::super::DARK
            } else {
                super::super::LIGHT
            };
            let tokens = mermaid(text, dark)
                .into_iter()
                .map(|(r, c)| (&text[r], c))
                .collect::<Vec<_>>();
            assert!(tokens.contains(&("flowchart", colors.bold)));
            assert!(tokens.contains(&("\"🪐 %% earth\"", colors.italic)));
            assert!(tokens.contains(&("-->", colors.link)));
            assert!(tokens.contains(&(r"\sqrt", colors.link)));
            assert_eq!(tokens.last(), Some(&("%% note", colors.muted)));
        }
    }
    #[test]
    fn active_tex_in_projected_text_keeps_unicode_and_escapes() {
        let text = r"€ $β\frac{11}{2}\%\ü % note";
        let colors = super::super::DARK;
        let values = math(text, 0, colors)
            .into_iter()
            .map(|(r, c)| (&text[r], c))
            .collect::<Vec<_>>();
        assert!(values.contains(&(r"\frac", colors.link)));
        assert!(values.contains(&("11", colors.italic)));
        assert!(values.contains(&(r"\ü", colors.link)));
        assert_eq!(values.last(), Some(&("% note", colors.muted)));
    }
    #[test]
    fn fenced_code_tracks_the_editor_palette_across_theme_changes() {
        let doc = Markdown::parse(
            &crate::Session::new(
                "x".into(),
                "Field notes\n\n~~~js\n// field notes\nconst name = \"Orion\";\nreturn 15;\n~~~",
            )
            .snapshot(),
        );
        let mut syntax = Highlighter::default();
        for p in [super::super::LIGHT, super::super::DARK, super::super::LIGHT] {
            syntax.set_dark(p.dark);
            let mut ink = |line: usize, word: &str| {
                let pos = doc.text(line).find(word).unwrap();
                syntax
                    .tokens(&doc, line)
                    .into_iter()
                    .find(|(range, _)| range.contains(&pos))
                    .unwrap()
                    .1
            };
            assert_eq!(ink(3, "field"), p.muted);
            assert_eq!(ink(4, "Orion"), p.success);
            assert_eq!(ink(5, "15"), p.warning);
            assert_eq!(syntax.blocks.len(), 1);
        }
    }

    #[test]
    fn rust_multiline_tokens_and_cache() {
        let doc = Markdown::parse(
            &crate::Session::new("x".into(), "```rust\n/* one\ntwo */\nlet x = 12;\n```")
                .snapshot(),
        );
        let mut colors = Highlighter::default();
        assert_eq!(colors.tokens(&doc, 1)[0].1, colors.tokens(&doc, 2)[0].1);
        assert!(colors.tokens(&doc, 3).len() >= 3);
        assert!(colors.tokens(&doc, 4).is_empty());
        assert_eq!(colors.blocks.len(), 1);
    }
}
