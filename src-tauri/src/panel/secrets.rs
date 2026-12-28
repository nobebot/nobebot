//! Takes keys and passwords out of a text before it is saved. It knows how they
//! usually look, so it can miss an unusual one.

use std::sync::LazyLock;

use regex::{Captures, Regex};

/// What is left of them.
const MASK: &str = "•••";

/// Tokens that can be recognized by their form alone.
static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    let forms = [
        // Private keys, also when the end is missing.
        r"(?s:-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----|\z))",
        r"\bsk-[A-Za-z0-9_-]{16,}",
        r"\b[srp]k_(?:live|test)_[A-Za-z0-9]{10,}",
        r"\bwhsec_[A-Za-z0-9+/=]{16,}",
        r"\bgh[pousr]_[A-Za-z0-9]{20,}",
        r"\bgithub_pat_[A-Za-z0-9_]{20,}",
        r"\bglpat-[A-Za-z0-9_.-]{16,}",
        r"\bxox[a-z]-[A-Za-z0-9-]{10,}",
        r"\bxapp-[A-Za-z0-9-]{10,}",
        r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
        r"\bAIza[A-Za-z0-9_-]{30,}",
        r"\bya29\.[A-Za-z0-9_-]{20,}",
        r"\bGOCSPX-[A-Za-z0-9_-]{16,}",
        r"\bnpm_[A-Za-z0-9]{30,}",
        r"\bpypi-[A-Za-z0-9_-]{30,}",
        r"\bhf_[A-Za-z0-9]{20,}",
        r"\bdop_v1_[a-f0-9]{32,}",
        r"\bSG\.[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{16,}",
        r"\bAGE-SECRET-KEY-1[A-Z0-9]{20,}",
        r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*",
    ];
    Regex::new(&forms.join("|")).unwrap()
});

/// In an address, between the name and the computer.
static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(://[^\s/:@]*:)([^\s/@]+)@").unwrap());

static HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(\bauthorization["']?\s*[:=]\s*["']?(?:[a-z]+\s+)?|\bbearer\s+)([^\s"',;]{6,})"#,
    )
    .unwrap()
});

/// Something with a name that says what it is.
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    let value = r#"("[^"\n]*"|'[^'\n]*'|[^\s"',;]+)"#;
    let name = r"[\w.-]*(?:passw(?:or)?d|passphrase|passwort|has[łl]o|pwd|secret|token|credential|api[_-]?key|access[_-]?key|private[_-]?key|auth[_-]?key|encryption[_-]?key)[\w.-]*";
    Regex::new(&format!(
        r#"(?i)((--{name})[ =]|({name})["'`]?\s*(?::=|=>|=|:)\s*|\b(?:password|passphrase|has[łl]o|pin)\s+(?:is|to|jest|brzmi)\s*:?\s+){value}"#
    ))
    .unwrap()
});

pub fn redact(text: &str) -> String {
    let text = TOKENS.replace_all(text, MASK);
    let text = ADDRESS.replace_all(&text, format!("${{1}}{MASK}@"));
    let hide = |parts: &Captures| {
        if has_digit(&parts[2]) {
            format!("{}{MASK}", &parts[1])
        } else {
            parts[0].to_owned()
        }
    };
    let text = HEADER.replace_all(&text, hide);
    let hide = |parts: &Captures| {
        let value = &parts[4];
        let bare = value.trim_matches(['"', '\'']);
        let quote = &value[..(value.len() - bare.len()) / 2];
        let name = parts.get(3).map_or("", |name| name.as_str());
        if is_secret(name, &parts[1], bare, !quote.is_empty()) {
            format!("{}{quote}{MASK}{quote}", &parts[1])
        } else {
            parts[0].to_owned()
        }
    };
    NAMED.replace_all(&text, hide).into_owned()
}

/// Whether a text contains something that must not be written down.
pub fn has_secret(text: &str) -> bool {
    redact(text) != text
}

