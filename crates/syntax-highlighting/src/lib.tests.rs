use ratatui::style::Color;
use two_face::theme::EmbeddedThemeName;

use super::SyntaxHighlighter;

#[test]
fn module_and_jsx_files_are_colored_as_their_language() {
    let highlighter = SyntaxHighlighter::new(EmbeddedThemeName::CatppuccinMocha, Color::White);
    let code = "import { spawn } from \"node:child_process\";\nconst view = <App name=\"x\" />;\n";
    let colors = |path: &str| {
        highlighter
            .highlight_snippet(path, code)
            .concat()
            .into_iter()
            .map(|token| token.color)
            .collect::<Vec<_>>()
    };
    for colored in ["start-web.js", "view.tsx"] {
        assert!(
            colors(colored).iter().any(|color| *color != Color::White),
            "{colored} is colored"
        );
    }
    for (path, read_as) in [
        ("start-web.mjs", "start-web.js"),
        ("start-web.cjs", "start-web.js"),
        ("view.jsx", "view.tsx"),
        ("START-WEB.MJS", "start-web.js"),
        ("mjs", "js"),
        ("jsx", "tsx"),
    ] {
        assert_eq!(colors(path), colors(read_as), "{path}");
    }
}

fn colored(code: &str) -> Vec<(String, Color)> {
    SyntaxHighlighter::new(EmbeddedThemeName::CatppuccinMocha, Color::White)
        .highlight_snippet("main.blood", code)
        .concat()
        .into_iter()
        .map(|token| (token.text.trim().to_owned(), token.color))
        .collect()
}

const MAUVE: Color = Color::Rgb(0xcb, 0xa6, 0xf7);
const GREEN: Color = Color::Rgb(0xa6, 0xe3, 0xa1);
const BLUE: Color = Color::Rgb(0x89, 0xb4, 0xfa);

#[test]
fn blood_interpolation_is_code_and_ends_with_its_braces() {
    let tokens = colored("let s = \"a ${if x { f(1) } else { 2 }} b\"\nreturn s\n");
    for expected in [
        ("\"a", GREEN),
        ("if", MAUVE),
        ("f", BLUE),
        ("else", MAUVE),
        ("b\"", GREEN),
        ("return", MAUVE),
    ] {
        assert!(
            tokens.contains(&(expected.0.to_owned(), expected.1)),
            "{expected:?} in {tokens:?}"
        );
    }
    let condition = tokens.iter().find(|(text, _)| text.starts_with('x'));
    assert_ne!(condition.unwrap().1, GREEN, "{tokens:?}");
}

#[test]
fn blood_strings_end_where_the_language_ends_them() {
    for string in [
        "r#\"a \"quoted\" ${x} b\"#",
        "\"\"\"\n    a \"quoted\" b\n    \"\"\"",
    ] {
        let tokens = colored(&format!("let s = {string}\nreturn s\n"));
        assert!(
            tokens.contains(&("return".to_owned(), MAUVE)),
            "{string} leaks: {tokens:?}"
        );
        assert!(
            tokens
                .iter()
                .any(|(text, color)| text.contains("quoted") && *color == GREEN),
            "{string}: {tokens:?}"
        );
    }
}

#[test]
fn blood_concurrency_words_are_names_in_a_condition() {
    let color = |code: &str| {
        colored(code)
            .into_iter()
            .find(|(text, _)| text.contains("all"))
            .unwrap()
            .1
    };
    assert_eq!(color("all { f() }\n"), MAUVE);
    assert_ne!(color("if all { f() }\n"), MAUVE);
}
