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

/// Secret lines taken out of code sent to a model (#37), to be put back in
/// its answer: each is replaced by a numbered marker the model can carry
/// over into code it returns, so a rewrite never loses the line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Hidden {
    lines: Vec<String>,
}

impl Hidden {
    fn marker(n: usize) -> String {
        format!("[secret {n} hidden by ackyDevelop]")
    }

    /// How many lines were hidden.
    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// `text` with every line that looks like it holds a secret replaced by
    /// a marker, its indentation kept. Lines keep their numbers.
    pub fn hide(&mut self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut in_key = false;
        for whole in text.split_inclusive('\n') {
            let line = whole.trim_end_matches(['\r', '\n']);
            in_key |= line.contains("-----BEGIN ") && line.contains("PRIVATE KEY");
            if in_key || holds_one(line) {
                let body = line.trim_start();
                out.push_str(&line[..line.len() - body.len()]);
                // The same line twice gets the same marker.
                let n = match self.lines.iter().position(|l| l == body) {
                    Some(i) => i + 1,
                    None => {
                        self.lines.push(body.to_owned());
                        self.lines.len()
                    }
                };
                out.push_str(&Self::marker(n));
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

    /// Every string in `value` (at any depth) hidden as [`Hidden::hide`].
    pub fn hide_json(&mut self, value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(s) => *s = self.hide(s),
            serde_json::Value::Array(items) => items.iter_mut().for_each(|v| self.hide_json(v)),
            serde_json::Value::Object(map) => map.values_mut().for_each(|v| self.hide_json(v)),
            _ => {}
        }
    }

    /// `answer` with every marker the model kept replaced by its line.
    pub fn restore(&self, answer: &str) -> String {
        let mut out = answer.to_owned();
        // Highest first, so "secret 1" never matches the start of "secret 12".
        for (i, line) in self.lines.iter().enumerate().rev() {
            out = out.replace(&Self::marker(i + 1), line);
        }
        out
    }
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
    fn secrets_sent_to_a_model_are_hidden_and_put_back_in_its_answer() {
        let code = "func connect() {\n\tconst apiKey = \"sk-abcdefghijklmnopqrstu\"\n\
                    \tpassword := `hunter2`\n\treturn dial(apiKey)\n}\n";
        let mut hidden = Hidden::default();
        let sent = hidden.hide(code);
        assert_eq!(hidden.len(), 2);
        assert!(
            !sent.contains("sk-abc") && !sent.contains("hunter2"),
            "{sent}"
        );
        assert!(
            sent.contains("\t[secret 1 hidden by ackyDevelop]\n"),
            "indent kept: {sent}"
        );
        assert_eq!(sent.lines().count(), code.lines().count());
        assert_eq!(
            hidden.restore(&sent),
            code,
            "a rewrite that keeps them loses nothing"
        );
        // A rewrite that moves them about still gets them back.
        let answer = "func connect() error {\n\t[secret 2 hidden by ackyDevelop]\n\
                      \t[secret 1 hidden by ackyDevelop]\n\treturn dial(apiKey)\n}";
        let back = hidden.restore(answer);
        assert!(
            back.contains("\tpassword := `hunter2`\n\tconst apiKey = \"sk-"),
            "{back}"
        );
        assert_eq!(hidden.hide("ordinary(code)\n"), "ordinary(code)\n");
    }

    #[test]
    fn every_string_in_a_message_is_hidden() {
        let mut hidden = Hidden::default();
        let mut user = serde_json::json!({
            "code": "x := 1\nDB_PASSWORD=hunter2\n",
            "before": "password: hunter2",
            "nested": ["token := \"ghp_abcdefghijklmnopqrstuvwxyz0123\""],
            "path": "main.go",
        });
        hidden.hide_json(&mut user);
        let text = user.to_string();
        assert!(
            !text.contains("hunter2") && !text.contains("ghp_"),
            "{text}"
        );
        assert_eq!(user["path"], "main.go");
        assert_eq!(hidden.len(), 3);
    }

    #[test]
    fn many_secrets_are_put_back_in_the_right_places() {
        let code: String = (1..=12)
            .map(|n| format!("DB_PASSWORD_{n}=value{n}\n"))
            .collect();
        let mut hidden = Hidden::default();
        let sent = hidden.hide(&code);
        assert_eq!(hidden.restore(&sent), code);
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