/// Programs also have types, variables and settings with such names.
fn is_secret(name: &str, start: &str, value: &str, is_quoted: bool) -> bool {
    const WORDS: &[&str] = &[
        "true",
        "false",
        "null",
        "none",
        "nil",
        "undefined",
        "string",
        "str",
        "bool",
        "boolean",
        "number",
        "int",
        "any",
        "unknown",
        "required",
        "optional",
        "text",
        "password",
        "bytes",
    ];
    let first = value.chars().next();
    // Refers to a value that is somewhere else.
    let is_reference = first.is_none_or(|first| "$%<{[(&*•".contains(first))
        || [
            "process.", "os.", "env.", "import.", "self.", "this.", "config.",
        ]
        .iter()
        .any(|start| value.starts_with(start))
        || value.contains('(');
    if is_reference || WORDS.contains(&value.to_lowercase().as_str()) {
        return false;
    }
    let name = name.to_lowercase();
    let is_password = ["pass", "pwd", "hasło", "haslo"]
        .iter()
        .any(|part| name.contains(part));
    let is_sentence = name.is_empty() && !start.starts_with("--");
    // `TOKEN=abc` is one, but `token: abc` is often only a part of a sentence.
    let is_assigned = start.trim_end().ends_with('=') || start.starts_with("--");
    let is_odd = has_digit(value) || value.chars().any(|char| char.is_ascii_punctuation());
    if is_sentence {
        is_odd
            && value
                .trim_end_matches(['.', '!', '?'])
                .chars()
                .any(|char| !char.is_alphabetic())
    } else {
        is_password || is_assigned || is_quoted && value.len() >= 8 || is_odd && value.len() >= 8
    }
}

fn has_digit(text: &str) -> bool {
    text.chars().any(|char| char.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_keys_and_passwords() {
        // In parts, so that nobody takes them for real ones.
        let token = |start: &str| format!("{start}{}", "a1B2".repeat(10));
        for start in [
            "sk-",
            "ghp_",
            "github_pat_",
            "glpat-",
            "xoxb-",
            "npm_",
            "hf_",
            "AIza",
        ] {
            let text = redact(&format!("Use {} here.", token(start)));
            assert_eq!(text, "Use ••• here.", "{start}");
        }
        for (text, expected) in [
            ("AKIAIOSFODNN7EXAMPLE x", "••• x"),
            ("eyJhbGciOiJI.eyJzdWIiOiIx.c2lnbmF0dXJl", "•••"),
            (
                "a\n-----BEGIN RSA PRIVATE KEY-----\nMII\n-----END RSA PRIVATE KEY-----\nb",
                "a\n•••\nb",
            ),
            ("-----BEGIN OPENSSH PRIVATE KEY-----\nb3Blbn", "•••"),
            (
                "postgres://me:p4ss@localhost/db",
                "postgres://me:•••@localhost/db",
            ),
            (
                "curl -H 'Authorization: Bearer abc.123-x' x",
                "curl -H 'Authorization: Bearer •••' x",
            ),
            (
                "Authorization: Basic dXNlcjpwYXNz1",
                "Authorization: Basic •••",
            ),
            ("DB_PASSWORD=kotek npm start", "DB_PASSWORD=••• npm start"),
            ("export API_KEY=\"abcdefgh\"", "export API_KEY=\"•••\""),
            ("SECRET_KEY = 'x1'", "SECRET_KEY = '•••'"),
            ("{\"password\": \"kotek\"}", "{\"password\": \"•••\"}"),
            ("password: hunter2, name: Jan", "password: •••, name: Jan"),
            (
                "mysql --password kotek --user jan",
                "mysql --password ••• --user jan",
            ),
            ("deploy --auth-token=abc", "deploy --auth-token=•••"),
            ("Moje hasło to kotek123 i już", "Moje hasło to ••• i już"),
            ("Hasło: kotek", "Hasło: •••"),
            ("the password is hunter2", "the password is •••"),
        ] {
            assert_eq!(redact(text), expected);
            assert!(has_secret(text));
            assert!(!has_secret(expected), "{expected}: nothing is left to hide");
        }
    }

    #[test]
    fn leaves_everything_else_alone() {
        for text in [
            "Dodaj pole na hasło i przycisk „Zaloguj”.",
            "Hasło to podstawa bezpieczeństwa.",
            "The bearer authentication does not work yet.",
            "const token = getToken();",
            "password: string",
            "token: number of tokens",
            "PASSWORD=$DB_PASSWORD npm start",
            "secret = process.env.SECRET",
            "npm run test:gra -- --watch",
            "http://localhost:5173/a@b",
            "sk-learn i desk-top",
            "The key idea: keep it short.",
        ] {
            assert_eq!(redact(text), text);
        }
    }
}
