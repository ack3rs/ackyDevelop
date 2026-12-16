//! What an MCP client may never be given (#34). Its answers usually end up
//! with a model, so Ackers' rule applies: no `.env` files, keys or
//! credentials. Protected files are refused whole
//! (`suggestions::never_send`); in anything else, lines that look like they
//! hold a secret are replaced.

use std::sync::LazyLock;

use regex::Regex;

/// Put in place of a line, so the client knows something was there.
pub const HIDDEN: &str = "[hidden by ackyDevelop: this line looks like it holds a secret]";

/// `text` with every line that looks like it holds a secret hidden. Lines
/// keep their numbers.
pub fn hide(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_key = false;
    for whole in text.split_inclusive('\n') {
        let line = whole.trim_end_matches(['\r', '\n']);
        in_key |= line.contains("-----BEGIN ") && line.contains("PRIVATE KEY");
        if in_key || holds_one(line) {
            out.push_str(HIDDEN);
        } else {
            out.push_str(line);
        }
        if line.contains("-----END ") {
            in_key = false;
        }
        out.push_str(&whole[line.len()..]);
    }
    out
}

/// Whether `line` looks like it holds a secret. Hiding too much only costs
/// a look in the editor, so this errs that way.
pub fn holds_one(line: &str) -> bool {
    static SHAPES: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?x) ://[^/\s@]*:[^/\s@]+@                       # in an address
            | (?i:\b(bearer|basic)\s+[a-z0-9._~+/=-]{12,})      # a header
            | \b(gh[pousr]_|github_pat_|glpat-|xox[abprs]-|xai-|sk-|hf_)[A-Za-z0-9_-]{16,}
            | \bAKIA[0-9A-Z]{16}\b | \bAIza[0-9A-Za-z_-]{30,}
            | \beyJ[A-Za-z0-9_-]{8,}\.eyJ                      # a signed token
            ",
        )
    });
    // name = "value", "name": 'value', name := `value`
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r#"([A-Za-z0-9_.-]+)["']?\s*(?::=|=>|=|:)\s*["'`]([^"'`]+)["'`]"#)
    });
    // name: value, or NAME = value, as in YAML and Makefiles
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"^\s*(?:-\s+|export\s+)?([A-Za-z0-9_.-]+)(?::\s+|\s*[:?]?=\s*)(\S.*)$")
    });
    crate::project_dir::sets_a_secret(line)
        || SHAPES.is_match(line)
        || QUOTED.captures_iter(line).any(|c| secret(&c[1], &c[2]))
        || PLAIN.captures(line).is_some_and(|c| {
            let (name, value) = (&c[1], c[2].trim());
            // `token = next()` is code; `TOKEN = next` and `token: x` aren't.
            let setting = name == name.to_uppercase() || !c[0].contains('=');
            setting && secret(name, value) || random(name, value)
        })
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

fn secret(name: &str, value: &str) -> bool {
    // A bare "key" is usually a map's, and `${NAME}` only says where it is.
    let bare = matches!(name.to_ascii_lowercase().as_str(), "key" | "keys");
    let elsewhere = value.starts_with("${") || value.starts_with("$(") || value.starts_with("{{");
    !bare && !elsewhere && crate::project_dir::secret_like(name)
}

/// `SOME_NAME=` and a long run of random-looking characters, as `env` prints.
fn random(name: &str, value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    let has = |test: fn(&char) -> bool| value.chars().any(|c| test(&c));
    name == name.to_uppercase()
        && value.len() >= 20
        && !value.starts_with('/')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+/=_-".contains(c))
        && has(char::is_ascii_digit)
        && has(char::is_ascii_lowercase)
        && has(char::is_ascii_uppercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_that_hold_secrets_are_hidden() {
        for line in [
            "export GROK_API_KEY=xai-123",
            "DB_PASSWORD = hunter2",
            "  api_key: \"abc123\"",
            "password: hunter2",
            "\"clientSecret\": \"abc\",",
            "const apiToken = \"abc123\"",
            "token := `abc123`",
            "url: https://me:hunter2@example.com/x",
            "Authorization: Bearer abcdefghijkl",
            "log ghp_abcdefghijklmnopqrstuvwxyz0123456789",
            "AKIAABCDEFGHIJKLMNOP",
            "SOME_HOST=Zk3Jd8fKq29sLmPx7VbN4tRw",
        ] {
            assert_eq!(hide(line), HIDDEN, "{line}");
        }
    }

    #[test]
    fn ordinary_code_is_left_alone() {
        let code = "key := os.Getenv(\"API_KEY\")\nfor key, value := range tokens {\n\
                    func (t *Token) Next() bool {\ntoken = next()\n  key: value.Name,\n\
                    PATH=/usr/local/bin:/usr/bin\nGOFLAGS=-mod=mod\npassword: ${DB_PASSWORD}\n\
                    <input type=\"password\" name=\"password\">\nif token == \"\" {\n\
                    \"key\": \"name\",\nVERSION=1.2.3\n\n// the secret: patience\n";
        assert_eq!(hide(code), code);
    }

    #[test]
    fn a_private_key_is_hidden_to_its_end() {
        let begin = ["-----BEGIN RSA PRIVATE", " KEY-----"].concat();
        let end = ["-----END RSA PRIVATE", " KEY-----"].concat();
        let text = format!("a\r\n{begin}\nMIIE\nabcd\n{end}\nb");
        let hidden = format!("a\r\n{HIDDEN}\n{HIDDEN}\n{HIDDEN}\n{HIDDEN}\nb");
        assert_eq!(hide(&text), hidden, "line numbers stay the same");
    }
}
